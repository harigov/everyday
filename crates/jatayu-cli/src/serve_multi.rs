//! `jatayu serve --multi-user`: one process holding several people's vaults,
//! each sealed under its own key.
//!
//! What differs from `jatayu serve` on one vault, and why:
//!
//! - **Nothing is opened at start.** No vault is open until its person signs
//!   in, and every restart leaves every vault locked. The server holds no key
//!   that could open anybody's vault by itself: a person's own device sends
//!   its half back after a restart (see `jatayu_server::host`).
//! - **A person is a [`UserRuntime`]**, built the first time somebody asks for
//!   it: their vault opened at their own folder, a `Service` of their own with
//!   the server's shared models behind the slots they left unset, and the
//!   same scheduler, jobs and mail supervisor a personal server runs
//!   ([`crate::serve::bring_up`]).
//! - **The system vault** is the server's own: the administrator's model
//!   settings and keys, the backup destination. It opens at boot from a
//!   machine credential when systemd hands one over, otherwise when the
//!   administrator runs `jatayu admin unlock`. Until then people sign in and
//!   work; only what needs the shared things waits.
//! - **The administrator's commands** (`jatayu users ...`, `jatayu admin
//!   ...`) arrive on a local socket, owner-only and checked by the peer's
//!   credentials, because the server owns the directory of people and the
//!   device list while it runs. They carry names and states, never anything
//!   from a vault.

use crate::args::{Cli, Command};
use crate::mcp_pipe::{command_error, mcp_address};
use crate::serve::{Brought, bring_up};
use crate::users::{apply, control_socket, ensure_layout, server_layout};
use jatayu_core::crypto::KdfParams;
use jatayu_core::host::{HostMode, set_host_mode};
use jatayu_core::id::UserId;
use jatayu_core::{Error, Journal, Result, Vault, VaultConfig};
use jatayu_server::Registry;
use jatayu_server::host::{Host, UserBackend, UserEntry, UserRuntime};
use jatayu_service::Service;
use jatayu_service::backup::ServerBackup;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use jatayu_vault::users::{UserDirectory, UserRecord, UserState};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

/// What the host's trait returns, spelled out: the same type as
/// `futures::future::BoxFuture<'static, T>` without a dependency for a name.
type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

/// What clients are told the server is called, in links and on their screens.
pub(crate) const SERVER_NAME: &str = "Jatayu server";

/// How long a person who is switched off may keep the scheduler finishing a
/// run before it is cut off.
const RETIRE_GRACE: Duration = Duration::from_secs(30);

/// Everything `serve --multi-user` takes from the command line.
struct Flags {
    config: jatayu_server::Config,
    mcp: bool,
    mcp_listen: Option<String>,
    web: Option<jatayu_server::web::Assets>,
}

/// `jatayu serve --multi-user`, from the parsed command line.
pub(crate) fn serve_from_cli(cli: &Cli) -> Result<()> {
    // First, before anything reads a path or a setting that depends on it:
    // see `jatayu_core::host`.
    set_host_mode(HostMode::MultiUser);

    let Command::Serve {
        listen,
        port,
        pair,
        no_remote_unlock,
        no_tls,
        mcp,
        mcp_listen,
        web,
        web_ui,
        keychain,
        ..
    } = &cli.command
    else {
        return Err(Error::Invalid("not a serve command".into()));
    };
    if *pair {
        return Err(Error::Invalid(
            "--pair means nothing on a server holding several people: each person joins with \
             `jatayu users add <handle>` and has their own devices"
                .into(),
        ));
    }
    if *keychain {
        return Err(Error::Invalid(
            "--keychain means nothing on a server holding several people: the machine keeps no \
             key that could open anybody's vault"
                .into(),
        ));
    }
    if cli.password.is_some() {
        eprintln!("note: a password is not used here; each person unlocks their own vault.");
    }
    if cli.vault.is_some() {
        eprintln!("note: --vault is not used here; each person's vault is under --root.");
    }

    let layout = server_layout(cli.root.as_deref(), cli.runtime.as_deref())?;
    ensure_layout(&layout)?;
    let ip: std::net::IpAddr =
        listen.parse().map_err(|_| Error::Invalid(format!("{listen} is not an address")))?;
    let flags = Flags {
        config: jatayu_server::Config {
            listen: std::net::SocketAddr::new(ip, *port),
            enabled: true,
            allow_remote_unlock: !no_remote_unlock,
            no_tls: *no_tls,
        },
        mcp: *mcp,
        mcp_listen: mcp_listen.clone(),
        // Before anything binds, as `serve` does: a missing interface is a
        // mistake to report, not something to find out from a browser.
        web: if *web { Some(crate::serve::web_assets(web_ui.as_deref())?) } else { None },
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Invalid(format!("could not start a runtime: {e}")))?;
    runtime.block_on(run(layout, flags))
}

