//! A plain copy of a server's files on this computer, kept in step.
//!
//! The files folder of a vault on this computer is the vault's: the catalog
//! lives beside it and a reconciler reads it. A vault on *another* computer has
//! no folder here, so its files are only a list until somebody opens one. The
//! mirror is the way to have them as ordinary files -- in Finder, in a text
//! editor, in anything -- on this disk: a folder, `~/Jatayu` by default, that
//! follows the server's files and that the server follows back.
//!
//! # Opt-in, and only for a connection
//!
//! Off until the person turns it on, per connection ([`settings`]). It runs only
//! while this shell is looking at a vault on another computer
//! ([`crate::remote::Session::Remote`]); a window on a vault in this process never
//! starts one, and nothing about a personal installation changes. Nothing here is
//! on the server's side: the server offers a list of its files ([`list_file_index`])
//! and a compare-and-swap replace, and everything else is this folder's.
//!
//! [`list_file_index`]: jatayu_service::domains::files
//!
//! # What the person is told
//!
//! On a server holding several people's vaults every file is sealed, and here
//! each is an ordinary file on this computer's disk, readable by anyone who can
//! open this account on it. That is the trade, and the settings say so. On a
//! personal server a sealed file is a deliberate choice and stays out
//! ([`MirrorStatus::includes_sealed`] is `false`).
//!
//! # When it runs
//!
//! A pass ([`sync::run_pass`]) runs when a file changes on the server by anyone
//! but the mirror itself ([`on_change`]), when something changes in the folder
//! (the same file watcher the server's own files task uses), at connect and
//! unlock, every five minutes, and on "Sync now". Wakes are debounced -- quiet
//! for three seconds, never waiting more than thirty -- because a bulk import
//! raises one for every file, and one pass at a time per connection.
//!
//! The decisions are [`plan`]'s and are pure; the folder's identity and what
//! each side held last time are [`manifest`]'s; this file is the task around
//! them.

pub mod commands;
mod manifest;
mod plan;
mod scan;
pub mod settings;
mod sync;

use crate::remote::Remote;
use jatayu_server::client::Connection;
use jatayu_service::error::codes;
use jatayu_service::events::{Change, Kind};
use plan::TopFolder;
use serde::Serialize;
use settings::MirrorSettings;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};
use sync::{PassFailure, PassInput, PassOutput, PassReport};
use tokio::sync::Notify;

/// The window name the mirror's requests carry. The server stamps what they
/// change `<device>#window:mirror`, which [`crate::remote::localize_origin`]
/// turns into [`ORIGIN`].
pub(crate) const WINDOW: &str = "mirror";

/// The origin of a change the mirror made, as this shell sees it.
pub(crate) const ORIGIN: &str = "window:mirror";

/// A pass at least this often, whatever has been heard.
const PERIODIC: Duration = Duration::from_secs(5 * 60);

/// A burst of changes settles for this long before a pass, and never waits more
/// than [`MOST_QUIET`] in all.
const QUIET: Duration = Duration::from_secs(3);
const MOST_QUIET: Duration = Duration::from_secs(30);

/// Where the mirror is, for the settings page.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MirrorState {
    /// Not switched on.
    Off,
    /// Switched on but not syncing now, and why: the folder is not there, the
    /// vault is locked.
    Unavailable { reason: String },
    /// Up to date as of the last pass.
    Idle,
    /// A pass is running.
    Syncing { done: u64, total: u64 },
    /// The last pass failed.
    Error { message: String },
}

/// What the settings page shows.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorStatus {
    /// Whether this window is on a vault on another computer whose server can
    /// take part. False on a vault in this process, or a server too old to list
    /// its files.
    pub available: bool,
    /// Whether the server's sealed files are mirrored: true only on a server
    /// holding several people's vaults.
    pub includes_sealed: bool,
    pub settings: MirrorSettings,
    /// The folder, as the settings mean it.
    pub root: String,
    pub state: MirrorState,
    pub last_pass: Option<jiff::Timestamp>,
    /// Files and bytes in step, as of the last pass.
    pub files: u64,
    pub bytes: u64,
    /// The folders at the top of what the server holds, for choosing from.
    pub top_folders: Vec<TopFolder>,
    pub report: Option<PassReport>,
}

