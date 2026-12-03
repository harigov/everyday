//! The work of listening and looking: two lanes -- recordings and films one
//! at a time, pictures one at a time beside them -- each taking what was
//! asked for (a tool, a chat hand-over, "Read now") before what the index
//! found. A supervised task (`extract`), started with the vault's other
//! refreshers and stopped when it locks; the queue is in memory, and what
//! was half done is carried on from its checkpoint in [`super::kept`].
//!
//! # Why two lanes
//!
//! A transcription holds the processor, or a paid connection, for minutes to
//! hours; a picture is one request to a model. A picture should not wait
//! behind a ten-hour book, and a book should not wait a second between
//! pictures, so each has a lane. Within a lane the one that was asked for
//! goes first, then the newest the index found.
//!
//! # What a job does
//!
//! It is read again from the catalog when its turn comes (the file may have
//! changed, been trashed or been switched off in Settings since it was
//! queued), listened to or looked at, and the result is kept
//! ([`super::kept`]) under the file's content hash. Whoever waits is woken
//! then, the documents index is told to look again, and the interface is told
//! the file changed.
//!
//! # When a lane is blocked
//!
//! No transcriber chosen, no model that can see: the listener or the looker
//! says so with [`codes::UNSUPPORTED`]. That is not the file's fault, so no
//! failure is remembered: the lane holds its jobs, keeps the sentence for
//! [`status`], and tries again when woken ([`wake`]: settings saved, models
//! changed) or every ten minutes.
//!
//! The same holds for anything that is about the setup or the moment and
//! not the file: no connection, a key refused, the provider rate limiting or
//! failing, a month's share used up ([`disposition`]). A recording that was
//! three hours into a book waits, and goes on from its checkpoint. One
//! picture the model answered badly goes to the back and is tried twice
//! more; the lane does not stop for it.
//!
//! Anything else that goes wrong is the file's, and is remembered in
//! [`super::kept`] so it is not tried again until somebody asks by name.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures::FutureExt;
use jatayu_core::Vault;
use jatayu_core::documents::{
    ContentsState, DocFormat, DocText, MediaIndexStatus, MediaWork, Reading,
};
use jatayu_core::files::{FileEntry, FileKind, FileOrigin, FileStatus, FilesSettings};
use jatayu_core::id::FileId;
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;

use super::Progress;
use super::media::probe::{Placed, Probed};
use super::media::transcribe::Listening;
use super::picture::Looking;
use crate::documents::DocumentsState;
use crate::error::{CommandError, CommandResult, codes};
use crate::service::{Service, blocking};
use crate::supervisor::{Outcome, TaskResult};

/// The supervised task's key.
pub const TASK_KEY: &str = "extract";

/// How often a blocked lane tries again when nothing has woken it.
const RETRY: Duration = Duration::from_secs(10 * 60);

/// The breath between one picture and the next, so a folder of thousands is
/// not a thousand requests in a minute.
const PICTURE_PAUSE: Duration = Duration::from_secs(1);

/// How many times one picture is asked about before its trouble is taken to
/// be its own.
const MAX_TRIES: u8 = 3;

/// The longest the index is left without a look at what landed, while more
/// is still being read: a folder of thousands of pictures would otherwise
/// have the index re-ask every waiting file after each one.
const DOCS_WAKE_EVERY: Duration = Duration::from_secs(30);

/// How long a stopping task waits for the job in hand before it is let go.
const STOP_GRACE: Duration = Duration::from_secs(15);

/// How old a scratch copy left behind must be before the next one made takes
/// it for a crash's: longer than any recording takes to hear.
const STALE_SCRATCH: Duration = Duration::from_secs(12 * 60 * 60);

/// The folder scratch copies go in, inside the scratch root.
const SCRATCH_NAME: &str = "jatayu-extract";

/// The most settled outcomes remembered for waiters before they are let go.
const MAX_SETTLED: usize = 2_000;

/// Who is waiting for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// Somebody asked: a tool, a file handed over in chat, "Read now".
    Asked,
    /// The index found it.
    Index,
}

/// What to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    /// A catalogued file.
    File(FileId),
    /// Bytes in no catalog, written to a private scratch copy at `path`,
    /// which the queue removes when it is done with it. `format` is what
    /// the bytes were found to be, which is not always what the name says.
    Bytes { hash: String, name: String, format: DocFormat, path: PathBuf },
}

/// The two lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    /// Recordings and films.
    Listen,
    /// Pictures.
    Look,
}

const LANES: [Lane; 2] = [Lane::Listen, Lane::Look];

impl Lane {
    fn of(format: DocFormat) -> Option<Lane> {
        match format.reading() {
            Reading::Listen => Some(Lane::Listen),
            Reading::Look => Some(Lane::Look),
            Reading::Parse => None,
        }
    }

    fn at(self) -> usize {
        match self {
            Lane::Listen => 0,
            Lane::Look => 1,
        }
    }

    fn reading(self) -> Reading {
        match self {
            Lane::Listen => Reading::Listen,
            Lane::Look => Reading::Look,
        }
    }
}

/// One thing waiting.
struct Job {
    subject: Subject,
    /// The content hash: what it is kept under and what waiters wait for.
    hash: String,
    name: String,
    lane: Lane,
    priority: Priority,
    /// Within a priority, the smallest goes first: when it was asked for,
    /// for what was asked; the newest first, for what the index found.
    order: i64,
    /// Asked for by name ("Read now"): music is transcribed too, and what is
    /// kept already is read again.
    force: bool,
    /// Every catalogued file with these contents that asked.
    files: Vec<FileId>,
    /// As far as the catalog knows, for the status.
    total_ms: u64,
    /// The lock this was taken in ([`Inner::epoch`]): a job that stops after
    /// the vault locked is not put back.
    epoch: u64,
    /// How often it has been tried and gone to the back ([`MAX_TRIES`]).
    tries: u8,
}

/// One thing being worked on.
struct Work {
    hash: String,
    name: String,
    lane: Lane,
    files: Vec<FileId>,
    progress: Arc<Progress>,
}

/// How something ended, for those waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Settled {
    Kept,
    Failed(String),
}

#[derive(Default)]
struct Inner {
    jobs: Vec<Job>,
    working: Vec<Work>,
    settled: HashMap<String, Settled>,
    /// Why a lane is not working, when it cannot.
    blocked: [Option<String>; 2],
    seq: i64,
    /// The hashes in `jobs`, so asking is not a search of thousands.
    queued: HashSet<String>,
    /// Asked again by name ("Read now") while it was being read: queued
    /// again, forced, when that run ends.
    reasked: HashMap<String, Job>,
    /// When the documents index was last woken for something that landed,
    /// and whether something has landed since.
    docs_woken: Option<Instant>,
    docs_pending: bool,
    /// Counts locks. A job taken before one belongs to a vault that is shut.
    epoch: u64,
}

/// One person's queue: see the module docs. Lives in
/// [`crate::userstate::UserState`], and is emptied when the vault locks.
pub(crate) struct QueueState {
    inner: Mutex<Inner>,
    /// Rings the task: something was asked for, or a lane may try again.
    wake: Notify,
    /// Raised each time something settles or a lane is blocked, for waiters.
    changed: watch::Sender<u64>,
}