async fn run(layout: ServerLayout, flags: Flags) -> Result<()> {
    jatayu_server::install_crypto_provider();
    let Flags { config, mcp, mcp_listen, web } = flags;

    let directory = UserDirectory::open(&layout.users_file())?;
    // One device list for every listener, as `serve` does: two of these over
    // one file would erase each other's rows.
    let registry = Arc::new(
        Registry::open(layout.server_dir().join(jatayu_server::DEVICES_FILE))
            .map_err(command_error)?,
    );
    let system = open_system_vault(&layout);

    let inner = Arc::new(Inner {
        layout: layout.clone(),
        directory,
        registry: registry.clone(),
        system,
        host: OnceLock::new(),
        oauth_redirect: Mutex::new(None),
        cells: Mutex::new(HashMap::new()),
        live: Mutex::new(Vec::new()),
        sink_sources: Mutex::new(Vec::new()),
    });
    let backend: Arc<dyn UserBackend> = Arc::new(MultiBackend { inner: inner.clone() });
    let host = Host::multi(registry.clone(), backend, SERVER_NAME.to_string());
    let _ = inner.host.set(Arc::downgrade(&host));

    // The certificate is the server's, kept with its other state and never
    // regenerated under paired devices: `local_names` is a fixed set.
    let identity = if config.no_tls {
        None
    } else {
        Some(
            jatayu_server::tls::Identity::load_or_create(
                &layout.tls_dir(),
                &jatayu_server::tls::local_names(&config.listen),
            )
            .map_err(command_error)?,
        )
    };
    let running =
        jatayu_server::start_host(host.clone(), identity, &config).await.map_err(command_error)?;

    // The administrator's commands, then the administrator's HTTP routes.
    let control = match serve_control(inner.clone(), control_socket(&layout)) {
        Ok(task) => Some(task),
        Err(e) => {
            eprintln!(
                "warning: no administrator socket, so `jatayu users` and `jatayu admin` cannot reach this server ({e})"
            );
            None
        }
    };
    let _admin_socket =
        match jatayu_server::serve_admin_socket(host.clone(), &layout.admin_socket()).await {
            Ok(stop) => Some(stop),
            Err(e) => {
                eprintln!("warning: no admin routes ({})", e.message);
                None
            }
        };

    let mcp_running = if mcp {
        let mut config = jatayu_server::mcp::Config::load(&layout.server_dir());
        if let Some(raw) = &mcp_listen {
            config.listen = mcp_address(raw, config.listen.port())?;
        }
        config.enabled = true;
        if !config.listen.ip().is_loopback() {
            eprintln!(
                "warning: MCP is answering on {}, which is not loopback, and that endpoint has \
                 no TLS.\n         Put it on a WireGuard or Tailscale address rather than a \
                 shared network.",
                config.listen
            );
        }
        let (started, server) = jatayu_server::mcp::start_host_with_server(host.clone(), &config)
            .await
            .map_err(command_error)?;
        println!("MCP endpoint: http://{}/mcp", started.address);
        inner.add_sink_source(Box::new(move |user| server.sink_for(user)));
        Some(started)
    } else {
        None
    };

    let web_running = match web {
        Some(assets) => {
            let mut config = jatayu_server::web::Config::load(&layout.server_dir());
            config.enabled = true;
            let web = Arc::new(jatayu_server::web::Web::start_host(
                host.clone(),
                assets,
                config,
                SERVER_NAME.to_string(),
            ));
            inner.add_sink_source({
                let web = web.clone();
                Box::new(move |user| web.sink_for(user))
            });
            web.first_look(Duration::from_secs(90)).await;
            let status = web.status();
            match (&status.problem, status.urls.first()) {
                (None, Some(url)) => {
                    println!("In a browser:  {url}");
                    // Sign-in with a mail provider returns here, to the
                    // server, not to whatever device began it.
                    inner.set_oauth_redirect(redirect_for(url));
                }
                (Some(problem), _) => {
                    eprintln!("warning: web access is not answering yet ({problem})");
                    eprintln!("         it will keep trying once a minute");
                }
                (None, None) => eprintln!("warning: web access is not answering yet"),
            }
            Some(web)
        }
        None => None,
    };

    let people = inner.directory.list().map(|l| l.len()).unwrap_or(0);
    println!("Serving {people} people on {}", running.address);
    println!("Every vault is locked until its person signs in.");
    match &inner.system {
        None => println!(
            "No system vault yet: shared models and server backups wait for `jatayu admin init`."
        ),
        Some(system) if !system.vault.is_unlocked() => {
            println!(
                "The system vault is locked: run `jatayu admin unlock` for shared models and backups."
            )
        }
        Some(_) => {}
    }
    println!("Press Ctrl-C to stop.");
    tokio::signal::ctrl_c().await.ok();
    println!();
    println!("Stopping.");

    // Everybody's scheduler first, and genuinely waited on, for the reason
    // `serve` gives: a routine mid-run holds its vault's writer.
    inner.shut_down_all().await;
    if let Some(web) = &web_running {
        web.stop_and_wait().await;
    }
    if let Some(mcp) = &mcp_running {
        mcp.stop();
    }
    running.stop();
    if let Some(task) = control {
        task.abort();
        let _ = std::fs::remove_file(control_socket(&layout));
    }
    if let Some(system) = &inner.system {
        let _ = system.vault.flush();
        system.vault.lock();
    }
    Ok(())
}

