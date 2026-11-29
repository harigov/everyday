//! Backups: sealed, date-stamped copies of the vault and this computer's
//! settings, in a folder or a bucket, made on a schedule and pruned to a
//! number of copies.
//!
//! # A repository, not a pile of archives
//!
//! A destination holds one repository per vault:
//!
//! ```text
//!   <folder, or bucket/prefix>/
//!     jatayu-backup.json         what this is, and whose (a keyed id)
//!     vault-header.json          the vault's header: what the password opens
//!     README.txt                 for whoever finds it
//!     snapshots/
//!       2026-11-14T030512Z.snapshot     one sealed manifest per copy
//!     chunks/3f/3f9a…            sealed pieces of files, named by keyed hash
//!     lock.json                  while a backup is writing
//! ```
//!
//! # On a server holding several people
//!
//! A person's repository there is the same shape with three differences, so
//! that a backup can be made whether or not the person is signed in and so
//! that no personal build mistakes it for its own: it is sealed under a key
//! the server derives for the person (`jatayu_core::server_backup`) instead
//! of the person's own; its marker says version 2 and `"server"`, which every
//! older build refuses; and its header is `vault-header.sealed`, itself
//! sealed. One coordinator ([`server::Coordinator`]) makes them, one person
//! at a time, from [`keyless`]; a person's own scheduler never does.
//!
//! A repository made while the application was called Karma Yoga has a
//! `karmayoga-backup.json` where this says `jatayu-backup.json`, and nothing
//! else different: it is found by that, backed up into and restored from as
//! it is, and never given a second marker (see `repo::marker`).
//!
//! Each manifest lists every file in that copy and the chunks it is made of,
//! so restoring one needs nothing from any other -- every copy is whole. But
//! two copies share every chunk that did not change between them, so a vault
//! of tens of gigabytes kept seven times over costs about one vault plus a
//! week of changes, and a nightly backup sends only what changed. That is the
//! whole reason this is not a zip per day: a mail vault is too large for that
//! to be something anybody would leave switched on.
//!
//! Sealing, naming and the key are `jatayu_core::backup`'s; see there for
//! why the key is the vault's own and the header is kept in the clear.
//!
//! # Chunks
//!
//! Every file is cut at fixed offsets: a database every 64 KiB, anything else
//! every megabyte. A database is copied page for page (see
//! `jatayu_store_sqlite`'s `backup_job`), so a day of mail changes only
//! the pages it touched, scattered through the file; small chunks keep each
//! of those from costing a megabyte. Everything else -- attachments, mail
//! packs -- is written once and appended to, never edited in the middle, so
//! large chunks cost nothing in what is shared and keep the number of
//! objects down. A file whose size and modification time match the last
//! copy's is not read at all: its chunks are the last copy's.
//!
//! # What a copy holds
//!
//! The vault -- its database (a consistent copy, made while the app keeps
//! writing), attachments, mail packs, a chat link's own store, recordings not
//! yet written up -- and, unless Settings says otherwise, this computer's
//! settings folder: the paired devices, the server's certificate and key, the
//! MCP token. Those travel sealed like everything else. Left out, because
//! each is either made again or not this vault's: downloaded models, the mail
//! search index, the pointer to the last vault opened, and the key kept in
//! the system keychain.
//!
//! And the files folder, when the vault has one set up: its files go in the
//! copy under `files/`, minus the folder Jatayu keeps for itself and the
//! names a scan of the folder leaves out. They are plain files on the disk
//! and sealed here like the rest.
//!
//! # A files folder that is not there
//!
//! The folder may be on an encrypted volume or a drive that is not mounted
//! tonight. A backup that took that for an empty folder would write a copy
//! without the files, and a few nights of it would push every copy that held
//! them out of "keep 7". So while the folder is unavailable -- the vault
//! says so, by the marker file its folder carries -- the previous copy's
//! `files/` entries are carried into the new manifest unchanged: the chunks
//! are already there, nothing is sent, and the run says it was done
//! ([`jatayu_core::backup::BackupReport::files_folder_unavailable`]).
//!
//! `files/` goes back to the folder the vault had, or one a restore is told
//! of, and one file can be brought back alone ([`restore::restore_file`]).

