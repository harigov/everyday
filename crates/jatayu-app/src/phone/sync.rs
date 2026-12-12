//! The sync: what the phone has seen, sent to the computer it is paired with,
//! and the computer's limits handed to the guard.
//!
//! Three steps, in this order, each only when the person turned it on here:
//!
//! 1. **Usage.** The runs of apps in front since the cursor (a week back the
//!    first time) are read, cut into heartbeats ([`super::beats`]) and sent
//!    with `record_screen_time`, a batch at a time. The cursor moves to the
//!    read's `now_ms` only once every batch was taken -- with, on Android,
//!    the start of whatever run was still open, so the next read sees it
//!    whole -- so a sync that failed halfway is read again exactly as it was
//!    next time, and the vault takes what it already has as the same time.
//!    After a rename, runs start no earlier than the clip, so the overlap
//!    with the read before is not sent again under the new name.
//! 2. **The guard.** `screen_time_collector`'s limits, handed to the native
//!    side as the vault keeps them. It enforces them by itself from then on,
//!    with or without this process; a sync that cannot reach the computer
//!    leaves it enforcing the limits it was last given.
//! 3. **Health.** Nothing is read while the computer last said the source
//!    is paused, unless somebody asked for this sync. Then a batch at a time, at most
//!    [`MAX_HEALTH_ROUNDS`] of them: read on the phone, sent with
//!    `record_phone_health` in calls of at most [`super::health::CHUNK`]
//!    entries, and only once every call was taken committed on the phone, so
//!    a batch the computer did not take is read again. A sync that found
//!    nothing new sends an empty batch every few hours, so the computer does
//!    not take a phone that syncs for one that has gone quiet.
//!
//! A failure is kept per feature in `phone.json` for the settings page, as a
//! sentence, and never raised: the sync runs on a timer with nobody to raise
//! it to, and a failure of one step does not stop the next. Nothing at all
//! happens while the phone is on its setup screen, paired with nothing.
//!
//! One sync at a time. A request that arrives while one runs waits for it,
//! and then is satisfied by the next sync to finish that *began* after the
//! request did -- its own, or another waiter's -- never by the one that was
//! already running, which may have read the settings before the change the
//! request is about (`phone_enable` turning usage on, then asking for a sync).

use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use jatayu_phone::{Error as NativeError, GuardConfig, NativeStatus, PhoneExt};
use jatayu_service::Ctx;
use jatayu_service::domains::health::PAUSED_PHONE_SOURCE;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jiff::Timestamp;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use super::beats::{self, Run};
use super::config::{FILE, Feature, PhoneConfig, UsageSent};
use super::status::said;
use crate::remote::{Remote, Session};
use crate::state::{AppState, SessionHandle};

/// How long after start the first sync waits: past the reconnection to the
/// computer that starting begins with, and out of the way of the interface's
/// own first loads.
const FIRST_SYNC: Duration = Duration::from_secs(20);

/// Between syncs while the process lives. Android keeps about ten days of
/// usage events, Health Connect's change tokens last 30 days and HealthKit's
/// anchors for ever, so nothing is lost by a phone that syncs rarely; this
/// is for Screen time being up to date when the person looks at it on the
/// computer, and for the guard having the limits as they were set there.
const SYNC_EVERY: Duration = Duration::from_secs(10 * 60);

/// Batches of health data in one sync. A read stops at about 5,000 records
/// (more when a page of them holds long series, see
/// [`super::health::CHUNK`]), so this is about 100,000 -- a month of a
/// watch's heart rate -- after which the rest waits for the next sync rather
/// than holding this one for minutes.
const MAX_HEALTH_ROUNDS: usize = 20;

/// The longest a call to the native side that shows the person nothing may
/// take. None should take more than seconds; this is the difference between
/// a sync that fails and one that never ends, holding back every sync after
/// it. Not applied to asking for a permission or to Apple's app picker,
/// which wait on the person.
pub(crate) const NATIVE_LIMIT: Duration = Duration::from_secs(120);