impl Default for QueueState {
    fn default() -> Self {
        Self { inner: Mutex::default(), wake: Notify::new(), changed: watch::channel(0).0 }
    }
}

impl QueueState {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(&self) {
        self.changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// The vault locked: nothing queued is kept, and the scratch copies
    /// made for it go.
    pub(crate) fn clear(&self) {
        let jobs = {
            let mut inner = self.lock();
            inner.settled.clear();
            inner.blocked = [None, None];
            inner.epoch += 1;
            // What is running will end as stopped; it is no longer counted.
            inner.working.clear();
            inner.queued.clear();
            inner.docs_pending = false;
            let reasked = std::mem::take(&mut inner.reasked);
            let mut jobs = std::mem::take(&mut inner.jobs);
            jobs.extend(reasked.into_values());
            jobs
        };
        for job in jobs {
            discard(&job.subject);
        }
        self.bump();
    }

    /// Let both lanes try again.
    fn unblock(&self) {
        let mut inner = self.lock();
        inner.blocked = [None, None];
        drop(inner);
        self.bump();
    }

    /// The next job for `lane`, if it is not blocked: moved to `working`.
    fn take(&self, lane: Lane, progress: &Arc<Progress>) -> Option<Job> {
        let mut inner = self.lock();
        if inner.blocked[lane.at()].is_some() {
            return None;
        }
        let at = inner
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| job.lane == lane)
            .min_by_key(|(_, job)| (job.priority, job.order))
            .map(|(at, _)| at)?;
        let mut job = inner.jobs.remove(at);
        inner.queued.remove(&job.hash);
        job.epoch = inner.epoch;
        inner.working.push(Work {
            hash: job.hash.clone(),
            name: job.name.clone(),
            lane,
            files: job.files.clone(),
            progress: progress.clone(),
        });
        Some(job)
    }

    /// `job` ended: the work is over, and waiters hear how.
    fn finish(&self, hash: &str, outcome: Option<Settled>) {
        {
            let mut inner = self.lock();
            inner.working.retain(|work| work.hash != hash);
            if let Some(outcome) = outcome {
                if inner.settled.len() >= MAX_SETTLED {
                    inner.settled.clear();
                }
                inner.settled.insert(hash.to_string(), outcome);
            }
            // "Read now" came in while this ran: it is a new ask, and the
            // answer just settled is not the one it waits for.
            if let Some(again) = inner.reasked.remove(hash) {
                if again.force && !inner.queued.contains(hash) {
                    inner.settled.remove(hash);
                    inner.queued.insert(hash.to_string());
                    inner.jobs.push(again);
                } else {
                    discard(&again.subject);
                }
            }
        }
        self.bump();
    }

    /// Whether the documents index should be woken for something that just
    /// landed: at once when nothing more is being read (or nothing more can
    /// be, for a blocked lane), else at most every [`DOCS_WAKE_EVERY`].
    /// What is held back is woken for by the next to land, or when the lanes
    /// go quiet.
    fn docs_due(&self) -> bool {
        let mut inner = self.lock();
        let idle = inner.working.is_empty()
            && inner.jobs.iter().all(|job| inner.blocked[job.lane.at()].is_some());
        let due = idle || inner.docs_woken.is_none_or(|at| at.elapsed() >= DOCS_WAKE_EVERY);
        if due {
            inner.docs_woken = Some(Instant::now());
            inner.docs_pending = false;
        } else {
            inner.docs_pending = true;
        }
        due
    }

    /// Whether something landed that the index has not been told of, taken:
    /// for when a lane goes quiet.
    fn take_docs_pending(&self) -> bool {
        let mut inner = self.lock();
        let idle = inner.working.is_empty()
            && inner.jobs.iter().all(|job| inner.blocked[job.lane.at()].is_some());
        if idle && inner.docs_pending {
            inner.docs_pending = false;
            inner.docs_woken = Some(Instant::now());
            return true;
        }
        false
    }

    /// `job` could not go on for now: back in the queue where it was.
    fn put_back(&self, job: Job, blocked: Option<String>) {
        self.requeue(job, blocked, false);
    }

    /// `job` went wrong in a way that may be about this attempt: tried again
    /// after the rest, with one try counted.
    fn put_behind(&self, job: Job) {
        self.requeue(job, None, true);
    }

    fn requeue(&self, mut job: Job, blocked: Option<String>, behind: bool) {
        {
            let mut inner = self.lock();
            inner.working.retain(|work| work.hash != job.hash);
            if job.epoch != inner.epoch {
                // The vault locked while this ran: its scratch copy is a
                // decrypted attachment, and nothing is left to read it for.
                drop(inner);
                discard(&job.subject);
                self.bump();
                return;
            }
            if let Subject::Bytes { path, .. } = &job.subject {
                // Waiting in a blocked lane can outlast the sweep of old
                // scratch copies; touched, it counts as new again.
                if let Ok(file) = std::fs::OpenOptions::new().write(true).open(path) {
                    let _ = file.set_modified(std::time::SystemTime::now());
                }
            }
            if let Some(why) = blocked {
                inner.blocked[job.lane.at()] = Some(why);
            }
            if behind {
                job.tries += 1;
                inner.seq += 1;
                job.order = if job.priority == Priority::Asked { inner.seq } else { i64::MAX };
            }
            // Asked for again by name while it ran: the stronger ask holds.
            if let Some(again) = inner.reasked.remove(&job.hash) {
                job.force |= again.force;
                if again.priority < job.priority {
                    job.priority = again.priority;
                    job.order = again.order;
                }
                discard(&again.subject);
            }
            if inner.queued.insert(job.hash.clone()) {
                inner.jobs.push(job);
            } else {
                discard(&job.subject);
            }
        }
        self.bump();
    }
}

/// Take away what a subject made for itself.
fn discard(subject: &Subject) {
    if let Subject::Bytes { path, .. } = subject {
        let _ = std::fs::remove_file(path);
    }
}

// ── Asking ───────────────────────────────────────────────────────────────

/// Put `subject` in the queue (or move it up, if it is there at a lower
/// priority) and wake the task.
pub fn ask(svc: &Arc<Service>, subject: Subject, priority: Priority) {
    ask_with(svc, subject, priority, false);
}

/// [`ask`], and with `force` for "Read now": music is transcribed too, and a
/// text already kept is made again.
pub fn ask_with(svc: &Arc<Service>, subject: Subject, priority: Priority, force: bool) {
    match subject {
        Subject::File(id) => {
            let Some(vault) = svc.get() else { return };
            match vault.file(id) {
                Ok(file) => ask_file(svc, &file, priority, force),
                Err(e) => {
                    tracing::debug!(%id, error = %e, "extract: not asking for a file not there")
                }
            }
        }
        Subject::Bytes { hash, name, format, path } => {
            // The format the bytes were found to be, not the name's.
            let Some(lane) = Lane::of(format) else {
                let _ = std::fs::remove_file(&path);
                return;
            };
            let subject = Subject::Bytes { hash: hash.clone(), name: name.clone(), format, path };
            enqueue(
                svc,
                Job {
                    subject,
                    hash,
                    name,
                    lane,
                    priority: Priority::Asked,
                    order: 0,
                    force,
                    files: Vec::new(),
                    total_ms: 0,
                    epoch: 0,
                    tries: 0,
                },
                priority,
            );
        }
    }
}

