//! Serving this window's vault to other machines.
//!
//! The desktop app's half of server mode. Everything about *how* a vault is
//! served lives in [`jatayu_server`]; what is here is the part that only
//! makes sense with a window in front of it -- turning it on from a settings
//! pane, showing a link and a QR code, listing the devices that have paired,
//! and taking one away again.
//!
//! # One runtime, one service
//!
//! The server runs on Tauri's own runtime and over the *same* [`Service`] the
//! window uses. Not a copy, and not a second runtime. A second runtime would
//! double the blocking pool and, worse, would mean the vault's one-writer rule
//! was being kept by two sets of threads that know nothing about each other. The
//! same service is also what makes a write from a phone appear in this window:
//! there is one vault handle and one event sink, fanned out to both.
//!
//! # Composing with MCP
//!
//! [`crate::mcp::Mcp`] is a second, independent switch over the same
//! service, and it wants a say in the same fan-out. Neither module reaches
//! into the other's state to get it: `start`, `stop` and `stop_and_remember`
//! below only start and stop the listener itself, and it is
//! [`crate::state::AppState::recompose_events`] -- called by `commands.rs`
//! right after any of them returns -- that asks both switches for their
//! current sink and folds them together through [`crate::fanout::compose`].
//! That used to be seven call sites in `commands.rs` each remembering to ask
//! the *other* listener for its sink, and forgetting one silently dropped a
//! stream rather than failing loudly.
//!
//! # One registry, handed in
//!
//! [`crate::mcp::Mcp`] is also a second, independent switch over the same
//! *device list* -- a paired phone and an issued MCP token are rows in the
//! one `devices.json`. Every method below that touches it therefore takes
//! an `&Registry` or `Arc<Registry>` from its caller rather than opening
//! the file itself; `commands.rs` gets that handle from
//! [`crate::state::AppState::registry`], which opens it once for the whole
//! process. See [`jatayu_server::Registry`]'s own doc for why a second
//! `Registry::open` of the same file is a bug and not just untidiness.

use jatayu_server::{Broadcaster, Config, Registry, Server};
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::events::EventSink;
use serde::Serialize;
use std::sync::{Arc, Mutex};

use crate::listener::Listener;

/// What the settings pane draws.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareStatus {
    pub sharing: bool,
    /// Where it is actually answering, which is not what was asked for when the
    /// listen address named every interface.
    pub address: Option<String>,
    /// Addresses this machine can be reached at, for the picker.
    pub addresses: Vec<String>,
    pub port: u16,
    pub allow_remote_unlock: bool,
    pub devices: Vec<jatayu_server::DeviceInfo>,
    /// The outstanding invitation, if somebody pressed "add a device".
    pub invitation: Option<jatayu_server::pairing::Invitation>,
    /// How many clients have an event stream open right now.
    pub listeners: usize,
}

#[derive(Default)]
pub struct Sharing {
    listener: Listener<Arc<Server>>,
    /// Kept across a stop and start so the broadcaster's own state --
    /// nothing today, but see `Broadcaster`'s own doc -- does not have to be
    /// rebuilt for no reason when somebody toggles the switch.
    ///
    /// Holds no [`Registry`] of its own: the device list is
    /// [`crate::state::AppState`]'s to open, once, and every method here
    /// that needs it is handed the same `Arc` that a running server
    /// authenticates against, whether or not one happens to be running.
    parts: Mutex<Option<SharedParts>>,
    /// Shared with the control socket, which offers to pair on `jatayu
    /// pair`'s behalf and puts what it offered here, so this pane shows it
    /// and can withdraw it like one made from the pane.
    invitation: Arc<Mutex<Option<jatayu_server::pairing::Invitation>>>,
    /// The control socket `jatayu pair` asks for a link, answering for as
    /// long as the listener is (see [`jatayu_server::control`]). Dropping it
    /// stops it.
    #[cfg(unix)]
    control: Mutex<Option<jatayu_server::control::Answering>>,
    /// The announcement on the local network, held for as long as the
    /// listener is. Never set for the loopback listener, and dropped (which
    /// withdraws it) wherever the listener stops.
    announcer: Mutex<Option<jatayu_server::discovery::Announcer>>,
}

struct SharedParts {
    broadcaster: Arc<Broadcaster>,
}