/// The longest turning Health off waits for the computer to pause the
/// phone's source there. It is a courtesy (see [`pause_source`]), and
/// turning Health off works with no computer to reach.
const PAUSE_LIMIT: Duration = Duration::from_secs(15);

/// The origin this shell's own calls are stamped with on the computer:
/// `window:phone-sync`, as a window of its own would be. Not [`Ctx::local`],
/// whose changes the phone's own window takes for its own and does not
/// reload for -- and the phone's Screen time and Health pages are exactly
/// where the person looks for what the sync just sent.
const ORIGIN: &str = "phone-sync";

fn ctx() -> Ctx {
    Ctx::window(ORIGIN)
}

/// What this phone is, in the words the computer and the interface use, and
/// what to say when it cannot do something.
pub(super) mod platform {
    use jatayu_phone::Permission;

    #[cfg(target_os = "android")]
    mod words {
        use jatayu_phone::Permission;

        pub const NAME: &str = "android";
        pub const CONNECTOR: &str = "healthConnect";
        pub const USAGE_PERMISSION: Permission = Permission::UsageAccess;
        pub const USAGE_UNAVAILABLE: &str = "This phone cannot share its app usage";
        pub const USAGE_NOT_ALLOWED: &str =
            "Usage access is off for Jatayu. Turn it on in the phone's settings";
        pub const GUARD_UNAVAILABLE: &str = "This phone cannot run the focus guard";
        pub const HEALTH_UNAVAILABLE: &str = "Health Connect is not available on this phone";
        pub const HEALTH_NOT_ALLOWED: &str =
            "Jatayu is not allowed to read Health Connect's data. Allow it in Health Connect";
    }

    #[cfg(target_os = "ios")]
    mod words {
        use jatayu_phone::Permission;

        pub const NAME: &str = "ios";
        pub const CONNECTOR: &str = "appleHealth";
        pub const USAGE_PERMISSION: Permission = Permission::FamilyControls;
        pub const USAGE_UNAVAILABLE: &str = "Sharing app usage needs iOS 26.4 or later, and a \
             build of the app that may read Screen Time's data";
        pub const USAGE_NOT_ALLOWED: &str = "Screen Time has not let Jatayu read app usage. \
             Allow it, with access to the data, when Jatayu asks";
        pub const GUARD_UNAVAILABLE: &str =
            "The focus guard needs iOS 16 or later, and a build of the app with Screen Time";
        pub const HEALTH_UNAVAILABLE: &str = "Health data is not available on this device";
        pub const HEALTH_NOT_ALLOWED: &str = "Jatayu has not asked Apple Health yet. Choose what it may read in Health, \
             under Sources";
    }

    /// `"android"` or `"ios"`: the platform in the status, and the collector
    /// this phone's usage is filed under in Screen time.
    pub const NAME: &str = words::NAME;
    /// The Health connector a source bound to this phone is.
    pub const CONNECTOR: &str = words::CONNECTOR;
    /// What reading app usage needs on this phone.
    pub const USAGE_PERMISSION: Permission = words::USAGE_PERMISSION;
    pub const USAGE_UNAVAILABLE: &str = words::USAGE_UNAVAILABLE;
    pub const USAGE_NOT_ALLOWED: &str = words::USAGE_NOT_ALLOWED;
    pub const GUARD_UNAVAILABLE: &str = words::GUARD_UNAVAILABLE;
    pub const HEALTH_UNAVAILABLE: &str = words::HEALTH_UNAVAILABLE;
    pub const HEALTH_NOT_ALLOWED: &str = words::HEALTH_NOT_ALLOWED;
    /// The computer's Jatayu is older than limits, so it hands over none, and
    /// the guard keeps the ones it was last given.
    pub const NO_LIMITS: &str = "The computer's Jatayu is too old to hand over Screen time's \
         limits; the guard keeps the ones it has. Update Jatayu there";
    /// The source this phone sent to was deleted on the computer (or bound to
    /// another device there), so sending stopped.
    pub const HEALTH_SOURCE_GONE: &str = "This phone's Health source was deleted on the \
         computer, so it stopped sending. Turn Health on again to send to a new one";
    /// The source this phone sends to is paused on the computer, so nothing
    /// is read or sent until it is resumed there.
    pub const HEALTH_PAUSED: &str =
        "Paused on the computer: resume it in Health → Sources to send again";
}