/// [`ask_with`] for a file the caller already has the catalog's entry of.
/// Not a recording, a film or a picture, one with no hash yet (the catalog
/// has not read it), Health's, or one not in the folder: nothing happens.
pub(crate) fn ask_file(svc: &Arc<Service>, file: &FileEntry, priority: Priority, force: bool) {
    let Some(lane) = DocFormat::of_file(file).and_then(Lane::of) else { return };
    if file.origin == FileOrigin::Health
        || !matches!(file.status, FileStatus::Present)
        || file.hash.is_empty()
    {
        return;
    }
    enqueue(
        svc,
        Job {
            subject: Subject::File(file.id),
            hash: file.hash.clone(),
            name: file.name.clone(),
            lane,
            priority,
            // What the index found goes newest first: the smallest order is
            // the latest added. What was asked for is ordered by when
            // ([`enqueue`]).
            order: -file.added_at.as_microsecond(),
            force,
            files: vec![file.id],
            total_ms: file.media.duration_ms.unwrap_or(0),
            epoch: 0,
            tries: 0,
        },
        priority,
    );
}

fn enqueue(svc: &Arc<Service>, mut job: Job, priority: Priority) {
    let q = &svc.state.extract;
    {
        let mut inner = q.lock();
        // A fresh ask is for a fresh answer: what was settled before is not
        // what the caller is waiting for.
        inner.settled.remove(&job.hash);
        inner.seq += 1;
        let seq = inner.seq;
        if let Some(work) = inner.working.iter_mut().find(|w| w.hash == job.hash) {
            for id in &job.files {
                if !work.files.contains(id) {
                    work.files.push(*id);
                }
            }
            // A harder ask than the one being read ("Read now" during an
            // index run of a song) is not lost: it is queued when this ends.
            if job.force || priority == Priority::Asked {
                job.priority = priority;
                job.order = seq;
                match inner.reasked.get_mut(&job.hash) {
                    Some(have) => {
                        have.force |= job.force;
                        for id in &job.files {
                            if !have.files.contains(id) {
                                have.files.push(*id);
                            }
                        }
                        discard(&job.subject);
                    }
                    // A scratch copy is the one being read's: this one only
                    // asks again, and a copy of bytes is not made twice.
                    None if matches!(job.subject, Subject::File(_)) => {
                        inner.reasked.insert(job.hash.clone(), job);
                    }
                    None => discard(&job.subject),
                }
            } else {
                discard(&job.subject);
            }
            return;
        }
        if priority == Priority::Asked {
            job.order = seq;
        }
        if !inner.queued.contains(&job.hash) {
            job.priority = priority;
            inner.queued.insert(job.hash.clone());
            inner.jobs.push(job);
        } else if let Some(have) = inner.jobs.iter_mut().find(|j| j.hash == job.hash) {
            for id in &job.files {
                if !have.files.contains(id) {
                    have.files.push(*id);
                }
            }
            have.force |= job.force;
            if priority < have.priority {
                have.priority = priority;
                have.order = job.order;
            }
            // What is waiting needs no second scratch copy.
            discard(&job.subject);
        }
    }
    q.wake.notify_one();
}

/// Wait up to `within` for content `hash` to be kept (or to fail). Whether
/// it finished -- false too when it will not soon: it is not queued, or its
/// lane is blocked, which [`blocked_reason`] says.
pub async fn wait_for(svc: &Arc<Service>, hash: &str, within: Duration) -> bool {
    let q = &svc.state.extract;
    let mut changes = q.changed.subscribe();
    let deadline = Instant::now() + within;
    loop {
        {
            let inner = q.lock();
            if inner.settled.contains_key(hash) {
                return true;
            }
            let queued = inner.jobs.iter().find(|j| j.hash == hash).map(|j| j.lane);
            let working = inner.working.iter().any(|w| w.hash == hash);
            match (queued, working) {
                (None, false) => return false,
                (Some(lane), _) if inner.blocked[lane.at()].is_some() => return false,
                _ => {}
            }
        }
        match tokio::time::timeout_at(deadline, changes.changed()).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) | Err(_) => return false,
        }
    }
}

/// What came of content `hash` this session: the reason it failed, if it did.
pub(crate) fn failed_reason(svc: &Service, hash: &str) -> Option<String> {
    match svc.state.extract.lock().settled.get(hash) {
        Some(Settled::Failed(reason)) => Some(reason.clone()),
        _ => None,
    }
}

/// Why content `hash`'s lane is not working, when it is waiting in one that
/// is not.
pub(crate) fn blocked_reason(svc: &Service, hash: &str) -> Option<String> {
    let inner = svc.state.extract.lock();
    let lane = inner.jobs.iter().find(|j| j.hash == hash)?.lane;
    inner.blocked[lane.at()].clone()
}

/// Whether content `hash` is waiting in the queue.
pub(crate) fn is_queued(svc: &Service, hash: &str) -> bool {
    svc.state.extract.lock().queued.contains(hash)
}

/// Why `reading`'s lane is not working, if it is not.
pub(crate) fn lane_blocked(svc: &Service, reading: Reading) -> Option<String> {
    let lane = match reading {
        Reading::Listen => Lane::Listen,
        Reading::Look => Lane::Look,
        Reading::Parse => return None,
    };
    svc.state.extract.lock().blocked[lane.at()].clone()
}

/// How far content `hash` has got and how long it is, while it is at work.
pub(crate) fn progress_of_hash(svc: &Service, hash: &str) -> Option<(u64, u64)> {
    let inner = svc.state.extract.lock();
    inner.working.iter().find(|w| w.hash == hash).map(|w| w.progress.get())
}

/// Files just handed over in chat: put every recording, film and picture
/// among them that has no kept words at the front of the queue. Never
/// Health's (the hand-over refuses them first).
pub fn prefetch(svc: &Arc<Service>, vault: &Arc<Vault>, files: &[FileId]) {
    let state = svc.documents().ok();
    for id in files {
        let Ok(file) = vault.file(*id) else { continue };
        if !DocFormat::of_file(&file).is_some_and(|f| f.is_media()) {
            continue;
        }
        let settings = vault.files_settings().unwrap_or_default();
        let done = state.as_ref().is_some_and(|s| {
            s.kept().get(&file.hash).is_some_and(|t| super::is_final_for(&t, &settings))
        });
        if !done {
            ask_file(svc, &file, Priority::Asked, false);
        }
    }
}

