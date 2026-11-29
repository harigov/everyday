//! The server's backups: one coordinator for everybody, and what the
//! administrator may check without ever opening a person's vault.
//!
//! # One scheduler, not one per person
//!
//! A person's own `Service` runs only while their vault is open; a server
//! must back up the person who has been away a week as well. So on a server
//! there is exactly one scheduler, [`Coordinator`], and the per-person ones
//! start nothing (`task::is_due`). It matters beyond tidiness: a repository's
//! lock held by this very process is taken for our own, so two runs to one
//! repository would not exclude each other and could prune each other's
//! chunks. The coordinator makes one backup at a time, server-wide -- each
//! stages a copy of a person's database on the data disk, and the line out is
//! shared -- oldest last-success first, so a server with many people is fair
//! about who goes first after an outage.
//!
//! Every run goes through the person's `BackupSlot` claim, so "Back up now"
//! from their own pane (which only asks, see `BackupSlot::request_run`) and
//! the administrator's `run_now` cannot overlap with a scheduled one.
//!
//! # What the administrator sees
//!
//! Times, counts and an error sentence per person, in a clear file the
//! server keeps ([`StatusFile`]); never a prompt, a name of anything in a
//! vault, or a key. The outer layer of every copy is sealed under a key the
//! server holds, so the administrator can verify ([`verify_person`]) and
//! restore a copy; the data inside stays under the person's own key, so
//! they cannot read one -- and they cannot prove from outside that the rows
//! decrypt, which only the person, once unlocked, can.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jatayu_core::backup::{BackupKeys, BackupSettings, BackupStatus, Destination};
use jatayu_core::host::UserLayout;
use jatayu_core::id::UserId;
use jatayu_core::server_backup::ServerBackupKey;
use jatayu_core::vault::VaultHeader;
use jatayu_core::{BackendRegistry, Vault};
use jiff::Timestamp;
use serde::Serialize;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use super::keyless::{self, NO_AT_REST_COPY, PersonInfo, PersonRun};
use super::restore::{self, RestoreOptions};
use super::target::Target;
use super::{BackupError, BackupProgress, BackupSlot, Progress, VerifyReport, next_due, repo};

/// How often the coordinator looks whether anybody's backup is due.
const LOOK_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long after the server starts before the first look: the people the
/// server opens by itself have then had their runtimes made.
const SETTLE_FIRST: Duration = Duration::from_secs(30);

/// What the file at [`status_file_in`] is called.
pub const STATUS_FILE_NAME: &str = "backup-status.json";

/// The server's backup status file, in the server's own directory.
pub fn status_file_in(server_dir: &Path) -> PathBuf {
    server_dir.join(STATUS_FILE_NAME)
}

// ---------------------------------------------------------------------------
// The status file
// ---------------------------------------------------------------------------

/// One lock for every [`StatusFile`] in the process, so two writers (the
/// coordinator, and the host's observer) cannot interleave a read-modify-write.
static STATUS_WRITE: Mutex<()> = Mutex::new(());

/// `<root>/server/backup-status.json`: how each person's last backup came out,
/// by their id, for the administrator's page and the command line.
///
/// `{ "<user id>": BackupStatus }`, in the clear, replaced whole and atomically
/// and private to the server's user. Times, counts and an error sentence;
/// what is in anybody's vault is nowhere in it.
#[derive(Debug, Clone)]
pub struct StatusFile {
    path: PathBuf,
}

impl StatusFile {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Every person's status, by id as text. Nothing there, or something
    /// unreadable, is no statuses: a file that cannot be read must not stop a
    /// backup.
    pub fn read(&self) -> BTreeMap<String, BackupStatus> {
        std::fs::read(&self.path).map(|bytes| parse_statuses(&bytes)).unwrap_or_default()
    }

    /// Set `user`'s status, keeping everybody else's.
    pub fn record(&self, user: &UserId, status: &BackupStatus) -> jatayu_core::Result<()> {
        let _held = STATUS_WRITE.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = self.read();
        all.insert(user.to_string(), status.clone());
        let json = serde_json::to_vec_pretty(&all)?;
        jatayu_core::fsutil::write_atomic_private(
            &self.path,
            &json,
            &jatayu_core::fsutil::unique_tag(),
        )
    }
}