/// The phone's own half, held in the app's state for the life of the process.
pub(crate) struct Shell {
    /// `phone.json`.
    path: PathBuf,
    config: Mutex<PhoneConfig>,
    /// The phone's own name, asked once: on Android it is two `getprop` runs.
    own_name: OnceLock<String>,
    /// How many syncs have begun. Read by a request on arrival, so it can
    /// tell a sync that began after it from the one it found running.
    started: AtomicU64,
    /// The sync lock, holding the number of the last sync to finish. Also
    /// held while a Health source is bound outside a sync, which must not
    /// happen beside one (see [`connect_now`]).
    finished: tokio::sync::Mutex<u64>,
    /// Held while the guard's switch is read and the native side is told
    /// what it says, by the sync and by turning the guard off. Without it a
    /// sync that read the switch on, and handed the limits over after the
    /// person turned the guard off, would start the guard again, blocking
    /// apps under a switch that says off until the next sync. Not the sync
    /// lock, which turning the guard off would wait behind for as long as a
    /// sync's health rounds take.
    guard_switch: tokio::sync::Mutex<()>,
}

impl Shell {
    fn load(path: PathBuf) -> Self {
        Self {
            config: Mutex::new(PhoneConfig::load(&path)),
            path,
            own_name: OnceLock::new(),
            started: AtomicU64::new(0),
            finished: tokio::sync::Mutex::new(0),
            guard_switch: tokio::sync::Mutex::new(()),
        }
    }

    /// The guard's switch, held: see the field.
    pub(super) async fn hold_guard_switch(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.guard_switch.lock().await
    }

    /// Never poisoned in effect: every change is one assignment or two, and
    /// a panic in one leaves settings no worse than a crash would.
    fn lock(&self) -> MutexGuard<'_, PhoneConfig> {
        self.config.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The settings as they are now.
    pub(super) fn snapshot(&self) -> PhoneConfig {
        self.lock().clone()
    }

    /// Change the settings and write them, answering a write that failed:
    /// for a command, whose change the person would otherwise think was kept.
    pub(super) fn change<T>(&self, change: impl FnOnce(&mut PhoneConfig) -> T) -> CommandResult<T> {
        let mut config = self.lock();
        let out = change(&mut config);
        config.save(&self.path)?;
        Ok(out)
    }

    /// [`Shell::change`], for the sync, where a write that failed costs no
    /// more than reading again after a restart -- the vault takes what it has
    /// as the same time, and binding a Health source again finds the same one
    /// -- so it is only logged, and the change stands for this process.
    fn change_quietly<T>(&self, change: impl FnOnce(&mut PhoneConfig) -> T) -> T {
        let mut config = self.lock();
        let out = change(&mut config);
        if let Err(e) = config.save(&self.path) {
            tracing::warn!(error = %e, "phone: settings could not be written");
        }
        out
    }

    /// The phone's own name, as the computer lists it among its paired
    /// devices: its maker and model on Android, "An iPhone" on an iPhone.
    pub(super) fn own_name(&self) -> &str {
        self.own_name.get_or_init(crate::commands::device_name)
    }

    /// The name this phone's usage is filed under.
    pub(super) fn device(&self, config: &PhoneConfig) -> String {
        config.device_or(|| self.own_name().to_string())
    }
}

