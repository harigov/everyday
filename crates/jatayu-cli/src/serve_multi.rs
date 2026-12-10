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
//! - **The shared models are metered.** What a person is handed from the
//!   system vault comes through [`MeteredModels`], which refuses a person
//!   whose month is used up and records counts -- never a prompt -- in the
//!   usage ledger the administrator sets limits on.
//! - **Everybody is backed up, locked or not,** by the coordinator in
//!   `jatayu_service::backup::server`, sealed under the server's backup key;
//!   the server's own state goes to its own folder of the destination
//!   (`admin_backups`).
//! - **The engines run in a process of their own** (`jatayu __infer`), so a
//!   native library aborting takes that child down and not this process,
//!   which holds every unlocked key. See `jatayu_service::infer`.
//! - **Somebody still locked after a restart is told so,** by a notice that
//!   carries no content: a fixed sentence and the server's name
//!   (`jatayu_server::wake`).

use crate::args::{Cli, Command};
use crate::mcp_pipe::{command_error, mcp_address};
use crate::serve::{Brought, bring_up};
use crate::users::{
    apply, apply_ledger, control_socket, ensure_layout, server_layout, text, tls_fingerprint,
};
use jatayu_core::crypto::KdfParams;
use jatayu_core::host::{HostMode, set_host_mode};
use jatayu_core::id::UserId;
use jatayu_core::llm::SharedModels;
use jatayu_core::server_backup::ServerBackupKey;
use jatayu_core::usage::UsageSink;
use jatayu_core::{Error, Journal, Result, Vault, VaultConfig};
use jatayu_server::Registry;
use jatayu_server::admin::wire::{UsageLine, UsageReport};
use jatayu_server::admin::{Invited, Person, PersonDetail, PersonState, UserAdmin};
use jatayu_server::host::{Host, UserBackend, UserEntry, UserRuntime};
use jatayu_server::wake::{EmailChannel, EmailConfig, Notifier, WakeConfig, WakeKind};
use jatayu_service::Service;
use jatayu_service::backup::keyless::person_prefix;
use jatayu_service::backup::restore::{RestoreUserOptions, restore_user};
use jatayu_service::backup::server::{BackupPeople, BackupPerson, Coordinator, CoordinatorHandle};
use jatayu_service::backup::{BackupSlot, ServerBackup, target::Target, under_prefix};
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use jatayu_vault::usage::{MeteredModels, UsageLedger};
use jatayu_vault::users::{Contact, UserDirectory, UserRecord, UserState};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

/// What the host's trait returns, spelled out: the same type as
/// `futures::future::BoxFuture<'static, T>` without a dependency for a name.
type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

/// What clients are told the server is called, in links and on their screens.
pub(crate) const SERVER_NAME: &str = "Jatayu server";

/// How long a person who is switched off may keep the scheduler finishing a
/// run before it is cut off.
const RETIRE_GRACE: Duration = Duration::from_secs(30);

/// How often the usage ledger is written down. A crash loses what was
/// counted since; the counts in memory are what enforces the limits.
const USAGE_FLUSH: Duration = Duration::from_secs(15);

/// How long a person kept out of the server for a restore stays out if the
/// command that began it never says it has finished.
const RESTORE_HOLD: Duration = Duration::from_secs(6 * 3600);

/// How long, at most, the backup coordinator and the server's own backup are
/// waited for when the server stops. A backup in flight is cancelled and
/// nothing is recorded for it.
const BACKUP_STOP_WAIT: Duration = Duration::from_secs(20);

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
    enable_engines();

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
    warn_if_scratch_on_disk(&layout);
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

/// Say loudly when decrypted scratch would land on a persistent disk. Not
/// fatal: tests and existing setups run without a memory-backed directory,
/// and the administrator may have good reason. Unknown (not Linux, or the
/// mount table is unreadable) says nothing.
fn warn_if_scratch_on_disk(layout: &ServerLayout) {
    if layout.scratch_in_memory() == Some(false) {
        eprintln!(
            "WARNING: the scratch directory {} is on a persistent disk, not memory.\n\
             Decrypted copies of sealed files, staged uploads and browser profiles are \
             written there while people are signed in, and a crash can leave them behind.\n\
             Name a memory-backed directory with --runtime (systemd's RuntimeDirectory=jatayu \
             gives /run/jatayu), and pass the same --runtime to `jatayu users` and `jatayu admin`.",
            layout.runtime().display()
        );
    }
}