impl MirrorStatus {
    /// What a window with no mirror answers: nothing to show, nothing on.
    pub fn none() -> Self {
        Self {
            available: false,
            includes_sealed: false,
            settings: MirrorSettings::default(),
            root: String::new(),
            state: MirrorState::Off,
            last_pass: None,
            files: 0,
            bytes: 0,
            top_folders: Vec::new(),
            report: None,
        }
    }
}

/// What the last pass left to be shown.
struct Live {
    state: MirrorState,
    last_pass: Option<jiff::Timestamp>,
    files: u64,
    bytes: u64,
    top_folders: Vec<TopFolder>,
    report: Option<PassReport>,
    includes_sealed: bool,
    /// The server answered `list_file_index` with `unknown_command`.
    unsupported: bool,
}

struct Inner {
    remote: Weak<Remote>,
    connection: Connection,
    /// Rung to ask for a pass: by the server's events, by the folder's watcher,
    /// by "Sync now".
    wake: Arc<Notify>,
    /// Set by "Sync now": no waiting for things to settle.
    forced: AtomicBool,
    /// Set when the person has said to go ahead with removals held back; taken
    /// by the next pass.
    confirm: AtomicBool,
    live: Mutex<Live>,
}

impl Inner {
    fn set_state(&self, state: MirrorState) {
        self.live.lock().unwrap().state = state;
    }

    fn finish(&self, out: PassOutput) {
        let mut live = self.live.lock().unwrap();
        live.state = MirrorState::Idle;
        live.last_pass = Some(out.finished);
        live.files = out.files;
        live.bytes = out.bytes;
        live.top_folders = out.top_folders;
        live.report = Some(out.report);
        live.includes_sealed = out.include_sealed;
    }
}

/// One connection's mirror: the task that keeps the folder in step, and what it
/// has to say.
pub struct Mirror {
    inner: Arc<Inner>,
    task: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
}

/// The wake of each running mirror, by connection id, so a change heard on the
/// events stream (`remote.rs`) can ring the right one without holding it.
fn wakes() -> &'static Mutex<HashMap<String, Arc<Notify>>> {
    static WAKES: OnceLock<Mutex<HashMap<String, Arc<Notify>>>> = OnceLock::new();
    WAKES.get_or_init(Mutex::default)
}

fn ring(connection: &str) {
    let wake = wakes().lock().unwrap().get(connection).cloned();
    if let Some(wake) = wake {
        wake.notify_one();
    }
}

/// A change arrived from the server. A file changed by anyone but the mirror
/// itself asks for a pass.
pub fn on_change(connection: &str, change: &Change) {
    if !matches!(change.kind, Kind::File) || change.origin.as_deref() == Some(ORIGIN) {
        return;
    }
    ring(connection);
}

/// The server's vault was unlocked: a pass that was waiting for it can go.
pub fn on_unlocked(connection: &str) {
    ring(connection);
}

/// Start the mirror for a connection just made. It does nothing until the
/// connection's settings turn it on, and stops with [`Mirror::stop`] or when
/// the connection goes.
pub fn attach(remote: Arc<Remote>) -> Mirror {
    let connection = remote.client.connection().clone();
    let inner = Arc::new(Inner {
        remote: Arc::downgrade(&remote),
        connection,
        wake: Arc::new(Notify::new()),
        forced: AtomicBool::new(false),
        confirm: AtomicBool::new(false),
        live: Mutex::new(Live {
            state: MirrorState::Off,
            last_pass: None,
            files: 0,
            bytes: 0,
            top_folders: Vec::new(),
            report: None,
            includes_sealed: false,
            unsupported: false,
        }),
    });
    wakes().lock().unwrap().insert(inner.connection.id.clone(), inner.wake.clone());
    let task = tauri::async_runtime::spawn(run(inner.clone()));
    // A pass at connect, if it is on.
    inner.wake.notify_one();
    Mirror { inner, task: Mutex::new(Some(task)) }
}