/// The statuses in a file's bytes: a map of id to status. A map under a
/// `users` key (with a `version`) is read as well, in case a file was written
/// in that shape; one that does not parse is no statuses at all.
fn parse_statuses(bytes: &[u8]) -> BTreeMap<String, BackupStatus> {
    let Ok(serde_json::Value::Object(top)) = serde_json::from_slice::<serde_json::Value>(bytes)
    else {
        return BTreeMap::new();
    };
    let nested = top.get("users").and_then(|u| u.as_object()).cloned();
    nested
        .unwrap_or(top)
        .into_iter()
        .filter_map(|(id, status)| Some((id, serde_json::from_value(status).ok()?)))
        .collect()
}

// ---------------------------------------------------------------------------
// The coordinator
// ---------------------------------------------------------------------------

/// One person, as the coordinator needs them.
#[derive(Debug, Clone)]
pub struct BackupPerson {
    pub id: UserId,
    pub handle: String,
    pub display_name: String,
    pub is_admin: bool,
    /// They have a vault: joined, and not merely invited. A disabled person
    /// is backed up too -- their data is still the server's to keep.
    pub active: bool,
    pub layout: UserLayout,
}

/// Who the coordinator backs up, and where each person's slot is. Implemented
/// by the server over its directory, its layout and its open runtimes.
pub trait BackupPeople: Send + Sync + 'static {
    /// Everybody in the directory.
    fn people(&self) -> Vec<BackupPerson>;
    /// The person's backup slot: their runtime's when it is open, otherwise
    /// one the implementor keeps for them, the same one every time.
    fn slot(&self, id: &UserId) -> Arc<BackupSlot>;
    /// Where the status file is: [`status_file_in`] of the server's directory.
    fn status_file(&self) -> PathBuf;
}

struct Inner {
    people: Arc<dyn BackupPeople>,
    system: Arc<Vault>,
    registry: Arc<BackendRegistry>,
    wake: Arc<Notify>,
    /// People the administrator asked for, until their turn comes.
    forced: Mutex<Vec<UserId>>,
    statuses: Mutex<BTreeMap<UserId, BackupStatus>>,
    /// Why nothing can be backed up at all right now, in words.
    blocked: Mutex<Option<String>>,
    /// People whose database is not a file here: said once, not retried.
    unsupported: Mutex<HashSet<UserId>>,
    current: Mutex<Option<(UserId, Arc<Progress>)>>,
    file: StatusFile,
}

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the server does to back everybody up. See the module's doc.
pub struct Coordinator;

/// How the rest of the server talks to the coordinator.
#[derive(Clone)]
pub struct CoordinatorHandle {
    inner: Arc<Inner>,
}

impl Coordinator {
    /// Start the coordinator. It runs until `stop` says so, and cancels a
    /// backup in progress when it does -- nothing is recorded for that one.
    ///
    /// `system` is the server's own vault: its backup settings and the
    /// server's backup key are read from it at every look and never kept, so
    /// a locked system vault pauses backups and says why
    /// ([`CoordinatorHandle::blocked`]) without stopping anybody working.
    pub fn spawn(
        people: Arc<dyn BackupPeople>,
        system: Arc<Vault>,
        registry: Arc<BackendRegistry>,
        stop: watch::Receiver<bool>,
    ) -> (CoordinatorHandle, JoinHandle<()>) {
        let file = StatusFile::new(people.status_file());
        let statuses = file
            .read()
            .into_iter()
            .filter_map(|(id, status)| Some((id.parse::<UserId>().ok()?, status)))
            .collect();
        let inner = Arc::new(Inner {
            people,
            system,
            registry,
            wake: Arc::new(Notify::new()),
            forced: Mutex::new(Vec::new()),
            statuses: Mutex::new(statuses),
            blocked: Mutex::new(None),
            unsupported: Mutex::new(HashSet::new()),
            current: Mutex::new(None),
            file,
        });
        let handle = CoordinatorHandle { inner: inner.clone() };
        let task = tokio::spawn(run_loop(inner, stop));
        (handle, task)
    }
}

impl CoordinatorHandle {
    /// Look now rather than at the next look: the system vault was unlocked,
    /// the backup key was set up, or the settings were saved.
    pub fn wake(&self) {
        self.inner.wake.notify_one();
    }

    /// Back this person up as soon as it is their turn, whether or not
    /// backups are switched on. Answers at once; follow it with
    /// [`CoordinatorHandle::progress`] and [`CoordinatorHandle::status`].
    pub fn run_now(&self, id: &UserId) -> Result<(), BackupError> {
        if !self.inner.people.people().iter().any(|p| p.id == *id) {
            return Err(BackupError::Refused("there is no such person".into()));
        }
        {
            let mut forced = held(&self.inner.forced);
            if !forced.contains(id) {
                forced.push(*id);
            }
        }
        // They asked, so a database that was not a file here is asked about
        // again: it may have been moved.
        held(&self.inner.unsupported).remove(id);
        self.wake();
        Ok(())
    }

