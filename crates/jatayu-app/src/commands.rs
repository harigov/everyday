//! What the webview can call.
//!
//! A small, fixed set, where there were ninety. Everything a vault can be
//! asked to do is in [`jatayu_service`] now and is reached through
//! [`call`], which takes a name and a bag of JSON and hands back JSON. What
//! is left here is the handful of things that are about *this process*
//! rather than about a vault.
//!
//! # Which things, and why they cannot be commands
//!
//! * **Opening and creating a vault**, and `bootstrap`, which decides what this
//!   session is about. A vault is handed to a service; a service does not go
//!   looking for one, and a remote client must not be able to make the server
//!   open a different vault.
//! * **`ready_to_close`**, which destroys the window.
//! * **The tray**, which is a platform menu this process owns, and the badge
//!   on the application's icon, which is the same kind of thing.
//! * **`put_blob`**, which is bytes rather than JSON -- see its own comment.
//! * **`send_message`**, which answers with a stream rather than a value.
//!
//! # `async fn`, always
//!
//! A `#[tauri::command]` on a *synchronous* function is dispatched inline on
//! the thread that runs the platform's UI loop, so it does not merely miss the
//! blocking pool -- it holds the window while it runs. Everything here is
//! `async` and the service does its own hop to the blocking pool inside.

use jatayu_core::VaultStatus;
#[cfg(desktop)]
use jatayu_core::{Journal, VaultConfig};
use jatayu_service::Ctx;
use jatayu_service::agent::AgentEvent;
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::service::blocking;
use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{Manager, State};

#[cfg(desktop)]
use crate::badge::Badge;
use crate::remote::{self, Remote};
use crate::remotes;
use crate::state::AppState;
#[cfg(desktop)]
use crate::tray::{Tray, TrayItem};
#[cfg(desktop)]
use jatayu_server::admin::wire::AdminOp;
use jatayu_server::client::{Connection, RemoteClient};
#[cfg(desktop)]
use jatayu_service::shellview::BadgeSources;

/// What the interface needs before any vault is open.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub vault_exists: bool,
    /// The vault location in play: the one last opened if it is still there,
    /// otherwise where a new vault would be created.
    pub default_path: PathBuf,
    /// Every backend this build can open, with the fields each one needs
    /// configuring. The setup screen renders these rather than knowing that
    /// Postgres exists.
    pub backends: Vec<jatayu_core::BackendInfo>,
    pub status: Option<VaultStatus>,
    /// The command surface this build speaks. The interface does not use it;
    /// it is here so that a mismatch is visible in a bug report.
    pub protocol: u32,
    /// Vaults on other computers this copy has paired with, most recent last.
    /// The picker offers them beside "open a vault".
    pub remotes: Vec<Connection>,
    /// The connection this window is on, if it is on one.
    pub remote: Option<Connection>,
    /// Whether this machine holds the key to the local vault, so that it
    /// opens without a password when the process starts. Off unless somebody
    /// turned it on; see `autounlock`.
    pub opens_itself: bool,
    /// The phone shell: always a remote client, so the setup screen offers
    /// the vaults it has paired with and a pairing link, and never a vault of
    /// its own. Also what tells the interface to lay itself out for a phone
    /// and to leave alone what the shell does not have -- the tray, the
    /// OS-wide keys, the microphone. See `mobile`.
    pub mobile: bool,
}

#[cfg(desktop)]
/// Turn "open this vault without a password" on or off, for this machine.
///
/// The password is asked for on the way *on* rather than taken from the open
/// vault, because this is the one switch whose whole effect is that the
/// password stops being needed -- so pressing it should cost the password
/// once, from somebody who knows it, rather than being available to anybody
/// who wandered past an unlocked screen.
#[tauri::command]
pub async fn set_opens_itself(
    state: State<'_, AppState>,
    on: bool,
    password: Option<String>,
) -> CommandResult<bool> {
    // The key of a vault on another computer is that computer's business: this
    // switch is about the one held here, which this window is not looking at.
    if state.is_remote() {
        return Err(CommandError::new(
            jatayu_service::error::codes::UNSUPPORTED,
            "this window is looking at a vault on another computer; its key is kept there",
        ));
    }
    let Some(path) = state.service().last_path() else {
        return Err(CommandError::new("no_vault", "no vault is open"));
    };
    // Off the async runtime, all of it. The keychain is a blocking call on
    // every platform and on Linux it is a D-Bus round trip that can sit there
    // for the length of an unlock prompt -- and a Tauri worker held for that
    // long is a window that has stopped answering.
    if !on {
        let at = path.clone();
        // `get`, not `require`: a vault that is not currently open has
        // nothing to flip the cached flag on, and forgetting the keychain
        // entry must still succeed regardless.
        let vault = state.service().get();
        return blocking(move || {
            jatayu_vault::autounlock::forget(&at)?;
            // Brings the stored `autoLockSeconds`/`forgetKeySeconds` straight
            // back into effect -- see `Vault::seconds_until_forget_key`. The
            // settings themselves were never touched, only this cached bit.
            if let Some(vault) = &vault {
                vault.set_key_in_keychain(false);
            }
            Ok(false)
        })
        .await;
    }
    let vault = state.service().require()?;
    blocking(move || {
        let key = vault.export_data_key(password.as_deref())?;
        jatayu_vault::autounlock::remember(&path, &key)?;
        // From this moment, signing in to this computer is what unlocks this
        // vault, so its own idle timer stops forgetting the key -- see
        // `Vault::seconds_until_forget_key`.
        vault.set_key_in_keychain(true);
        Ok(true)
    })
    .await
}

#[tauri::command]
pub async fn bootstrap(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Bootstrap> {
    // A window already looking at another machine's vault is not one that
    // should quietly open a local one underneath it.
    if state.is_remote() {
        return Ok(remote_bootstrap(&state).await);
    }

    #[cfg(mobile)]
    {
        // A phone holds no vault of its own -- see `mobile` -- so there is
        // nothing to look for on disk, open or resume serving.
        let _ = app;
        Ok(Bootstrap {
            vault_exists: false,
            default_path: PathBuf::new(),
            backends: Vec::new(),
            status: None,
            protocol: jatayu_service::PROTOCOL,
            remotes: remotes::list(),
            remote: None,
            opens_itself: false,
            mobile: true,
        })
    }
    #[cfg(desktop)]
    bootstrap_local(app, state).await
}

/// [`bootstrap`] for a window already looking at a vault on another computer.
async fn remote_bootstrap(state: &AppState) -> Bootstrap {
    let session = state.session().as_session();
    Bootstrap {
        vault_exists: true,
        default_path: jatayu_vault::default_vault_dir(),
        backends: jatayu_vault::available_backends(),
        status: session.status().await,
        protocol: jatayu_service::PROTOCOL,
        remotes: remotes::list(),
        remote: session.connection(),
        // The vault's own key is the other computer's business and this
        // switch, for a vault there, is about what this device keeps: its
        // half of the key, which the server unwraps after a restart. See
        // `enable_remote_unlock`.
        opens_itself: match session.connection() {
            Some(connection) => {
                blocking(move || Ok(remotes::has_unlock_key(&connection))).await.unwrap_or(false)
            }
            None => false,
        },
        mobile: cfg!(mobile),
    }
}

/// Whether `JATAYU_FORCE_REMOTE` asks for the network path. Only `1`: a
/// variable that is set to anything else, or empty, is not a request.
#[cfg(desktop)]
fn forced(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "1")
}

#[cfg(desktop)]
fn force_remote_wanted() -> bool {
    forced(std::env::var_os("JATAYU_FORCE_REMOTE").as_deref())
}