/// Open the system vault if there is one, and unlock it from the machine
/// credential when systemd handed one over. Never fatal: people can work
/// without it.
fn open_system_vault(layout: &ServerLayout) -> Option<Arc<SystemVault>> {
    match SystemVault::open(layout) {
        Ok(system) => {
            match system.unlock_from_credential() {
                Ok(true) => println!("The system vault is open (from the machine credential)."),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("warning: the machine credential did not open the system vault ({e})")
                }
            }
            Some(Arc::new(system))
        }
        Err(e) => {
            if jatayu_vault::exists(&layout.system_vault()) {
                eprintln!("warning: the system vault could not be opened ({e})");
            }
            None
        }
    }
}

/// Where a mail provider sends somebody back, given the address the web
/// interface answers on.
fn redirect_for(origin: &str) -> String {
    format!("{}{}", origin.trim_end_matches('/'), jatayu_server::wire::path::OAUTH_CALLBACK)
}

/// A time zone the joining device named, if it is one we know. Anything
/// else is dropped: a bad name here would make the whole settings record
/// unsaveable.
fn usable_zone(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && jiff::tz::TimeZone::get(name).is_ok()
}

fn entry(record: UserRecord) -> UserEntry {
    UserEntry {
        id: record.id,
        handle: record.handle,
        active: matches!(record.state, UserState::Active),
        is_admin: record.is_admin,
    }
}

// ---- the people ------------------------------------------------------------

/// A person's runtime and the things that run behind it.
struct Live {
    rt: Arc<UserRuntime>,
    brought: Brought,
}

/// What the host needs from outside its crate: the directory, making a
/// person's vault, bringing a person's service up. See `jatayu_server::host`.
struct Inner {
    layout: ServerLayout,
    directory: UserDirectory,
    registry: Arc<Registry>,
    system: Option<Arc<SystemVault>>,
    /// The host these runtimes are inserted into. Weak: the host holds the
    /// backend, which holds this.
    host: OnceLock<Weak<Host>>,
    /// Where a mail provider returns to, once web access is answering.
    oauth_redirect: Mutex<Option<String>>,
    /// One cell per person, so two first requests for the same person open
    /// their vault once -- a second open would be read-only beside the first.
    cells: Mutex<HashMap<UserId, Arc<tokio::sync::OnceCell<Arc<UserRuntime>>>>>,
    live: Mutex<Vec<Live>>,
    /// What each listener that wants to hear about a person's lock and
    /// unlock gives for them: web access's and MCP's.
    sink_sources: Mutex<Vec<SinkSource>>,
}