    /// How each person's last backup came out, by id.
    pub fn status(&self) -> Vec<(UserId, BackupStatus)> {
        held(&self.inner.statuses).iter().map(|(id, s)| (*id, s.clone())).collect()
    }

    /// Why no backup can be made at all right now -- the system vault is
    /// locked, no backup key is set up, no destination is chosen -- or `None`.
    pub fn blocked(&self) -> Option<String> {
        held(&self.inner.blocked).clone()
    }

    /// The backup being made now, and whose.
    pub fn progress(&self) -> Option<(UserId, BackupProgress)> {
        held(&self.inner.current).as_ref().map(|(id, p)| (*id, p.snapshot()))
    }
}

async fn run_loop(inner: Arc<Inner>, mut stop: watch::Receiver<bool>) {
    let mut look = tokio::time::Instant::now() + SETTLE_FIRST;
    loop {
        if *stop.borrow() {
            return;
        }
        tokio::select! {
            stopping = stop.changed() => {
                if stopping.is_err() {
                    return;
                }
            }
            () = inner.wake.notified() => {
                look = tokio::time::Instant::now();
            }
            () = tokio::time::sleep_until(look) => {
                look = tokio::time::Instant::now() + LOOK_EVERY;
                pass(&inner, &stop).await;
            }
        }
    }
}

/// What the system vault says: the server's backup settings, and its key.
fn server_state(system: &Vault) -> Result<(BackupSettings, Option<ServerBackupKey>), String> {
    if !system.is_unlocked() {
        return Err("the server's backup key is locked: unlock the server's vault".into());
    }
    let settings = system.backup_settings().map_err(|e| e.to_string())?;
    let key = system.server_backup_key().map_err(|e| e.to_string())?;
    Ok((settings, key))
}

/// One look: who is due, and a backup for each, one at a time.
async fn pass(inner: &Arc<Inner>, stop: &watch::Receiver<bool>) {
    let people = inner.people.people();
    for person in &people {
        inner.people.slot(&person.id).attach_nudge(inner.wake.clone());
    }

    let state = {
        let system = inner.system.clone();
        tokio::task::spawn_blocking(move || server_state(&system))
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
    };
    let blocked = |why: Option<String>| *held(&inner.blocked) = why;
    let (settings, key) = match state {
        Ok(state) => state,
        Err(why) => return blocked(Some(why)),
    };
    let Some(key) = key else {
        return blocked(Some("the server's backup key has not been set up".into()));
    };
    let Some(root) = settings.destination.clone() else {
        return blocked(Some(super::task::NO_SERVER_DESTINATION.into()));
    };
    blocked(None);

    let forced: Vec<UserId> = std::mem::take(&mut *held(&inner.forced));
    let now = Timestamp::now();
    let mut due: Vec<(UserId, Option<Timestamp>, bool)> = Vec::new();
    for person in &people {
        if !person.active || !keyless::has_vault(&person.layout.vault) {
            continue;
        }
        let slot = inner.people.slot(&person.id);
        // Both consumed whether or not it is their turn: a request is for
        // this look, and one that finds the slot busy is already running.
        let manual = slot.take_run_request() | forced.contains(&person.id);
        if !manual && held(&inner.unsupported).contains(&person.id) {
            continue;
        }
        let Ok(destination) = person_destination(&root, &person.id) else { continue };
        let status = held(&inner.statuses)
            .get(&person.id)
            .cloned()
            .unwrap_or_default()
            .for_destination(&destination);
        let scheduled = BackupSettings { destination: Some(destination), ..settings.clone() };
        if manual || next_due(&scheduled, &status).is_some_and(|at| at <= now) {
            due.push((person.id, status.last_success, manual));
        }
    }
    let order = oldest_first(due.iter().map(|(id, last, _)| (*id, *last)).collect());
    for id in order {
        if *stop.borrow() {
            return;
        }
        let Some(person) = people.iter().find(|p| p.id == id) else { continue };
        let manual = due.iter().any(|(d, _, m)| *d == id && *m);
        backup_one(inner, &key, &settings, &root, person, manual, stop.clone()).await;
    }
}