/// Held while the test mode below makes its connection, so two windows
/// bootstrapping together make one.
#[cfg(desktop)]
static FORCE_REMOTE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Test mode, `JATAYU_FORCE_REMOTE=1`: after this computer's vault is open,
/// serve it from a second service of this same process on a loopback port, pair
/// this same app to that as a desktop, and look at it through the connection --
/// so every feature runs over the network path on one machine, the way it
/// would against a server elsewhere. Meant for testing the desktop as a client
/// without a second computer; entirely inert when the variable is not `1`.
///
/// What it does, in order:
///
/// 1. Lets go of the vault in the window's own service (`connect` would anyway)
///    and opens it again in a new one with the scheduler, jobs, supervisor and
///    chat links of a real server, whose only events are its server's stream.
///    Where this machine holds the vault's key it is unlocked as it was;
///    otherwise the lock screen is the remote one and the password unlocks it
///    over the wire.
/// 2. Starts the loopback server (`Sharing::start_loopback`): 127.0.0.1, a
///    port the system chooses, nothing saved of the person's sharing settings.
/// 3. Pairs with it as a desktop, so the desk, the panel and the typist are
///    lent to it as they would be to a server on another computer, and
///    attaches. The pairing is not remembered: the next start makes its own.
///
/// A failure after step 1 is returned, not papered over: the window has
/// nothing to look at, and a test that thinks it ran over the network when it
/// did not is worse than one that stops.
#[cfg(desktop)]
async fn force_remote(
    app: &tauri::AppHandle,
    state: &State<'_, AppState>,
) -> CommandResult<Connected> {
    let local = state.service();
    let path = local
        .last_path()
        .ok_or_else(|| CommandError::new("no_vault", "no vault is open to look at remotely"))?;
    let key = {
        let at = path.clone();
        blocking(move || Ok(jatayu_vault::autounlock::recall(&at))).await?
    };

    // The vault's write lock is one process's one holder: the window's service
    // lets go before the server's takes it.
    local.close().await;
    let opened = {
        let at = path.clone();
        blocking(move || jatayu_vault::open(&at).map_err(CommandError::from)).await?
    };
    let server = Arc::new(jatayu_service::Service::new());
    server.remember(&path);
    let vault = server.set(opened);
    let was_locked = !vault.is_unlocked();
    let invite = {
        let registry = state.registry()?;
        state.sharing().start_loopback(server.clone(), registry).await?
    };

    let (stop, listen) = tokio::sync::watch::channel(false);
    // For the life of the process, as the window's own scheduler is.
    std::mem::forget(stop);
    tauri::async_runtime::spawn(jatayu_service::scheduler::run(server.clone(), listen.clone()));
    tauri::async_runtime::spawn(jatayu_service::jobs::run(server.clone(), listen));
    server.set_supervisor(Arc::new(jatayu_service::supervisor::Supervisor::new(server.events())));
    server.set_chat_runner(Arc::new(jatayu_chat::Runner));
    let started = server.clone();
    blocking(move || {
        // The same gate as the unlock command takes, so a lock (or the idle
        // auto-lock) cannot land between the unlock and the tasks starting.
        let _gate = started.lock_gate_blocking();
        if let Some(key) = key
            && !vault.is_unlocked()
            && vault.unlock_with_key(key.as_str()).is_ok()
        {
            vault.set_key_in_keychain(true);
        }
        // What the window's own bootstrap does once the key is in.
        if was_locked && vault.is_unlocked() {
            started.unlocked();
        } else {
            started.start_refreshers();
        }
        Ok(())
    })
    .await?;

    // The code `start_loopback` minted needs no password: nobody was shown
    // it, and this process holds the vault already.
    let (client, _token) =
        RemoteClient::pair(&invite, "This computer (forced remote)", None).await?;
    tracing::info!(host = %invite.host, "JATAYU_FORCE_REMOTE: looking at this vault over loopback");
    attach(app, state, client).await
}

/// [`bootstrap`] for a window on this computer's own vault: open the one last
/// opened, unlock it if this machine holds its key, and resume serving it
/// wherever that was on.
#[cfg(desktop)]
async fn bootstrap_local(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Bootstrap> {
    let service = state.service();
    // Prefer the vault this user last had open. Only fall back to the default
    // location when nothing was recorded or what was recorded is gone -- an
    // external disk that is not plugged in should show the setup screen, not an
    // error about a path the user cannot see.
    let path = service
        .last_path()
        .filter(|p| jatayu_vault::exists(p))
        .unwrap_or_else(jatayu_vault::default_vault_dir);
    let backends = jatayu_vault::available_backends();

    // Whether the keychain held a key for the vault, when this call asked it
    // -- the same lookup `autounlock::enabled` would make again below.
    let mut recalled = None;
    // Open eagerly so an unencrypted vault is usable immediately and an
    // encrypted one can name itself on the lock screen.
    if service.get().is_none() && jatayu_vault::exists(&path) {
        let opened = {
            let path = path.clone();
            blocking(move || jatayu_vault::open(&path).map_err(CommandError::from)).await
        };
        match opened {
            Ok(vault) => {
                service.remember(&path);
                let vault = service.set(vault);
                // If this machine has been told to, open it without asking.
                // Best effort in every direction: a keychain that cannot be
                // reached, or a key that no longer fits because the password
                // was changed elsewhere, is a lock screen -- which is what
                // would have happened anyway.
                //
                // Off the runtime, because this is the startup path and the
                // keychain can block: a window that has drawn nothing yet
                // must not be waiting on D-Bus.
                let at = path.clone();
                let was_locked = !vault.is_unlocked();
                let unlocked = blocking(move || {
                    let Some(key) = jatayu_vault::autounlock::recall(&at) else {
                        return Ok(false);
                    };
                    if !vault.is_unlocked() {
                        vault.unlock_with_key(key.as_str())?;
                    }
                    // The recalled key is what just opened this vault, or was
                    // already right for it -- either way the keychain holds a
                    // working key for it right now, so the idle timer that
                    // forgets the key for lack of activity has nothing left
                    // to protect against: a reboot gets it back on its own.
                    // Signing in to this computer *is* unlocking this vault
                    // from here on, until somebody turns the switch off or
                    // locks it themselves. See
                    // `Vault::seconds_until_forget_key`.
                    vault.set_key_in_keychain(true);
                    Ok(true)
                })
                .await;
                match unlocked {
                    Ok(found) => {
                        recalled = Some(found);
                        // `Service::set`, moments ago, saw this vault still
                        // locked and had nothing of mail's to open; the key
                        // the keychain just supplied is what makes it usable
                        // now, so mail's storage and its account tasks start
                        // here rather than waiting for a lock/unlock cycle
                        // nothing in this path will ever ask for.
                        //
                        // Off the runtime, like the steps before it: opening
                        // mail's index and starting every task is
                        // synchronous work, and this window is still waiting
                        // to draw. Not `blocking`, whose caller is a command
                        // whose own writes it reports.
                        let after = service.clone();
                        let started = tauri::async_runtime::spawn_blocking(move || {
                            // Held across the start, like the unlock command.
                            let _gate = after.lock_gate_blocking();
                            if was_locked {
                                after.unlocked();
                            } else {
                                after.start_refreshers();
                            }
                        })
                        .await;
                        if let Err(e) = started {
                            tracing::warn!(error = %e, "could not start the vault's tasks");
                        }
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "the key in the keychain did not open the vault");
                    }
                }
            }
            // A vault we cannot open is not fatal: the interface should still
            // start and be able to say why.
            Err(e) => tracing::warn!(error = %e, "could not open the vault at startup"),
        }
    }

    // A machine that was sharing when it was shut down is sharing when it
    // comes back, and the same is true of MCP. Done here rather than in
    // `setup` because there is nothing to serve until a vault is open, and
    // this is the call that opens it. Not fatal in either case, and not a
    // dialog: a port already taken, or a network that is not up yet, should
    // not stop somebody reading their journal, and each pane says what
    // happened when somebody goes looking.
    let sharing_config = crate::sharing::Sharing::config();
    resume_listener(
        sharing_config.enabled
            && service.get().is_some()
            && !state.sharing().is_running()
            && state.sink().is_some(),
        "sharing this vault",
        async || {
            let registry = state.registry()?;
            state.sharing().start(service.clone(), sharing_config, registry).await?;
            state.recompose_events();
            Ok(())
        },
    )
    .await;

    let mcp_config = crate::mcp::Mcp::config();
    resume_listener(
        mcp_config.enabled
            && service.get().is_some()
            && !state.mcp().is_running()
            && state.sink().is_some(),
        "serving MCP",
        async || {
            let registry = state.registry()?;
            state.mcp().start(service.clone(), mcp_config, registry).await?;
            state.recompose_events();
            Ok(())
        },
    )
    .await;

    let web_config = crate::web::WebAccess::config();
    resume_listener(
        web_config.enabled
            && service.get().is_some()
            && !state.web().is_running()
            && state.sink().is_some(),
        "web access",
        async || {
            let registry = state.registry()?;
            state
                .web()
                .start(service.clone(), registry, crate::web::assets(&app), web_config, false)
                .await?;
            state.recompose_events();
            Ok(())
        },
    )
    .await;

    // Test mode: look at this very vault through the network path. See
    // `force_remote`. After everything above, so the vault is open and, where
    // this machine holds its key, unlocked, exactly as a person would find it.
    if force_remote_wanted() && service.get().is_some() {
        let _one_at_a_time = FORCE_REMOTE.lock().await;
        if !state.is_remote() {
            force_remote(&app, &state).await?;
        }
        return Ok(remote_bootstrap(&state).await);
    }

    Ok(Bootstrap {
        vault_exists: jatayu_vault::exists(&path),
        opens_itself: match recalled {
            Some(found) => found,
            None => {
                let at = path.clone();
                blocking(move || Ok(jatayu_vault::autounlock::enabled(&at))).await?
            }
        },
        default_path: path,
        backends,
        status: service.get().map(|v| v.status()),
        protocol: jatayu_service::PROTOCOL,
        remotes: remotes::list(),
        remote: None,
        mobile: false,
    })
}