/// Have the local engines -- the decision models, the recognisers, the
/// voices -- run in a process of their own from here on. Only here: a
/// personal installation never asks, and its engines stay in its own process
/// as they always were. Not fatal: with no worker to start (an odd platform,
/// a binary that cannot find itself) they stay in this process, which is
/// where they were.
fn enable_engines() {
    use jatayu_service::infer;
    let models = jatayu_service::local::files::models_dir();
    let enabled = infer::Config::for_current_exe(models)
        .map_err(|e| e.to_string())
        .and_then(|config| infer::enable(config).map_err(|e| e.to_string()));
    if let Err(why) = enabled {
        eprintln!("warning: the local engines will run inside this process ({why})");
    }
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
    // What each person uses of the shared models, counted and capped. Not
    // fatal: without it nobody is capped, which is how a server with no
    // limits set behaves anyway, and the warning says why.
    let ledger = match UsageLedger::open(&layout) {
        Ok(ledger) => Some(ledger),
        Err(e) => {
            eprintln!("warning: use of the shared models is not being counted or capped ({e})");
            None
        }
    };
    let _flusher = ledger.as_ref().map(|l| l.start_flusher(USAGE_FLUSH));

    let inner = Arc::new(Inner {
        layout: layout.clone(),
        directory,
        registry: registry.clone(),
        system,
        ledger: ledger.clone(),
        listen: config.listen,
        no_tls: config.no_tls,
        host: OnceLock::new(),
        oauth_redirect: Mutex::new(None),
        cells: Mutex::new(HashMap::new()),
        live: Mutex::new(Vec::new()),
        sink_sources: Mutex::new(Vec::new()),
        coordinator: OnceLock::new(),
        restoring: Mutex::new(HashMap::new()),
        enrolling: Mutex::new(HashSet::new()),
        epochs: Mutex::new(HashMap::new()),
        stopping: AtomicBool::new(false),
    });
    let backend: Arc<dyn UserBackend> = Arc::new(MultiBackend { inner: inner.clone() });
    let host = Host::multi(registry.clone(), backend.clone(), SERVER_NAME.to_string());
    let _ = inner.host.set(Arc::downgrade(&host));

    // The certificate is the server's, kept with its other state and never
    // regenerated under paired devices: `local_names` is a fixed set.
    let identity = if config.no_tls {
        None
    } else {
        Some(
            jatayu_server::tls::Identity::load_or_create_with(
                &layout.tls_dir(),
                &jatayu_server::tls::local_names(&config.listen),
                false,
            )
            .map_err(command_error)?,
        )
    };
    let running =
        jatayu_server::start_host(host.clone(), identity, &config).await.map_err(command_error)?;
    // Findable on the local network (the server's name only, never who
    // uses it) for as long as the process serves, unless it listens on
    // loopback only.
    let announcer = jatayu_server::discovery::Announcer::start_for(
        &host.name,
        running.address,
        running.fingerprint(),
    );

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

    // Everything that runs beside the listeners and ends with the server.
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let mut background: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    if let Some(system) = &inner.system {
        let people = Arc::new(PeopleForBackup { inner: inner.clone(), slots: Mutex::default() });
        let (handle, task) = Coordinator::spawn(
            people,
            system.vault.clone(),
            jatayu_vault::registry(),
            stop_rx.clone(),
        );
        let _ = inner.coordinator.set(handle);
        background.push(task);
        background.push(crate::admin_backups::spawn_system_backup(
            layout.clone(),
            system.clone(),
            stop_rx.clone(),
        ));
    }
    // The notice a person gets when the server restarted and their vault is
    // still shut: only when the administrator set one up.
    match WakeConfig::load(&layout) {
        Ok(Some(config)) => {
            let relay = config.email.clone();
            let notifier = Notifier::new(config, backend.clone(), layout.wake_ledger());
            if let Some(relay) = relay {
                notifier.set_email(Arc::new(SmtpRelay(relay)));
            }
            host.set_notifier(notifier.clone());
            background.push(tokio::spawn(notifier.watch_boot(host.clone(), stop_rx.clone())));
            println!("Restart notices are on.");
        }
        Ok(None) => {}
        Err(e) => eprintln!("warning: restart notices are off ({})", e.message),
    }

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
    crate::serve::stop_requested().await;
    println!();
    println!("Stopping.");

    // Backups stop being started, and one under way is cancelled, before the
    // vaults are shut.
    let _ = stop_tx.send(true);
    for task in background {
        let _ = tokio::time::timeout(BACKUP_STOP_WAIT, task).await;
    }
    // Everybody's scheduler first, and genuinely waited on, for the reason
    // `serve` gives: a routine mid-run holds its vault's writer.
    inner.shut_down_all().await;
    if let Some(web) = &web_running {
        web.stop_and_wait().await;
    }
    if let Some(mcp) = &mcp_running {
        mcp.stop();
    }
    drop(announcer);
    running.stop();
    if let Some(task) = control {
        task.abort();
        let _ = std::fs::remove_file(control_socket(&layout));
    }
    if let Some(system) = &inner.system {
        let _ = system.vault.flush();
        system.vault.lock();
    }
    // What was counted since the last write, before the process ends.
    if let Some(ledger) = &ledger {
        let _ = ledger.flush();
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
    /// What each person has used of the shared models, and their limits.
    ledger: Option<Arc<UsageLedger>>,
    /// Where the server listens, for the address in an invitation's link.
    listen: std::net::SocketAddr,
    no_tls: bool,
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
    /// The one that backs everybody up, once it has started.
    coordinator: OnceLock<CoordinatorHandle>,
    /// People kept out while their vault is put back from a backup, and since
    /// when: nothing may open a vault's folder while it is being swapped.
    restoring: Mutex<HashMap<UserId, Instant>>,
    /// Invitations being redeemed right now, by person: a joining that is
    /// slow (Argon2, a database being made) and is retried must not run twice
    /// over the same vault folder.
    enrolling: Mutex<HashSet<UserId>>,
    /// How many times each person's runtime has been wound down. A first
    /// request that read it before opening their vault and finds it changed
    /// afterwards was overtaken by a disable, a removal or a restore, and
    /// drops what it opened.
    epochs: Mutex<HashMap<UserId, u64>>,
    /// The server is stopping: no runtime is opened from here on, so none is
    /// missed by the shutdown that is waiting on the ones already up.
    stopping: AtomicBool,
}

/// Keeps one person out of their vault for a restore; lets them back in when
/// dropped, so no exit path -- an error, a cancelled future -- leaves them
/// held for hours.
struct RestoreHold<'a> {
    held: &'a Mutex<HashMap<UserId, Instant>>,
    user: UserId,
    armed: bool,
}

impl<'a> RestoreHold<'a> {
    fn take(held: &'a Mutex<HashMap<UserId, Instant>>, user: UserId) -> Self {
        held.lock().unwrap_or_else(|e| e.into_inner()).insert(user, Instant::now());
        Self { held, user, armed: true }
    }

    /// Leave the hold in place past this guard: a later call ends it.
    fn keep(mut self) {
        self.armed = false;
    }
}

impl Drop for RestoreHold<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.user);
        }
    }
}

/// Holds one person's place among those joining; gives it up when dropped.
struct Enrolling<'a> {
    set: &'a Mutex<HashSet<UserId>>,
    user: UserId,
}