/// [`prefetch`] off the caller's thread, which is a turn's: the catalog and
/// the kept texts are read on the blocking pool, and the turn does not wait.
pub fn prefetch_later(svc: &Arc<Service>, vault: &Arc<Vault>, files: Vec<FileId>) {
    if files.is_empty() {
        return;
    }
    let (svc, vault) = (svc.clone(), vault.clone());
    tokio::task::spawn_blocking(move || prefetch(&svc, &vault, &files));
}

// ── Looking at the queue ─────────────────────────────────────────────────

/// Where one file stands in the queue: waiting, at work (with how far), or
/// neither (`None`).
pub fn state_of(svc: &Service, file: FileId) -> Option<(ContentsState, u64, u64)> {
    let inner = svc.state.extract.lock();
    if let Some(work) = inner.working.iter().find(|w| w.files.contains(&file)) {
        let (done, total) = work.progress.get();
        return Some((ContentsState::Working, done, total));
    }
    inner
        .jobs
        .iter()
        .find(|j| j.files.contains(&file))
        .map(|j| (ContentsState::Waiting, 0, j.total_ms))
}

/// How listening and looking stand, for [`jatayu_core::documents::DocIndexStatus::media`].
/// What was kept and what failed are the documents pass's counts.
pub fn status(svc: &Service, vault: &Vault) -> MediaIndexStatus {
    let _ = vault;
    let mut status = svc.documents().map(|state| state.media_counts()).unwrap_or_default();
    let inner = svc.state.extract.lock();
    for job in &inner.jobs {
        match job.lane {
            Lane::Listen => {
                status.waiting_recordings += 1;
                status.waiting_ms += job.total_ms;
            }
            Lane::Look => status.waiting_pictures += 1,
        }
    }
    status.working = inner
        .working
        .iter()
        .map(|work| {
            let (done_ms, total_ms) = work.progress.get();
            MediaWork {
                file: work.files.first().copied(),
                name: work.name.clone(),
                reading: work.lane.reading(),
                done_ms,
                total_ms,
            }
        })
        .collect();
    status.listen_blocked = inner.blocked[Lane::Listen.at()].clone();
    status.look_blocked = inner.blocked[Lane::Look.at()].clone();
    status
}

/// Wake the task: something was asked for, or settings changed. A blocked
/// lane tries again.
pub fn wake(svc: &Service) {
    svc.state.extract.unblock();
    svc.state.extract.wake.notify_one();
}

// ── The task ─────────────────────────────────────────────────────────────

/// Whether this process runs the extract task for `vault`: one that does not
/// (a second window that only reads) has nothing that will take a job.
pub(crate) fn can_run(vault: &Vault) -> bool {
    vault.is_writable() && vault.supports_files()
}

/// Start the supervised task, if the vault is one it serves.
///
/// Only a process that holds the vault's write claim, for a vault with a
/// catalog: what is kept is written beside the vault, and a second window
/// that merely reads must not listen to hours of sound it cannot keep.
pub fn ensure_task(svc: &Arc<Service>, vault: &Arc<Vault>) {
    if !can_run(vault) {
        return;
    }
    let svc_for_task = svc.clone();
    svc.supervisor().ensure(TASK_KEY, move |stop| {
        let svc = svc_for_task.clone();
        Box::pin(async move {
            match svc.get() {
                Some(vault) if vault.is_writable() && vault.supports_files() => {
                    run(svc, vault, stop).await
                }
                _ => Ok(Outcome::Done),
            }
        })
    });
}

async fn run(svc: Arc<Service>, vault: Arc<Vault>, mut stop: watch::Receiver<bool>) -> TaskResult {
    let flag = Arc::new(AtomicBool::new(false));
    let mut running: JoinSet<Lane> = JoinSet::new();
    let mut busy = [false; 2];
    let mut retry_at = Instant::now() + RETRY;
    loop {
        if *stop.borrow() || !crate::files::still_open(&svc, &vault) {
            break;
        }
        for lane in LANES {
            if busy[lane.at()] {
                continue;
            }
            let progress = Arc::new(Progress::default());
            if let Some(job) = svc.state.extract.take(lane, &progress) {
                busy[lane.at()] = true;
                let (svc, vault, flag) = (svc.clone(), vault.clone(), flag.clone());
                running.spawn(async move { work(svc, vault, job, progress, flag).await });
            }
        }
        tokio::select! {
            stopping = stop.changed() => {
                if stopping.is_err() {
                    break;
                }
            }
            () = svc.state.extract.wake.notified() => {}
            Some(ended) = running.join_next(), if !running.is_empty() => {
                match ended {
                    Ok(lane) => busy[lane.at()] = false,
                    // `work` catches a panic in a job and still answers with
                    // its lane, so this is the task itself being cancelled:
                    // the lanes are counted again from what is running.
                    Err(e) => {
                        tracing::warn!(error = %e, "extract: a job's task ended");
                        let lanes = svc.state.extract.lock().working.iter().map(|w| w.lane).collect::<Vec<_>>();
                        busy = [false; 2];
                        for lane in lanes {
                            busy[lane.at()] = true;
                        }
                        svc.state.extract.bump();
                    }
                }
            }
            () = tokio::time::sleep_until(retry_at) => {
                svc.state.extract.unblock();
                retry_at = Instant::now() + RETRY;
            }
        }
    }
    flag.store(true, Ordering::SeqCst);
    let drained =
        tokio::time::timeout(STOP_GRACE, async { while running.join_next().await.is_some() {} })
            .await;
    if drained.is_err() {
        running.abort_all();
    }
    Ok(Outcome::Done)
}

/// How a job ended.
enum End {
    /// Kept: now, or already.
    Kept,
    /// The file's own fault, and why.
    Failed(String),
    /// Not the file's fault: nothing can do it now.
    Blocked(String),
    /// Perhaps not the file's fault: it goes to the back, and is tried again.
    Retry(String),
    /// No longer wanted, or not there to read.
    Dropped,
    /// The vault is locking.
    Stopped,
}

/// One job, start to finish, and the pause after it.
async fn work(
    svc: Arc<Service>,
    vault: Arc<Vault>,
    job: Job,
    progress: Arc<Progress>,
    stop: Arc<AtomicBool>,
) -> Lane {
    let lane = job.lane;
    let hash = job.hash.clone();
    // A job that panics is a failure of its own, and the lane stays this
    // task's to free: the other job in it, if any, is still running.
    let ran = std::panic::AssertUnwindSafe(run_job(&svc, &vault, &job, &progress, &stop))
        .catch_unwind()
        .await;
    let end = match ran {
        Ok(end) => end,
        Err(_) => {
            tracing::warn!(name = %job.name, "extract: a job panicked");
            svc.state.extract.finish(&hash, Some(Settled::Failed("it could not be read".into())));
            discard(&job.subject);
            return lane;
        }
    };
    let paused = matches!(end, End::Kept | End::Failed(_) | End::Retry(_)) && lane == Lane::Look;
    match end {
        End::Kept => {
            svc.state.extract.finish(&hash, Some(Settled::Kept));
            discard(&job.subject);
            landed(&svc, &job);
        }
        End::Failed(reason) => {
            tracing::debug!(name = %job.name, %reason, "extract: could not read a file");
            let remembering = (svc.clone(), hash.clone(), reason.clone());
            let _ = blocking(move || {
                if let Ok(state) = remembering.0.documents() {
                    let _ = state.kept().remember_failure(&remembering.1, &remembering.2);
                }
                Ok(())
            })
            .await;
            svc.state.extract.finish(&hash, Some(Settled::Failed(reason)));
            discard(&job.subject);
            landed(&svc, &job);
        }
        End::Blocked(why) => {
            tracing::info!(reason = %why, "extract: a lane is blocked");
            svc.state.extract.put_back(job, Some(why));
            // Nothing more will land until it is unblocked: what did is
            // not held back from the index.
            if svc.state.extract.take_docs_pending() {
                crate::documents::task::wake(&svc);
            }
        }
        End::Retry(why) => {
            tracing::debug!(name = %job.name, %why, tries = job.tries + 1, "extract: trying a file again later");
            svc.state.extract.put_behind(job);
        }
        End::Stopped => svc.state.extract.put_back(job, None),
        End::Dropped => {
            svc.state.extract.finish(&hash, None);
            discard(&job.subject);
        }
    }
    if paused && !stop.load(Ordering::SeqCst) {
        tokio::time::sleep(PICTURE_PAUSE).await;
    }
    lane
}