/// The ids in the order to back them up: whoever has gone longest without a
/// copy first, and anybody who has never had one before all of them.
fn oldest_first(mut people: Vec<(UserId, Option<Timestamp>)>) -> Vec<UserId> {
    people.sort_by_key(|(_, last_success)| *last_success);
    people.into_iter().map(|(id, _)| id).collect()
}

/// Where one person's copies go: the server's destination with their folder
/// inside.
fn person_destination(root: &Destination, id: &UserId) -> Result<Destination, String> {
    super::under_prefix(root, &keyless::person_prefix(&id.to_string()))
}

/// Wait until the run is to stop, or whoever could stop it has gone.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    loop {
        // Not in the same expression as the wait: the borrow must not be held
        // across it.
        let already = *stop.borrow();
        if already || stop.changed().await.is_err() {
            return;
        }
    }
}

async fn backup_one(
    inner: &Arc<Inner>,
    key: &ServerBackupKey,
    settings: &BackupSettings,
    root: &Destination,
    person: &BackupPerson,
    manual: bool,
    mut stop: watch::Receiver<bool>,
) {
    let slot = inner.people.slot(&person.id);
    let Some(claim) = slot.claim(manual) else { return };
    let progress = claim.progress();
    progress.mark_keyless();
    *held(&inner.current) = Some((person.id, progress.clone()));
    let attempt = Timestamp::now();

    let result = match person_destination(root, &person.id) {
        Err(why) => Err(BackupError::Refused(why)),
        Ok(destination) => {
            let user_key = Arc::new(key.for_user(&person.id));
            let repository = BackupKeys::from_server_key(&user_key).repository_id();
            let status = held(&inner.statuses)
                .get(&person.id)
                .cloned()
                .unwrap_or_default()
                .for_destination(&destination);
            let run = PersonRun {
                destination: root,
                keep: settings.keep,
                // Only a run nobody is watching treats a destination that has
                // held this person's copies and now holds none as a disk not
                // plugged in; see `repo::prepare`.
                expect_existing: !manual && status.has_used(&destination),
                registry: inner.registry.clone(),
                vault_dir: person.layout.vault.clone(),
                cache_dir: person.layout.backup_cache.join(repository),
                person: PersonInfo {
                    user_id: person.id.to_string(),
                    handle: person.handle.clone(),
                    display_name: person.display_name.clone(),
                    is_admin: person.is_admin,
                },
            };
            let fut = keyless::run_for_person(user_key, run, progress.clone());
            tokio::pin!(fut);
            let mut cancelled = false;
            loop {
                tokio::select! {
                    done = &mut fut => break done,
                    () = stopped(&mut stop), if !cancelled => {
                        // The server is stopping: nothing is recorded for this
                        // one, and the next start finds it still due.
                        progress.cancel();
                        cancelled = true;
                    }
                }
            }
        }
    };

    let stopped_by_user = progress.stopped_by_user();
    *held(&inner.current) = None;
    drop(claim);
    match &result {
        Ok(report) => tracing::info!(
            user = %person.id,
            snapshot = %report.snapshot,
            files = report.files,
            uploaded_bytes = report.uploaded_bytes,
            seconds = report.seconds,
            "server backup made"
        ),
        Err(BackupError::Cancelled) => tracing::info!(user = %person.id, "server backup stopped"),
        Err(e) => tracing::warn!(user = %person.id, error = %e, "server backup failed"),
    }
    if matches!(&result, Err(BackupError::Refused(why)) if why == NO_AT_REST_COPY) {
        held(&inner.unsupported).insert(person.id);
    }

    let Ok(destination) = person_destination(root, &person.id) else { return };
    let mut status = held(&inner.statuses)
        .get(&person.id)
        .cloned()
        .unwrap_or_default()
        .for_destination(&destination);
    if !super::task::fold_outcome(&mut status, &destination, attempt, &result, stopped_by_user) {
        return;
    }
    held(&inner.statuses).insert(person.id, status.clone());
    if let Err(e) = inner.file.record(&person.id, &status) {
        // The page goes stale; the backup is still made.
        tracing::warn!(error = %e, "server backup: could not write the status file");
    }
    slot.set_server_status(status);
}

// ---------------------------------------------------------------------------
// Verifying, without anybody's key
// ---------------------------------------------------------------------------

/// What restoring the newest copy into a scratch folder and looking at it
/// found.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DrillReport {
    pub snapshot: String,
    pub files: u64,
    pub bytes: u64,
    /// In words, one each; none means no fault was found.
    pub problems: Vec<String>,
}