impl Sharing {
    /// Where the configuration, the certificate and the device list live.
    ///
    /// The application's own configuration directory, never the vault: a
    /// Postgres vault can be served from two machines and each has its own
    /// devices, and `jatayu backup` copies a vault, so a private key kept
    /// there would end up in every backup somebody ever made.
    fn dir() -> std::path::PathBuf {
        jatayu_vault::config_dir()
    }

    pub fn config() -> Config {
        Config::load(&Self::dir())
    }

    /// Change whether a connected computer may unlock the vault.
    ///
    /// Not a restart. It used to be one, and a restart rebinds the port --
    /// which races the old listener's shutdown, and losing that race left
    /// sharing switched off with "address already in use" behind it. The
    /// server holds it as an atomic and reads it per request.
    pub fn set_remote_unlock(
        &self,
        registry: &Registry,
        allow: bool,
    ) -> CommandResult<ShareStatus> {
        self.listener.with(|running| {
            if let Some(running) = running {
                running.server.set_allow_remote_unlock(allow);
            }
        });
        let dir = Self::dir();
        let mut config = Config::load(&dir);
        config.allow_remote_unlock = allow;
        config.save(&dir)?;
        Ok(self.status(registry))
    }

    /// Start answering.
    ///
    /// `registry` is the process's one [`Registry`] over `devices.json` --
    /// see this module's doc's "One registry, handed in" -- and is handed
    /// straight to [`jatayu_server::prepare_with`] rather than opened
    /// again here. The caller -- `commands.rs` -- is the one that points the
    /// service's events at the window and every other listener, by calling
    /// [`crate::state::AppState::recompose_events`] once this returns; see
    /// the module doc's "Composing with MCP".
    pub async fn start(
        &self,
        service: Arc<jatayu_service::Service>,
        mut config: Config,
        registry: Arc<Registry>,
    ) -> CommandResult<ShareStatus> {
        // Awaited, not merely signalled: what follows binds an address, and
        // the old listener may still be holding it.
        self.stop_and_wait().await;
        jatayu_server::install_crypto_provider();

        let dir = Self::dir();
        // Where it was asked to answer, unless that is an address this
        // machine no longer has -- see `addresses::bindable`. Only for this
        // run: what was chosen is what is saved, so the address is used again
        // the day it is back.
        let mut serving = config.clone();
        serving.listen = jatayu_server::addresses::bindable(config.listen);
        if serving.listen != config.listen {
            tracing::warn!(
                chosen = %config.listen,
                instead = %serving.listen,
                "this computer no longer has the address sharing was set to answer on; \
                 answering on every network instead"
            );
        }
        let parts = jatayu_server::prepare_with(&dir, &serving, registry.clone())?;
        let broadcaster = parts.broadcaster.clone();

        let vault_path = service.get().map(|v| v.path().to_path_buf());
        let name = service.get().map(|v| v.name()).unwrap_or_else(|| "Jatayu".into());
        let running = jatayu_server::start(service, parts, &serving, name).await?;
        // Findable by other machines on this network while it is on, under
        // this machine's name rather than the vault's (which is often its
        // owner's). Nothing listens for it, so nothing is lost where the
        // network will not carry it. Announced only once the listener is
        // kept: a failed save below drops `running`, which stops the server,
        // and an announcement made before it would outlive it.
        let address = running.address;
        let fingerprint = running.fingerprint().to_string();

        config.enabled = true;
        config.save(&dir)?;
        *self.parts.lock().unwrap() = Some(SharedParts { broadcaster });
        #[cfg(unix)]
        if let Some(vault_path) = vault_path {
            self.serve_control(&running, &vault_path).await;
        }
        #[cfg(not(unix))]
        let _ = vault_path;
        self.listener.set(running);
        *self.announcer.lock().unwrap() = jatayu_server::discovery::Announcer::start_for(
            &jatayu_server::discovery::machine_name(),
            address,
            &fingerprint,
        );
        Ok(self.status(&registry))
    }