/// Load `phone.json`, keep it in the app's state, and start syncing: the
/// first time shortly, then every [`SYNC_EVERY`] for the life of the process.
/// Called once, from the phone's setup, after its window exists.
pub(crate) fn start(app: &AppHandle) {
    // The same directory `jatayu_vault::set_app_dirs` was given, the app's
    // private one; the vault's own choice only if the platform could not say.
    let dir = app.path().app_config_dir().unwrap_or_else(|_| jatayu_vault::config_dir());
    app.manage(Shell::load(dir.join(FILE)));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // The phone's own name, asked now and off the async workers -- on
        // Android it runs `getprop` -- so that the settings page never waits
        // on it.
        let asking = app.clone();
        let _ = tauri::async_runtime::spawn_blocking(move || {
            asking.state::<Shell>().own_name();
        })
        .await;
        tokio::time::sleep(FIRST_SYNC).await;
        let mut every = tokio::time::interval(SYNC_EVERY);
        // A phone asleep for an hour syncs once when it wakes, not six times.
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            sync(&app).await;
        }
    });
}

/// Sync, or wait for a sync that began after this was asked to finish. See
/// the module's doc.
pub(super) async fn sync(app: &AppHandle) {
    let shell = app.state::<Shell>();
    let asked = shell.started.load(Ordering::SeqCst);
    let mut finished = shell.finished.lock().await;
    if *finished > asked {
        return;
    }
    let this = shell.started.fetch_add(1, Ordering::SeqCst) + 1;
    run(app, &shell).await;
    *finished = this;
}

async fn run(app: &AppHandle, shell: &Shell) {
    // On the setup screen, paired with nothing: there is nowhere to send
    // anything, and the guard keeps whatever it was last given.
    let SessionHandle::Remote(remote) = app.state::<AppState>().session() else { return };
    adopt(app, shell, &remote).await;
    let session = Session::Remote(remote);
    let config = shell.snapshot();
    // Asked once for the whole sync, to say "not allowed" in a sentence of
    // ours rather than as whatever the read would fail with. Unknown when
    // the native side could not answer, and then each step tries anyway.
    let status = ask(app, Some(NATIVE_LIMIT), |app| async move { app.phone().status().await });
    let native = match status.await {
        Ok(native) => Some(native),
        Err(e) => {
            tracing::debug!(error = %e, "phone: no status from the native side");
            None
        }
    };

    if config.usage {
        let result = usage(app, shell, &session, native.as_ref()).await;
        note(shell, Feature::Usage, result);
    }
    if config.guard {
        let result = guard(app, shell, &session).await;
        note(shell, Feature::Guard, result);
    } else {
        // Told every time, not only when it seems to be running: the native
        // side keeps its own copy of whether it is on, which a phone that
        // lost its settings here, or a switch turned off while the native
        // side could not be told, would leave saying yes -- and its service
        // would start enforcing again the moment a missing permission was
        // granted, or the phone restarted. Unless the switch was turned on
        // since this sync read it: turning it on asked for a sync of its own,
        // which hands the guard its limits, and stopping it now would only
        // undo that for a while.
        let _switch = shell.hold_guard_switch().await;
        if !shell.snapshot().guard {
            let stop = ask(app, Some(NATIVE_LIMIT), |app| async move {
                app.phone().set_guard(&GuardConfig::default()).await
            })
            .await;
            if let Err(e) = stop {
                tracing::debug!(error = %e, "phone: the guard could not be told to stop");
            }
        }
    }
    if config.health {
        let result = health(app, shell, &session, native.as_ref()).await;
        // Turned off by hand while this ran -- which paused the source on the
        // computer and cleared the last error -- how it ended is nothing to
        // show any more, least of all a batch refused because the source had
        // just been paused. Turned off by the sync itself, its source gone,
        // it is what to show; that leaves no source kept.
        let now = shell.snapshot();
        if now.health || now.health_source.is_none() {
            note(shell, Feature::Health, result);
        }
    }
}