mod creds;
pub mod folder;
pub mod gcs;
pub mod keyless;
mod manifest;
mod repo;
pub mod restore;
mod run;
pub mod s3;
pub mod server;
pub mod target;
pub mod task;

pub use manifest::ServerInfo;
pub use repo::{VerifyReport, verify, verify_scoped};
pub use restore::{RestoreOptions, RestoreReport, restore};
pub use run::{Plan, run};

use jatayu_core::backup::{
    BackupKeys, BackupSettings, BackupStatus, Destination, S3Keys, SnapshotInfo,
};
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use target::{Target, TargetError, TargetErrorKind};

/// What a backup is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BackupPhase {
    /// Copying the databases, listing files.
    Preparing,
    /// Reading what the destination already has.
    Listing,
    /// Sending what it does not.
    Copying,
    /// Letting go of copies beyond the number kept.
    Pruning,
}

/// A backup in progress, as Settings draws it. Mirrors the TS
/// `BackupProgress`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupProgress {
    pub phase: BackupPhase,
    pub manual: bool,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub uploaded_bytes: u64,
    pub uploaded_chunks: u64,
    pub started: Timestamp,
}

/// What trying a destination came to. Mirrors the TS `DestinationCheck`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationCheck {
    pub ok: bool,
    pub message: String,
}

/// Why a backup is being made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// Its time came round.
    Schedule,
    /// Somebody pressed "Back up now".
    Now,
}

/// Why a backup or a restore stopped.
#[derive(Debug)]
pub enum BackupError {
    /// The destination failed.
    Target(TargetError),
    /// The vault did: locked, unreadable, a disk full while staging.
    Vault(jatayu_core::Error),
    /// Somebody stopped it, or the vault locked.
    Cancelled,
    /// Something about the repository or the request that is nobody's
    /// network: another vault's backups, a copy that is not there, a folder
    /// to restore into that is not empty.
    Refused(String),
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Target(e) => f.write_str(&e.message),
            Self::Vault(e) => write!(f, "{e}"),
            Self::Cancelled => f.write_str("the backup was stopped"),
            Self::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for BackupError {}

impl From<TargetError> for BackupError {
    fn from(e: TargetError) -> Self {
        Self::Target(e)
    }
}

impl From<jatayu_core::Error> for BackupError {
    fn from(e: jatayu_core::Error) -> Self {
        Self::Vault(e)
    }
}

impl BackupError {
    /// Whether this is the destination not being reachable at all -- a
    /// laptop offline, a disk not plugged in -- rather than anything that
    /// needs somebody to act.
    pub fn unreachable(&self) -> bool {
        matches!(
            self,
            Self::Target(TargetError {
                kind: TargetErrorKind::Unreachable | TargetErrorKind::Missing,
                ..
            })
        )
    }
}

/// One backup's progress, shared between the run and whoever asks after it.
pub struct Progress {
    manual: bool,
    started: Timestamp,
    phase: Mutex<BackupPhase>,
    files_done: AtomicU64,
    files_total: AtomicU64,
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
    uploaded_bytes: AtomicU64,
    uploaded_chunks: AtomicU64,
    cancelled: AtomicBool,
    /// Stopped by somebody, rather than by the vault locking.
    by_user: AtomicBool,
    /// A server's keyless run, made from the person's sealed data under a key
    /// the server derives: it holds nothing from the vault, so the vault
    /// locking is no reason to stop it.
    keyless: AtomicBool,
}

impl Progress {
    pub fn new(manual: bool) -> Arc<Self> {
        Arc::new(Self {
            manual,
            started: Timestamp::now(),
            phase: Mutex::new(BackupPhase::Preparing),
            files_done: AtomicU64::new(0),
            files_total: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
            uploaded_bytes: AtomicU64::new(0),
            uploaded_chunks: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            by_user: AtomicBool::new(false),
            keyless: AtomicBool::new(false),
        })
    }