impl Drop for Enrolling<'_> {
    fn drop(&mut self) {
        self.set.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.user);
    }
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

    fn admin(&self) -> Option<Arc<dyn UserAdmin>> {
        Some(Arc::new(MultiAdmin { inner: self.inner.clone() }))
    }

    fn contact(&self, id: &UserId) -> Option<Contact> {
        self.inner.directory.contact_of(id).ok()
    }

    fn set_contact(&self, id: &UserId, contact: Contact) -> CommandResult<()> {
        Ok(self.inner.directory.set_contact(id, contact)?)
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
        // One joining per person at a time: `redeem` does not spend the code,
        // so a retry while the first call is still working would otherwise
        // delete the vault the first is making.
        if !self.enrolling.lock().unwrap_or_else(|e| e.into_inner()).insert(record.id) {
            return Err(CommandError::new(
                codes::BUSY,
                "that invitation is being used right now; try again in a minute",
            ));
        }
        let _turn = Enrolling { set: &self.enrolling, user: record.id };
        // Looked at again now that the place is ours: a joining that finished
        // between `redeem` and here has spent the code.
        if !matches!(
            self.directory.by_id(&record.id)?.map(|r| r.state),
            Some(UserState::Invited { .. })
        ) {
            return Err(CommandError::new(
                codes::FORBIDDEN,
                "that invitation is not valid, or has run out",
            ));
        }
        let layout = self.layout.user(&record.id);
        // Never through a link: an adopted vault is a link to somebody's data
        // kept elsewhere, and is not this joining's to clear away.
        if std::fs::symlink_metadata(&layout.vault).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(CommandError::new(
                codes::CONFLICT,
                "that person's vault is a link to a vault kept elsewhere; it cannot be joined over",
            ));
        }
        // Whatever a joining that failed before it finished left -- a whole
        // vault, or only its empty folder if the server stopped part way:
        // the person was never activated, so it holds nothing of theirs.
        if std::fs::symlink_metadata(&layout.vault).is_ok_and(|m| m.is_dir()) {
            std::fs::remove_dir_all(&layout.vault).map_err(|e| {
                CommandError::new(codes::IO, format!("{}: {e}", layout.vault.display()))
            })?;
        }
        // Nothing is there now, so whatever is there after this call made it
        // -- the only thing the error path below removes.
        if std::fs::symlink_metadata(&layout.vault).is_ok() {
            return Err(CommandError::new(
                codes::CONFLICT,
                "something other than a vault is where this person's vault goes",
            ));
        }
        let layout = match self.layout.user_dirs(&record.id) {
            Ok(layout) => layout,
            Err(e) => {
                // Its folders are made one after another; one that failed
                // leaves the vault's behind, for the next try to clear.
                let _ = std::fs::remove_dir_all(&layout.vault);
                return Err(e.into());
            }
        };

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
                // next try starts from nothing. Only what this call made --
                // the place was empty and this call held it.
                let _ = std::fs::remove_dir_all(&layout.vault);
                Err(e.into())
            }
        }
    }

    /// `user`'s runtime, built the first time it is asked for.
    async fn runtime_of(self: Arc<Self>, user: UserId) -> CommandResult<Arc<UserRuntime>> {
        if self.stopping.load(Ordering::SeqCst) {
            return Err(CommandError::new(codes::BUSY, "The server is stopping."));
        }
        // Before the checks below, so a change made after them shows.
        let epoch = self.epoch_of(&user);
        if self.is_restoring(&user) {
            return Err(CommandError::new(
                codes::BUSY,
                "Your data is being put back from a backup. Try again in a few minutes.",
            ));
        }
        let record = self
            .directory
            .by_id(&user)?
            .filter(|r| matches!(r.state, UserState::Active))
            .ok_or_else(|| CommandError::new(codes::FORBIDDEN, "that person cannot sign in"))?;
        let cell = {
            let mut cells = self.cells.lock().unwrap_or_else(|e| e.into_inner());
            // A cached runtime whose stop signal is set was wound down (a
            // request cancelled part way through `retire` can leave it so):
            // serving it would lock the person out until a restart. Drop it
            // and open afresh.
            if cells.get(&user).and_then(|c| c.get()).is_some_and(|rt| *rt.stop.borrow()) {
                cells.remove(&user);
            }
            cells.entry(user).or_default().clone()
        };
        let me = self.clone();
        let runtime = cell
            .get_or_try_init(|| async move { me.open_runtime(user, record.handle, epoch).await })
            .await?;
        Ok(runtime.clone())
    }

    /// Open `user`'s vault where it lives -- locked -- and bring their
    /// service up.
    async fn open_runtime(
        self: Arc<Self>,
        user: UserId,
        handle: String,
        epoch: u64,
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
            service.set_shared_models(Some(self.shared_models_for(system, user)));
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
        // Taking its place among the live ones is one step with the check that
        // nothing wound this person down, or the server up for stopping, while
        // their vault was opening: `retire` and `shut_down_all` look at this
        // list after changing what they change, so they find what is pushed
        // here or this finds that they came.
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        if self.stopping.load(Ordering::SeqCst) || self.epoch_of(&user) != epoch {
            drop(live);
            rt.stop_now();
            if let Some(vault) = rt.service.get() {
                let _ = vault.flush();
                vault.lock();
                rt.service.locked().await;
            }
            return Err(CommandError::new(
                codes::BUSY,
                "That person was switched off, or the server began stopping, while their data opened.",
            ));
        }
        let brought = bring_up(service, rt.event_sink());
        live.push(Live { rt: rt.clone(), brought });
        if let Some(host) = self.host.get().and_then(Weak::upgrade) {
            host.insert(rt.clone());
        }
        drop(live);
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
        // Their copies are sealed under a key made from the server's and
        // their id, so a person who is away -- their vault shut -- is still
        // backed up. With the server's key not made yet there is none, and
        // the person's pane says so.
        let keys =
            system.vault.server_backup_key().ok().flatten().map(|key| Arc::new(key.for_user(user)));
        Some(ServerBackup {
            settings,
            prefix: person_prefix(&user.to_string()),
            keys,
            observer: None,
        })
    }

    /// The server's models as `user` may use them: the system vault's door,
    /// with their month counted and capped when the ledger is there.
    fn shared_models_for(&self, system: &SystemVault, user: UserId) -> Arc<dyn SharedModels> {
        let server: Arc<dyn SharedModels> = system.vault.clone();
        match &self.ledger {
            Some(ledger) => {
                let sink: Arc<dyn UsageSink> = ledger.clone();
                Arc::new(MeteredModels::new(server, sink, user))
            }
            None => server,
        }
    }

    /// How many times `user`'s runtime has been wound down.
    fn epoch_of(&self, user: &UserId) -> u64 {
        self.epochs.lock().unwrap_or_else(|e| e.into_inner()).get(user).copied().unwrap_or(0)
    }

    /// Whether `user` is being kept out for a restore. A hold the command
    /// never ended lapses on its own.
    fn is_restoring(&self, user: &UserId) -> bool {
        let mut held = self.restoring.lock().unwrap_or_else(|e| e.into_inner());
        match held.get(user) {
            Some(since) if since.elapsed() < RESTORE_HOLD => true,
            Some(_) => {
                held.remove(user);
                false
            }
            None => false,
        }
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
    /// stopped, their vault flushed and locked. Used when they are disabled,
    /// removed or restored. Their devices are not touched: a disable or a
    /// removal revokes them first (the route, the registry, `apply`), and a
    /// restore leaves a person who stays who they are signed in.
    async fn retire(&self, user: &UserId) {
        // First, so a vault opening right now sees it and drops itself.
        *self.epochs.lock().unwrap_or_else(|e| e.into_inner()).entry(*user).or_insert(0) += 1;
        self.cells.lock().unwrap_or_else(|e| e.into_inner()).remove(user);
        let one = {
            let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            let at = live.iter().position(|l| l.rt.id == *user);
            at.map(|i| live.swap_remove(i))
        };
        // After the list, which an opening runtime joins together with the
        // host: what was pushed is out of the host here too.
        if let Some(host) = self.host.get().and_then(Weak::upgrade) {
            let _ = host.retire(user);
        }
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
            // What a lock must also do: close their web sessions, and drop
            // the in-memory credentials and plaintext the service holds.
            rt.service.locked().await;
        }
    }

    /// The server is stopping: every person's scheduler waited on (a second
    /// Ctrl-C says they meant it), jobs left for the next unlock to requeue,
    /// supervised tasks stopped, vaults flushed and locked.
    async fn shut_down_all(&self) {
        // Before the list is taken: a runtime opened after this is refused,
        // and one opened before is in the list.
        self.stopping.store(true, Ordering::SeqCst);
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
                one.rt.service.locked().await;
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
        if let Some(coordinator) = self.coordinator.get() {
            coordinator.wake();
        }
        Ok(json!({}))
    }
}

/// Said when a verb needs the system vault and there is none.
const NO_SYSTEM_VAULT: &str =
    "this server has no system vault: make one with `jatayu admin init`, then restart it";

fn io_text(e: Error) -> String {
    e.to_string()
}

impl Inner {
    /// Forget a removed person's use of the shared models and their own
    /// limits. Best effort: a ledger that cannot be written is said once at
    /// the next flush.
    fn forget_use(&self, user: &UserId) {
        if let Some(ledger) = &self.ledger {
            let _ = ledger.forget(user);
        }
    }

    /// The person who signs in as `handle`, or a plain sentence.
    fn person(&self, handle: &str) -> std::result::Result<UserRecord, String> {
        self.directory
            .by_handle(handle.trim())
            .map_err(io_text)?
            .ok_or_else(|| format!("there is nobody called {}", handle.trim()))
    }