/// Something was kept or failed: the index looks again, and the interface
/// is told the files changed.
fn landed(svc: &Arc<Service>, job: &Job) {
    if svc.state.extract.docs_due() {
        crate::documents::task::wake(svc);
    }
    crate::files::announce(svc, job.files.clone());
}

/// What a job needs once its blocking preparation is done. Boxed whole where
/// it travels ([`Prep::Go`]), so its variants' sizes do not matter.
#[allow(clippy::large_enum_variant)]
enum Source {
    Listen {
        copy: Scratch,
        probed: Box<Probed>,
        settings: Box<FilesSettings>,
        resume: Option<DocText>,
        /// Whether to keep what is heard so far as it goes. Not when a
        /// complete text is kept already and this is a re-read: a checkpoint
        /// would put half a reading where the whole one was.
        checkpoints: bool,
    },
    Look {
        looking: Box<Looking>,
    },
}

/// What preparing a job found.
enum Prep {
    Go { state: Arc<DocumentsState>, name: String, source: Box<Source> },
    Over(End),
}

async fn run_job(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    job: &Job,
    progress: &Arc<Progress>,
    stop: &Arc<AtomicBool>,
) -> End {
    let preparing = (svc.clone(), vault.clone());
    let prep = {
        let (hash, subject, lane, priority, force, name) = (
            job.hash.clone(),
            job.subject.clone(),
            job.lane,
            job.priority,
            job.force,
            job.name.clone(),
        );
        blocking(move || {
            Ok(prepare(&preparing.0, &preparing.1, &hash, &subject, lane, priority, force, &name))
        })
        .await
    };
    let (state, name, source) = match prep {
        Ok(Prep::Go { state, name, source }) => (state, name, source),
        Ok(Prep::Over(end)) => return end,
        Err(e) if e.code == codes::LOCKED => return End::Stopped,
        Err(e) => return End::Failed(e.message),
    };

    let made = match *source {
        Source::Listen { copy, probed, settings, resume, checkpoints } => {
            if let Some(ms) = probed.facts.duration_ms {
                progress.set(0, ms);
            }
            let hash = job.hash.clone();
            let keeping = state.clone();
            let checkpoint = move |text: &DocText| {
                if !checkpoints {
                    return;
                }
                if let Err(e) = keeping.kept().put(&hash, text) {
                    tracing::debug!(error = %e, "extract: could not keep a checkpoint");
                }
            };
            let made = super::media::transcribe::transcribe(
                Listening {
                    vault,
                    path: copy.path(),
                    name: &name,
                    probed: &probed,
                    settings: &settings,
                    resume,
                    asked: job.force,
                },
                progress,
                &checkpoint,
                stop,
            )
            .await;
            drop(copy);
            made
        }
        Source::Look { looking } => super::picture::describe(vault, *looking).await,
    };

    // A mail attachment's name is the sender's: not in a sentence the mail
    // tool shows outside `untrusted_text`.
    let what = match job.subject {
        Subject::File(_) => name.clone(),
        Subject::Bytes { .. } => "the attachment".to_string(),
    };
    match made {
        Ok(text) => {
            let (hash, keeping) = (job.hash.clone(), state);
            match blocking(move || Ok(keeping.kept().put(&hash, &text)?)).await {
                Ok(()) => End::Kept,
                Err(e) => End::Failed(format!("could not keep what {what} says: {}", e.message)),
            }
        }
        Err(_) if stop.load(Ordering::SeqCst) => End::Stopped,
        Err(e) if e.code == codes::LOCKED => End::Stopped,
        Err(e) => match disposition(job.lane, &e.code) {
            Disposition::Block => End::Blocked(e.message),
            Disposition::Retry if job.tries + 1 < MAX_TRIES => End::Retry(e.message),
            Disposition::Retry | Disposition::Fail => End::Failed(e.message),
        },
    }
}

/// What a failed job's error says about what to do with it.
#[derive(Debug, PartialEq, Eq)]
enum Disposition {
    /// About the setup or the moment, not the file: the lane waits, and the
    /// job goes on from its checkpoint when it can.
    Block,
    /// Maybe about this try only: to the back, a few times.
    Retry,
    /// About the file: remembered.
    Fail,
}

/// Sort an error from listening or looking. Kept as a failure, a setup
/// problem would never be read again, and a mail attachment has no "Read
/// now"; and one bad picture must not stop every other.
fn disposition(lane: Lane, code: &str) -> Disposition {
    match code {
        // No model, no transcriber, no connection, a key refused, a month's
        // share used up, the provider limiting or failing.
        codes::UNSUPPORTED
        | codes::NETWORK
        | codes::UNREACHABLE
        | codes::QUOTA_REACHED
        | codes::RATE_LIMITED
        | codes::FORBIDDEN => Disposition::Block,
        // Hours of listening are not thrown away for a provider's bad
        // minute; for a picture it is one request, and may be its own.
        codes::TIMED_OUT | codes::PROVIDER if lane == Lane::Listen => Disposition::Block,
        codes::TIMED_OUT | codes::PROVIDER | codes::QUICK if lane == Lane::Look => {
            Disposition::Retry
        }
        _ => Disposition::Fail,
    }
}