    fn set_phase(&self, phase: BackupPhase) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = phase;
    }

    fn totals(&self, files: u64, bytes: u64) {
        self.files_total.store(files, Ordering::Relaxed);
        self.bytes_total.store(bytes, Ordering::Relaxed);
    }

    fn file_done(&self) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
    }

    fn read(&self, bytes: u64) {
        self.bytes_done.fetch_add(bytes, Ordering::Relaxed);
    }

    fn uploaded(&self, bytes: u64) {
        self.uploaded_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.uploaded_chunks.fetch_add(1, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// Say this run holds no key from the vault ([`BackupSlot::cancel`] then
    /// leaves it be). Stopping it by hand or with the server still works.
    pub fn mark_keyless(&self) {
        self.keyless.store(true, Ordering::Relaxed);
    }

    fn is_keyless(&self) -> bool {
        self.keyless.load(Ordering::Relaxed)
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Stopped because somebody asked: [`BackupSlot::stop`] rather than [`BackupSlot::cancel`].
    pub fn stopped_by_user(&self) -> bool {
        self.by_user.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> BackupProgress {
        BackupProgress {
            phase: *self.phase.lock().unwrap_or_else(|e| e.into_inner()),
            manual: self.manual,
            files_done: self.files_done.load(Ordering::Relaxed),
            files_total: self.files_total.load(Ordering::Relaxed),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total.load(Ordering::Relaxed),
            uploaded_bytes: self.uploaded_bytes.load(Ordering::Relaxed),
            uploaded_chunks: self.uploaded_chunks.load(Ordering::Relaxed),
            started: self.started,
        }
    }
}

/// Holding the slot. Dropping it frees the slot.
pub struct Claim {
    slot: Arc<BackupSlot>,
    progress: Arc<Progress>,
}

impl Claim {
    pub fn progress(&self) -> Arc<Progress> {
        self.progress.clone()
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut current = self.slot.current.lock().unwrap_or_else(|e| e.into_inner());
        if current.as_ref().is_some_and(|p| Arc::ptr_eq(p, &self.progress)) {
            *current = None;
        }
    }
}

/// The one place a server holding several people sends all their backups, and
/// the folder inside it that is this person's.
///
/// The administrator chooses the destination and its credentials once; they
/// are never in a person's vault. Each person's copies go to `prefix` inside
/// it -- a folder, or a bucket key prefix -- sealed under a key the server
/// derives for that person ([`ServerBackup::keys`]) around the person's own
/// sealed data, so the administrator can restore a copy but cannot read one.
/// They are made by the server's coordinator whether or not the person is
/// signed in, in the repository format of [`keyless`], not by the person's
/// own scheduler.
///
/// What the person's own settings say is ignored while one is set: where,
/// how often and how many are the server's, and "this computer's settings"
/// (the server's own certificate, tokens, devices) is never in a person's
/// copy. See [`BackupSlot::set_server`].
#[derive(Debug, Clone)]
pub struct ServerBackup {
    /// The server's destination, schedule and number of copies kept.
    pub settings: BackupSettings,
    /// This person's folder inside the destination: one path segment, or
    /// several joined by `/`, with nothing in them that leaves it. See
    /// [`keyless::person_prefix`].
    pub prefix: String,
    /// The person's backup key (`K_u`), when the server makes their backups
    /// from outside their vault -- which, on a server, is always. While it is
    /// set the person's own scheduler starts nothing and "Back up now" asks
    /// the server's coordinator ([`server::Coordinator`]) instead; with none,
    /// there is no key to seal under and a person's backups are refused.
    pub keys: Option<Arc<jatayu_core::server_backup::UserBackupKey>>,
    /// Told how each of this person's backups came out, so the administrator
    /// can see it without opening anybody's vault. Only the host sets one.
    pub observer: Option<Arc<dyn BackupObserver>>,
}

/// Where the outcome of a person's backup goes besides their own vault: the
/// server's clear-text status file, which the administrator's page reads. The
/// outcome holds times and an error sentence, never a name of anything in the
/// vault. A failure in an observer never fails a backup.
pub trait BackupObserver: Send + Sync + std::fmt::Debug {
    /// A backup finished: `ok`, when, and why not when it did not. Not told
    /// of one stopped by the vault locking, which is not an outcome.
    fn finished(&self, ok: bool, at: Timestamp, error: Option<&str>);
}

impl ServerBackup {
    /// The destination this person's copies go to: the server's, with the
    /// person's prefix inside it. `Err`, in words, when the server has no
    /// destination or the prefix would leave its folder.
    pub fn destination(&self) -> Result<Destination, String> {
        let destination = self
            .settings
            .destination
            .as_ref()
            .ok_or_else(|| "the administrator has not chosen where backups go".to_string())?;
        under_prefix(destination, &self.prefix)
    }

    /// The settings this person's backups run on: the server's, aimed at the
    /// person's own prefix, and never including the server's own settings
    /// folder. When the server has no usable destination, the same with none
    /// and switched off, so the person's pane says there is nowhere to go.
    pub fn effective(&self) -> BackupSettings {
        let mut settings = self.settings.clone();
        settings.include_config = false;
        match self.destination() {
            Ok(destination) => settings.destination = Some(destination),
            Err(_) => {
                settings.destination = None;
                settings.enabled = false;
            }
        }
        settings
    }
}

/// `destination` with `prefix` inside it: a subfolder of a folder, or a key
/// prefix in a bucket. Refuses a prefix that is empty or could climb out --
/// `..`, an absolute path, a backslash -- since it names who owns what is
/// kept there, and two people must never share one.
pub fn under_prefix(destination: &Destination, prefix: &str) -> Result<Destination, String> {
    let refused = || format!("{prefix:?} is not a folder name a person's backups can go in");
    let prefix = prefix.trim_matches('/');
    if prefix.is_empty() {
        return Err(refused());
    }
    for part in prefix.split('/') {
        let bad = part.is_empty()
            || part == "."
            || part == ".."
            || part.contains(['\\', '\0'])
            || part.chars().any(char::is_control);
        if bad {
            return Err(refused());
        }
    }
    let joined = |base: &str| {
        let base = base.trim().trim_matches('/');
        if base.is_empty() { prefix.to_string() } else { format!("{base}/{prefix}") }
    };
    let inside = match destination {
        Destination::Folder { path } => Destination::Folder {
            path: std::path::Path::new(path.trim()).join(prefix).display().to_string(),
        },
        Destination::S3 { bucket, prefix: base, region, endpoint, profile, credentials } => {
            Destination::S3 {
                bucket: bucket.clone(),
                prefix: joined(base),
                region: region.clone(),
                endpoint: endpoint.clone(),
                profile: profile.clone(),
                credentials: *credentials,
            }
        }
        Destination::Gcs { bucket, prefix: base, credentials_file } => Destination::Gcs {
            bucket: bucket.clone(),
            prefix: joined(base),
            credentials_file: credentials_file.clone(),
        },
    };
    Ok(inside.normalized())
}

/// The settings a person's backups run on: the server's, aimed at their
/// prefix, when `server` is set; their own vault's otherwise.
pub fn effective_settings(
    vault: &jatayu_core::Vault,
    server: Option<&ServerBackup>,
) -> jatayu_core::Result<BackupSettings> {
    match server {
        Some(server) => Ok(server.effective()),
        None => vault.backup_settings(),
    }
}

/// One person's backup: the one they may have going, the scheduler's wake and
/// whether a failure has been said. One `Service` holds one, in
/// [`crate::userstate::UserState`]; the command line, which has no `Service`,
/// makes its own.
///
/// One backup at a time per person, because two would race for the
/// destination's lock and stage the same databases. Two people's backups do
/// not contend: each has their own vault, destination and staging folder.
#[derive(Default)]
pub struct BackupSlot {
    current: Mutex<Option<Arc<Progress>>>,
    /// Rings the backup scheduler: the settings changed. `notify_one`, so a
    /// ring while the scheduler is busy is kept for its next wait.
    wake: tokio::sync::Notify,
    /// Whether a failure has been said and not yet taken back.
    said: std::sync::atomic::AtomicBool,
    /// The server's destination, on a server holding several people. `None`
    /// on a personal install, where the person's own settings rule.
    server: std::sync::RwLock<Option<ServerBackup>>,
    /// How the server's last backup of this person came out, pushed by the
    /// coordinator: the person's own vault is not written to by a backup made
    /// while it may be locked, so this is where their pane reads it from.
    server_status: Mutex<Option<BackupStatus>>,
    /// "Back up now" was pressed and the coordinator has not taken it up yet.
    requested: AtomicBool,
    /// The coordinator's wake, to ring when a request is made.
    nudge: Mutex<Option<Arc<tokio::sync::Notify>>>,
}

impl BackupSlot {
    /// Set (or, with `None`, take away) the server's destination for this
    /// person, and ring the scheduler: a backup may have just become due.
    pub fn set_server(&self, server: Option<ServerBackup>) {
        *self.server.write().unwrap_or_else(|e| e.into_inner()) = server;
        self.wake.notify_one();
    }

    /// The server's destination for this person, when there is one.
    pub fn server(&self) -> Option<ServerBackup> {
        self.server.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether the server makes this person's backups from outside their
    /// vault, with their server-held key, whether or not they are signed in
    /// ([`ServerBackup::keys`]). Their own scheduler then starts nothing.
    pub fn keyless(&self) -> bool {
        self.server().is_some_and(|s| s.keys.is_some())
    }

    /// How the server's last backup of this person came out, as the
    /// coordinator last pushed it. `None` before the first.
    pub fn server_status(&self) -> Option<BackupStatus> {
        self.server_status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Record how the server's backup of this person came out, for their
    /// pane. Only the coordinator calls this.
    pub fn set_server_status(&self, status: BackupStatus) {
        *self.server_status.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
    }

    /// Ask the server's coordinator for a backup of this person now: noted
    /// here, and the coordinator woken if it has made itself known
    /// ([`BackupSlot::attach_nudge`]). Taken up within seconds; if it is
    /// busy with somebody else's, when that is done.
    pub fn request_run(&self) {
        self.requested.store(true, Ordering::Relaxed);
        if let Some(nudge) = self.nudge.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            nudge.notify_one();
        }
    }

    /// Whether a run was asked for since this was last called, and forget it.
    pub fn take_run_request(&self) -> bool {
        self.requested.swap(false, Ordering::Relaxed)
    }

    /// Let this person's requests ring `nudge`. The coordinator does this for
    /// every person it looks after.
    pub fn attach_nudge(&self, nudge: Arc<tokio::sync::Notify>) {
        *self.nudge.lock().unwrap_or_else(|e| e.into_inner()) = Some(nudge);
    }

    /// Whether this person's backups are the server's to arrange: a server
    /// holding several people, with or without a destination yet. Where they
    /// go, and the credentials to get there, are then not the person's to
    /// choose -- a destination of their own would be a way to take a copy of
    /// what the server cannot read, or to write to a folder it can.
    pub fn managed(&self) -> bool {
        jatayu_core::host::is_multi_user() || self.server().is_some()
    }

    /// The settings this person's backups run on. See [`effective_settings`];
    /// on a multi-user server that has set no destination, none is chosen.
    pub fn settings(&self, vault: &jatayu_core::Vault) -> jatayu_core::Result<BackupSettings> {
        match self.server() {
            Some(server) => Ok(server.effective()),
            None if self.managed() => Ok(BackupSettings {
                enabled: false,
                destination: None,
                include_config: false,
                ..vault.backup_settings()?
            }),
            None => vault.backup_settings(),
        }
    }

    /// Take the slot for a backup, or `None` if one is already running.
    pub fn claim(self: &Arc<Self>, manual: bool) -> Option<Claim> {
        let mut current = self.current.lock().unwrap_or_else(|e| e.into_inner());
        if current.is_some() {
            return None;
        }
        let progress = Progress::new(manual);
        *current = Some(progress.clone());
        Some(Claim { slot: self.clone(), progress })
    }

    /// The backup being made, if one is.
    pub fn progress(&self) -> Option<BackupProgress> {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|p| p.snapshot())
    }

    /// Whether a backup is running for this person. Mail's compaction waits
    /// for it: a pack rewritten and dropped between the database being copied
    /// and the packs being read would be messages the copy names and does not
    /// hold.
    pub fn running(&self) -> bool {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Stop the backup in progress, if there is one, because the vault is
    /// locking: a backup holds keys derived from the vault's, and the lock
    /// promises none are left in memory. Nothing is recorded; the backup is
    /// still due, and is made after the next unlock. A server's keyless run
    /// ([`Progress::mark_keyless`]) holds no such key and carries on: the
    /// person locking must not cost them their backup.
    pub fn cancel(&self) {
        if let Some(p) = self.current.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && !p.is_keyless()
        {
            p.cancel();
        }
    }

    /// Stop the backup in progress because somebody pressed Stop. Recorded, so
    /// the schedule waits a whole interval instead of starting it again at its
    /// next look.
    pub fn stop(&self) {
        if let Some(p) = self.current.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            p.by_user.store(true, Ordering::Relaxed);
            p.cancel();
        }
    }

    /// Whether a backup is running of the vault at `vault_root`, by this
    /// person here or by any process at all -- `jatayu backups run` on the
    /// command line while the app is open. Mail's compaction asks, before it
    /// drops a pack a backup may still be about to read. Another process is
    /// seen by its staging folder; see [`repo::staging_in_use`], which is
    /// keyed by the vault's folder and so is the same for everybody.
    pub fn running_on(&self, vault_root: &std::path::Path) -> bool {
        self.running() || repo::staging_in_use(vault_root)
    }
}

impl crate::service::Service {
    /// Send this person's backups to the server's destination, in their own
    /// folder inside it, on the server's schedule -- see [`ServerBackup`].
    /// `None` puts them back on their own settings. Called by the server
    /// when it opens a person's service; a personal install never does.
    pub fn set_server_backup(&self, server: Option<ServerBackup>) {
        self.state.backup.set_server(server);
    }

    /// This person's backup slot -- the running backup, its progress and its
    /// wake -- for a server's coordinator, which backs up people whose vault
    /// is locked, so it and the person's own "Back up now" share one slot.
    pub fn backup_slot(&self) -> std::sync::Arc<BackupSlot> {
        self.state.backup.clone()
    }
}

/// How long after a failed backup the next is tried: half an hour, or the
/// schedule's own interval if that is shorter.
const RETRY_AFTER: SignedDuration = SignedDuration::from_mins(30);

/// When the next backup is due on its own, or `None` when they are off.
///
/// Due `every_hours` after the last one that worked -- and at once if none
/// ever has. After a failure, not before [`RETRY_AFTER`] has passed, so a
/// destination that keeps refusing is not asked every few minutes. After
/// somebody pressed Stop, not before a whole interval has passed.
pub fn next_due(settings: &BackupSettings, status: &BackupStatus) -> Option<Timestamp> {
    if !settings.enabled || settings.destination.is_none() {
        return None;
    }
    let every = SignedDuration::from_hours(i64::from(settings.every_hours));
    let scheduled = status
        .last_success
        .and_then(|t| t.checked_add(every).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH);
    let mut due = match (status.last_error.is_some(), status.last_attempt) {
        (true, Some(attempt)) => {
            let retry = attempt.checked_add(RETRY_AFTER.min(every)).unwrap_or(attempt);
            scheduled.max(retry)
        }
        _ => scheduled,
    };
    // Stopped by somebody since the last one that worked: that backup is
    // skipped, and the next is a whole interval later.
    if let Some(stopped) = status.stopped_at
        && status.last_success.is_none_or(|ok| stopped > ok)
    {
        due = due.max(stopped.checked_add(every).unwrap_or(stopped));
    }
    Some(due)
}

/// The copies kept at `destination`, newest first. Needs no key: the names
/// are the dates.
pub async fn list_snapshots(
    destination: &Destination,
    s3_keys: Option<S3Keys>,
) -> Result<Vec<SnapshotInfo>, TargetError> {
    let target = Target::open(destination, s3_keys)?;
    let mut names = repo::snapshots(&target).await?;
    names.reverse();
    Ok(names
        .into_iter()
        .filter_map(|name| {
            let created = jatayu_core::backup::parse_snapshot_name(&name)?;
            Some(SnapshotInfo { name, created })
        })
        .collect())
}

/// Try `destination`: write a small object, read it back, delete it, and
/// look at what is already there -- answering in words either way.
///
/// A folder is made if it is not there yet, since trying it is somebody
/// choosing it.
pub async fn check_destination(
    destination: &Destination,
    s3_keys: Option<S3Keys>,
    keys: Option<&BackupKeys>,
) -> DestinationCheck {
    match try_destination(destination, s3_keys, keys).await {
        Ok(message) => DestinationCheck { ok: true, message },
        Err(e) => DestinationCheck { ok: false, message: e.to_string() },
    }
}

async fn try_destination(
    destination: &Destination,
    s3_keys: Option<S3Keys>,
    keys: Option<&BackupKeys>,
) -> Result<String, BackupError> {
    let target = Target::open(destination, s3_keys)?;
    target.create_root().await?;
    let probe = format!("probe-{:016x}", rand::random::<u64>());
    let body = bytes::Bytes::from_static(b"jatayu backup probe");
    target.put(&probe, body.clone()).await?;
    let back = target.get(&probe).await;
    target.delete(&probe).await?;
    if back?.as_deref() != Some(&body[..]) {
        return Err(BackupError::Refused(
            "what was written there did not read back the same".into(),
        ));
    }
    let snapshots = repo::snapshots(&target).await?.len();
    match (repo::marker(&target).await?, keys) {
        (None, _) => Ok(format!("Works. Nothing is kept at {} yet.", destination.label())),
        (Some(marker), Some(keys)) if marker.repository != keys.repository_id() => {
            Err(BackupError::Refused(format!(
                "{} holds another vault's backups; choose somewhere else",
                destination.label()
            )))
        }
        (Some(_), _) => Ok(match snapshots {
            1 => "Works. One backup of this vault is kept there already.".to_string(),
            n => format!("Works. {n} backups of this vault are kept there already."),
        }),
    }
}

/// How to reach a bucket named on a command line, beyond its name.
#[derive(Debug, Clone, Default)]
pub struct LocationOptions {
    pub region: Option<String>,
    pub endpoint: Option<String>,
    pub profile: Option<String>,
    pub credentials_file: Option<String>,
}

/// A destination written as a person would type it: `s3://bucket/prefix`,
/// `gs://bucket/prefix`, or a folder. A relative folder is taken from where
/// the command was run. A bucket's credentials are always this computer's;
/// a pasted access key lives in a vault, and a restore may have none.
pub fn parse_location(raw: &str, options: &LocationOptions) -> Result<Destination, String> {
    fn split(rest: &str) -> (String, String) {
        let rest = rest.trim_matches('/');
        match rest.split_once('/') {
            Some((bucket, prefix)) => (bucket.to_string(), prefix.to_string()),
            None => (rest.to_string(), String::new()),
        }
    }
    let destination = if let Some(rest) = raw.strip_prefix("s3://") {
        let (bucket, prefix) = split(rest);
        Destination::S3 {
            bucket,
            prefix,
            region: options.region.clone(),
            endpoint: options.endpoint.clone(),
            profile: options.profile.clone(),
            credentials: jatayu_core::backup::S3Credentials::ThisComputer,
        }
    } else if let Some(rest) = raw.strip_prefix("gs://") {
        let (bucket, prefix) = split(rest);
        Destination::Gcs { bucket, prefix, credentials_file: options.credentials_file.clone() }
    } else if raw.contains("://") {
        return Err(format!("{raw} is not a folder, an s3:// bucket or a gs:// bucket"));
    } else {
        let path = std::path::Path::new(raw);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir().map_err(|e| e.to_string())?.join(path)
        };
        Destination::Folder { path: path.display().to_string() }
    }
    .normalized();
    destination.validate().map_err(|e| e.to_string())?;
    Ok(destination)
}

/// This computer's name, for a manifest and a lock: which machine made a
/// copy, or is making one now.
pub fn host_name() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod server_tests {
    use super::*;

    #[test]
    fn locking_stops_a_vault_keyed_backup_but_not_a_keyless_one() {
        let slot = Arc::new(BackupSlot::default());
        let keyed = slot.claim(false).unwrap();
        slot.cancel();
        assert!(keyed.progress().cancelled());
        drop(keyed);

        let keyless = slot.claim(false).unwrap();
        keyless.progress().mark_keyless();
        slot.cancel();
        assert!(!keyless.progress().cancelled());
        // Stopping it on purpose still works.
        slot.stop();
        assert!(keyless.progress().cancelled());
    }

    fn folder(path: &str) -> Destination {
        Destination::Folder { path: path.into() }
    }

    #[test]
    fn a_person_goes_in_a_folder_of_their_own() {
        let inside = under_prefix(&folder("/srv/backups"), "u-123").unwrap();
        assert_eq!(inside, folder("/srv/backups/u-123"));
    }

    #[test]
    fn a_bucket_prefix_is_joined_with_slashes() {
        let bucket = Destination::Gcs {
            bucket: "b".into(),
            prefix: "jatayu/".into(),
            credentials_file: None,
        };
        let Destination::Gcs { prefix, .. } = under_prefix(&bucket, "/u-123/").unwrap() else {
            panic!("still a bucket");
        };
        assert_eq!(prefix, "jatayu/u-123");
        let bare =
            Destination::Gcs { bucket: "b".into(), prefix: String::new(), credentials_file: None };
        let Destination::Gcs { prefix, .. } = under_prefix(&bare, "u-123").unwrap() else {
            panic!("still a bucket");
        };
        assert_eq!(prefix, "u-123");
    }

    #[test]
    fn a_prefix_that_could_leave_its_folder_is_refused() {
        for bad in ["", "/", "..", "a/../b", "a//b", "./a", "a\\b", "a\0b", "a\nb"] {
            assert!(under_prefix(&folder("/srv"), bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_effective_settings_are_the_servers_aimed_at_the_person() {
        let server = ServerBackup {
            settings: BackupSettings {
                enabled: true,
                destination: Some(folder("/srv/backups")),
                every_hours: 12,
                keep: 3,
                include_config: true,
            },
            prefix: "u-1".into(),
            keys: None,
            observer: None,
        };
        let got = server.effective();
        assert!(got.enabled);
        assert_eq!(got.every_hours, 12);
        assert_eq!(got.keep, 3);
        assert!(!got.include_config, "the server's own settings are never in a person's copy");
        assert_eq!(got.destination, Some(folder("/srv/backups/u-1")));
    }

    #[test]
    fn a_server_without_a_destination_leaves_nothing_to_back_up_to() {
        let server = ServerBackup {
            settings: BackupSettings { enabled: true, ..BackupSettings::default() },
            prefix: "u-1".into(),
            keys: None,
            observer: None,
        };
        let got = server.effective();
        assert!(!got.enabled);
        assert!(got.destination.is_none());
    }
}