    /// Keep the server's backup key in the system vault, once the
    /// administrator has typed back the end of its code.
    fn backup_key_set(&self, code: &str, tail: &str) -> std::result::Result<Value, String> {
        let system = self.system.as_ref().ok_or(NO_SYSTEM_VAULT)?;
        if !system.vault.is_unlocked() {
            return Err("the system vault is locked: run `jatayu admin unlock` first".into());
        }
        if system.vault.server_backup_key().map_err(io_text)?.is_some() {
            return Err(crate::admin_backups::already_has_a_key().into());
        }
        let key = ServerBackupKey::from_code(code).map_err(io_text)?;
        system.vault.set_server_backup_key(&key, tail).map_err(io_text)?;
        // Everybody running learns they now have a key to be backed up under,
        // and the coordinator looks at once.
        self.refresh_server_backup();
        if let Some(coordinator) = self.coordinator.get() {
            coordinator.wake();
        }
        Ok(json!({}))
    }

    /// The server's backup code again, for somebody who proves they know the
    /// system vault's passphrase.
    async fn backup_key_show(
        self: &Arc<Self>,
        passphrase: String,
    ) -> std::result::Result<Value, String> {
        let system = self.system.clone().ok_or(NO_SYSTEM_VAULT)?;
        tokio::task::spawn_blocking(move || -> std::result::Result<Value, String> {
            // The passphrase is checked, whatever else is true: a code is not
            // shown to somebody who only reached the socket.
            system.export_key(&passphrase).map_err(io_text)?;
            if !system.vault.is_unlocked() {
                return Err("the system vault is locked: run `jatayu admin unlock` first".into());
            }
            let key = system
                .vault
                .server_backup_key()
                .map_err(io_text)?
                .ok_or("this server has no backup key yet: `jatayu admin backup-key init`")?;
            Ok(json!({ "code": key.to_code().display() }))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// Where backups go, whether they can be made, and how each person's last
    /// one went.
    fn backups_status(&self) -> std::result::Result<Value, String> {
        let mut answer =
            crate::admin_backups::status_json(&self.layout, &self.directory).map_err(io_text)?;
        if let Some(system) = &self.system {
            let open = system.vault.is_unlocked();
            answer["systemVault"] = json!(if open { "unlocked" } else { "locked" });
            if open {
                if let Ok(settings) = system.vault.backup_settings()
                    && let Some(destination) = &settings.destination
                {
                    answer["destination"] = json!(destination.label());
                    answer["enabled"] = json!(settings.enabled);
                    answer["everyHours"] = json!(settings.every_hours);
                    answer["keep"] = json!(settings.keep);
                }
                answer["keySet"] = json!(matches!(system.vault.server_backup_key(), Ok(Some(_))));
            }
        }
        if let Some(why) = self.coordinator.get().and_then(CoordinatorHandle::blocked) {
            answer["blocked"] = json!(why);
        }
        Ok(answer)
    }

    /// Ask the coordinator to back up `handle` -- or everybody who has joined
    /// -- as soon as it is their turn.
    fn backups_run(&self, handle: Option<&str>) -> std::result::Result<Value, String> {
        let coordinator = self.coordinator.get().ok_or(NO_SYSTEM_VAULT)?;
        let targets: Vec<UserId> = match handle {
            Some(handle) => {
                let id = self.person(handle)?.id;
                // A copy taken while the folder is being swapped would be half
                // old, half new: say why it is refused rather than "no such
                // person".
                if self.is_restoring(&id) {
                    return Err(format!(
                        "{handle} is being restored from a backup right now; \
                         back them up once that has finished"
                    ));
                }
                vec![id]
            }
            // Everybody who has joined, switched off or not (their data is
            // still the server's to keep), except those mid-restore.
            None => self
                .directory
                .list()
                .map_err(io_text)?
                .into_iter()
                .filter(|r| !matches!(r.state, UserState::Invited { .. }))
                .filter(|r| !self.is_restoring(&r.id))
                .map(|r| r.id)
                .collect(),
        };
        let mut started = 0u64;
        for id in &targets {
            coordinator.run_now(id).map_err(|e| e.to_string())?;
            started += 1;
        }
        Ok(json!({ "started": started }))
    }

    /// Take `handle` off the server for a restore: their runtime wound down
    /// and their vault let go, and nobody let back in until it is over.
    async fn restore_begin(self: &Arc<Self>, handle: &str) -> std::result::Result<Value, String> {
        let record = self.person(handle)?;
        // Released if this future is dropped while winding them down: the
        // caller that never learns it began would never end it either.
        let hold = RestoreHold::take(&self.restoring, record.id);
        self.retire(&record.id).await;
        // Begun: `restore_end` lets them back in, or the hold lapses.
        hold.keep();
        Ok(json!({ "id": record.id.to_string() }))
    }

    /// The restore is over, or was given up: let them back in.
    fn restore_end(&self, handle: &str) -> std::result::Result<Value, String> {
        let record = self.person(handle)?;
        self.restoring.lock().unwrap_or_else(|e| e.into_inner()).remove(&record.id);
        Ok(json!({}))
    }

    /// A test restart notice to `handle`, over whatever they and the
    /// administrator have set up.
    async fn wake_test(&self, handle: &str) -> std::result::Result<Value, String> {
        let record = self.person(handle)?;
        let notifier = self.host.get().and_then(Weak::upgrade).and_then(|h| h.notifier()).ok_or(
            "restart notices are not set up: the administrator's settings are notify.json in \
             the server's directory",
        )?;
        let outcomes = notifier.wake(&record.id, WakeKind::Test).await;
        Ok(json!({ "outcomes": outcomes }))
    }

    /// Put `handle`'s newest copy back in place of their vault, in this
    /// process: for the administrator's page. The route has taken their
    /// runtime out of the host already; this lets go of what still holds the
    /// folder, keeps them out, and swaps the folders.
    async fn restore_in_process(
        self: Arc<Self>,
        handle: String,
        snapshot: Option<String>,
        use_backup_header: bool,
    ) -> CommandResult<Value> {
        let invalid = |m: String| CommandError::new(codes::INVALID, m);
        let record = self.person(&handle).map_err(|m| CommandError::new(codes::NOT_FOUND, m))?;
        let system = self.system.clone().ok_or_else(|| invalid(NO_SYSTEM_VAULT.into()))?;
        let (destination, key) = {
            let system = system.clone();
            tokio::task::spawn_blocking(move || -> CommandResult<_> {
                if !system.vault.is_unlocked() {
                    return Err(CommandError::new(
                        codes::LOCKED,
                        "The server's own vault is locked. Run `jatayu admin unlock` on the server.",
                    ));
                }
                let destination = system.vault.backup_settings()?.destination.ok_or_else(|| {
                    CommandError::new(codes::INVALID, "no destination for backups is set")
                })?;
                let key = system.vault.server_backup_key()?.ok_or_else(|| {
                    CommandError::new(codes::INVALID, "this server has no backup key yet")
                })?;
                Ok((destination, key))
            })
            .await
            .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))??
        };
        let target = Target::open(
            &under_prefix(&destination, &person_prefix(&record.id.to_string())).map_err(invalid)?,
            None,
        )
        .map_err(|e| CommandError::new(codes::INVALID, e.message))?;
        let user_key = key.for_user(&record.id);
        let layout = self.layout.user(&record.id);

        // Dropped on every way out, a cancelled request included.
        let hold = RestoreHold::take(&self.restoring, record.id);
        self.retire(&record.id).await;
        let options = RestoreUserOptions { snapshot, use_backup_header };
        let mut result = None;
        for attempt in 0..8 {
            let done = restore_user(&target, &user_key, &layout, options.clone(), None).await;
            // The vault lets go a moment after the runtime does.
            let held = matches!(&done, Err(jatayu_service::backup::BackupError::Refused(why))
                if why.contains("is open"));
            result = Some(done);
            if !held || attempt == 7 {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        drop(hold);
        match result {
            Some(Ok(report)) => Ok(json!({
                "snapshot": report.restore.snapshot,
                "files": report.restore.files,
                "bytes": report.restore.bytes,
                "keptOld": report.kept_old.map(|p| p.display().to_string()),
                "usedBackupHeader": report.used_backup_header,
            })),
            Some(Err(e)) => Err(CommandError::new(codes::INVALID, e.to_string())),
            None => Err(CommandError::new(codes::INTERNAL, "the restore did not run")),
        }
    }
}

// ---- the backup coordinator's view of the people -----------------------------

/// Who the backup coordinator backs up: everybody in the directory who has
/// joined, with where their folders are, and a backup slot for each -- the
/// running person's own when there is one, so a "Back up now" in their app
/// and the coordinator claim the same one.
struct PeopleForBackup {
    inner: Arc<Inner>,
    /// Slots for people with no runtime yet, the same one every time.
    slots: Mutex<HashMap<UserId, Arc<BackupSlot>>>,
}

impl BackupPeople for PeopleForBackup {
    fn people(&self) -> Vec<BackupPerson> {
        self.inner
            .directory
            .list()
            .unwrap_or_default()
            .into_iter()
            // Somebody invited and never joined has no vault to copy.
            .filter(|r| !matches!(r.state, UserState::Invited { .. }))
            // Not while their vault folder is being swapped for a restore: a
            // copy taken now would be half old, half new. A forced run for
            // them finds no such person and says so, as for anybody unknown.
            .filter(|r| !self.inner.is_restoring(&r.id))
            .map(|r| BackupPerson {
                layout: self.inner.layout.user(&r.id),
                // Somebody switched off is backed up too: their data is still
                // the server's to keep. Everybody who passed the filter above
                // has joined.
                active: r.has_joined(),
                id: r.id,
                handle: r.handle,
                display_name: r.display_name,
                is_admin: r.is_admin,
            })
            .collect()
    }

    fn slot(&self, id: &UserId) -> Arc<BackupSlot> {
        if let Some(host) = self.inner.host.get().and_then(Weak::upgrade)
            && let Some(rt) = host.resolve(id)
        {
            return rt.backup_slot();
        }
        self.slots.lock().unwrap_or_else(|e| e.into_inner()).entry(*id).or_default().clone()
    }

    fn status_file(&self) -> PathBuf {
        self.inner.layout.backup_status_file()
    }
}

// ---- the administrator's routes -----------------------------------------------

/// What the administrator's HTTP routes ask of the directory and the disk.
/// Names, states, sizes and counts; no vault is opened to answer any of it.
struct MultiAdmin {
    inner: Arc<Inner>,
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new(codes::INVALID, message)
}

/// A refusal from the directory, with the code a route should say it with:
/// a name already taken is a conflict, a name nobody has is not found.
fn directory_refusal(message: String) -> CommandError {
    let code = if message.contains("already") {
        codes::CONFLICT
    } else if message.contains("nobody called") {
        codes::NOT_FOUND
    } else {
        codes::INVALID
    };
    CommandError::new(code, message)
}

impl Inner {
    /// The address clients reach this server at, for the link in an
    /// invitation: the one it listens on, or when that is every address, this
    /// machine's first.
    fn invitation_link(&self, code: &str, handle: &str) -> String {
        let fingerprint = if self.no_tls { String::new() } else { tls_fingerprint(&self.layout) };
        crate::users::enroll_link(
            &jatayu_server::addresses::link_host(self.listen),
            &fingerprint,
            code,
            handle,
            SERVER_NAME,
        )
    }

    /// `jatayu pair --user`: a pairing link that adds a device for `handle`,
    /// good once for five minutes. Spending it asks for their vault's
    /// password, as a sign-in does; the code only says which person.
    fn pairing_link(
        &self,
        handle: &str,
        desktop: bool,
        host: Option<&str>,
    ) -> std::result::Result<Value, String> {
        let handle = handle.trim().to_lowercase();
        let record = self
            .directory
            .by_handle(&handle)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("there is nobody called {handle}"))?;
        match record.state {
            UserState::Active => {}
            UserState::Invited { .. } => {
                return Err(format!(
                    "{handle} has not joined yet, so there is no vault to add a device to. \
                     They join with the invitation `jatayu users add` printed."
                ));
            }
            UserState::Disabled { .. } => {
                return Err(format!("{handle} is switched off: `jatayu users enable` first"));
            }
        }
        let code = self.registry.new_pairing_code_for(&record.id, desktop);
        let fingerprint = if self.no_tls { String::new() } else { tls_fingerprint(&self.layout) };
        let host = host
            .map(str::trim)
            .filter(|h| !h.is_empty())
            .map(|h| crate::users::host_with_port(h, self.listen.port()))
            .unwrap_or_else(|| jatayu_server::addresses::link_host(self.listen));
        let invitation =
            jatayu_server::pairing::invitation(&host, &fingerprint, &code, SERVER_NAME);
        let mut answer = serde_json::to_value(&invitation).map_err(|e| e.to_string())?;
        answer["user"] = json!(handle);
        Ok(answer)
    }
}

/// How a person's last backup is said in the list, from the status file.
fn person_backup_line(
    statuses: &std::collections::BTreeMap<String, jatayu_core::backup::BackupStatus>,
    id: &UserId,
    now: jiff::Timestamp,
) -> Option<String> {
    statuses.get(&id.to_string()).and_then(|s| crate::admin_backups::backup_line(s, now))
}

impl UserAdmin for MultiAdmin {
    fn people(&self) -> CommandResult<Vec<Person>> {
        let statuses = crate::admin_backups::read_status(&self.inner.layout);
        let now = jiff::Timestamp::now();
        Ok(self
            .inner
            .directory
            .list()?
            .into_iter()
            .map(|r| Person {
                backup: person_backup_line(&statuses, &r.id, now),
                id: r.id,
                handle: r.handle,
                display_name: r.display_name,
                state: match r.state {
                    UserState::Invited { .. } => PersonState::Invited,
                    UserState::Active => PersonState::Active,
                    UserState::Disabled { .. } => PersonState::Disabled,
                },
                is_admin: r.is_admin,
                created_at: r.created_at,
                last_login: r.last_login,
                // Measured by the route itself, off its thread and cached.
                vault_bytes: None,
            })
            .collect())
    }

    fn details(&self) -> CommandResult<Vec<PersonDetail>> {
        Ok(self
            .inner
            .directory
            .list()?
            .into_iter()
            .map(|r| {
                let (invite_expires_at, disabled_since) = match r.state {
                    UserState::Invited { expires_at, .. } => (Some(expires_at), None),
                    UserState::Disabled { since } => (None, Some(since)),
                    UserState::Active => (None, None),
                };
                PersonDetail { id: r.id, invite_expires_at, disabled_since }
            })
            .collect())
    }

    fn invite(&self, handle: &str, display_name: &str, days: u32) -> CommandResult<Invited> {
        let answer = apply(
            &self.inner.directory,
            &self.inner.registry,
            &self.inner.layout,
            &json!({ "op": "invite", "handle": handle, "displayName": display_name, "days": days }),
        )
        .map_err(directory_refusal)?;
        let code = answer.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
        let user = answer
            .get("user")
            .and_then(Value::as_str)
            .and_then(|u| UserId::parse(u).ok())
            .ok_or_else(|| {
            CommandError::new(codes::INTERNAL, "the invitation has no person")
        })?;
        let link = self.inner.invitation_link(&code, handle);
        Ok(Invited { user, code, link })
    }

    fn reinvite(&self, handle: &str, days: u32) -> CommandResult<Invited> {
        let record =
            self.inner.person(handle).map_err(|m| CommandError::new(codes::NOT_FOUND, m))?;
        // Somebody who joined is refused by the directory itself, as a name
        // already taken.
        let made = self
            .inner
            .directory
            .invite(&record.handle, &record.display_name, days)
            .map_err(|e| directory_refusal(e.to_string()))?;
        let link = self.inner.invitation_link(&made.code, &record.handle);
        Ok(Invited { user: made.user, code: made.code, link })
    }

    fn set_active(&self, handle: &str, active: bool) -> BoxFuture<CommandResult<UserId>> {
        let inner = self.inner.clone();
        let handle = handle.to_string();
        Box::pin(async move {
            let record =
                inner.person(&handle).map_err(|m| CommandError::new(codes::NOT_FOUND, m))?;
            if active {
                inner.directory.enable(&record.id)?;
            } else {
                inner.directory.disable(&record.id)?;
                // Their devices were revoked by the route; their scheduler,
                // jobs and mail tasks are wound down here.
                inner.retire(&record.id).await;
            }
            Ok(record.id)
        })
    }

    fn remove(&self, handle: &str) -> BoxFuture<CommandResult<UserId>> {
        let inner = self.inner.clone();
        let handle = handle.to_string();
        Box::pin(async move {
            let record =
                inner.person(&handle).map_err(|m| CommandError::new(codes::NOT_FOUND, m))?;
            let _ = inner.registry.revoke_user(&record.id);
            inner.directory.remove(&record.id)?;
            inner.retire(&record.id).await;
            inner.forget_use(&record.id);
            Ok(record.id)
        })
    }

    fn system_vault(&self) -> Option<Arc<Vault>> {
        self.inner.system.as_ref().map(|s| s.vault.clone())
    }

    fn data_root(&self) -> Option<PathBuf> {
        Some(self.inner.layout.root().to_path_buf())
    }

    fn storage_dirs(&self, user: &UserId) -> Option<(PathBuf, PathBuf)> {
        let layout = self.inner.layout.user(user);
        Some((layout.vault, layout.files))
    }

    fn backup_status_file(&self) -> Option<PathBuf> {
        Some(self.inner.layout.backup_status_file())
    }

    fn usage(&self, month: Option<&str>) -> CommandResult<Option<UsageReport>> {
        let Some(ledger) = &self.inner.ledger else { return Ok(None) };
        let names: HashMap<UserId, String> =
            self.inner.directory.list()?.into_iter().map(|r| (r.id, r.handle)).collect();
        let rows = ledger.report(month)?;
        let month = rows
            .first()
            .map(|p| p.month.clone())
            .or_else(|| month.map(str::to_string))
            .unwrap_or_else(|| jiff::Timestamp::now().strftime("%Y-%m").to_string());
        let mut people: Vec<UsageLine> = rows
            .iter()
            .filter_map(|p| {
                // Somebody since removed has nothing to be shown against.
                let handle = names.get(&p.who)?.clone();
                // One number to put against the bar: the cap on the first of
                // the language models the person has one for.
                let limit_tokens =
                    p.caps.large_units.or(p.caps.medium_units).or(p.caps.small_units);
                Some(UsageLine {
                    handle,
                    calls: p.total.requests,
                    input_tokens: p.total.input_tokens.saturating_add(p.total.cached_tokens),
                    output_tokens: p.total.output_tokens,
                    limit_tokens,
                })
            })
            .collect();
        people.sort_by(|a, b| a.handle.cmp(&b.handle));
        Ok(Some(UsageReport { month, people }))
    }

    fn limits(&self) -> CommandResult<Value> {
        let ledger = self.inner.ledger.as_ref().ok_or_else(no_ledger)?;
        apply_ledger(ledger, &self.inner.directory, &json!({ "op": "limits" })).map_err(invalid)
    }

    fn set_limits(&self, handle: Option<&str>, caps: Option<Value>) -> CommandResult<Value> {
        let ledger = self.inner.ledger.as_ref().ok_or_else(no_ledger)?;
        // No caps for a person takes their own away; none for everybody means
        // no limit at all.
        let op = match &caps {
            Some(caps) => json!({ "op": "limits", "handle": handle, "caps": caps }),
            None => json!({ "op": "limits", "handle": handle, "clear": true }),
        };
        apply_ledger(ledger, &self.inner.directory, &op).map_err(directory_refusal)
    }

    fn run_backup(&self, handle: Option<&str>) -> BoxFuture<CommandResult<()>> {
        let inner = self.inner.clone();
        let handle = handle.map(str::to_string);
        Box::pin(async move {
            inner
                .backups_run(handle.as_deref())
                .map(|_| ())
                .map_err(|m| CommandError::new(codes::UNSUPPORTED, m))
        })
    }

    fn restore_user(
        &self,
        handle: &str,
        snapshot: Option<String>,
        use_backup_header: bool,
    ) -> BoxFuture<CommandResult<Value>> {
        let inner = self.inner.clone();
        let handle = handle.to_string();
        Box::pin(async move { inner.restore_in_process(handle, snapshot, use_backup_header).await })
    }
}

fn no_ledger() -> CommandError {
    CommandError::new(
        codes::UNSUPPORTED,
        "use of the shared models is not being counted: the usage ledger could not be opened \
         when the server started",
    )
}

// ---- mail for the restart notice ------------------------------------------------

/// Sends the restart notice by the administrator's mail relay. The message is
/// built here by hand, from a fixed title and sentence and two addresses that
/// were checked for line breaks where they were made, so nothing a person
/// typed can reach a header.
struct SmtpRelay(EmailConfig);

/// What goes on the wire for one notice, as `jatayu_mail` wants it. `Err`
/// for anything that could break a header apart.
fn relay_message(
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
    at: jiff::Timestamp,
    unique: &str,
) -> std::result::Result<jatayu_mail::compose::Built, String> {
    // Nothing that could start a header of its own, or an address list.
    if [from, to, subject].iter().any(|s| s.chars().any(char::is_control)) {
        return Err("an address or subject has a line break in it".into());
    }
    if to.chars().any(|c| c.is_whitespace() || "<>,;\"".contains(c)) {
        return Err("that is not one address".into());
    }
    // `Name <address>`, or a bare address.
    let sender = match (from.rfind('<'), from.rfind('>')) {
        (Some(open), Some(close)) if open < close => from[open + 1..close].trim(),
        _ => from.trim(),
    };
    let domain = sender.rsplit_once('@').map(|(_, d)| d).filter(|d| !d.is_empty());
    let (Some(domain), true) = (domain, to.contains('@')) else {
        return Err("the relay's sender or the recipient is not an address".into());
    };
    let date = at.strftime("%a, %d %b %Y %H:%M:%S +0000");
    let raw = format!(
        "From: {from}\r\nTo: {to}\r\nSubject: {subject}\r\nDate: {date}\r\n\
         Message-ID: <{unique}@{domain}>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n\
         {body}\r\n"
    );
    Ok(jatayu_mail::compose::Built {
        raw: raw.into_bytes(),
        message_id: format!("<{unique}@{domain}>"),
        envelope_from: sender.to_string(),
        envelope_to: vec![to.to_string()],
    })
}

impl EmailChannel for SmtpRelay {
    fn send(
        &self,
        to: &str,
        subject: &str,
        body: &str,
    ) -> BoxFuture<std::result::Result<(), String>> {
        let config = self.0.clone();
        let built = relay_message(
            &config.from,
            to,
            subject,
            body,
            jiff::Timestamp::now(),
            &UserId::new().as_uuid().simple().to_string(),
        );
        Box::pin(async move {
            let built = built?;
            if config.user.is_empty() {
                return Err("the relay needs a user name".to_string());
            }
            let security = if config.tls.eq_ignore_ascii_case("tls") {
                jatayu_mail::imap::Security::Tls
            } else {
                jatayu_mail::imap::Security::StartTls
            };
            let credential = jatayu_mail::session::Credential::Password {
                user: config.user.clone(),
                pass: config.password.clone().into(),
            };
            let transport =
                jatayu_mail::smtp::connect(&config.host, config.port, security, &credential)
                    .await
                    .map_err(|e| e.to_string())?;
            transport.send(&built).await.map(|_| ()).map_err(|e| e.to_string())
        })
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
        Some(verb @ ("disable" | "remove")) => {
            // The directory and the device list first, so nothing signed in
            // as them is answered again; then their runtime is wound down.
            let handle = op.get("handle").and_then(Value::as_str).map(str::to_string);
            let person = handle.and_then(|h| inner.directory.by_handle(&h).ok().flatten());
            let answer = apply(&inner.directory, &inner.registry, &inner.layout, &op)?;
            if let Some(record) = person {
                inner.retire(&record.id).await;
                if verb == "remove" {
                    inner.forget_use(&record.id);
                }
            }
            Ok(answer)
        }
        Some("usage" | "limits") => {
            let ledger = inner.ledger.as_ref().ok_or(
                "use of the shared models is not being counted: the usage ledger could not be \
                 opened when the server started",
            )?;
            apply_ledger(ledger, &inner.directory, &op)
        }
        Some("wake_test") => inner.wake_test(text(&op, "handle")?).await,
        Some("backup_key_set") => inner.backup_key_set(text(&op, "code")?, text(&op, "tail")?),
        Some("backup_key_show") => {
            inner.backup_key_show(text(&op, "passphrase")?.to_string()).await
        }
        Some("backups_status") => inner.backups_status(),
        Some("backups_run") => inner.backups_run(op.get("handle").and_then(Value::as_str)),
        Some("restore_begin") => inner.restore_begin(text(&op, "handle")?).await,
        Some("restore_end") => inner.restore_end(text(&op, "handle")?),
        // Only here, never in `apply`'s offline path: a pairing code lives in
        // the running server's memory, and one minted with no server running
        // would be a link to nothing.
        Some("pair") => inner.pairing_link(
            text(&op, "handle")?,
            op.get("desktop").and_then(Value::as_bool).unwrap_or(false),
            op.get("host").and_then(Value::as_str),
        ),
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

    /// A server with nobody and no system vault, in `dir`.
    fn bare_inner(dir: &std::path::Path) -> Arc<Inner> {
        let layout = ServerLayout::new(dir, Some(dir.join("run")));
        layout.ensure().unwrap();
        let registry = Arc::new(Registry::open(layout.server_dir().join("devices.json")).unwrap());
        Arc::new(Inner {
            directory: UserDirectory::open(&layout.users_file()).unwrap(),
            layout,
            registry,
            system: None,
            ledger: None,
            listen: "127.0.0.1:7397".parse().unwrap(),
            no_tls: true,
            host: OnceLock::new(),
            oauth_redirect: Mutex::new(None),
            cells: Mutex::new(HashMap::new()),
            live: Mutex::new(Vec::new()),
            sink_sources: Mutex::new(Vec::new()),
            coordinator: OnceLock::new(),
            restoring: Mutex::new(HashMap::new()),
            enrolling: Mutex::new(HashSet::new()),
            epochs: Mutex::new(HashMap::new()),
            stopping: AtomicBool::new(false),
        })
    }

    #[test]
    fn a_restore_hold_is_given_up_when_dropped_unless_kept() {
        let held = Mutex::new(HashMap::new());
        let id = UserId::new();
        drop(RestoreHold::take(&held, id));
        assert!(held.lock().unwrap().is_empty(), "dropped: released");
        RestoreHold::take(&held, id).keep();
        assert!(held.lock().unwrap().contains_key(&id), "kept: stays for restore_end");
    }

    #[tokio::test]
    async fn nobody_is_let_in_while_the_server_stops() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        let alma = inner.directory.adopt("alma", "Alma", None, false).unwrap();
        inner.shut_down_all().await;
        match inner.clone().runtime_of(alma.id).await {
            Err(e) => assert_eq!(e.code, codes::BUSY),
            Ok(_) => panic!("a runtime was opened on a server that is stopping"),
        }
    }

    #[tokio::test]
    async fn winding_a_person_down_is_counted_for_whoever_was_opening() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        let alma = inner.directory.adopt("alma", "Alma", None, false).unwrap();
        let before = inner.epoch_of(&alma.id);
        inner.retire(&alma.id).await;
        assert_ne!(inner.epoch_of(&alma.id), before);
        assert_eq!(inner.epoch_of(&UserId::new()), 0, "it is one person's");
    }

    #[test]
    fn one_joining_per_person_at_a_time() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        let invited = inner.directory.invite("alma", "Alma", 7).unwrap();
        // Somebody is already joining on this invitation.
        inner.enrolling.lock().unwrap().insert(invited.user);
        let e = inner.enroll_blocking(&invited.code, "a long enough password", None).unwrap_err();
        assert_eq!(e.code, codes::BUSY);
        assert!(inner.enrolling.lock().unwrap().contains(&invited.user), "theirs is left alone");
    }