impl Mirror {
    pub fn connection(&self) -> &Connection {
        &self.inner.connection
    }

    /// What the settings page shows now.
    pub fn status(&self) -> MirrorStatus {
        let settings = settings::load(&self.inner.connection.id);
        let root = settings::root_of(&self.inner.connection, &settings);
        let live = self.inner.live.lock().unwrap();
        let state = if settings.enabled { live.state.clone() } else { MirrorState::Off };
        MirrorStatus {
            available: !live.unsupported,
            includes_sealed: live.includes_sealed,
            settings,
            root: root.to_string_lossy().into_owned(),
            state,
            last_pass: live.last_pass,
            files: live.files,
            bytes: live.bytes,
            top_folders: live.top_folders.clone(),
            report: live.report.clone(),
        }
    }

    /// Ask for a pass now, without waiting for things to settle.
    pub fn sync_now(&self) {
        self.inner.forced.store(true, Ordering::SeqCst);
        self.inner.wake.notify_one();
    }

    /// Say go ahead with the removals the last pass held back, and run a pass.
    pub fn confirm_held_back(&self) {
        self.inner.confirm.store(true, Ordering::SeqCst);
        self.sync_now();
    }

    /// Stop for good: this connection is over or replaced.
    pub fn stop(&self) {
        if let Some(task) = self.task.lock().unwrap().take() {
            task.abort();
        }
        let mut wakes = wakes().lock().unwrap();
        // Only this mirror's own entry: a connection made again has already put
        // its own there.
        if wakes.get(&self.inner.connection.id).is_some_and(|w| Arc::ptr_eq(w, &self.inner.wake)) {
            wakes.remove(&self.inner.connection.id);
        }
    }
}