/// The blocking half of a job: look at the catalog again, check it is still
/// wanted, and get the file into something the listener or looker can use.
#[allow(clippy::too_many_arguments)]
fn prepare(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    hash: &str,
    subject: &Subject,
    lane: Lane,
    priority: Priority,
    force: bool,
    name: &str,
) -> Prep {
    let Ok(state) = svc.documents() else { return Prep::Over(End::Stopped) };
    let Ok(settings) = vault.files_settings() else { return Prep::Over(End::Stopped) };
    let existing = state.kept().get(hash);
    let final_now = existing.as_ref().is_some_and(|text| super::is_final_for(text, &settings));
    // What is kept already is not made again, unless asked for by name.
    // Asked for by name only skips the music guard and a remembered failure.
    if !force {
        if final_now {
            return Prep::Over(End::Kept);
        }
        if state.kept().failure(hash).is_some() {
            return Prep::Over(End::Dropped);
        }
    }
    // A transcription left partway is carried on from, forced or not. A
    // complete one that is read again starts over, and is not checkpointed
    // over: it stays what is kept until the new reading is whole.
    let resume = existing.filter(|text| text.media.as_ref().is_some_and(|m| !m.complete));
    let checkpoints = !final_now;
    match subject {
        Subject::File(id) => {
            let Ok(file) = vault.file(*id) else { return Prep::Over(End::Dropped) };
            if file.origin == FileOrigin::Health
                || !matches!(file.status, FileStatus::Present)
                || file.hash != hash
            {
                return Prep::Over(End::Dropped);
            }
            if priority == Priority::Index && !settings.indexes(&file) {
                return Prep::Over(End::Dropped);
            }
            let source = match lane {
                Lane::Listen => {
                    let copy = match Scratch::of_file(vault, &file) {
                        Ok(copy) => copy,
                        Err(e) if e.code == codes::LOCKED => return Prep::Over(End::Stopped),
                        Err(_) => return Prep::Over(End::Dropped),
                    };
                    let folder = file
                        .path()
                        .and_then(|p| p.rsplit_once('/').map(|(dir, _)| dir.to_string()))
                        .or_else(|| file.folder.clone())
                        .unwrap_or_default();
                    let placed = Placed {
                        name: &file.name,
                        folder: &folder,
                        film: file.kind == FileKind::Video,
                    };
                    match super::media::probe::probe(copy.path(), placed) {
                        Ok(probed) => Source::Listen {
                            copy,
                            probed: Box::new(probed),
                            settings: Box::new(settings),
                            resume,
                            checkpoints,
                        },
                        Err(e) => return Prep::Over(End::Failed(e.message)),
                    }
                }
                Lane::Look => {
                    let thumbnail = vault.file_thumbnail(file.id).ok().flatten();
                    let bytes = if file.size <= crate::pictures::MAX_BYTES as u64 {
                        match vault.read_file_range(file.id, 0, file.size) {
                            Ok(bytes) => bytes,
                            Err(jatayu_core::Error::Locked) => return Prep::Over(End::Stopped),
                            // Not reachable now: the index asks again.
                            Err(_) => return Prep::Over(End::Dropped),
                        }
                    } else if let Some(small) = thumbnail.clone() {
                        small
                    } else {
                        return Prep::Over(End::Failed(format!(
                            "{} is over {} MB and has no small copy to look at",
                            file.name,
                            crate::pictures::MAX_BYTES / (1024 * 1024)
                        )));
                    };
                    Source::Look {
                        looking: Box::new(Looking {
                            name: file.name.clone(),
                            bytes,
                            fallback: thumbnail,
                        }),
                    }
                }
            };
            Prep::Go { state, name: file.name, source: Box::new(source) }
        }
        Subject::Bytes { path, name: given, format, .. } => {
            // The copy can be gone (swept, or the lock): not a failure of the
            // bytes, which a later ask supplies again.
            if !path.exists() {
                return Prep::Over(End::Dropped);
            }
            let source = match lane {
                Lane::Listen => {
                    let placed =
                        Placed { name: given, folder: "", film: *format == DocFormat::Video };
                    match super::media::probe::probe(path, placed) {
                        Ok(probed) => Source::Listen {
                            copy: Scratch { path: path.clone(), remove: false },
                            probed: Box::new(probed),
                            settings: Box::new(settings),
                            resume,
                            checkpoints,
                        },
                        Err(e) => return Prep::Over(End::Failed(e.message)),
                    }
                }
                Lane::Look => match read_capped(path) {
                    Ok(bytes) => Source::Look {
                        looking: Box::new(Looking { name: given.clone(), bytes, fallback: None }),
                    },
                    Err(why) => return Prep::Over(End::Failed(why)),
                },
            };
            Prep::Go { state, name: name.to_string(), source: Box::new(source) }
        }
    }
}

/// Remove the scratch copies of `root` (the scratch base) at lock: a decrypted
/// attachment is plaintext with no key to justify it.
pub(crate) fn clear_scratch(root: &Path) {
    let dir = root.join(SCRATCH_NAME);
    if let Err(e) = std::fs::remove_dir_all(&dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(path = %dir.display(), error = %e, "could not delete extract copies at lock");
    }
}

/// A picture's bytes from a scratch copy, refused over the size a picture
/// is looked at up to.
fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let len = std::fs::metadata(path).map(|m| m.len()).map_err(|e| e.to_string())?;
    if len > crate::pictures::MAX_BYTES as u64 {
        return Err(format!(
            "That picture is over {} MB.",
            crate::pictures::MAX_BYTES / (1024 * 1024)
        ));
    }
    std::fs::read(path).map_err(|e| e.to_string())
}

// ── Scratch copies ───────────────────────────────────────────────────────

/// The folder scratch copies are made in: the person's own scratch directory
/// on a server holding several people (memory-backed, wiped at lock), and in
/// the cache directory otherwise. Outside the files folder, which a sync
/// tool may be carrying to every device.
pub(crate) fn scratch_dir(vault: &Vault) -> PathBuf {
    let root = match vault.layout() {
        Some(layout) => layout.scratch,
        None => jatayu_core::files::disk::scratch_base(vault.path()),
    };
    root.join(SCRATCH_NAME)
}

/// A file on disk that can be read: its own, when plain, or a private copy
/// of this task's own, removed when this is dropped however the work ended.
pub(crate) struct Scratch {
    path: PathBuf,
    remove: bool,
}

impl Scratch {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    fn of_file(vault: &Vault, file: &FileEntry) -> CommandResult<Self> {
        if !file.is_sealed() {
            return Ok(Self { path: vault.plain_path(file.id)?, remove: false });
        }
        let path = new_scratch_path(vault, &file.name)?;
        vault.export_file(file.id, &path)?;
        // The folder is owner-only already; the copy is too, whatever the
        // export made it.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(Self { path, remove: true })
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.remove {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// A new, unused path in the scratch folder, which is made (owner-only) and
/// swept of copies a crash left, named for nothing but itself.
fn new_scratch_path(vault: &Vault, name: &str) -> CommandResult<PathBuf> {
    let dir = scratch_dir(vault);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).map_err(|e| {
        CommandError::new(codes::IO, format!("Could not make room to read the file: {e}."))
    })?;
    clear_stale(&dir);
    // The extension is what the decoder is told of the format; whatever a
    // sender called the file, only plain letters and digits get through.
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("bin");
    Ok(dir.join(format!("{}.{extension}", FileId::new())))
}

/// Write `bytes` to a new private (owner-only) scratch copy and say where.
/// For bytes in no catalog, so a listener or looker can be handed a path.
pub(crate) fn write_scratch(vault: &Vault, name: &str, bytes: &[u8]) -> CommandResult<PathBuf> {
    use std::io::Write;
    let path = new_scratch_path(vault, name)?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options.open(&path).and_then(|mut file| file.write_all(bytes));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&path);
        return Err(CommandError::new(
            codes::IO,
            format!("Could not copy the file to read it: {e}."),
        ));
    }
    Ok(path)
}