#[cfg(desktop)]
/// Start a listener again on the way up, if it was on when the process last
/// stopped.
///
/// `bootstrap` used to have two copies of this shape, one for sharing and one
/// for MCP, differing only in which config, which switch and which words go
/// in the warning. `should_resume` is the caller's whole gate -- config
/// enabled, a vault open, not already running, a window sink to compose
/// around -- computed there because it names two different switches and two
/// different configs and there is nothing generic left to say about it here.
async fn resume_listener(
    should_resume: bool,
    what: &str,
    start: impl AsyncFnOnce() -> CommandResult<()>,
) {
    if !should_resume {
        return;
    }
    if let Err(e) = start().await {
        tracing::warn!(error = %e, "could not resume {what}");
    }
}

#[cfg(desktop)]
#[tauri::command]
pub async fn create_vault(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: PathBuf,
    name: String,
    backend: String,
    // `settings` is whatever the chosen backend asked for in its spec -- a
    // connection URL, a schema name -- and is absent for a local vault. It is
    // sealed under the vault key once the vault exists; see `VaultHeader`.
    settings: Option<jatayu_core::BackendSettings>,
    password: Option<String>,
) -> CommandResult<VaultStatus> {
    if let Some(p) = password.as_deref() {
        jatayu_vault::validate_password(p)?;
    }
    let settings = settings.unwrap_or_default();
    // Checked here as well as inside `create`, so a missing connection URL is a
    // message on the setup screen and not a half-made vault directory.
    jatayu_vault::validate_settings(&backend, &settings)?;
    let config = VaultConfig {
        name,
        backend,
        settings,
        password,
        kdf: Default::default(),
        auto_lock_seconds: 15 * 60,
        // Never, by default. The machine holding a vault serves it -- to its
        // own window, to a phone, to the assistant -- and a key that went
        // away because one keyboard was idle would take all of that with it.
        forget_key_seconds: 0,
    };
    let service = state.service();
    close_app_windows(&app).await;
    state.disconnect();
    service.close().await;
    let created = {
        let path = path.clone();
        blocking(move || {
            let vault = jatayu_vault::create(&path, config)?;
            // A vault with no journal is a dead end; give it one.
            vault.save_journal(&Journal::new("Journal"))?;
            Ok(vault)
        })
        .await?
    };
    service.remember(&path);
    let vault = service.set(created);
    service.start_refreshers();
    Ok(vault.status())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn open_vault(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: PathBuf,
) -> CommandResult<VaultStatus> {
    let service = state.service();
    // Windows of apps first: they hold what was typed in them for the vault
    // being left.
    close_app_windows(&app).await;
    // Back to a vault in this process, if this window was looking elsewhere.
    state.disconnect();
    // Release the vault we already hold first. Its write lock is this process's,
    // and opening a second vault -- including the same one again -- while still
    // holding it would come up read-only. See `Service::close`.
    service.close().await;
    let opened = {
        let path = path.clone();
        blocking(move || jatayu_vault::open(&path).map_err(CommandError::from)).await?
    };
    service.remember(&path);
    let vault = service.set(opened);
    service.start_refreshers();
    Ok(vault.status())
}

/// Run any command in the service by name.
///
/// The one entry point for everything the interface does to a vault. `args` is
/// the same bag of named arguments each command took as separate parameters
/// before, so nothing about the wire changed when they moved.
///
/// `request_id` is minted by the interface for a write. It does nothing on a
/// local vault, where a command cannot half-happen, and everything on a remote
/// one -- see `jatayu_service::idempotency`. Carrying it on both paths is
/// what keeps the two identical.
///
/// Stamped with the window it came from -- see `windows::ctx_for` -- so a
/// write made in a window of one app reaches the main window's lists, and
/// the other way round.
///
/// Two checks come before the service sees anything, both in `guard` and both
/// for the case that script in a window is not the interface. A window that
/// is not the main window or an app window runs only the service commands its
/// own page uses. And a connection that would run a program on this computer
/// -- added, or changed to run a different one -- is put to the person in a
/// dialog of the platform's own, which no script can click, before the
/// service is asked to make it.
#[tauri::command]
pub async fn call(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    name: String,
    args: Option<Value>,
    request_id: Option<String>,
) -> CommandResult<Value> {
    crate::guard::check_window_call(webview.label(), &name)?;
    let args = args.unwrap_or(Value::Null);
    // For a vault anywhere: what the question is about is read through the
    // session, so a script in a window gets the dialog it cannot click with a
    // vault on another computer too; see `guard::confirm_call`.
    let session = state.session().as_session();
    crate::guard::confirm_call(webview.app_handle(), &session, &name, &args).await?;
    let ctx = ctx_for(webview.label()).with_request_id(request_id);
    session.call(ctx, &name, args).await
}

// ---- looking at another computer's vault --------------------------------

/// Every server this copy has paired with.
#[tauri::command]
pub async fn list_remotes() -> CommandResult<Vec<Connection>> {
    Ok(remotes::list())
}

/// Jatayu servers nearby: announced on this network, or answering on the
/// tailnet. Lists only -- connecting still needs a code or a password. See
/// `jatayu_server::discovery`.
#[cfg(desktop)]
#[tauri::command]
pub async fn find_servers() -> CommandResult<Vec<jatayu_server::discovery::FoundServer>> {
    Ok(jatayu_server::discovery::find(std::time::Duration::from_secs(3)).await)
}

/// What connecting answers with.
///
/// Both halves, because the caller needs both and cannot derive either from
/// the other. The interface used to match the new connection out of the list
/// by comparing the vault's *name*, which is wrong the moment somebody has two
/// machines each holding a vault called "Journal" -- and that is not an exotic
/// case, it is the default name.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Connected {
    pub status: VaultStatus,
    pub connection: Connection,
}

/// Pair with a server from the link somebody copied, and connect to it.
///
/// `password` is the vault's, which the server asks for before it spends the
/// code: a link on its own does not add a vault.
///
/// One command rather than pair-then-connect, for the reason `subscribe_calendar`
/// is one command: the two are not independent. A pairing that succeeded and a
/// connection that then failed would leave a row in the picker whose token the
/// user has no way to know is good.
#[tauri::command]
pub async fn connect_remote(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    link: String,
    password: Option<String>,
) -> CommandResult<Connected> {
    let invite = jatayu_server::pairing::parse(&link)
        .map_err(|message| CommandError::new("invalid", message))?;
    // Off the async workers: on a Mac it starts `scutil` and waits for it.
    let device_name = tauri::async_runtime::spawn_blocking(device_name)
        .await
        .unwrap_or_else(|_| "A computer".to_string());
    let password = password.filter(|p| !p.is_empty());
    let (client, token) = RemoteClient::pair(&invite, &device_name, password.as_deref()).await?;
    remotes::remember(client.connection(), &token)?;
    attach(&app, &state, client).await
}

/// A link to a server, read for signing in or joining: a pairing link or an
/// invitation link, with or without a code in it.
///
/// [`jatayu_server::pairing::parse`] insists on a code, which a sign-in has
/// none of; the invitation link a person is handed carries its code and the
/// name they were invited as, and both are read so neither is typed twice.
fn read_server_link(link: &str) -> CommandResult<jatayu_server::pairing::Invite> {
    jatayu_server::pairing::parse_server_link(link)
        .map_err(|message| CommandError::new("invalid", message))
}

/// This computer's name for the server's device list, without blocking the
/// async workers (on a Mac it starts `scutil` and waits for it).
async fn this_device_name() -> String {
    tauri::async_runtime::spawn_blocking(device_name)
        .await
        .unwrap_or_else(|_| "A computer".to_string())
}