/// Keep what became of `feature`'s step for the settings page, and say a
/// failure in the log too -- at `info`, since the commonest is the vault
/// locked on the computer, every ten minutes until somebody opens it.
fn note(shell: &Shell, feature: Feature, result: Result<(), String>) {
    if let Err(error) = &result {
        tracing::info!(?feature, %error, "phone: sync step failed");
    }
    shell.change_quietly(|c| c.record(feature, result, Timestamp::now()));
}

/// Make the settings' cursors belong to the computer this phone is connected
/// to now, starting them over when they belonged to another pairing -- the
/// native side's health reading too, since the source it will send to has
/// none of what was read for the old one.
async fn adopt(app: &AppHandle, shell: &Shell, remote: &Remote) {
    let server = remote.client.connection().id.clone();
    if shell.change_quietly(|c| c.adopt_server(&server)) {
        tracing::info!("phone: a new pairing; usage and health start over");
        if let Err(e) = reset_health(app).await {
            tracing::warn!(error = %e, "phone: health reading could not be started over");
        }
    }
}

/// Step 1: the app usage since the cursor, to Screen time.
async fn usage(
    app: &AppHandle,
    shell: &Shell,
    session: &Session,
    native: Option<&NativeStatus>,
) -> Result<(), String> {
    if let Some(native) = native {
        if !native.usage_available {
            return Err(platform::USAGE_UNAVAILABLE.to_string());
        }
        if !native.usage_permitted {
            return Err(platform::USAGE_NOT_ALLOWED.to_string());
        }
    }
    let config = shell.snapshot();
    let device = shell.device(&config);
    let since = beats::since(config.usage_cursor_ms, Timestamp::now().as_millisecond());
    let from = config.usage_open_from_ms;
    let read = ask(app, Some(NATIVE_LIMIT), move |app| async move {
        app.phone().usage_since(since, from).await
    })
    .await
    .map_err(|e| e.to_string())?;
    let clip = config.usage_clip_ms;
    let runs = read.runs.iter().map(|run| {
        Run { app: &run.app, name: &run.name, start_ms: run.start_ms, end_ms: run.end_ms }
            .after(clip)
    });
    let beats = beats::heartbeats(runs, read.now_ms);
    for batch in beats::batches(&beats) {
        let args = json!({ "device": device, "collector": platform::NAME, "beats": batch });
        session.call(ctx(), "record_screen_time", args).await.map_err(|e| said(&e))?;
    }
    let sent = UsageSent {
        server: &config.server,
        sent_as: &device,
        clip_ms: clip,
        now_ms: read.now_ms,
        open_from_ms: read.open_from_ms,
    };
    shell.change_quietly(|c| {
        let name_now = shell.device(c);
        c.usage_sent(sent, &name_now);
    });
    Ok(())
}