/// A listener's part of one person's event fan-out.
type SinkSource = Box<dyn Fn(&UserId) -> Arc<dyn jatayu_service::events::EventSink> + Send + Sync>;

struct MultiBackend {
    inner: Arc<Inner>,
}

impl UserBackend for MultiBackend {
    fn by_handle(&self, handle: &str) -> Option<UserEntry> {
        self.inner.directory.by_handle(handle).ok().flatten().map(entry)
    }

    fn by_id(&self, id: &UserId) -> Option<UserEntry> {
        self.inner.directory.by_id(id).ok().flatten().map(entry)
    }

    fn list(&self) -> Vec<UserEntry> {
        self.inner.directory.list().map(|l| l.into_iter().map(entry).collect()).unwrap_or_default()
    }

    fn enroll(
        &self,
        code: &str,
        password: &str,
        timezone: Option<&str>,
    ) -> BoxFuture<CommandResult<(UserId, String)>> {
        let inner = self.inner.clone();
        let (code, password, timezone) =
            (code.to_string(), password.to_string(), timezone.map(str::to_string));
        Box::pin(async move {
            // Argon2 and a database being made: off the async threads.
            tokio::task::spawn_blocking(move || {
                inner.enroll_blocking(&code, &password, timezone.as_deref())
            })
            .await
            .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?
        })
    }

    fn runtime(&self, user: &UserId) -> BoxFuture<CommandResult<Arc<UserRuntime>>> {
        let inner = self.inner.clone();
        let user = *user;
        Box::pin(async move { inner.runtime_of(user).await })
    }
}

impl Inner {
    /// Somebody joining: spend their invitation, make their vault under the
    /// password they chose, give them a recovery code, and record who they
    /// are. The vault's key exists from this moment and only under their
    /// password -- the server sees the password for as long as this call
    /// lasts and keeps nothing of it.
    fn enroll_blocking(
        &self,
        code: &str,
        password: &str,
        timezone: Option<&str>,
    ) -> CommandResult<(UserId, String)> {
        jatayu_vault::validate_password(password)?;
        let Some(record) = self.directory.redeem(code)? else {
            return Err(CommandError::new(
                codes::FORBIDDEN,
                "that invitation is not valid, or has run out",
            ));
        };
        let layout = self.layout.user(&record.id);
        // A vault left by a joining that failed before it finished: the
        // person was never activated, so it holds nothing of theirs.
        if jatayu_vault::exists(&layout.vault) {
            std::fs::remove_dir_all(&layout.vault).map_err(|e| {
                CommandError::new(codes::IO, format!("{}: {e}", layout.vault.display()))
            })?;
        }
        let layout = self.layout.user_dirs(&record.id)?;

        let made = (|| -> Result<String> {
            let vault = jatayu_vault::create(
                &layout.vault,
                VaultConfig {
                    name: record.display_name.clone(),
                    backend: jatayu_vault::DEFAULT_BACKEND.to_string(),
                    settings: Default::default(),
                    password: Some(password.to_string()),
                    // The default sits inside the ceiling a server enforces.
                    kdf: KdfParams::default(),
                    auto_lock_seconds: 15 * 60,
                    forget_key_seconds: 0,
                },
            )?;
            // A vault with no journal is a dead end; give it one.
            vault.save_journal(&Journal::new("Journal"))?;
            // Their days are theirs, not the server's: the zone of the device
            // they joined from. Best effort -- the setting can be changed.
            if let Some(zone) = timezone.filter(|z| usable_zone(z)) {
                let zone = zone.to_string();
                let _ = vault.update_agent_settings(move |settings| {
                    settings.timezone = Some(zone);
                    Ok(())
                });
            }
            let recovery = vault.set_recovery(password)?;
            let shown = recovery.display();
            let vault_id = vault
                .vault_id()
                .ok_or_else(|| Error::Invalid("the new vault has no identity".into()))?;
            let _ = vault.flush();
            vault.lock();
            drop(vault);
            self.directory.activate(&record.id, vault_id)?;
            Ok(shown)
        })();
        match made {
            Ok(shown) => Ok((record.id, shown)),
            Err(e) => {
                // Not left behind: the invitation is still good, and the
                // next try starts from nothing.
                let _ = std::fs::remove_dir_all(&layout.vault);
                Err(e.into())
            }
        }
    }