/// Sign in to a server holding several people's vaults, as `user`, and
/// connect to that person's vault.
///
/// `desktop` is whether this device lends its desk to the server (the
/// assistant opening a link, typing where this keyboard has focus); a phone
/// does not. The answer is [`connect_remote`]'s.
#[tauri::command]
pub async fn connect_remote_login(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    link: String,
    user: String,
    password: String,
    desktop: Option<bool>,
) -> CommandResult<Connected> {
    let invite = read_server_link(&link)?;
    // An invitation link names who it is for; a sign-in typed over it wins.
    let user = Some(user.trim()).filter(|u| !u.is_empty()).unwrap_or(&invite.user);
    if user.is_empty() || password.is_empty() {
        return Err(CommandError::new("invalid", "enter your name and your password"));
    }
    let device_name = this_device_name().await;
    // This device's earlier row for the same person on the same server, which
    // the server revokes once this sign-in succeeds.
    let replaces = remotes::previous_device(&invite.host, &invite.fingerprint, user);
    let (client, token) = RemoteClient::login(
        &invite,
        user,
        &password,
        &device_name,
        desktop.unwrap_or(cfg!(desktop)),
        replaces,
    )
    .await?;
    remotes::remember(client.connection(), &token)?;
    attach(&app, &state, client).await
}

/// What joining a server answers with: [`Connected`], and the recovery code
/// to show once. It is the person's only way back in if the password is
/// forgotten -- nobody on the server can reset it -- and it is not kept
/// anywhere this can show it again.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrolledRemote {
    #[serde(flatten)]
    pub connected: Connected,
    pub recovery_code: String,
}

/// Join a server holding several people's vaults with an invitation, choosing
/// a password, and connect to the vault that makes.
///
/// The person's time zone is this computer's: the server has no other way to
/// know when their day starts, and it is theirs to change afterwards.
#[tauri::command]
pub async fn enroll_remote(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    link: String,
    code: String,
    password: String,
    desktop: Option<bool>,
) -> CommandResult<EnrolledRemote> {
    let invite = read_server_link(&link)?;
    // The code in an invitation link is used when none is typed.
    let code = Some(code.trim()).filter(|c| !c.is_empty()).unwrap_or(&invite.code);
    if code.is_empty() || password.is_empty() {
        return Err(CommandError::new(
            "invalid",
            "enter the invitation code and choose a password",
        ));
    }
    let device_name = this_device_name().await;
    let zone = jiff::tz::TimeZone::system().iana_name().map(str::to_string);
    let (client, token, recovery_code) = RemoteClient::enroll(
        &invite,
        code,
        &password,
        &device_name,
        desktop.unwrap_or(cfg!(desktop)),
        zone.as_deref(),
    )
    .await?;
    remotes::remember(client.connection(), &token)?;
    let connected = attach(&app, &state, client).await?;
    Ok(EnrolledRemote { connected, recovery_code })
}

/// The connection this window is on, and its client, or why this is not a
/// vault on another computer.
fn this_remote(state: &AppState) -> CommandResult<Arc<Remote>> {
    match state.session() {
        crate::state::SessionHandle::Remote(remote) => Ok(remote),
        crate::state::SessionHandle::Local(_) => Err(CommandError::new(
            jatayu_service::error::codes::UNSUPPORTED,
            "this window is looking at a vault on this computer; its key is kept here",
        )),
    }
}

/// Let this device open the vault on the server after the server restarts,
/// without the password.
///
/// The password is asked for here, as for `set_opens_itself`: the switch's
/// whole effect is that the password stops being needed from this device.
/// This device makes a key of its own and keeps it in its keychain; the
/// server keeps the vault's key wrapped under it, beside this device's entry
/// in its device list, and sends it back to nobody. Anyone using this device
/// while it is on can open the vault; revoking the device on the server ends
/// that.
///
/// The key is kept *first*, so a server that took the wrapped key can never
/// be left holding one nothing here can open. If the server then refuses
/// (a wrong password, a vault with no password), the key kept is dropped
/// again -- or, if this device had a working one already, put back.
#[tauri::command]
pub async fn enable_remote_unlock(
    state: State<'_, AppState>,
    password: String,
) -> CommandResult<bool> {
    let remote = this_remote(&state)?;
    let connection = remote.client.connection().clone();
    let key = jatayu_core::crypto::KeyText::new(jatayu_core::hex::encode(
        jatayu_core::crypto::SecretKey::random().expose(),
    ));
    let (kept, held) = (connection.clone(), key);
    // Off the async runtime: the keychain is a blocking call everywhere.
    let (previous, key) = blocking(move || {
        let previous = remotes::unlock_key(&kept);
        remotes::put_unlock_key(&kept, &held)?;
        Ok((previous, held))
    })
    .await?;
    let sent = remote.client.enable_device_unlock(&Ctx::local(), &password, key.as_str()).await;
    if let Err(e) = sent {
        let _ = blocking(move || {
            match previous {
                Some(old) => {
                    let _ = remotes::put_unlock_key(&connection, &old);
                }
                None => remotes::forget_unlock_key(&connection),
            }
            Ok(())
        })
        .await;
        return Err(e);
    }
    Ok(true)
}

/// Stop this device opening the vault on the server after a restart: the
/// server drops its half, then this device drops its own.
///
/// In that order, so a server that could not be reached leaves the key where
/// it is and the switch can be tried again, rather than a device that
/// forgot a key the server still honours.
#[tauri::command]
pub async fn disable_remote_unlock(state: State<'_, AppState>) -> CommandResult<bool> {
    let remote = this_remote(&state)?;
    remote.client.disable_device_unlock(&Ctx::local()).await?;
    let connection = remote.client.connection().clone();
    blocking(move || {
        remotes::forget_unlock_key(&connection);
        Ok(())
    })
    .await?;
    Ok(false)
}

// ---- when the server restarts ------------------------------------------------
//
// On a server holding several people's vaults a restart leaves every vault
// locked until somebody unlocks it, and a phone with its app closed is told
// nothing. The server can send one fixed sentence -- "<server> restarted. Please
// unlock your diary." -- to a topic of the person's own on an ntfy server the
// administrator runs, or to an address they give. The contact is kept by the
// *server*, in its directory, because it has to be there while the person's vault
// is locked; so these are calls the server answers itself, ahead of the vault
// (`jatayu_server::wake::intercept`), and the shell only carries them.
//
// None of them reads or writes anything in the vault. On a personal server they
// are refused here, before a request is made.

/// The remote this window is on, if it is a person's on a server holding
/// several: the only kind the restart notice is for.
fn this_person_remote(state: &AppState) -> CommandResult<Arc<Remote>> {
    let remote = match state.session() {
        crate::state::SessionHandle::Remote(remote) => remote,
        crate::state::SessionHandle::Local(_) => {
            return Err(CommandError::new(
                jatayu_service::error::codes::UNSUPPORTED,
                "this window is looking at a vault on this computer, which is not restarted \
                 from somewhere else",
            ));
        }
    };
    if remote.client.connection().user.is_empty() {
        return Err(CommandError::new(
            jatayu_service::error::codes::UNSUPPORTED,
            "only a server holding several people's vaults sends a notice when it restarts",
        ));
    }
    Ok(remote)
}

/// How the server reaches this person while their vault is locked: the ntfy
/// topic and the address it would use, what the administrator has switched on,
/// and the server's name. Nothing in it is from the vault.
#[tauri::command]
pub async fn get_wake_contact(state: State<'_, AppState>) -> CommandResult<Value> {
    let remote = this_person_remote(&state)?;
    remote.client.call(&Ctx::local(), "get_wake_contact", serde_json::json!({})).await
}

/// Change how the server reaches this person after a restart: switch ntfy on
/// (`ntfy: true` makes a topic of their own) or off, set or clear (`""`) an
/// address, or set how many hours pass between reminders (`0` for none). A field
/// left out is left as it is. Answers the contact as it is now.
///
/// No password is asked: the notice carries no content, and the person sees the
/// new contact the next time they look.
#[tauri::command]
pub async fn set_wake_contact(
    state: State<'_, AppState>,
    ntfy: Option<bool>,
    email: Option<String>,
    remind_hours: Option<u32>,
) -> CommandResult<Value> {
    let remote = this_person_remote(&state)?;
    let mut args = serde_json::Map::new();
    if let Some(ntfy) = ntfy {
        args.insert("ntfy".into(), Value::Bool(ntfy));
    }
    if let Some(email) = email {
        // The server checks an address properly; this only keeps a request from
        // carrying something that is not a line of text.
        if email.len() > 254 || email.chars().any(char::is_control) {
            return Err(CommandError::new(
                jatayu_service::error::codes::INVALID,
                "that is not an email address",
            ));
        }
        args.insert("email".into(), Value::String(email));
    }
    if let Some(hours) = remind_hours {
        args.insert("remindHours".into(), Value::from(hours));
    }
    remote.client.call(&Ctx::local(), "set_wake_contact", Value::Object(args)).await
}