impl Drop for Mirror {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Wait for a burst of wakes to settle: quiet for [`QUIET`], and never longer
/// than [`MOST_QUIET`] from the first. "Sync now" does not wait at all.
async fn settle(inner: &Inner) {
    let started = Instant::now();
    loop {
        if inner.forced.swap(false, Ordering::SeqCst) || started.elapsed() >= MOST_QUIET {
            return;
        }
        let left = MOST_QUIET.saturating_sub(started.elapsed()).min(QUIET);
        tokio::select! {
            _ = inner.wake.notified() => {}
            _ = tokio::time::sleep(left) => return,
        }
    }
}

/// The task: a pass whenever woken, and every [`PERIODIC`].
async fn run(inner: Arc<Inner>) {
    let mut watching: Option<(PathBuf, jatayu_service::files::watch::Watch)> = None;
    let mut woken = true;
    loop {
        if woken {
            settle(&inner).await;
        }
        if !pass(&inner, &mut watching).await {
            return;
        }
        woken = tokio::select! {
            _ = inner.wake.notified() => true,
            _ = tokio::time::sleep(PERIODIC) => false,
        };
    }
}

/// Watch the folder while the mirror is on and the folder is there.
fn keep_watch(
    inner: &Inner,
    settings: &MirrorSettings,
    root: &Path,
    watching: &mut Option<(PathBuf, jatayu_service::files::watch::Watch)>,
) {
    let watched = watching.as_ref().map(|(path, _)| path.clone());
    if !settings.enabled || !root.is_dir() {
        *watching = None;
    } else if watched.as_deref() != Some(root) {
        *watching = jatayu_service::files::watch::start(root, inner.wake.clone())
            .map(|watch| (root.to_path_buf(), watch));
    }
}

/// One turn of the task. `false` when the connection is gone and the task
/// should end.
async fn pass(
    inner: &Arc<Inner>,
    watching: &mut Option<(PathBuf, jatayu_service::files::watch::Watch)>,
) -> bool {
    let Some(remote) = inner.remote.upgrade() else { return false };
    let settings = settings::load(&inner.connection.id);
    let root = settings::root_of(&inner.connection, &settings);
    keep_watch(inner, &settings, &root, watching);

    if !settings.enabled {
        inner.set_state(MirrorState::Off);
        return true;
    }
    if inner.live.lock().unwrap().unsupported {
        return true;
    }
    if !remote.unlocked() {
        inner.set_state(MirrorState::Unavailable { reason: "The vault is locked.".to_string() });
        return true;
    }

    inner.set_state(MirrorState::Syncing { done: 0, total: 0 });
    let progress: Arc<dyn Fn(u64, u64) + Send + Sync> = {
        let inner = inner.clone();
        Arc::new(move |done, total| inner.set_state(MirrorState::Syncing { done, total }))
    };
    let input = PassInput {
        remote,
        connection: inner.connection.clone(),
        settings,
        root,
        confirm_held_back: inner.confirm.swap(false, Ordering::SeqCst),
    };
    match sync::run_pass(input, progress).await {
        Ok(out) => inner.finish(out),
        Err(PassFailure::Unavailable(reason)) => {
            inner.set_state(MirrorState::Unavailable { reason });
        }
        Err(PassFailure::Failed(e)) if e.code == codes::UNKNOWN_COMMAND => {
            let mut live = inner.live.lock().unwrap();
            live.unsupported = true;
            live.state = MirrorState::Error {
                message: "This server is too old to sync files with this computer.".to_string(),
            };
        }
        Err(PassFailure::Failed(e)) if e.code == codes::LOCKED => {
            inner
                .set_state(MirrorState::Unavailable { reason: "The vault is locked.".to_string() });
        }
        Err(PassFailure::Failed(e)) => {
            tracing::debug!(code = %e.code, "a mirror pass failed");
            inner.set_state(MirrorState::Error { message: e.message });
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_state_is_told_to_the_page_as_a_kind_and_its_details() {
        let json = |state: MirrorState| serde_json::to_value(state).unwrap();
        assert_eq!(json(MirrorState::Off), serde_json::json!({ "kind": "off" }));
        assert_eq!(json(MirrorState::Idle), serde_json::json!({ "kind": "idle" }));
        assert_eq!(
            json(MirrorState::Syncing { done: 40, total: 300 }),
            serde_json::json!({ "kind": "syncing", "done": 40, "total": 300 })
        );
        assert_eq!(
            json(MirrorState::Unavailable { reason: "x".into() }),
            serde_json::json!({ "kind": "unavailable", "reason": "x" })
        );
        assert_eq!(
            json(MirrorState::Error { message: "y".into() }),
            serde_json::json!({ "kind": "error", "message": "y" })
        );
    }

    #[test]
    fn a_window_with_no_mirror_says_it_is_unavailable_and_off() {
        let status = serde_json::to_value(MirrorStatus::none()).unwrap();
        assert_eq!(status["available"], false);
        assert_eq!(status["state"]["kind"], "off");
        assert_eq!(status["settings"]["enabled"], false);
        assert_eq!(status["settings"]["exclude"], serde_json::json!(["Feed"]));
        for key in ["includesSealed", "root", "lastPass", "files", "bytes", "topFolders", "report"]
        {
            assert!(status.get(key).is_some(), "{key}");
        }
    }

    #[test]
    fn only_a_file_change_by_somebody_else_rings_the_mirror() {
        let wake = Arc::new(Notify::new());
        wakes().lock().unwrap().insert("test-connection".to_string(), wake.clone());
        let mut change = Change::new(Kind::Task, jatayu_service::events::Op::Updated);
        on_change("test-connection", &change);
        // A task changing is not a file changing: no permit was stored.
        let waited = futures_util::FutureExt::now_or_never(wake.notified());
        assert!(waited.is_none());

        change = Change::new(Kind::File, jatayu_service::events::Op::Updated);
        change.origin = Some(ORIGIN.to_string());
        on_change("test-connection", &change);
        assert!(futures_util::FutureExt::now_or_never(wake.notified()).is_none());

        change.origin = Some("window:app-files".to_string());
        on_change("test-connection", &change);
        assert!(futures_util::FutureExt::now_or_never(wake.notified()).is_some());
        wakes().lock().unwrap().remove("test-connection");
    }
}