/// Step 2: the computer's limits, handed to the guard.
async fn guard(app: &AppHandle, shell: &Shell, session: &Session) -> Result<(), String> {
    let answer =
        session.call(ctx(), "screen_time_collector", json!({})).await.map_err(|e| said(&e))?;
    // Passed through as the vault keeps them: the native side reads what it
    // enforces, and a field added to a limit later reaches it untouched.
    // A computer on a build from before limits answers without the key at
    // all -- not "no limits", but nothing to say about them. Handing the guard
    // an empty list then would make an iPhone forget every app chosen for a
    // limit, so the guard keeps what it has.
    let Some(limits) = answer.get("limits").and_then(Value::as_array).cloned() else {
        return Err(platform::NO_LIMITS.to_string());
    };
    // The switch read again, under its lock: turned off since this sync
    // began, the guard is told to stop -- as turning it off told it, maybe a
    // moment ago -- rather than started again on the limits just fetched.
    let _switch = shell.hold_guard_switch().await;
    let config = if shell.snapshot().guard {
        GuardConfig { enabled: true, limits }
    } else {
        GuardConfig::default()
    };
    ask(app, Some(NATIVE_LIMIT), move |app| async move { app.phone().set_guard(&config).await })
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Step 3: the health data read since the last commit, to the Health source
/// bound to this phone.
async fn health(
    app: &AppHandle,
    shell: &Shell,
    session: &Session,
    native: Option<&NativeStatus>,
) -> Result<(), String> {
    if let Some(native) = native {
        if !native.health_available {
            return Err(native
                .health_note
                .clone()
                .unwrap_or_else(|| platform::HEALTH_UNAVAILABLE.into()));
        }
        if !native.health_permitted {
            return Err(platform::HEALTH_NOT_ALLOWED.to_string());
        }
    }
    let config = shell.snapshot();
    // The computer said the source is paused: the timer's syncs read nothing
    // until somebody asks for one (see `PhoneConfig::health_paused`). Not
    // asked of the computer first, on every sync -- any read but the ingest
    // itself counts as somebody at the vault there, and a phone asking every
    // ten minutes would keep the vault from ever locking itself.
    if config.health_paused {
        return Err(platform::HEALTH_PAUSED.to_string());
    }
    let source = match config.health_source {
        Some(source) => source,
        // A new pairing, or a source bound whose reading could not be
        // started over: bind one on this computer now, and keep it once the
        // reading has started over for it.
        None => {
            let bound = connect(shell, session).await.map_err(|e| said(&e))?;
            reset_health(app).await.map_err(|e| e.to_string())?;
            keep_source(shell, &config.server, &bound.id);
            if bound.paused {
                return Err(paused(shell));
            }
            bound.id
        }
    };
    let mut sent = false;
    for _ in 0..MAX_HEALTH_ROUNDS {
        // Turned off, or the source no longer this one's, while this sync
        // ran: stopped before a read, which leaves nothing half done -- never
        // between a send and its commit.
        let now = shell.snapshot();
        if !now.health || now.health_source.as_deref() != Some(source.as_str()) {
            return Ok(());
        }
        let read =
            ask(app, Some(NATIVE_LIMIT), |app| async move { app.phone().health_read().await })
                .await
                .map_err(|e| e.to_string())?;
        for call in super::health::chunks(read.batch, super::health::CHUNK) {
            send(app, shell, session, &source, call).await?;
            sent = true;
        }
        // Committed even when there was nothing to send: the cursor may have
        // moved past deletions, which the vault keeps no record of.
        let cursor = read.cursor;
        ask(
            app,
            Some(NATIVE_LIMIT),
            move |app| async move { app.phone().health_commit(&cursor).await },
        )
        .await
        .map_err(|e| e.to_string())?;
        if !read.more {
            break;
        }
    }
    // Nothing new, every read committed: now and then an empty batch, which
    // the computer takes as word that this phone still sends. On an iPhone
    // it also hides access to Health turned off in the phone's settings --
    // HealthKit reads a refused type as empty, so the phone cannot tell
    // that from nothing recorded, and neither could the computer's notice.
    if !sent && super::health::heartbeat_due(config.health_heard_at, Timestamp::now()) {
        send(app, shell, session, &source, super::health::empty(platform::NAME)).await?;
    }
    Ok(())
}

/// One `record_phone_health` call into `source`, answering what the
/// settings page says when it was not taken.
async fn send(
    app: &AppHandle,
    shell: &Shell,
    session: &Session,
    source: &str,
    batch: Value,
) -> Result<(), String> {
    let args = json!({ "sourceId": source, "batch": batch });
    match session.call(ctx(), "record_phone_health", args).await {
        Ok(_) => {
            shell.change_quietly(|c| c.health_heard_at = Some(Timestamp::now()));
            Ok(())
        }
        Err(e) if e.code == codes::NOT_FOUND || e.code == codes::FORBIDDEN => {
            Err(gone(app, shell, source).await)
        }
        Err(e) if e.code == codes::INVALID && e.message == PAUSED_PHONE_SOURCE => {
            Err(paused(shell))
        }
        Err(e) => Err(said(&e)),
    }
}

/// The computer refused a batch because this phone's source is paused there:
/// remembered, so the timer's syncs stop reading batches only to have them
/// refused. Answers what the settings page says.
fn paused(shell: &Shell) -> String {
    shell.change_quietly(|c| c.health_paused = true);
    platform::HEALTH_PAUSED.to_string()
}

/// The source this phone sent to was deleted on the computer, or bound to
/// another device there. Somebody did that on purpose, and Health there says
/// readings stop until it is connected again -- so this phone stops sending,
/// rather than quietly binding a new source the person just deleted. Turning
/// Health on again binds a new one, and reads everything from the start.
/// Answers what the settings page says.
async fn gone(app: &AppHandle, shell: &Shell, source: &str) -> String {
    tracing::info!("phone: health source gone; Health is off");
    shell.change_quietly(|c| {
        if c.health_source.as_deref() == Some(source) {
            c.health = false;
            c.health_source = None;
        }
    });
    // Started over now, for whichever source comes next. One that fails here
    // is made when Health is turned on again: with no source kept, the one
    // bound then is a different one, and the reading starts over for it.
    if let Err(e) = reset_health(app).await {
        tracing::warn!(error = %e, "phone: health reading could not be started over");
    }
    platform::HEALTH_SOURCE_GONE.to_string()
}

/// The source `id` as the computer holds it now (a `HealthSource`, as JSON),
/// or none when it holds no such source.
async fn held_source(session: &Session, id: &str) -> CommandResult<Option<Value>> {
    let sources = session.call(ctx(), "list_health_sources", json!({})).await?;
    let held = sources
        .as_array()
        .into_iter()
        .flatten()
        .find(|source| source.get("id").and_then(Value::as_str) == Some(id));
    Ok(held.cloned())
}

fn is_paused(source: &Value) -> bool {
    source.get("paused").and_then(Value::as_bool).unwrap_or(false)
}

/// A Health source bound to this phone on the computer.
struct Bound {
    id: String,
    paused: bool,
}

/// Bind a Health source to this phone on the computer it is connected to --
/// the one already bound to it, or a new one. Not kept here: see
/// [`keep_source`].
async fn connect(shell: &Shell, session: &Session) -> CommandResult<Bound> {
    let name = shell.device(&shell.snapshot());
    let args = json!({ "connector": platform::CONNECTOR, "name": name });
    let answer = session.call(ctx(), "connect_phone_health", args).await?;
    let id = answer
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            CommandError::new(codes::INTERNAL, "the computer bound a health source with no id")
        })?;
    Ok(Bound { id, paused: is_paused(&answer) })
}