/// Make a new ntfy topic: the old one stops working. For a topic somebody else
/// has learned.
#[tauri::command]
pub async fn rotate_wake_topic(state: State<'_, AppState>) -> CommandResult<Value> {
    let remote = this_person_remote(&state)?;
    remote.client.call(&Ctx::local(), "rotate_wake_topic", serde_json::json!({})).await
}

/// Send this person the notice now, to see that it arrives. Answers what each
/// way of reaching them came to. The server allows one a minute.
#[tauri::command]
pub async fn test_wake_contact(state: State<'_, AppState>) -> CommandResult<Value> {
    let remote = this_person_remote(&state)?;
    remote.client.call(&Ctx::local(), "test_wake_contact", serde_json::json!({})).await
}

// ---- administering the server -----------------------------------------------------
//
// On a server holding several people's vaults the administrator may run the
// Server page from a person's own connection, with a token `jatayu admin token`
// printed on the server. The token goes from the page to the keychain once
// (`set_admin_token`) and is never given back: after that the page asks the
// shell to make a request (`admin_call`) and the shell adds the token. The page
// cannot name a path -- `AdminOp` is a closed set of requests, each of a fixed
// method and route -- so there is one place that decides what the page may ask,
// and one place (`guard::confirm_admin`) that asks the person about the ones that
// matter. Nothing here reaches a vault: these are the server's own routes, and
// they see names, sizes, dates and devices.

/// Whether this window can administer a server, and whether this computer holds
/// the token to.
#[cfg(desktop)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminStatus {
    /// This window is on a person's vault on a server holding several.
    pub supported: bool,
    /// This computer keeps an administrator's token for that server.
    pub held: bool,
}

/// What the Server page needs to know before it shows anything. No request is
/// made: the answer is from the connection and the keychain.
#[cfg(desktop)]
#[tauri::command]
pub async fn admin_status(state: State<'_, AppState>) -> CommandResult<AdminStatus> {
    let crate::state::SessionHandle::Remote(remote) = state.session() else {
        return Ok(AdminStatus { supported: false, held: false });
    };
    let connection = remote.client.connection().clone();
    if connection.user.is_empty() {
        return Ok(AdminStatus { supported: false, held: false });
    }
    // The keychain is a blocking call.
    let held = blocking(move || Ok(remotes::has_admin_token(&connection))).await?;
    Ok(AdminStatus { supported: true, held })
}

/// The remote this window is on, if its server can be administered.
#[cfg(desktop)]
fn this_admin_remote(state: &AppState) -> CommandResult<Arc<Remote>> {
    let remote = this_remote(state).map_err(|_| {
        CommandError::new(
            jatayu_service::error::codes::UNSUPPORTED,
            "a server is administered from a window that looks at a vault on it",
        )
    })?;
    if remote.client.connection().user.is_empty() {
        return Err(CommandError::new(
            jatayu_service::error::codes::UNSUPPORTED,
            "only a server holding several people's vaults has an administrator's page",
        ));
    }
    Ok(remote)
}

/// Keep an administrator's token for this connection's server.
///
/// The server is asked who the token is *first*, and the token is stored only if
/// it is good, so a mistyped one never replaces one that works. Answers what the
/// server said (its name and version, whose token it is); the token is not
/// echoed, logged, or kept anywhere the page can read.
#[cfg(desktop)]
#[tauri::command]
pub async fn set_admin_token(state: State<'_, AppState>, token: String) -> CommandResult<Value> {
    let remote = this_admin_remote(&state)?;
    let token = token.trim().to_string();
    if token.is_empty() || token.len() > 512 || token.chars().any(char::is_control) {
        return Err(CommandError::new(
            jatayu_service::error::codes::INVALID,
            "that is not an administrator's token",
        ));
    }
    let client = Arc::new(remote.client.admin(token.clone()));
    let who = client.send(&AdminOp::Whoami).await?;
    let connection = remote.client.connection().clone();
    blocking(move || remotes::put_admin_token(&connection, &token)).await?;
    remote.set_admin(client);
    Ok(who)
}

/// Forget this computer's administrator's token for this connection's server.
#[cfg(desktop)]
#[tauri::command]
pub async fn clear_admin_token(state: State<'_, AppState>) -> CommandResult<()> {
    let remote = this_admin_remote(&state)?;
    let connection = remote.client.connection().clone();
    blocking(move || {
        remotes::forget_admin_token(&connection);
        Ok(())
    })
    .await?;
    remote.clear_admin();
    Ok(())
}

/// Make one of the administrator's requests and answer the server's JSON
/// unchanged. Asks the person first about the ones that give somebody a way in,
/// take one away, or move where everybody's model traffic goes
/// ([`crate::guard::admin_prompt`]).
#[cfg(desktop)]
#[tauri::command]
pub async fn admin_call(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    op: AdminOp,
) -> CommandResult<Value> {
    let remote = this_admin_remote(&state)?;
    crate::guard::confirm_admin(&app, &op, &remote).await?;
    let client = remote.admin().await?;
    let mut answer = client.send(&op).await?;
    if let AdminOp::Invite { host, .. } | AdminOp::Reinvite { host, .. } = &op {
        word_invitation(&mut answer, host.as_deref(), remote.client.connection());
    }
    Ok(answer)
}

/// Put the link and its QR code in an invitation's answer, from the address
/// the one inviting said people reach the server by, or else the one this
/// computer reached it by.
///
/// The server cannot do it: it does not know its own public address, and what
/// it guesses (its listen address, an interface) is often a name nobody else
/// can reach. The certificate to pin is the one this connection pinned. An
/// answer with no code to put in a link is left as the server sent it.
#[cfg(desktop)]
fn word_invitation(answer: &mut Value, host: Option<&str>, connection: &Connection) {
    let text = |key: &str| answer.get(key).and_then(Value::as_str).map(str::to_string);
    let (Some(code), Some(handle)) = (text("code"), text("handle")) else { return };
    let host = host.map(str::trim).filter(|h| !h.is_empty()).unwrap_or(&connection.host);
    let invitation = jatayu_server::pairing::enroll_invitation(
        host,
        &connection.fingerprint,
        &code,
        &handle,
        &connection.name,
    );
    if let Some(object) = answer.as_object_mut() {
        object.insert("link".into(), Value::String(invitation.url));
        object.insert("qrSvg".into(), Value::String(invitation.qr_svg));
    }
}