/// Remove what is left in `dir` by a crash: copies older than any reading
/// takes.
fn clear_stale(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| std::time::SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age >= STALE_SCRATCH);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::VaultConfig;
    use jatayu_core::files::ImportOptions;

    fn open() -> (tempfile::TempDir, tempfile::TempDir, Arc<Service>, Arc<Vault>) {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let config = VaultConfig { password: None, ..Default::default() };
        let vault = jatayu_vault::create(home.path(), config).unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        vault.set_up_files_folder(Some(folder.path())).unwrap();
        (home, folder, svc, vault)
    }

    fn import(vault: &Vault, name: &str, bytes: &[u8]) -> FileEntry {
        vault.import_bytes(bytes, name, &ImportOptions::new(FileOrigin::Files)).unwrap()
    }

    #[test]
    fn what_was_asked_for_goes_before_what_the_index_found_and_the_newest_first() {
        let (_h, _f, svc, vault) = open();
        let old = import(&vault, "old.mp3", b"old sound");
        let new = import(&vault, "new.mp3", b"new sound");
        let asked = import(&vault, "asked.mp3", b"asked sound");
        // Pictures are the other lane.
        let picture = import(&vault, "p.png", b"\x89PNG\r\n\x1a\n");
        let (old, new) = if old.added_at <= new.added_at { (old, new) } else { (new, old) };

        ask_file(&svc, &old, Priority::Index, false);
        ask_file(&svc, &new, Priority::Index, false);
        ask_file(&svc, &asked, Priority::Asked, false);
        ask_file(&svc, &picture, Priority::Index, false);
        // Asked twice is one job.
        ask_file(&svc, &asked, Priority::Asked, false);

        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let order: Vec<String> = std::iter::from_fn(|| {
            q.take(Lane::Listen, &progress).inspect(|j| q.finish(&j.hash, None))
        })
        .map(|j| j.name)
        .collect();
        assert_eq!(order, ["asked.mp3", "new.mp3", "old.mp3"].map(String::from).to_vec());
        let look = q.take(Lane::Look, &progress).unwrap();
        assert_eq!(look.name, "p.png");
    }

    #[test]
    fn a_bad_picture_does_not_stop_the_lane_but_a_bad_setup_does() {
        use Disposition::*;
        // About the setup or the moment: the lane waits.
        for code in [codes::UNSUPPORTED, codes::NETWORK, codes::UNREACHABLE, codes::QUOTA_REACHED] {
            assert_eq!(disposition(Lane::Look, code), Block, "{code}");
            assert_eq!(disposition(Lane::Listen, code), Block, "{code}");
        }
        assert_eq!(disposition(Lane::Look, codes::RATE_LIMITED), Block);
        // Hours of listening wait out a provider's bad minute.
        assert_eq!(disposition(Lane::Listen, codes::TIMED_OUT), Block);
        assert_eq!(disposition(Lane::Listen, codes::PROVIDER), Block);
        // One picture's trouble is tried again, then its own.
        for code in [codes::QUICK, codes::TIMED_OUT, codes::PROVIDER] {
            assert_eq!(disposition(Lane::Look, code), Retry, "{code}");
        }
        // The file's own fault.
        for code in [codes::UNREADABLE, codes::NOT_AN_IMAGE, codes::TOO_LARGE] {
            assert_eq!(disposition(Lane::Look, code), Fail, "{code}");
            assert_eq!(disposition(Lane::Listen, code), Fail, "{code}");
        }
    }

    #[test]
    fn a_picture_sent_behind_goes_after_the_rest_and_is_counted() {
        let (_h, _f, svc, vault) = open();
        let first = import(&vault, "a.png", b"\x89PNG\r\n\x1a\nA");
        let second = import(&vault, "b.png", b"\x89PNG\r\n\x1a\nB");
        ask_file(&svc, &first, Priority::Index, false);
        ask_file(&svc, &second, Priority::Index, false);
        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let one = q.take(Lane::Look, &progress).unwrap();
        let name = one.name.clone();
        q.put_behind(one);
        assert!(q.lock().blocked[Lane::Look.at()].is_none(), "the lane is not stopped");
        let next = q.take(Lane::Look, &progress).unwrap();
        assert_ne!(next.name, name, "the other goes first");
        q.finish(&next.hash, None);
        let again = q.take(Lane::Look, &progress).unwrap();
        assert_eq!((again.name, again.tries), (name, 1));
    }

    #[test]
    fn the_queued_index_follows_the_jobs() {
        let (_h, _f, svc, vault) = open();
        let file = import(&vault, "talk.mp3", b"some sound");
        ask_file(&svc, &file, Priority::Index, false);
        let q = &svc.state.extract;
        assert!(is_queued(&svc, &file.hash));
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Listen, &progress).unwrap();
        assert!(!is_queued(&svc, &file.hash));
        q.put_back(job, None);
        assert!(is_queued(&svc, &file.hash));
        q.clear();
        assert!(!is_queued(&svc, &file.hash) && q.lock().jobs.is_empty());
    }

    /// "Read now" during an index run of a song is not lost.
    #[test]
    fn asking_by_name_while_it_is_read_queues_it_again_forced() {
        let (_h, _f, svc, vault) = open();
        let file = import(&vault, "song.mp3", b"la la la");
        ask_file(&svc, &file, Priority::Index, false);
        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Listen, &progress).unwrap();
        assert!(!job.force);

        ask_file(&svc, &file, Priority::Asked, true);
        assert!(!is_queued(&svc, &file.hash), "not twice at once");
        q.finish(&job.hash, Some(Settled::Kept));
        let again = q.take(Lane::Listen, &progress).expect("queued again when the run ended");
        assert!(again.force && again.priority == Priority::Asked);
        // And the answer that just settled is not what its waiter wants.
        assert!(!q.lock().settled.contains_key(&file.hash));
    }

    #[test]
    fn the_index_is_woken_at_once_when_idle_and_not_after_every_picture() {
        let (_h, _f, svc, vault) = open();
        let q = &svc.state.extract;
        assert!(q.docs_due(), "the first, and nothing else waiting");
        // More is waiting and a lane is free to take it: held back.
        let file = import(&vault, "p.png", b"\x89PNG\r\n\x1a\n");
        ask_file(&svc, &file, Priority::Index, false);
        assert!(!q.docs_due(), "woken a moment ago");
        assert!(!q.take_docs_pending(), "not while pictures are waiting");
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Look, &progress).unwrap();
        q.finish(&job.hash, Some(Settled::Kept));
        assert!(q.take_docs_pending(), "the lanes went quiet: what was held is told");
        assert!(!q.take_docs_pending());
    }

    #[test]
    fn a_forced_reading_goes_on_from_a_partial_and_a_whole_one_is_protected() {
        let (_h, _f, svc, vault) = open();
        let state = svc.documents().unwrap();
        let mut partial = DocText::new(DocFormat::Audio);
        partial.media = Some(jatayu_core::documents::MediaFacts {
            complete: false,
            done_ms: 60_000,
            ..Default::default()
        });
        let mut whole = partial.clone();
        whole.media.as_mut().unwrap().complete = true;
        let (long, done) = (import(&vault, "long.mp3", b"long"), import(&vault, "done.mp3", b"d"));
        state.kept().put(&long.hash, &partial).unwrap();
        state.kept().put(&done.hash, &whole).unwrap();
        let settings = vault.files_settings().unwrap();

        // `prepare` carries on from what is partial and checkpoints over it,
        // forced or not; what is whole is read again from the start and
        // never checkpointed over. (The probe of made-up sound fails, so the
        // choice is read from the same rules.)
        let existing = state.kept().get(&long.hash).unwrap();
        assert!(!super::super::is_final_for(&existing, &settings));
        assert!(existing.media.as_ref().is_some_and(|m| !m.complete));
        let existing = state.kept().get(&done.hash).unwrap();
        assert!(super::super::is_final_for(&existing, &settings));
    }

    #[test]
    fn a_blocked_lane_holds_its_jobs_and_says_why_until_woken() {
        let (_h, _f, svc, vault) = open();
        let file = import(&vault, "talk.mp3", b"some sound");
        ask_file(&svc, &file, Priority::Asked, false);
        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Listen, &progress).unwrap();
        assert_eq!(state_of(&svc, file.id).map(|s| s.0), Some(ContentsState::Working));
        q.put_back(job, Some("Choose a transcriber in Settings → Models.".into()));

        assert_eq!(state_of(&svc, file.id).map(|s| s.0), Some(ContentsState::Waiting));
        assert!(q.take(Lane::Listen, &progress).is_none(), "held while blocked");
        assert_eq!(
            blocked_reason(&svc, &file.hash).unwrap(),
            "Choose a transcriber in Settings → Models."
        );
        let status = status(&svc, &vault);
        assert_eq!(status.waiting_recordings, 1);
        assert!(status.listen_blocked.is_some() && status.look_blocked.is_none());

        wake(&svc);
        assert!(q.take(Lane::Listen, &progress).is_some());
    }

    #[tokio::test]
    async fn a_waiter_hears_when_content_is_kept_and_stops_waiting_when_blocked() {
        let (_h, _f, svc, vault) = open();
        let file = import(&vault, "talk.mp3", b"some sound");
        ask_file(&svc, &file, Priority::Asked, false);
        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Listen, &progress).unwrap();

        let waiting = {
            let (svc, hash) = (svc.clone(), file.hash.clone());
            tokio::spawn(async move { wait_for(&svc, &hash, Duration::from_secs(10)).await })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        q.finish(&job.hash, Some(Settled::Kept));
        assert!(waiting.await.unwrap());

        // Blocked: the wait ends at once, not after its time.
        let again = import(&vault, "other.mp3", b"other sound");
        ask_file(&svc, &again, Priority::Asked, false);
        let job = q.take(Lane::Listen, &progress).unwrap();
        q.put_back(job, Some("no transcriber".into()));
        let started = std::time::Instant::now();
        assert!(!wait_for(&svc, &again.hash, Duration::from_secs(10)).await);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn bytes_are_queued_by_what_they_are_not_by_their_name() {
        let (_h, _f, svc, vault) = open();
        let path = write_scratch(&vault, "attachment", b"\xFF\xD8\xFF\xE0jfif").unwrap();
        let subject = Subject::Bytes {
            hash: "h1".into(),
            name: "notes.txt".into(),
            format: DocFormat::Image,
            path: path.clone(),
        };
        ask(&svc, subject, Priority::Asked);
        assert!(path.exists());
        let progress = Arc::new(Progress::default());
        assert!(svc.state.extract.take(Lane::Look, &progress).is_some());
    }

    #[test]
    fn a_job_that_stops_after_the_lock_is_not_put_back_and_its_copy_goes() {
        let (_h, _f, svc, vault) = open();
        let path = write_scratch(&vault, "a.mp3", b"sound").unwrap();
        let subject = Subject::Bytes {
            hash: "h2".into(),
            name: "a.mp3".into(),
            format: DocFormat::Audio,
            path: path.clone(),
        };
        ask(&svc, subject, Priority::Asked);
        let q = &svc.state.extract;
        let progress = Arc::new(Progress::default());
        let job = q.take(Lane::Listen, &progress).unwrap();
        q.clear();
        q.put_back(job, None);
        assert!(q.lock().jobs.is_empty());
        assert!(!path.exists());
    }

    #[test]
    fn a_copy_that_is_gone_is_dropped_not_remembered_as_a_failure() {
        let (_h, _f, svc, vault) = open();
        let subject = Subject::Bytes {
            hash: "h3".into(),
            name: "a.mp3".into(),
            format: DocFormat::Audio,
            path: scratch_dir(&vault).join("missing.mp3"),
        };
        let prep =
            prepare(&svc, &vault, "h3", &subject, Lane::Listen, Priority::Asked, false, "a.mp3");
        assert!(matches!(prep, Prep::Over(End::Dropped)));
    }

    #[test]
    fn health_trashed_and_hashless_files_are_never_queued() {
        let (_h, _f, svc, vault) = open();
        let options =
            ImportOptions { encrypted: Some(true), ..ImportOptions::new(FileOrigin::Health) };
        let health = vault.import_bytes(b"labs sound", "labs.mp3", &options).unwrap();
        ask_file(&svc, &health, Priority::Asked, false);
        let mut hashless = import(&vault, "x.mp3", b"x sound");
        hashless.hash.clear();
        ask_file(&svc, &hashless, Priority::Asked, false);
        let document = import(&vault, "notes.txt", b"words");
        ask_file(&svc, &document, Priority::Asked, false);
        assert!(svc.state.extract.lock().jobs.is_empty());
    }

    #[test]
    fn a_scratch_copy_is_private_named_plainly_and_removed_when_dropped() {
        let (_h, _f, _svc, vault) = open();
        let sealed = {
            let options =
                ImportOptions { encrypted: Some(true), ..ImportOptions::new(FileOrigin::Files) };
            vault.import_bytes(b"sealed sound", "evil name.mp3", &options).unwrap()
        };
        let copy = Scratch::of_file(&vault, &sealed).unwrap();
        let path = copy.path().to_path_buf();
        assert!(path.starts_with(scratch_dir(&vault)));
        assert_eq!(std::fs::read(&path).unwrap(), b"sealed sound");
        assert_eq!(path.extension().unwrap(), "mp3");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        }
        drop(copy);
        assert!(!path.exists());

        // Bytes from a sender: only plain letters make the extension.
        let written = write_scratch(&vault, "a.m p3\u{0}", b"x").unwrap();
        assert_eq!(written.extension().unwrap(), "bin");
        assert!(written.starts_with(scratch_dir(&vault)));
        std::fs::remove_file(written).unwrap();
    }
}