/// Keep `id` as the source this phone sends to -- only once the native
/// side's reading was started over for it, when it is not the one kept
/// before. Kept first and the reset failing, the next sync would find a
/// source kept, never start over, and send on from where the old source's
/// reading had got to: the new source would never get what came before.
/// Only for the pairing `server` it was bound on; one made meanwhile has
/// its own.
fn keep_source(shell: &Shell, server: &str, id: &str) {
    shell.change_quietly(|c| {
        if c.server == server {
            c.health_source = Some(id.to_string());
        }
    });
}

/// Tell the native side to forget where its health reading had got to, so
/// the next read starts over: for a source that has none of it yet.
async fn reset_health(app: &AppHandle) -> jatayu_phone::Result<()> {
    ask(app, Some(NATIVE_LIMIT), |app| async move { app.phone().health_reset().await }).await
}

/// Turning Health on: bind a source on the computer this phone is connected
/// to, now, so the person learns at once that it cannot be done (the vault
/// locked, nothing paired) rather than from the sync's last error later.
/// The computer resumes the source if it was paused, as turning Health off
/// left it.
///
/// Under the sync lock. A sync running beside this could commit a health
/// read made for the old source after this started the reading over for the
/// new one, and the new source would never get the data before it.
pub(super) async fn connect_now(app: &AppHandle) -> CommandResult<()> {
    let SessionHandle::Remote(remote) = app.state::<AppState>().session() else {
        return Err(CommandError::new(
            codes::NO_VAULT,
            "This phone is not connected to a computer yet",
        ));
    };
    let shell = app.state::<Shell>();
    let _not_beside_a_sync = shell.finished.lock().await;
    adopt(app, &shell, &remote).await;
    let config = shell.snapshot();
    let bound = connect(&shell, &Session::Remote(remote)).await?;
    if config.health_source.as_deref() != Some(bound.id.as_str()) {
        reset_health(app).await.map_err(native_error)?;
        keep_source(&shell, &config.server, &bound.id);
    }
    Ok(())
}