    /// `user`'s runtime, built the first time it is asked for.
    async fn runtime_of(self: Arc<Self>, user: UserId) -> CommandResult<Arc<UserRuntime>> {
        let record = self
            .directory
            .by_id(&user)?
            .filter(|r| matches!(r.state, UserState::Active))
            .ok_or_else(|| CommandError::new(codes::FORBIDDEN, "that person cannot sign in"))?;
        let cell = {
            let mut cells = self.cells.lock().unwrap_or_else(|e| e.into_inner());
            cells.entry(user).or_default().clone()
        };
        let me = self.clone();
        let runtime = cell
            .get_or_try_init(|| async move { me.open_runtime(user, record.handle).await })
            .await?;
        Ok(runtime.clone())
    }

    /// Open `user`'s vault where it lives -- locked -- and bring their
    /// service up.
    async fn open_runtime(
        self: Arc<Self>,
        user: UserId,
        handle: String,
    ) -> CommandResult<Arc<UserRuntime>> {
        let layout = self.layout.user(&user);
        let vault = {
            let layout = layout.clone();
            let this = self.clone();
            tokio::task::spawn_blocking(move || -> Result<Vault> {
                // Their folders, and their scratch: memory-backed,
                // owner-only, emptied at lock by the service that uses it.
                this.layout.user_dirs(&user)?;
                if !jatayu_vault::exists(&layout.vault) {
                    return Err(Error::NoVault(layout.vault));
                }
                jatayu_vault::open(&layout.vault)
            })
            .await
            .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))??
        };

        let service = Arc::new(Service::new());
        // Before the vault is handed over: `Service::set` tells the vault
        // where its files go and whose models fill the slots it left.
        service.set_user(user);
        service.set_layout(layout);
        if let Some(system) = &self.system {
            let shared: Arc<dyn jatayu_core::llm::SharedModels> = system.vault.clone();
            service.set_shared_models(Some(shared));
        }
        service.set_oauth_redirect(
            self.oauth_redirect.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        );
        service.set_server_backup(self.server_backup_for(&user));
        let _ = service.set(vault);

        let rt = UserRuntime::new(user, handle, service.clone());
        // Web access and MCP each tell their part of this person's event
        // fan-out what happened to them -- a lock ends their browser
        // sessions, an unlock tells their open streams.
        for source in self.sink_sources.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            rt.add_sink(source(&user));
        }
        let brought = bring_up(service, rt.event_sink());
        self.live.lock().unwrap_or_else(|e| e.into_inner()).push(Live { rt: rt.clone(), brought });
        if let Some(host) = self.host.get().and_then(Weak::upgrade) {
            host.insert(rt.clone());
        }
        Ok(rt)
    }

    /// Where `user`'s backups go, from the server's own settings: the one
    /// destination, under a prefix of their own, their contents sealed under
    /// their own key as ever. `None` while the system vault is locked or
    /// names no destination.
    fn server_backup_for(&self, user: &UserId) -> Option<ServerBackup> {
        let system = self.system.as_ref()?;
        if !system.vault.is_unlocked() {
            return None;
        }
        let settings = system.vault.backup_settings().ok()?;
        settings.destination.as_ref()?;
        Some(ServerBackup { settings, prefix: format!("users/{user}") })
    }

    /// Hand every running person the server's backup settings again -- the
    /// system vault was just unlocked.
    fn refresh_server_backup(&self) {
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        for one in live.iter() {
            one.rt.service.set_server_backup(self.server_backup_for(&one.rt.id));
        }
    }

    /// A listener started: give it a say in everybody's events, those up
    /// already and those to come.
    fn add_sink_source(&self, source: SinkSource) {
        for one in self.live.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            one.rt.add_sink(source(&one.rt.id));
        }
        self.sink_sources.lock().unwrap_or_else(|e| e.into_inner()).push(source);
    }

    fn set_oauth_redirect(&self, redirect: String) {
        *self.oauth_redirect.lock().unwrap_or_else(|e| e.into_inner()) = Some(redirect.clone());
        let live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        for one in live.iter() {
            one.rt.service.set_oauth_redirect(Some(redirect.clone()));
        }
    }

    /// Switch one person's runtime off: out of the host, their scheduler
    /// stopped, their vault flushed and locked. Used when they are disabled
    /// or removed.
    async fn retire(&self, user: &UserId) {
        self.cells.lock().unwrap_or_else(|e| e.into_inner()).remove(user);
        if let Some(host) = self.host.get().and_then(Weak::upgrade) {
            let _ = host.remove(user);
        }
        let one = {
            let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            let at = live.iter().position(|l| l.rt.id == *user);
            at.map(|i| live.swap_remove(i))
        };
        let Some(Live { rt, brought }) = one else { return };
        let _ = brought.stop.send(true);
        let mut scheduling = brought.scheduling;
        if tokio::time::timeout(RETIRE_GRACE, &mut scheduling).await.is_err() {
            scheduling.abort();
        }
        brought.working.abort();
        brought.supervisor.stop_all().await;
        rt.stop_now();
        if let Some(vault) = rt.service.get() {
            let _ = vault.flush();
            vault.lock();
        }
    }

    /// The server is stopping: every person's scheduler waited on (a second
    /// Ctrl-C says they meant it), jobs left for the next unlock to requeue,
    /// supervised tasks stopped, vaults flushed and locked.
    async fn shut_down_all(&self) {
        let mut lives: Vec<Live> =
            std::mem::take(&mut *self.live.lock().unwrap_or_else(|e| e.into_inner()));
        for one in &lives {
            let _ = one.brought.stop.send(true);
        }
        if lives.iter().any(|l| !l.brought.scheduling.is_finished()) {
            println!("Waiting for the assistant to finish what it was doing…");
        }
        let waiting = async {
            for one in lives.iter_mut() {
                let _ = (&mut one.brought.scheduling).await;
            }
        };
        tokio::select! {
            _ = waiting => {}
            _ = tokio::signal::ctrl_c() => {
                println!("Stopping anyway. A run in flight will not be written down.");
            }
        }
        for one in &lives {
            // A background job is not waited for: the worker's sweep puts one
            // left `Running` back in the queue the next time its vault opens.
            one.brought.working.abort();
            one.brought.supervisor.stop_all().await;
            one.rt.stop_now();
        }
        for one in &lives {
            if let Some(vault) = one.rt.service.get() {
                let _ = vault.flush();
                vault.lock();
            }
        }
    }

    /// Unlock the system vault with the administrator's passphrase.
    async fn unlock_system(
        self: &Arc<Self>,
        passphrase: String,
    ) -> std::result::Result<Value, String> {
        let Some(system) = self.system.clone() else {
            return Err(
                "this server has no system vault: make one with `jatayu admin init`, then restart it"
                    .into(),
            );
        };
        tokio::task::spawn_blocking(move || system.unlock(&passphrase))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        self.refresh_server_backup();
        Ok(json!({}))
    }
}