    #[tokio::test]
    async fn a_restore_keeps_the_person_out_until_it_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        let alma = inner.directory.adopt("alma", "Alma", None, false).unwrap();
        assert!(!inner.is_restoring(&alma.id));

        inner.restore_begin("alma").await.unwrap();
        assert!(inner.is_restoring(&alma.id));
        // Nothing opens their vault while it is being swapped.
        match inner.clone().runtime_of(alma.id).await {
            Err(e) => assert_eq!(e.code, codes::BUSY),
            Ok(_) => panic!("a person being restored got a runtime"),
        }
        // Somebody else is not kept out.
        let rafa = inner.directory.adopt("rafa", "Rafa", None, false).unwrap();
        assert!(!inner.is_restoring(&rafa.id));

        inner.restore_end("alma").unwrap();
        assert!(!inner.is_restoring(&alma.id));
        assert!(inner.restore_begin("nobody").await.is_err());
    }

    #[test]
    fn a_hold_nobody_ended_lapses_by_itself() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        let id = UserId::new();
        let Some(long_ago) = Instant::now().checked_sub(RESTORE_HOLD + Duration::from_secs(1))
        else {
            return; // a machine up for less than the hold: nothing to age
        };
        inner.restoring.lock().unwrap().insert(id, long_ago);
        assert!(!inner.is_restoring(&id));
        assert!(inner.restoring.lock().unwrap().is_empty(), "and it is forgotten");
    }

    #[test]
    fn with_no_system_vault_the_backup_verbs_say_so_and_the_status_is_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let inner = bare_inner(tmp.path());
        inner.directory.adopt("alma", "Alma", None, false).unwrap();
        let status = inner.backups_status().unwrap();
        assert_eq!(status["people"][0]["handle"], "alma");
        assert!(status.get("destination").is_none() && status.get("systemVault").is_none());
        assert!(inner.backups_run(None).unwrap_err().contains("system vault"));
        assert!(inner.backup_key_set("JBK1-x", "XXXXXXXX").unwrap_err().contains("system vault"));
    }

    #[test]
    fn the_administrators_list_names_people_with_their_state_and_never_their_vault() {
        let tmp = tempfile::tempdir().unwrap();
        let admin = MultiAdmin { inner: bare_inner(tmp.path()) };
        admin.inner.directory.adopt("alma", "Alma", None, true).unwrap();
        let invited = admin.invite("maren", "Maren", 3).unwrap();
        assert!(
            invited.link.starts_with("jatayu://enroll?host=127.0.0.1:7397&code="),
            "{}",
            invited.link
        );
        assert!(!invited.link.contains("fp="), "no certificate to pin on a server without TLS");
        let people = admin.people().unwrap();
        let state = |h: &str| people.iter().find(|p| p.handle == h).map(|p| p.state);
        assert_eq!(state("alma"), Some(PersonState::Active));
        assert_eq!(state("maren"), Some(PersonState::Invited));
        assert!(people.iter().all(|p| p.vault_bytes.is_none() && p.backup.is_none()));
        // The invitation's lapse is a detail of it, not of the list.
        let details = admin.details().unwrap();
        let maren = people.iter().find(|p| p.handle == "maren").unwrap();
        assert!(details.iter().any(|d| d.id == maren.id && d.invite_expires_at.is_some()));
        // Somebody who joined cannot be invited again, and says so as a conflict.
        assert_eq!(admin.reinvite("alma", 3).unwrap_err().code, codes::CONFLICT);
        assert_eq!(admin.reinvite("nobody", 3).unwrap_err().code, codes::NOT_FOUND);
        // A new code for the one still invited.
        let again = admin.reinvite("maren", 3).unwrap();
        assert_ne!(again.code, invited.code);
        assert_eq!(again.user, invited.user);
    }

    #[test]
    fn nothing_is_measured_or_capped_without_a_ledger() {
        let tmp = tempfile::tempdir().unwrap();
        let admin = MultiAdmin { inner: bare_inner(tmp.path()) };
        assert!(admin.usage(None).unwrap().is_none());
        assert_eq!(admin.limits().unwrap_err().code, codes::UNSUPPORTED);
        assert_eq!(admin.set_limits(None, None).unwrap_err().code, codes::UNSUPPORTED);
    }

    #[test]
    fn a_notice_by_mail_is_one_plain_message_to_one_address() {
        let at: jiff::Timestamp = "2026-11-29T12:00:00Z".parse().unwrap();
        let built = relay_message(
            "Jatayu <jatayu@example.org>",
            "alma@example.com",
            "Jatayu restarted",
            "Home restarted. Please unlock your diary.",
            at,
            "abc123",
        )
        .unwrap();
        assert_eq!(built.envelope_from, "jatayu@example.org");
        assert_eq!(built.envelope_to, ["alma@example.com"]);
        assert_eq!(built.message_id, "<abc123@example.org>");
        let raw = String::from_utf8(built.raw).unwrap();
        assert!(raw.starts_with("From: Jatayu <jatayu@example.org>\r\nTo: alma@example.com\r\n"));
        assert!(raw.contains("Subject: Jatayu restarted\r\n"));
        assert!(raw.contains("Date: Sun, 29 Nov 2026 12:00:00 +0000\r\n"), "{raw}");
        assert!(raw.ends_with("\r\n\r\nHome restarted. Please unlock your diary.\r\n"), "{raw}");
        // A bare sender is its own envelope address.
        let bare = relay_message("j@example.org", "a@b.c", "s", "b", at, "u").unwrap();
        assert_eq!(bare.envelope_from, "j@example.org");
    }

    #[test]
    fn nothing_that_breaks_a_header_or_names_two_people_is_sent() {
        let at = jiff::Timestamp::now();
        let ok = ("j@example.org", "a@b.c", "s");
        for (from, to, subject) in [
            ("j@example.org\r\nBcc: x@y.z", ok.1, ok.2),
            (ok.0, "a@b.c\r\nBcc: x@y.z", ok.2),
            (ok.0, ok.1, "s\nX: y"),
            (ok.0, "a@b.c, d@e.f", ok.2),
            (ok.0, "a@b.c;d@e.f", ok.2),
            (ok.0, "<a@b.c>", ok.2),
            (ok.0, "nobody", ok.2),
            ("not an address", ok.1, ok.2),
        ] {
            assert!(relay_message(from, to, subject, "b", at, "u").is_err(), "{from:?} {to:?}");
        }
    }

    #[test]
    fn a_directory_refusal_is_said_with_the_code_that_fits() {
        assert_eq!(directory_refusal("alma is already somebody here".into()).code, codes::CONFLICT);
        assert_eq!(directory_refusal("there is nobody called x".into()).code, codes::NOT_FOUND);
        assert_eq!(directory_refusal("not a handle".into()).code, codes::INVALID);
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
            joined: false,
            is_admin: true,
            created_at: now,
            last_login: None,
            contact: Default::default(),
        };
        assert!(entry(record(UserState::Active)).active);
        assert!(!entry(record(UserState::Disabled { since: now })).active);
        let invited = UserState::Invited { code_hash: "h".into(), expires_at: now };
        let e = entry(record(invited));
        assert!(!e.active && e.is_admin && e.handle == "alice");
    }
}