/// Turning Health off: pause the phone's source on the computer too, so it
/// does not wait there for readings that will not come -- the computer says
/// "No health data from your phone" every day about a source that has gone
/// quiet without being paused. Best effort and never long: Health is off on
/// the phone whether or not this worked, and a source left unpaused costs
/// the person a notice, not their data.
pub(super) async fn pause_source(app: &AppHandle, id: &str) {
    let SessionHandle::Remote(remote) = app.state::<AppState>().session() else { return };
    let session = Session::Remote(remote);
    match tokio::time::timeout(PAUSE_LIMIT, pause(&session, id)).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::info!(code = %e.code, "phone: the health source was not paused"),
        Err(_) => tracing::info!("phone: the computer did not pause the health source in time"),
    }
}

/// `id` paused on the computer, as its card there pauses it. A source the
/// computer no longer holds has nothing to pause.
async fn pause(session: &Session, id: &str) -> CommandResult<()> {
    let Some(mut held) = held_source(session, id).await? else { return Ok(()) };
    if is_paused(&held) {
        return Ok(());
    }
    if let Some(fields) = held.as_object_mut() {
        fields.insert("paused".to_string(), Value::Bool(true));
    }
    session.call(ctx(), "save_health_source", json!({ "source": held })).await?;
    Ok(())
}

/// Ask the native side something, in a task of its own.
///
/// Its own task because of how Tauri reaches the native side. On Android a
/// call is dispatched to the app's activity, and with none Tauri panics
/// rather than failing. As a rule there is one for as long as this process
/// lives: when the activity is destroyed -- the app swiped from Recents --
/// Tauri ends the process, and this sync with it, and Android starts the
/// guard's service again by itself, which enforces the limits it was last
/// given without any of this; nothing syncs until the app is opened again.
/// But a call that meets the activity on its way out would panic, and in a
/// task of its own that panic ends the task and comes back here as a
/// failure, rather than unwinding through the sync and the lock it holds.
/// And because a call must not be dropped while the native side may still
/// answer it, which Tauri also meets with a panic: `limit` stops waiting for
/// the task, never the task itself, which finishes whenever the native side
/// answers and its answer is thrown away.
pub(crate) async fn ask<T, F, Fut>(
    app: &AppHandle,
    limit: Option<Duration>,
    call: F,
) -> jatayu_phone::Result<T>
where
    F: FnOnce(AppHandle) -> Fut,
    Fut: Future<Output = jatayu_phone::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let task = tauri::async_runtime::spawn(call(app.clone()));
    let joined = match limit {
        Some(limit) => match tokio::time::timeout(limit, task).await {
            Ok(joined) => joined,
            Err(_) => return Err(NativeError::Native("The phone did not answer in time".into())),
        },
        None => task.await,
    };
    joined.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "phone: a call to the native side failed");
        Err(NativeError::Native("The phone's side of the app was not ready".into()))
    })
}

/// A native failure, for a command to answer with.
pub(crate) fn native_error(error: NativeError) -> CommandError {
    match error {
        NativeError::Unsupported(message) => CommandError::new(codes::UNSUPPORTED, message),
        NativeError::Native(message) => CommandError::new(codes::IO, message),
    }
}