// ---- the administrator's socket -------------------------------------------

/// One request in, one answer out: a line of JSON each way, then the
/// connection closes. Names, states and dates; a passphrase on the way in
/// for `unlock`, never echoed or logged.
async fn dispatch(inner: &Arc<Inner>, op: Value) -> std::result::Result<Value, String> {
    match op.get("op").and_then(Value::as_str) {
        Some("unlock") => {
            let passphrase = op
                .get("passphrase")
                .and_then(Value::as_str)
                .ok_or("the request has no passphrase")?
                .to_string();
            inner.unlock_system(passphrase).await
        }
        Some("disable" | "remove") => {
            // The directory and the device list first, so nothing signed in
            // as them is answered again; then their runtime is wound down.
            let handle = op.get("handle").and_then(Value::as_str).map(str::to_string);
            let person = handle.and_then(|h| inner.directory.by_handle(&h).ok().flatten());
            let answer = apply(&inner.directory, &inner.registry, &inner.layout, &op)?;
            if let Some(record) = person {
                inner.retire(&record.id).await;
            }
            Ok(answer)
        }
        _ => apply(&inner.directory, &inner.registry, &inner.layout, &op),
    }
}

/// Listen on `path`: owner-only, and each connection's peer is checked, so a
/// socket somebody made reachable by mistake still answers only the user the
/// server runs as and root.
fn serve_control(inner: Arc<Inner>, path: PathBuf) -> std::io::Result<tokio::task::JoinHandle<()>> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // A socket left by a server that crashed would refuse to bind; a live
    // one would still be holding it, and `serve` is the only thing that
    // starts here.
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    // The owner of the file we just made is whoever this server runs as.
    let owner = std::fs::metadata(&path)?.uid();
    Ok(tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                // Out of descriptors, say: do not spin on it.
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let inner = inner.clone();
            tokio::spawn(async move {
                if let Err(e) = serve_one(inner, stream, owner).await {
                    warn_command_failed(&e);
                }
            });
        }
    }))
}