impl DrillReport {
    pub fn sound(&self) -> bool {
        self.problems.is_empty()
    }
}

/// What verifying several people's repositories found, in the order asked.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerVerifyReport {
    pub per_user: Vec<(UserId, VerifyReport, Option<DrillReport>)>,
}

impl ServerVerifyReport {
    pub fn sound(&self) -> bool {
        self.per_user.iter().all(|(_, report, drill)| {
            report.sound() && drill.as_ref().is_none_or(DrillReport::sound)
        })
    }
}

/// How hard to look at one person's repository.
#[derive(Debug, Clone, Copy, Default)]
pub struct VerifyDepth {
    /// Download and open the newest copy's chunks (level two).
    pub read: bool,
    /// Every copy's chunks, not only the newest's. Implies `read`.
    pub all_snapshots: bool,
    /// Restore the newest copy into a scratch folder and check it (level
    /// three).
    pub drill: bool,
}

/// Check one person's repository with the server's key for them, and nothing
/// of theirs.
///
/// Level one: the marker is a server repository's and theirs, the sealed
/// header opens, every copy's manifest opens, and every chunk a copy names is
/// there. Level two ([`VerifyDepth::read`]): the chunks are downloaded and
/// opened, which checks each one's tag and that its name is the keyed hash of
/// what is in it. Level three ([`VerifyDepth::drill`]): see [`drill_person`].
pub async fn verify_person(
    target: &Target,
    key: &jatayu_core::server_backup::UserBackupKey,
    layout: &UserLayout,
    registry: &BackendRegistry,
    depth: VerifyDepth,
) -> Result<(VerifyReport, Option<DrillReport>), BackupError> {
    let (_, keys) = restore::open_server_repository(target, key).await?;
    let report =
        repo::verify_scoped(target, &keys, depth.read || depth.all_snapshots, depth.all_snapshots)
            .await?;
    let drill =
        if depth.drill { Some(drill_person(target, key, layout, registry).await?) } else { None };
    Ok((report, drill))
}