    /// Serve `service` on this computer's loopback address only, for
    /// `JATAYU_FORCE_REMOTE` (see `commands::force_remote`), and answer the
    /// invitation of a *desktop* pairing -- so this same app can pair with
    /// itself and go through the network path for everything.
    ///
    /// Not the person's sharing: nothing is saved (sharing stays as they left
    /// it for the next start), the port is whichever the system gives, the
    /// address never leaves the machine, and a connected computer may unlock
    /// the vault, since the lock screen is how the test gets in.
    ///
    /// `service` is a second one over the same vault, with no window: the
    /// window's own is the client's, and a client that is also the server
    /// would be looking at itself.
    pub async fn start_loopback(
        &self,
        service: Arc<jatayu_service::Service>,
        registry: Arc<Registry>,
    ) -> CommandResult<jatayu_server::pairing::Invite> {
        self.stop_and_wait().await;
        jatayu_server::install_crypto_provider();

        let dir = Self::dir();
        let mut config = Config::load(&dir);
        config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        config.allow_remote_unlock = true;
        let parts = jatayu_server::prepare_with(&dir, &config, registry)?;
        let broadcaster = parts.broadcaster.clone();
        // This service's only sink: what a client hears is what the server
        // says, as it is with a server nobody sits at.
        service.set_events(broadcaster.clone());

        let name = service.get().map(|v| v.name()).unwrap_or_else(|| "Jatayu".into());
        let running = jatayu_server::start(service, parts, &config, name).await?;
        let invite = jatayu_server::pairing::Invite {
            host: running.address.to_string(),
            fingerprint: running.fingerprint().to_string(),
            code: running.server.registry.new_pairing_code_without_password(),
            name: running.server.name.clone(),
            user: String::new(),
        };
        *self.parts.lock().unwrap() = Some(SharedParts { broadcaster });
        self.listener.set(running);
        Ok(invite)
    }

    /// Answer `jatayu pair` for the vault at `vault_path` while `running`
    /// is. Not fatal: sharing works without it, and the command says it
    /// found nothing to ask.
    #[cfg(unix)]
    async fn serve_control(
        &self,
        running: &jatayu_server::Running<Arc<Server>>,
        vault_path: &std::path::Path,
    ) {
        let shown = self.invitation.clone();
        let pairing = jatayu_server::control::Pairing {
            server: running.server.clone(),
            listen: running.address,
            on_invite: Some(Arc::new(move |invitation| {
                *shown.lock().unwrap() = Some(invitation.clone());
            })),
        };
        let path = jatayu_server::control::socket_path(vault_path);
        match jatayu_server::control::serve(path, pairing).await {
            Ok(stop) => *self.control.lock().unwrap() = Some(stop),
            Err(e) => {
                tracing::warn!(error = %e.message, "`jatayu pair` will not find this vault")
            }
        }
    }

    fn stop_control(&self) {
        #[cfg(unix)]
        if let Some(answering) = self.control.lock().unwrap().take() {
            answering.stop();
        }
    }

    /// [`Sharing::stop_control`], waiting until its socket is gone: for a
    /// caller about to answer at the same path.
    async fn stop_control_and_wait(&self) {
        #[cfg(unix)]
        {
            let answering = self.control.lock().unwrap().take();
            if let Some(answering) = answering {
                answering.stop_and_wait().await;
            }
        }
    }

    /// Stop answering. Paired devices are remembered.
    pub fn stop(&self) {
        self.stop_control();
        *self.announcer.lock().unwrap() = None;
        self.listener.stop();
        *self.invitation.lock().unwrap() = None;
    }

    /// Stop answering, and wait for the socket to be released.
    ///
    /// For a caller that is about to bind the same address. Signalling a
    /// shutdown is not the same as having shut down.
    pub async fn stop_and_wait(&self) {
        self.stop_control_and_wait().await;
        *self.announcer.lock().unwrap() = None;
        *self.invitation.lock().unwrap() = None;
        self.listener.stop_and_wait().await;
    }

    /// Stop answering, and remember not to start next time.
    ///
    /// As with `start`, the caller recomposes the event fan-out once this
    /// returns; nothing here touches `service.set_events` any more.
    pub fn stop_and_remember(&self, registry: &Registry) -> CommandResult<ShareStatus> {
        self.stop();
        let dir = Self::dir();
        let mut config = Config::load(&dir);
        config.enabled = false;
        config.save(&dir)?;
        Ok(self.status(registry))
    }