/// Reconnect to a server this copy already paired with.
#[tauri::command]
pub async fn reconnect_remote(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<Connected> {
    let client = remote::resume(&id).await?;
    attach(&app, &state, client).await
}

/// Stop looking at another computer's vault. The pairing survives.
#[tauri::command]
pub async fn disconnect_remote(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<()> {
    close_app_windows(&app).await;
    state.disconnect();
    Ok(())
}

/// Forget a pairing: the connection and its token.
#[tauri::command]
pub async fn forget_remote(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<()> {
    if state.session().as_session().connection().is_some_and(|c| c.id == id) {
        close_app_windows(&app).await;
        state.disconnect();
    }
    remotes::forget(&id)
}

/// Apps open in windows of their own close first, writing what was typed in
/// them to the vault they were looking at, whenever this shell is about to
/// look at a different one -- a vault created or opened here, a connection
/// made, left or forgotten. A window left open would keep drawing the old
/// vault's stores over the new one's. They are not reopened: which apps the
/// person has open is theirs to say again. See `windows`.
async fn close_app_windows(app: &tauri::AppHandle) {
    #[cfg(mobile)]
    let _ = app;
    #[cfg(desktop)]
    {
        crate::windows::close_all(app);
        crate::windows::settle(app, crate::CLOSE_GRACE / 2).await;
    }
}

pub(crate) async fn attach(
    app: &tauri::AppHandle,
    state: &State<'_, AppState>,
    client: RemoteClient,
) -> CommandResult<Connected> {
    let sink =
        state.sink().ok_or_else(|| CommandError::new("internal", "the window is not ready yet"))?;
    let connection = client.connection().clone();
    // Apps open in windows of their own close first, writing what was typed
    // in them to the vault they were looking at -- which `connect` is about
    // to close. See `close_app_windows`.
    close_app_windows(app).await;
    // A server that restarted while this device was away is locked, and a
    // device that was told to open it does so now, before anything looks.
    // Only here, on a connection being made: never on a lock heard over one
    // that is live, which would undo somebody's own Lock. See
    // `remote::settle_lock_after_outage`. The outcome is not needed -- the
    // status read below is the truth -- and a key the server refuses is
    // forgotten by the attempt itself.
    let _ = remote::open_with_device_key(&client).await;
    let remote = Remote::start(client, sink, app);
    state.connect(remote).await;
    let status =
        state.session().as_session().status().await.ok_or_else(|| {
            CommandError::new("network", "that computer did not say what it holds")
        })?;
    Ok(Connected { status, connection })
}

/// Where the request came from, for the service: an app window of its own or
/// the main one. See `windows::ctx_for`.
#[cfg(desktop)]
use crate::windows::ctx_for;

/// A phone has one window, and it is the main one.
#[cfg(mobile)]
fn ctx_for(_label: &str) -> jatayu_service::Ctx {
    jatayu_service::Ctx::local()
}

/// What the computer being paired with lists this device as: the phone's own
/// maker and model, as its settings show them -- there is no hostname.
#[cfg(target_os = "android")]
pub(crate) fn device_name() -> String {
    let prop = |name: &str| {
        std::process::Command::new("getprop")
            .arg(name)
            .output()
            .ok()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
            .filter(|v| !v.is_empty())
    };
    match (prop("ro.product.manufacturer"), prop("ro.product.model")) {
        (Some(maker), Some(model)) if model.to_lowercase().starts_with(&maker.to_lowercase()) => {
            model
        }
        (Some(maker), Some(model)) => format!("{maker} {model}"),
        (_, Some(model)) => model,
        _ => "An Android phone".to_string(),
    }
}

/// What to call this machine in the other one's device list.
///
/// The host name, because that is what somebody looking at a list of paired
/// devices at two in the morning will recognise. Not an identifier of any kind:
/// it is shown to the person who owns both machines and to nobody else.
///
/// On a Mac, the name it goes by in its own Sharing settings ("Sam's
/// MacBook Air") rather than the host name made from it. Neither `HOSTNAME`
/// nor /etc/hostname exists on a Mac or on Windows, so before the system's
/// own host name was the last resort every one of them was "A computer".
#[cfg(desktop)]
pub(crate) fn device_name() -> String {
    #[cfg(target_os = "macos")]
    if let Some(name) = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
        .filter(|name| !name.is_empty())
    {
        return name;
    }
    std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
        })
        .or_else(|| {
            let host = gethostname::gethostname().to_string_lossy().trim().to_string();
            (!host.is_empty()).then_some(host)
        })
        .unwrap_or_else(|| "A computer".to_string())
}

/// What the computer being paired with lists an iPhone or an iPad as. Since
/// iOS 16 an app is told only "iPhone" or "iPad" for the device's name,
/// whatever its owner called it, so the kind is all there is to say. Read
/// from the hardware's model identifier ("iPad13,4"), which needs no main
/// thread; the simulator says which device it is pretending to be.
#[cfg(target_os = "ios")]
pub(crate) fn device_name() -> String {
    let model = std::env::var("SIMULATOR_MODEL_IDENTIFIER").ok().or_else(hardware_model);
    if model.is_some_and(|m| m.starts_with("iPad")) {
        "An iPad".to_string()
    } else {
        "An iPhone".to_string()
    }
}

/// `hw.machine`, as `sysctl` gives it.
#[cfg(target_os = "ios")]
fn hardware_model() -> Option<String> {
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const std::ffi::c_char,
            old: *mut std::ffi::c_void,
            old_len: *mut usize,
            new: *mut std::ffi::c_void,
            new_len: usize,
        ) -> std::ffi::c_int;
    }
    let mut buffer = [0u8; 64];
    let mut len = buffer.len();
    // SAFETY: a NUL-terminated name, and a buffer whose length is passed in
    // and written back; nothing is set.
    let status = unsafe {
        sysctlbyname(
            c"hw.machine".as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let text = &buffer[..len.min(buffer.len())];
    let text = text.split(|b| *b == 0).next().unwrap_or_default();
    Some(String::from_utf8_lossy(text).into_owned())
}

/// Store an attachment and return its content address.
///
/// The bytes arrive as the request's *raw body* rather than as a named
/// argument, and that is the whole point of the odd signature. Tauri serialises
/// command arguments as JSON, and a `Uint8Array` inside a JSON object becomes an
/// array of numbers -- so a 100 MB video was turned into a hundred million
/// JavaScript numbers, stringified into roughly 350 MB of text, and parsed back
/// a byte at a time on this side. It froze the window for as long as it took
/// and peaked at something over a gigabyte of memory for a file the disk had
/// already handed us as a buffer.
///
/// A payload that *is* an `ArrayBuffer` at the top level is sent as
/// `application/octet-stream` instead and lands here as bytes.
#[tauri::command]
pub async fn put_blob(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> CommandResult<String> {
    let bytes = match request.body() {
        tauri::ipc::InvokeBody::Raw(bytes) => bytes.clone(),
        // The slow path, kept working rather than refused. Tauri falls back to
        // `postMessage` when a webview blocks its custom protocol, and there a
        // buffer really does arrive as an array of numbers. Losing attachments
        // entirely in that configuration would be a worse outcome than the
        // allocation this exists to avoid.
        tauri::ipc::InvokeBody::Json(value) => serde_json::from_value::<Vec<u8>>(value.clone())
            .map_err(|_| CommandError::new("invalid", "attachment payload was not a buffer"))?,
    };
    let ctx = ctx_for(webview.label());
    state.session().as_session().put_blob(&ctx, bytes).await
}

/// Say something to the assistant, and stream what it says back.
///
/// The reply arrives on `channel` rather than as this command's return value: a
/// turn takes seconds and calls tools while it runs, and a panel that could draw
/// none of that until the end would read as a hang. What this returns is only
/// whether the turn finished.
///
/// One argument per field the interface sends, because a Tauri command's
/// arguments *are* its wire format; bundling them into a struct would change
/// what every window already sends.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn send_message(
    webview: tauri::Webview,
    state: State<'_, AppState>,
    conversation_id: jatayu_core::ConversationId,
    prompt: String,
    // Passed through untouched as JSON: the service reads it leniently --
    // see `jatayu_core::agent::onscreen::OnScreen::lenient` -- and a
    // typed argument here would refuse, before the service ever saw it, the
    // very message that leniency exists to let through.
    on_screen: Option<serde_json::Value>,
    // Pictures sent with the prompt, each made ready by `prepare_picture`.
    // Passed through as JSON for the service to check against the vault --
    // see `jatayu_service::pictures::checked`. Optional, so a window built
    // before pictures could be sent still sends what it always has.
    attachments: Option<Vec<serde_json::Value>>,
    // Files from the files catalog handed over with the prompt, by id.
    // Passed through as JSON for the same reason as `attachments`: the
    // service checks each against the catalog, and an id it cannot read
    // refuses the message there rather than here. Optional, so a window built
    // before files could be sent still sends what it always has.
    files: Option<Vec<serde_json::Value>>,
    channel: tauri::ipc::Channel<AgentEvent>,
) -> CommandResult<()> {
    let session = state.session().as_session();
    // A question the turn puts while the window that asked is out of sight
    // goes on the panel too, answered there as the window would answer it,
    // and taken down once the call goes on or the turn ends. See `askcard`.
    #[cfg(desktop)]
    let questions =
        crate::askcard::WindowQuestions::new(webview.app_handle().clone(), webview.label());
    let sink: jatayu_service::agent::Sink = Arc::new(move |event| {
        #[cfg(desktop)]
        questions.see(&event);
        let _ = channel.send(event);
    });
    session
        .send_message(
            // The turn is announced to every window but the one that asked,
            // which is drawing it from `channel` already.
            ctx_for(webview.label()),
            serde_json::json!({
                "conversationId": conversation_id,
                "prompt": prompt,
                "onScreen": on_screen,
                "attachments": attachments.unwrap_or_default(),
                "files": files.unwrap_or_default(),
            }),
            sink,
        )
        .await
}

#[cfg(desktop)]
/// The interface reporting that its pending writes have landed.
///
/// Second half of the close handshake begun in `run`'s `CloseRequested`
/// handler: that one cancelled the close and asked for a flush, this one
/// completes it. Locking here rather than in the window handler is what makes
/// the ordering right -- the key is dropped after the last write, not before it.
///
/// From a window of one app, only that window goes: the vault is still the
/// main window's, open or hidden. From the main window, the windows of one
/// app it asked to close as well are given a moment to land their own
/// writes first -- see `windows::settle`.
#[tauri::command]
pub async fn ready_to_close(
    window: tauri::Window,
    state: State<'_, AppState>,
) -> CommandResult<()> {
    if crate::windows::is_app_window(window.label()) {
        return window.destroy().map_err(|e| CommandError::new("close_failed", e.to_string()));
    }
    crate::windows::settle(window.app_handle(), crate::CLOSE_GRACE / 2).await;
    // Copies of another computer's files made to open here go with the app.
    crate::remote::copies::wipe_all();
    // Only a vault in this process is this window's to lock: the one on
    // another computer keeps its own lock policy, and quitting here is no
    // reason to lock it for everybody else using it.
    if state.is_remote() {
        return window.destroy().map_err(|e| CommandError::new("close_failed", e.to_string()));
    }
    if let Some(vault) = state.service().get() {
        blocking(move || {
            // Best-effort: a checkpoint failing is not a reason to refuse to
            // quit, and the data is committed either way.
            let _ = vault.flush();
            vault.lock();
            Ok(())
        })
        .await?;
    }
    window.destroy().map_err(|e| CommandError::new("close_failed", e.to_string()))
}

// ---- sharing this vault -------------------------------------------------

#[cfg(desktop)]
/// What the sharing pane draws.
#[tauri::command]
pub async fn share_status(
    state: State<'_, AppState>,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    Ok(state.sharing().status(&registry))
}

#[cfg(desktop)]
/// Change whether a connected computer may unlock this vault.
///
/// Its own command rather than an argument to `share_start`, because it is not
/// a reason to restart a server: the interface used to call `share_start`
/// again to flip it, which rebound the port and could fail with "address
/// already in use" -- leaving sharing off because somebody moved a switch.
///
/// Turning it on asks first, in a dialog of the platform's own; see `guard`.
/// Turning it off is never asked about.
#[tauri::command]
pub async fn set_remote_unlock(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    allow: bool,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    if allow {
        crate::guard::ask(&app, crate::guard::remote_unlock_prompt()).await?;
    }
    state.sharing().set_remote_unlock(&registry, allow)
}

#[cfg(desktop)]
/// Start answering other machines.
///
/// On an address another computer could reach -- which is the default, every
/// interface -- the person is asked first, in a dialog of the platform's own;
/// see `guard`. Sharing on this computer's loopback address alone is not.
#[tauri::command]
pub async fn share_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    port: Option<u16>,
    address: Option<String>,
    allow_remote_unlock: Option<bool>,
) -> CommandResult<crate::sharing::ShareStatus> {
    // Sharing a vault this window does not hold would be forwarding, which is
    // a thing nobody has asked for and a good way to build a loop.
    if state.is_remote() {
        return Err(CommandError::new(
            "unsupported",
            "this window is looking at a vault on another computer; share it from there",
        ));
    }
    if state.sink().is_none() {
        return Err(CommandError::new("internal", "the window is not ready yet"));
    }

    let mut config = crate::sharing::Sharing::config();
    if let Some(unlock) = allow_remote_unlock {
        config.allow_remote_unlock = unlock;
    }
    let port = port.unwrap_or_else(|| config.listen.port());
    let ip: std::net::IpAddr = match address.as_deref() {
        // Every interface. What somebody on a private network wants, and what
        // makes the certificate cover more than one address.
        None | Some("") | Some("0.0.0.0") => std::net::IpAddr::from([0, 0, 0, 0]),
        Some(other) => other
            .parse()
            .map_err(|_| CommandError::new("invalid", format!("{other} is not an address")))?,
    };
    config.listen = std::net::SocketAddr::new(ip, port);

    let served = crate::guard::Served::Sharing { allow_remote_unlock: config.allow_remote_unlock };
    if let Some(prompt) = crate::guard::listening_prompt(served, config.listen) {
        crate::guard::ask(&app, prompt).await?;
    }
    let status = state.sharing().start(state.service(), config, state.registry()?).await?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
/// Stop answering, and remember not to start next time.
#[tauri::command]
pub async fn share_stop(state: State<'_, AppState>) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    let status = state.sharing().stop_and_remember(&registry)?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
/// Offer to pair, for the next five minutes.
///
/// A code is what turns another computer into a device of this vault, so the
/// person is asked first, in a dialog of the platform's own; see `guard`. Not
/// when sharing is off: there is nothing to pair with then, `invite` says so,
/// and a question that leads only to that refusal is noise.
#[tauri::command]
pub async fn new_pairing_code(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    if state.sharing().status(&registry).sharing {
        crate::guard::ask(&app, crate::guard::pairing_prompt()).await?;
    }
    state.sharing().invite(&registry)
}

#[cfg(desktop)]
/// Offer to pair another *desktop* of the person's own, for the next five
/// minutes: the same as [`new_pairing_code`], but what pairs is trusted as a
/// desk -- where the person sits -- and lends it to this computer's assistant.
///
/// Asked about first, in the same dialog and for the same reason, and the
/// kind is the one thing a code carries: this is the only way to make one.
#[tauri::command]
pub async fn share_invite_desktop(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    if state.sharing().status(&registry).sharing {
        crate::guard::ask(&app, crate::guard::pairing_prompt()).await?;
    }
    state.sharing().invite_as(&registry, true)
}

#[cfg(desktop)]
/// Withdraw the offer.
#[tauri::command]
pub async fn cancel_pairing(
    state: State<'_, AppState>,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    Ok(state.sharing().cancel_invite(&registry))
}

#[cfg(desktop)]
/// Take a device's access away. It has to pair again to get it back.
#[tauri::command]
pub async fn revoke_device(
    state: State<'_, AppState>,
    id: String,
) -> CommandResult<crate::sharing::ShareStatus> {
    let registry = state.registry()?;
    state.sharing().revoke(&registry, &id)
}

// ---- letting an MCP client use this vault --------------------------------

#[cfg(desktop)]
/// What the MCP pane draws.
#[tauri::command]
pub async fn mcp_status(state: State<'_, AppState>) -> CommandResult<crate::mcp::McpStatus> {
    Ok(state.mcp().status())
}

#[cfg(desktop)]
/// Start answering `POST /mcp`.
///
/// Loopback unless the interface names another address, and another address
/// is asked about first, in a dialog of the platform's own; see `guard`.
#[tauri::command]
pub async fn mcp_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    port: Option<u16>,
    address: Option<String>,
) -> CommandResult<crate::mcp::McpStatus> {
    // Serving a vault this window does not hold would be forwarding, which is
    // a thing nobody has asked for -- same guard as `share_start`.
    if state.is_remote() {
        return Err(CommandError::new(
            "unsupported",
            "this window is looking at a vault on another computer; serve it from there",
        ));
    }
    if state.sink().is_none() {
        return Err(CommandError::new("internal", "the window is not ready yet"));
    }

    let mut config = crate::mcp::Mcp::config();
    let port = port.unwrap_or_else(|| config.listen.port());
    let ip: std::net::IpAddr = match address.as_deref() {
        // Loopback by default, unlike sharing's "every interface": an MCP
        // server is for an agent on this desk, and the network case is what
        // the address picker is for. See `jatayu_server::mcp`'s module doc.
        None | Some("") => std::net::IpAddr::from([127, 0, 0, 1]),
        Some(other) => other
            .parse()
            .map_err(|_| CommandError::new("invalid", format!("{other} is not an address")))?,
    };
    config.listen = std::net::SocketAddr::new(ip, port);

    if let Some(prompt) = crate::guard::listening_prompt(crate::guard::Served::Mcp, config.listen) {
        crate::guard::ask(&app, prompt).await?;
    }
    let status = state.mcp().start(state.service(), config, state.registry()?).await?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
/// Stop answering, and remember not to start next time.
#[tauri::command]
pub async fn mcp_stop(state: State<'_, AppState>) -> CommandResult<crate::mcp::McpStatus> {
    let status = state.mcp().stop_and_remember()?;
    state.recompose_events();
    Ok(status)
}

// ---- Web access -------------------------------------------------------------
//
// The interface in a browser on this machine's tailnet. See
// `docs/plans/web-access.md` and `crate::web`.

#[cfg(desktop)]
#[tauri::command]
pub async fn web_status(
    state: State<'_, AppState>,
) -> CommandResult<jatayu_server::web::WebStatus> {
    Ok(state.web().status())
}

#[cfg(desktop)]
/// Switch web access on. `port` is remembered for next time.
#[tauri::command]
pub async fn web_start(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    port: Option<u16>,
) -> CommandResult<jatayu_server::web::WebStatus> {
    // Same guard as `share_start`: serving a vault this window does not hold
    // would be forwarding somebody else's.
    if state.is_remote() {
        return Err(CommandError::new(
            "unsupported",
            "this window is looking at a vault on another computer; open it in a browser from there",
        ));
    }
    if state.sink().is_none() {
        return Err(CommandError::new("internal", "the window is not ready yet"));
    }
    let mut config = crate::web::WebAccess::config();
    if let Some(port) = port {
        config.port = port;
    }
    // Opens the vault's interface to browsers on the tailnet, signed in to with
    // the vault password: asked about in a dialog of the platform's own, as
    // `share_start` is. See `guard`.
    crate::guard::ask(&app, crate::guard::web_access_prompt(config.port)).await?;
    let registry = state.registry()?;
    let status = state
        .web()
        .start(state.service(), registry, crate::web::assets(&app), config, true)
        .await?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
#[tauri::command]
pub async fn web_stop(state: State<'_, AppState>) -> CommandResult<jatayu_server::web::WebStatus> {
    let status = state.web().stop_and_remember().await?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
/// Change whether a destructive tool is offered at all. Off by default; see
/// `docs/plans/mcp.md`'s "Destructive tools are absent, not refused".
///
/// Turning it on asks first, in a dialog of the platform's own; see `guard`.
/// Turning it off is never asked about.
#[tauri::command]
pub async fn mcp_set_destructive(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    allow: bool,
) -> CommandResult<crate::mcp::McpStatus> {
    if allow {
        crate::guard::ask(&app, crate::guard::destructive_tools_prompt()).await?;
    }
    let status = state.mcp().set_destructive(state.service(), allow, state.registry()?).await?;
    state.recompose_events();
    Ok(status)
}

#[cfg(desktop)]
/// Mint a token for an MCP client, and hand it back once.
///
/// The interface shows it exactly once, with a copy button and a warning
/// that it will not be shown again -- this call is the only moment it exists
/// in plaintext outside `mcp.json`. `scopes` defaults to
/// [`jatayu_service::Scope::All`], matching what a paired desktop is
/// issued and what turning the switch on has always implied; the settings
/// panel offers checkboxes to narrow it, and `Registry::issue` itself is
/// what refuses an empty list rather than silently widening it back to
/// `All` -- see that function's own doc.
///
/// A token is a key to the vault that works from any program that holds it,
/// so the person is asked first, in a dialog of the platform's own that
/// script in a window cannot click; see `guard`. Declined, nothing is made.
#[tauri::command]
pub async fn mcp_issue_token(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    scopes: Option<Vec<jatayu_service::Scope>>,
) -> CommandResult<String> {
    let scopes = scopes.unwrap_or_else(|| vec![jatayu_service::Scope::All]);
    crate::guard::ask(&app, crate::guard::token_prompt(&scopes)).await?;
    let registry = state.registry()?;
    state.mcp().issue_token(&registry, scopes)
}

// ---- the OS-wide hotkey -------------------------------------------------

#[cfg(desktop)]
/// Whether the desktop granted the key that raises the palette.
///
/// Answers false on a Wayland session with no portal, which is a fact about
/// the desktop rather than a failure -- the settings pane says so and offers
/// the tray instead.
#[tauri::command]
pub async fn hotkey_status(app: tauri::AppHandle) -> CommandResult<HotkeyStatus> {
    let status =
        app.state::<crate::hotkey::Hotkeys>().status(&app, crate::hotkey::Binding::Palette);
    Ok(HotkeyStatus { registered: status.registered, shortcut: status.shortcut })
}

#[cfg(desktop)]
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HotkeyStatus {
    pub registered: bool,
    /// How to write it on screen -- the desktop's own answer where it keeps
    /// the binding.
    pub shortcut: String,
}

#[cfg(desktop)]
/// Claim the palette's key, or give it back.
#[tauri::command]
pub async fn set_hotkey(app: tauri::AppHandle, on: bool) -> CommandResult<HotkeyStatus> {
    let hotkeys = app.state::<crate::hotkey::Hotkeys>();
    let answer = hotkeys.answer();
    hotkeys.set_palette(&app, on)?;
    answer.await;
    hotkey_status(app).await
}

// ---- the tray -----------------------------------------------------------

#[cfg(desktop)]
/// Put `items` in the tray menu, showing the icon if it is not up yet.
///
/// The whole menu is sent every time rather than patched. A quick action's
/// label, its enabled state and whether it is offered at all are derived from
/// vault state that moves, so a change is as likely to be "this item is gone" as
/// "this item's label differs" -- and there is no patch protocol for that which
/// is simpler than resending six items. The interface only calls this when the
/// description has actually changed, so "every time" is a handful of calls per
/// session.
///
/// False means the desktop has no tray to put an icon in.
#[tauri::command]
pub async fn set_tray_menu(app: tauri::AppHandle, items: Vec<TrayItem>) -> CommandResult<bool> {
    // Off the async runtime like everything else here, though for a different
    // reason: building a menu is a series of hops to the main thread, each of
    // which blocks the caller until the event loop answers.
    blocking(move || app.state::<Tray>().show(&app, &items)).await
}

#[cfg(desktop)]
#[tauri::command]
pub async fn hide_tray(app: tauri::AppHandle) -> CommandResult<()> {
    blocking(move || {
        app.state::<Tray>().hide();
        Ok(())
    })
    .await
}

#[cfg(desktop)]
/// Turn the tray's "show the next meeting" line on or off, and show the
/// effect immediately rather than waiting for the next minute's tick.
///
/// A machine preference, not a vault one, the same way the tray switch
/// above it is: it says nothing a vault needs sealed, and it has to be
/// known for a window that opens with no vault unlocked yet to clear it
/// rather than leave a stale title up from a previous session. See
/// `ui/src/lib/tray.svelte.ts`'s `meetingPref`, where it is stored, and
/// `tray::Tray::set_meeting_enabled`, which does the work.
#[tauri::command]
pub async fn set_tray_meeting(app: tauri::AppHandle, on: bool) -> CommandResult<()> {
    blocking(move || {
        app.state::<Tray>().set_meeting_enabled(&app, on)?;
        Ok(())
    })
    .await
}

// ---- the badge on the application's icon ----------------------------------

#[cfg(desktop)]
/// Choose what the number on the application's icon counts -- tasks, unread
/// mail, the assistant's unseen work, added together -- and show it at once.
/// Nothing chosen takes the badge off.
///
/// A machine preference rather than a vault one, the same as the tray's
/// switches: an icon in this desktop's dock is a fact about this machine, and
/// the choice has to be known before anything is unlocked. See
/// `ui/src/lib/badge.svelte.ts`, where it is stored, and `badge.rs`, which
/// does the counting.
#[tauri::command]
pub async fn set_badge(app: tauri::AppHandle, sources: BadgeSources) -> CommandResult<()> {
    blocking(move || {
        app.state::<Badge>().set_sources(&app, sources);
        Ok(())
    })
    .await
}

#[cfg(all(test, desktop))]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// The test mode is for the person who asked: only `1`, and never by
    /// accident of a variable that merely exists.
    #[test]
    fn only_one_asks_for_the_network_path() {
        assert!(forced(Some(OsStr::new("1"))));
        for no in [None, Some(OsStr::new("")), Some(OsStr::new("0")), Some(OsStr::new("true"))] {
            assert!(!forced(no), "{no:?}");
        }
    }

    fn connection() -> Connection {
        Connection {
            id: "c1".into(),
            name: "Home server".into(),
            host: "100.64.0.9:7397".into(),
            fingerprint: "ab12".into(),
            cert_pem: String::new(),
            paired: jiff::Timestamp::UNIX_EPOCH,
            user: "admin".into(),
        }
    }

    /// The link is the shell's: from the address typed, or the one this
    /// computer connected by, and it reads back as the invitation it is.
    #[test]
    fn an_invitation_is_worded_from_the_address_it_is_reached_by() {
        let answer = || serde_json::json!({ "handle": "alma", "code": "CODE 1", "link": "x" });
        let mut said = answer();
        word_invitation(&mut said, None, &connection());
        let invite =
            jatayu_server::pairing::parse_server_link(said["link"].as_str().unwrap()).unwrap();
        assert_eq!(invite.host, "100.64.0.9:7397");
        assert_eq!(invite.fingerprint, "ab12");
        assert_eq!((invite.code.as_str(), invite.user.as_str()), ("CODE 1", "alma"));
        assert!(said["qrSvg"].as_str().unwrap().starts_with("<svg"));

        let mut typed = answer();
        word_invitation(&mut typed, Some(" box.tail.ts.net:7397 "), &connection());
        assert!(typed["link"].as_str().unwrap().contains("host=box.tail.ts.net:7397&"));

        // Nothing to put in a link: the answer is left as the server sent it.
        let mut bare = serde_json::json!({ "handle": "alma", "link": "x" });
        word_invitation(&mut bare, None, &connection());
        assert_eq!(bare, serde_json::json!({ "handle": "alma", "link": "x" }));
    }
}