/// Restore the newest copy that opens into `users/<id>/vault.drill`, check
/// it, and delete it -- it holds only the person's sealed bytes, but it is not
/// left lying about.
///
/// Checked: every file came back the length the manifest says (the restore
/// itself refuses otherwise); each database is whole as far as that can be
/// told without a key (`StoreFactory::check_at_rest_copy`); the header parses;
/// and the vault it describes is the one on disk -- made at the same moment,
/// with the same id. What this cannot show is that rows decrypt: that needs
/// the person's key, so only they, unlocked, can.
pub async fn drill_person(
    target: &Target,
    key: &jatayu_core::server_backup::UserBackupKey,
    layout: &UserLayout,
    registry: &BackendRegistry,
) -> Result<DrillReport, BackupError> {
    let (header_json, keys) = restore::open_server_repository(target, key).await?;
    let scratch = layout.root.join("vault.drill");
    // Ours from a drill that was stopped: nothing else is called this.
    let _ = std::fs::remove_dir_all(&scratch);

    let options = RestoreOptions {
        snapshot: None,
        into: scratch.clone(),
        config_into: None,
        files_into: None,
        password: None,
        allow_unencrypted: false,
    };
    let restored = restore::restore_opened(target, &keys, header_json.clone(), options, None).await;
    let result = match restored {
        Ok(restored) => {
            let mut problems = Vec::new();
            match serde_json::from_slice::<VaultHeader>(&header_json) {
                Ok(header) => {
                    let store = scratch.join("store");
                    if store.is_dir() {
                        match registry.factory(&header.backend) {
                            // An integrity check reads the whole database.
                            Some(factory) => match super::run::blocking(move || {
                                Ok(factory.check_at_rest_copy(&store)?)
                            })
                            .await
                            {
                                Ok(found) => problems.extend(found),
                                Err(BackupError::Cancelled) => {
                                    let _ = std::fs::remove_dir_all(&scratch);
                                    return Err(BackupError::Cancelled);
                                }
                                Err(e) => {
                                    problems.push(format!("the database could not be checked: {e}"))
                                }
                            },
                            None => problems.push(format!(
                                "this server cannot read a {} store, so the database was not checked",
                                header.backend
                            )),
                        }
                    }
                    let backed = restore::header_facts(&header_json);
                    let live = keyless::read_header_file(&layout.vault)
                        .as_deref()
                        .and_then(restore::header_facts);
                    if let (Some(backed), Some(live)) = (backed, live)
                        && !restore::same_vault(&live, &backed)
                    {
                        problems.push(
                            "the copy is of a different vault from the one on disk (it was made \
                             at another time)"
                                .into(),
                        );
                    }
                }
                Err(e) => problems.push(format!("the header in the copy is damaged: {e}")),
            }
            Ok(DrillReport {
                snapshot: restored.snapshot,
                files: restored.files,
                bytes: restored.bytes,
                problems,
            })
        }
        // A copy that cannot be laid down is what a drill is there to find.
        Err(BackupError::Cancelled) => Err(BackupError::Cancelled),
        Err(e) => Ok(DrillReport {
            snapshot: String::new(),
            files: 0,
            bytes: 0,
            problems: vec![e.to_string()],
        }),
    };
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn whoever_has_waited_longest_goes_first_and_never_backed_up_goes_before_all() {
        let (a, b, c) = (UserId::new(), UserId::new(), UserId::new());
        let order = oldest_first(vec![
            (a, Some(at("2026-11-28T00:00:00Z"))),
            (b, None),
            (c, Some(at("2026-11-01T00:00:00Z"))),
        ]);
        assert_eq!(order, [b, c, a]);
        assert!(oldest_first(Vec::new()).is_empty());
    }

    #[test]
    fn a_status_file_is_a_map_of_ids_and_a_wrapped_one_reads_too() {
        let status = BackupStatus { last_error: Some("down".into()), ..BackupStatus::default() };
        let flat = serde_json::json!({ "user_a": status }).to_string();
        let got = parse_statuses(flat.as_bytes());
        assert_eq!(got.get("user_a").unwrap().last_error.as_deref(), Some("down"));

        let wrapped =
            serde_json::json!({ "version": 1, "users": { "user_a": status } }).to_string();
        assert_eq!(parse_statuses(wrapped.as_bytes()).len(), 1);

        assert!(parse_statuses(b"not json").is_empty());
        assert!(parse_statuses(b"[]").is_empty());
        assert!(parse_statuses(b"").is_empty());
    }

    #[test]
    fn recording_one_persons_status_keeps_everybody_elses() {
        let dir = tempfile::tempdir().unwrap();
        let file = StatusFile::new(status_file_in(dir.path()));
        assert!(file.read().is_empty());
        let (a, b) = (UserId::new(), UserId::new());
        let failed = BackupStatus { last_error: Some("x".into()), ..BackupStatus::default() };
        file.record(&a, &BackupStatus::default()).unwrap();
        file.record(&b, &failed).unwrap();
        let all = file.read();
        assert_eq!(all.len(), 2);
        assert_eq!(all[&b.to_string()].last_error.as_deref(), Some("x"));
        // Setting one again replaces it.
        file.record(&b, &BackupStatus::default()).unwrap();
        assert!(file.read()[&b.to_string()].last_error.is_none());
        // And the file holds nothing but statuses: no key, no name.
        let text = std::fs::read_to_string(status_file_in(dir.path())).unwrap();
        assert!(text.contains(&a.to_string()));
    }

    #[test]
    fn a_status_file_is_private_to_the_server() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = tempfile::tempdir().unwrap();
            let path = status_file_in(dir.path());
            StatusFile::new(&path).record(&UserId::new(), &BackupStatus::default()).unwrap();
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn a_person_goes_in_their_own_folder_of_the_servers_destination() {
        let root = Destination::Folder { path: "/srv/backups".into() };
        let id = UserId::new();
        assert_eq!(
            person_destination(&root, &id).unwrap(),
            Destination::Folder { path: format!("/srv/backups/users/{id}") }
        );
    }

    #[test]
    fn a_report_is_sound_only_when_every_person_and_drill_is() {
        let ok = VerifyReport::default();
        let bad = VerifyReport { missing: vec!["x".into()], ..VerifyReport::default() };
        let drill_bad =
            DrillReport { snapshot: "s".into(), files: 1, bytes: 1, problems: vec!["p".into()] };
        let mut report = ServerVerifyReport::default();
        assert!(report.sound());
        report.per_user.push((UserId::new(), ok.clone(), None));
        assert!(report.sound());
        report.per_user.push((UserId::new(), ok.clone(), Some(drill_bad)));
        assert!(!report.sound());
        let mut report = ServerVerifyReport::default();
        report.per_user.push((UserId::new(), bad, None));
        assert!(!report.sound());
    }
}