fn warn_command_failed(e: &std::io::Error) {
    // Content-free by construction: an I/O error names no request.
    eprintln!("warning: an administrator's command failed to complete ({e})");
}

async fn serve_one(
    inner: Arc<Inner>,
    stream: tokio::net::UnixStream,
    owner: u32,
) -> std::io::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    let uid = stream.peer_cred()?.uid();
    if uid != owner && uid != 0 {
        return Ok(());
    }
    let (read, mut write) = stream.into_split();
    // A request is a line; anything much longer is not one.
    let mut reader = tokio::io::BufReader::new(read.take(64 * 1024));
    let mut line = String::new();
    let got = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line)).await;
    let reply = match got {
        Ok(Ok(n)) if n > 0 => match serde_json::from_str::<Value>(line.trim()) {
            Ok(op) => match dispatch(&inner, op).await {
                Ok(data) => json!({ "ok": true, "data": data }),
                Err(error) => json!({ "ok": false, "error": error }),
            },
            Err(_) => json!({ "ok": false, "error": "that was not a request" }),
        },
        _ => json!({ "ok": false, "error": "no request arrived" }),
    };
    let mut out = reply.to_string();
    out.push('\n');
    write.write_all(out.as_bytes()).await?;
    write.shutdown().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oauth_redirect_is_the_web_origin_plus_the_callback() {
        assert_eq!(
            redirect_for("https://box.ts.net:7400/"),
            format!("https://box.ts.net:7400{}", jatayu_server::wire::path::OAUTH_CALLBACK)
        );
        assert_eq!(redirect_for("https://box.ts.net"), redirect_for("https://box.ts.net/"));
    }

    #[test]
    fn only_a_known_zone_is_taken_from_the_joining_device() {
        assert!(usable_zone("America/Los_Angeles"));
        assert!(usable_zone("UTC"));
        assert!(!usable_zone(""));
        assert!(!usable_zone("Not/AZone"));
        assert!(!usable_zone(&"x".repeat(100)));
    }

    #[test]
    fn a_person_is_active_only_when_their_state_says_so() {
        let now = jiff::Timestamp::now();
        let record = |state| UserRecord {
            id: UserId::new(),
            handle: "alice".into(),
            display_name: "Alice".into(),
            state,
            vault_id: None,
            is_admin: true,
            created_at: now,
            last_login: None,
        };
        assert!(entry(record(UserState::Active)).active);
        assert!(!entry(record(UserState::Disabled { since: now })).active);
        let invited = UserState::Invited { code_hash: "h".into(), expires_at: now };
        let e = entry(record(invited));
        assert!(!e.active && e.is_admin && e.handle == "alice");
    }
}