    /// Offer to pair, for the next five minutes.
    pub fn invite(&self, registry: &Registry) -> CommandResult<ShareStatus> {
        self.invite_as(registry, false)
    }

    /// [`Sharing::invite`], for another *desktop* of the person's own when
    /// `desktop` is true: what pairs with that code is a desk, not a phone.
    ///
    /// A desktop paired this way is trusted to be where the person sits --
    /// the assistant here may reach it to open a link, ask a question or type
    /// -- and may move a secret once it has shown the vault password
    /// (`Ctx::require_trusted`). Everything else about the pairing, and the
    /// five minutes, is the same; the code is the only difference, so the
    /// kind is chosen by what the person pressed here and never by what the
    /// other computer asks for.
    pub fn invite_as(&self, registry: &Registry, desktop: bool) -> CommandResult<ShareStatus> {
        let invitation = self.listener.with(|running| {
            let running =
                running.ok_or_else(|| CommandError::new("not_sharing", "turn sharing on first"))?;
            let code = running.server.registry.new_pairing_code_as(desktop);
            Ok::<_, CommandError>(jatayu_server::pairing::invitation(
                &advertised_host(running),
                running.fingerprint(),
                &code,
                &running.server.name,
            ))
        })?;
        *self.invitation.lock().unwrap() = Some(invitation);
        Ok(self.status(registry))
    }

    /// Withdraw the offer.
    pub fn cancel_invite(&self, registry: &Registry) -> ShareStatus {
        self.listener.with(|running| {
            if let Some(running) = running {
                running.server.registry.clear_pairing_code();
            }
        });
        *self.invitation.lock().unwrap() = None;
        self.status(registry)
    }

    pub fn revoke(&self, registry: &Registry, id: &str) -> CommandResult<ShareStatus> {
        registry.revoke(id)?;
        Ok(self.status(registry))
    }

    /// Is a server actually listening right now?
    pub fn is_running(&self) -> bool {
        self.listener.is_running()
    }

    /// This switch's own contribution to the event fan-out, if it is on.
    ///
    /// `None` when off -- not when `parts` merely still holds the last
    /// session's broadcaster, which it does even while stopped (see
    /// `parts`'s own doc), because nothing should be told to fan events out
    /// to a broadcaster nobody is running a server against any more.
    pub fn sink(&self) -> Option<Arc<dyn EventSink>> {
        if !self.is_running() {
            return None;
        }
        self.parts.lock().unwrap().as_ref().map(|p| p.broadcaster.clone() as Arc<dyn EventSink>)
    }

    /// `registry` is read directly rather than through `parts`: it is the
    /// same [`Arc`] whether or not a server happens to be running right
    /// now, so there is no "sharing is off" fallback to open a second copy
    /// of the file for -- see this module's doc's "One registry, handed
    /// in".
    pub fn status(&self, registry: &Registry) -> ShareStatus {
        self.listener.with(|running| {
            let config = Self::config();
            ShareStatus {
                sharing: running.is_some(),
                address: running.map(|r| r.address.to_string()),
                addresses: advertisable_addresses(),
                port: config.listen.port(),
                // From the running server when there is one, because it is
                // live there and the file is only where it is remembered.
                allow_remote_unlock: running
                    .map(|r| r.server.allow_remote_unlock())
                    .unwrap_or(config.allow_remote_unlock),
                devices: registry.devices(),
                invitation: self.invitation.lock().unwrap().clone(),
                listeners: self
                    .parts
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|p| p.broadcaster.listeners())
                    .unwrap_or(0),
            }
        })
    }
}

/// The address to put in a pairing link: see
/// [`jatayu_server::addresses::link_host`].
fn advertised_host(running: &jatayu_server::Running<Arc<Server>>) -> String {
    jatayu_server::addresses::link_host(running.address)
}

/// The addresses worth offering, best first: a tailnet address, then the
/// home network's. See [`jatayu_server::addresses`] for the order and for
/// what is left out.
///
/// `pub(crate)` rather than private: [`crate::mcp::Mcp`] offers the same
/// picker for the same reason, over a listener that defaults to loopback
/// instead of every interface.
pub(crate) fn advertisable_addresses() -> Vec<String> {
    jatayu_server::addresses::advertisable().into_iter().map(|ip| ip.to_string()).collect()
}
