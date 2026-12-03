//! The background pass that keeps the documents' search index in step with
//! the files folder. See the module docs of [`super`].
//!
//! # What a pass does
//!
//! It lists the catalog's documents, keeps those the settings say to index
//! ([`FilesSettings::indexes`](jatayu_core::files::FilesSettings::indexes):
//! plain, present, under the chosen folders and not under the skipped ones),
//! and compares them with what the index holds and at which version -- the
//! cache's name for the file's contents. A
//! document that is new or changed is read ([`DocumentsState::text`], so what
//! the indexer parses the reader finds already cached) and put into the index
//! as passages; one the index holds and the settings no longer want is taken
//! out. A pass never leaves the index holding a stale version of a file it
//! could not read: that file is taken out and listed as failed.
//!
//! One document at a time, each on the blocking pool, with a short breath
//! between them and a check that the vault has not locked -- a pass over a
//! thousand books is minutes of parsing that must not hold up the lock, nor
//! the window the person is reading in. The index is committed every few
//! documents, so what is found is searchable as the pass goes and a pass cut
//! short keeps what it did.
//!
//! # Recordings, films and pictures
//!
//! They are listed with the documents, and the settings decide which are
//! indexed ([`FilesSettings::indexes`](jatayu_core::files::FilesSettings::indexes)).
//! A pass never listens to or looks at anything itself: one with a complete
//! kept text ([`crate::extract::kept`]) is indexed like any document, its
//! passages carrying where they were said; one without is asked for from the
//! extraction queue ([`crate::extract::queue`], newest first, behind what a
//! person asked for) and counted as waiting, not pending -- it may be hours
//! away. A kept failure counts as a failure and is not asked for again until
//! a person asks by name. When the queue keeps something it wakes this task.
//!
//! # When
//!
//! Shortly after unlock, then every few minutes, and soon after something
//! says there is work, by [`wake`]: a reindex asked for, Files' settings
//! saved (which choose what is indexed), and a pass of the files reconciler
//! that found the folder changed. Nothing looks at the catalog on a timer:
//! the five minutes between passes are the backstop for whatever does not
//! ring (a file imported or trashed by a command, which the reconciler never
//! sees), and a pass that has nothing to do costs one read of the catalog.
//!
//! A pass that cannot take the index's writer -- the last session's handle is
//! still being dropped after a lock and unlock in quick succession -- tries
//! again soon, not in five minutes.
//!
//! # What is not tried again
//!
//! A document that cannot be parsed -- too large, or not what its name says
//! -- is recorded with its version, and is not tried again until its contents
//! change or a reindex is asked for: parsing a broken file again every five
//! minutes would be the same wasted work for ever. A file that could not be
//! *reached* (the folder is away, the disk is busy), or that the reader of
//! documents was not ready to look at, is not recorded; it is tried again at
//! the next pass.
//!
//! The record is kept past a restart ([`remember_failure`]): a file that
//! makes the parse worker die would otherwise kill it once more every time
//! the app is opened. It is a sealed entry in the documents' cache, named
//! by the file's version like the parsed texts are, so it is swept with them
//! once the file has changed or gone, and a reindex (which raises the
//! state's epoch) makes the old ones count for nothing.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use jatayu_core::Vault;
use jatayu_core::documents::{DOC_TEXT_VERSION, DocFormat, DocMeta, DocText};
use jatayu_core::error::{Error, Result as CoreResult};
use jatayu_core::files::{
    FileEntry, FileFilter, FileKind, FileOrigin, FileQuery, FileSort, StatusFilter,
};
use jatayu_core::id::FileId;
use jatayu_docindex::Passage;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{DocumentsState, LoadError};
use crate::service::{Service, blocking};
use crate::supervisor::{Outcome, TaskResult};

/// The supervisor's key for this task.
pub const TASK_KEY: &str = "documents";

/// How long after the vault unlocks the first pass starts: after the files
/// reconciler's own first (ten seconds), so it indexes what that has found.
const FIRST: Duration = Duration::from_secs(20);

/// How often a pass runs when nothing prompts one.
const EVERY: Duration = Duration::from_secs(5 * 60);

/// How long after a [`wake`] the pass it brings forward starts: long enough
/// for a burst of files arriving, each pass of the reconciler ringing, to be
/// one pass here.
const SOON: Duration = Duration::from_secs(3);

/// How long a pass that could not take the index's writer waits before it
/// tries again.
const WRITER_RETRY: Duration = Duration::from_secs(15);

/// The breath between one document and the next.
const PAUSE: Duration = Duration::from_millis(25);

/// How many documents are put in before the index is committed.
const COMMIT_EVERY: usize = 10;

/// How often the cache is swept of what no document maps to any more.
const SWEEP_EVERY: Duration = Duration::from_secs(60 * 60);

/// How many catalog rows are read at a time.
const CATALOG_PAGE: u32 = 500;

/// About how much text a passage holds. A passage is the unit a search finds
/// and a snippet is cut from, so it is a few sentences, not a chapter.
pub const PASSAGE_CHARS: usize = 1_200;

/// A block longer than this is cut into passages of its own, all at the same
/// block: a text file that is one long paragraph must be searchable all the
/// way down, and a block is the address a hit opens at.
const OVERSIZE_CHARS: usize = 3_000;

/// Ask for a pass soon: after a reindex, a change to what is indexed, or a
/// pass of the files reconciler that changed the catalog.
///
/// Rings this service's own signal (`UserState::documents_wake`), which the
/// documents state shares, so one person's reindex does not bring forward
/// another's pass.
pub fn wake(svc: &Service) {
    svc.state.documents_wake.notify_one();
}

/// Start the indexer if it is not already running. Idempotent, like every
/// supervised task's `ensure_task`.
///
/// Only a process that holds the vault's write claim runs it, and only for a
/// vault that keeps a catalog: a second window that merely reads must not
/// write the index the first is writing, and has no folder to index without
/// a catalog.
pub fn ensure_task(svc: &Arc<Service>, vault: &Arc<Vault>) {
    if !vault.is_writable() || !vault.supports_files() {
        return;
    }
    // Looks the vault up each time it starts rather than keeping one: see
    // `calendar_refresh::ensure_task` for why a vault held by a factory the
    // supervisor keeps for good would be wrong.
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

/// The supervised loop: a pass [`FIRST`] after it starts, then every
/// [`EVERY`], and sooner after a [`wake`]. Returns when `stop` turns `true`.
async fn run(svc: Arc<Service>, vault: Arc<Vault>, mut stop: watch::Receiver<bool>) -> TaskResult {
    let wake = svc.state.documents_wake.clone();
    let mut pass_at = Instant::now() + FIRST;
    let mut swept: Option<Instant> = None;
    loop {
        if *stop.borrow() {
            return Ok(Outcome::Done);
        }
        tokio::select! {
            stopping = stop.changed() => {
                if stopping.is_err() {
                    return Ok(Outcome::Done);
                }
            }
            () = wake.notified() => {
                pass_at = pass_at.min(Instant::now() + SOON);
            }
            () = tokio::time::sleep_until(pass_at) => {
                if !vault.is_unlocked() {
                    pass_at = Instant::now() + EVERY;
                    continue;
                }
                let sweep = swept.is_none_or(|at| at.elapsed() >= SWEEP_EVERY);
                let ended = pass(&svc, &vault, &stop, sweep).await;
                // The interval is counted from when a pass ends, not from when
                // it began: one that took twenty minutes is not owed another
                // at once.
                pass_at = Instant::now() + EVERY;
                match ended {
                    End::Done { swept: true } => swept = Some(Instant::now()),
                    End::Done { swept: false } | End::Stopped => {}
                    // What the pass found out was cleared from under it: begin
                    // again rather than wait out the interval.
                    End::Again => pass_at = Instant::now() + SOON,
                    End::Busy => pass_at = Instant::now() + WRITER_RETRY,
                }
            }
        }
    }
}

/// How a pass ended.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// All of it done; `swept` says whether the cache was swept too.
    Done { swept: bool },
    /// The vault locked, or the task was told to stop.
    Stopped,
    /// The index was cleared while the pass ran.
    Again,
    /// The index's writer is held by another handle for now.
    Busy,
}

/// What a pass is going to do, worked out before it starts.
#[derive(Default)]
struct Plan {
    /// Documents to read into the index: new, or changed since they were.
    work: Vec<FileEntry>,
    /// Indexed files the settings no longer want.
    remove: Vec<FileId>,
    /// The cache's names for every document the catalog holds, whatever its
    /// state: what a sweep spares.
    names: HashSet<String>,
    /// The folder is not there: nothing is compared with it.
    unavailable: bool,
    /// Indexing is switched off.
    off: bool,
    /// Recordings, films and pictures the index wants and has no complete
    /// kept words for, to be asked of the queue, newest first.
    asks: Vec<FileEntry>,
    /// The content hashes of every recording, film and picture the catalog
    /// holds, whatever its state: what a sweep of the kept texts spares.
    hashes: HashSet<String>,
    /// The ones the settings index: for the counts of what is read.
    media: Vec<(FileId, DocFormat, String)>,
}

/// Marks a pass as running for as long as it lives, and says so no longer
/// however it ends.
struct Running<'a>(&'a DocumentsState);

impl<'a> Running<'a> {
    fn begin(state: &'a DocumentsState) -> Self {
        state.progress().running = true;
        Running(state)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        let mut progress = self.0.progress();
        progress.running = false;
        // Whatever this pass had left is worked out afresh by the next.
        progress.pending = 0;
    }
}

/// What came of one document.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Indexed,
    /// Could not be read, and will not be tried again as it is.
    Failed,
    /// Left for the next pass: unreachable, or not wanted after all.
    Skipped,
    /// The vault locked.
    Locked,
}

/// One pass: see the module docs. Returns how it ended.
async fn pass(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    stop: &watch::Receiver<bool>,
    sweep: bool,
) -> End {
    // Opening the documents' state opens the index and the cache: disk work,
    // off the runtime's threads like everything else here that touches either.
    let opening = svc.clone();
    let Ok(state) = blocking(move || opening.documents()).await else { return End::Stopped };
    if state.index().is_none() {
        // The index would not open at all: reading works, indexing does not.
        return End::Done { swept: false };
    }
    // An index this handle cannot write is not the same for ever: see
    // `DocIndex::ensure_writer`.
    let checking = state.clone();
    let writable =
        blocking(move || Ok(checking.index().is_some_and(|index| index.ensure_writer()))).await;
    if !writable.unwrap_or(false) {
        return End::Busy;
    }
    let _running = Running::begin(&state);
    let epoch = state.epoch();

    let planning = (state.clone(), vault.clone());
    let planning = (svc.clone(), planning.0, planning.1);
    let plan = match blocking(move || Ok(plan(&planning.0, &planning.1, &planning.2)?)).await {
        Ok(plan) => plan,
        Err(e) => {
            tracing::debug!(error = %e, "documents: could not plan an indexing pass");
            return End::Done { swept: false };
        }
    };
    if plan.off || plan.unavailable {
        return End::Done { swept: false };
    }
    state.progress().pending = (plan.work.len() + plan.remove.len()) as u64;

    let stopped = || *stop.borrow() || !crate::files::still_open(svc, vault);

    if !plan.remove.is_empty() {
        let (state, remove) = (state.clone(), plan.remove);
        let _ = blocking(move || {
            if let Some(index) = state.index() {
                for id in &remove {
                    if let Err(e) = index.remove(*id) {
                        tracing::debug!(error = %e, "documents: could not unindex a file");
                    }
                }
                if let Err(e) = index.commit() {
                    tracing::warn!(error = %e, "documents: could not commit the index");
                }
            }
            let mut progress = state.progress();
            progress.pending = progress.pending.saturating_sub(remove.len() as u64);
            Ok(())
        })
        .await;
    }

    for (n, file) in plan.work.into_iter().enumerate() {
        if stopped() {
            return End::Stopped;
        }
        if state.epoch() != epoch {
            return End::Again;
        }
        let (state, vault, commit) = (state.clone(), vault.clone(), (n + 1) % COMMIT_EVERY == 0);
        match blocking(move || Ok(index_one(&state, &vault, &file, commit))).await {
            Ok(Step::Locked) | Err(_) => return End::Stopped,
            Ok(_) => {}
        }
        // A breath, and a chance for the lock to be heard.
        tokio::time::sleep(PAUSE).await;
    }
    if stopped() {
        return End::Stopped;
    }
    if state.epoch() != epoch {
        return End::Again;
    }

    let (finishing, names, hashes, media) = (state.clone(), plan.names, plan.hashes, plan.media);
    let done = blocking(move || {
        if let Some(index) = finishing.index() {
            if let Err(e) = index.commit() {
                tracing::warn!(error = %e, "documents: could not commit the index");
            }
            // Counted afresh, so the status is what the index says and not a
            // sum of what this pass thought it did.
            if let Ok(all) = index.indexed() {
                finishing.progress().indexed = Some(all.len() as u64);
                count_media(&finishing, &media, &all);
            }
        }
        if sweep {
            let removed = finishing.cache().sweep(&names);
            if removed > 0 {
                tracing::debug!(removed, "documents: swept the cache of documents nothing maps to");
            }
            let removed = finishing.kept().sweep(&hashes);
            if removed > 0 {
                tracing::debug!(removed, "documents: swept the kept texts nothing maps to");
            }
        }
        Ok(())
    })
    .await;
    if done.is_ok() {
        state.progress().last_pass = Some(svc.now());
    }
    End::Done { swept: sweep && done.is_ok() }
}

/// What the status says of recordings, films and pictures: how many of those
/// the settings index are in the index as they are now, and how many failed.
fn count_media(
    state: &DocumentsState,
    media: &[(FileId, DocFormat, String)],
    indexed: &HashMap<FileId, String>,
) {
    let mut counts = super::MediaCounts::default();
    let mut progress = state.progress();
    for (id, format, version) in media {
        if indexed.get(id) == Some(version) {
            match format {
                DocFormat::Image => counts.described += 1,
                _ => counts.transcribed += 1,
            }
        } else if progress.failed.contains_key(id) {
            counts.failed += 1;
        }
    }
    progress.media = counts;
}

/// Read one document and put it into the index; commit after it when
/// `commit`. Blocking.
fn index_one(state: &DocumentsState, vault: &Vault, file: &FileEntry, commit: bool) -> Step {
    let Some(index) = state.index() else { return Step::Skipped };
    let version = state.version_of(file);
    // Not kept in memory: a pass over a library would push out the book that
    // is open in the reader.
    let step = match state.load_as(vault, file, false) {
        // Listened to partway: indexed when it is all there, not before.
        Ok(text) if !crate::extract::is_final(&text) => Step::Skipped,
        Ok(text) => {
            let passages = passages_of(&text);
            match index.put(file.id, &version, &title_of(&text, file), &passages) {
                Ok(()) => {
                    state.progress().failed.remove(&file.id);
                    Step::Indexed
                }
                Err(e) => {
                    tracing::warn!(error = %e, "documents: could not index a document");
                    Step::Skipped
                }
            }
        }
        // Not listened to or looked at yet: the queue has it.
        Err(LoadError::NotYet(_)) => Step::Skipped,
        // The reader was not ready to look: not the file's fault.
        Err(LoadError::Unparsable(reason)) if super::parse::is_temporary(&reason) => Step::Skipped,
        Err(LoadError::Unparsable(reason)) => {
            // Nothing of an older version is left to be found.
            if let Err(e) = index.remove(file.id) {
                tracing::debug!(error = %e, "documents: could not take a file out of the index");
            }
            remember_failure(state, &version, &reason);
            state.progress().failed.insert(file.id, (version, reason));
            Step::Failed
        }
        Err(LoadError::Unreadable(Error::Locked)) => Step::Locked,
        Err(LoadError::Unreadable(e)) => {
            tracing::debug!(error = %e, file = %file.name, "documents: could not reach a document");
            Step::Skipped
        }
        // The catalog changed under the pass: the next one will not want it.
        Err(LoadError::Refused(_)) => Step::Skipped,
    };
    {
        let mut progress = state.progress();
        progress.pending = progress.pending.saturating_sub(1);
    }
    if commit && let Err(e) = index.commit() {
        tracing::warn!(error = %e, "documents: could not commit the index");
    }
    step
}

/// The cache's name for the record that the file at `version` could not be
/// read. A keyed hash like every name there, from a string no file's identity
/// looks like.
fn failure_name(state: &DocumentsState, version: &str) -> String {
    state.cache().name(&format!("unreadable:{version}"))
}

/// Keep, sealed in the cache, that the file at `version` could not be read,
/// so that a restart does not try it again. The entry is a document with no
/// text whose warnings say why and in which epoch of the state it was
/// recorded.
fn remember_failure(state: &DocumentsState, version: &str, reason: &str) {
    let record = DocText {
        media: None,
        version: DOC_TEXT_VERSION,
        format: DocFormat::Text,
        pages: 0,
        meta: DocMeta::default(),
        sections: Vec::new(),
        chapters: Vec::new(),
        blocks: Vec::new(),
        warnings: vec![reason.to_string(), state.epoch().to_string()],
    };
    if let Err(e) = state.cache().put(&failure_name(state, version), &record) {
        tracing::debug!(error = %e, "documents: could not keep that a file cannot be read");
    }
}

/// Why the file at `version` was recorded as unreadable by an earlier run, if
/// it was, and not before this epoch (a reindex asks for everything again).
fn recalled_failure(state: &DocumentsState, version: &str) -> Option<String> {
    let record = state.cache().get(&failure_name(state, version))?;
    let [reason, epoch] = record.warnings.as_slice() else { return None };
    (epoch.parse::<u64>().ok()? == state.epoch()).then(|| reason.clone())
}

/// Work out what a pass has to do. Blocking.
fn plan(svc: &Arc<Service>, state: &DocumentsState, vault: &Vault) -> CoreResult<Plan> {
    // A reindex that could not empty the index when it was asked to.
    state.apply_pending_clear();
    let settings = vault.files_settings()?;
    let Some(index) = state.index() else { return Ok(Plan::default()) };

    if !settings.index_documents {
        // Switched off: what is in the index goes, once, and the status says
        // there is nothing.
        if !index.indexed()?.is_empty() {
            index.clear()?;
        }
        let mut progress = state.progress();
        progress.indexed = Some(0);
        progress.pending = 0;
        progress.failed.clear();
        return Ok(Plan { off: true, ..Plan::default() });
    }
    if !vault.folder_state()?.is_available() {
        // A drive that is not mounted is not a folder with nothing in it.
        return Ok(Plan { unavailable: true, ..Plan::default() });
    }

    let indexed = index.indexed()?;
    let mut plan = Plan::default();
    let mut wanted: HashMap<FileId, String> = HashMap::new();
    let failed = state.progress().failed.clone();
    each_document(vault, |file| {
        let format = DocFormat::of_file(&file);
        if let Some(format) = format.filter(|f| f.is_media()) {
            plan_media(state, &settings, &indexed, &failed, &mut wanted, &mut plan, file, format);
            return;
        }
        let version = state.version_of(&file);
        plan.names.insert(version.clone());
        // What was recorded as unreadable is kept as long as its file's
        // version is, so the sweep must not take it.
        plan.names.insert(failure_name(state, &version));
        if !settings.indexes(&file) {
            return;
        }
        let current = indexed.get(&file.id) == Some(&version);
        let mut given_up = failed.get(&file.id).is_some_and(|(was, _)| *was == version);
        if !current
            && !given_up
            && let Some(reason) = recalled_failure(state, &version)
        {
            // Found unreadable by an earlier run.
            state.progress().failed.insert(file.id, (version.clone(), reason));
            given_up = true;
        }
        wanted.insert(file.id, version);
        if !current && !given_up {
            plan.work.push(file);
        }
    })?;
    plan.remove = indexed.keys().filter(|id| !wanted.contains_key(*id)).copied().collect();

    // Newest first, behind anything a person asked for.
    plan.asks.sort_by_key(|file| std::cmp::Reverse(file.added_at));
    for file in &plan.asks {
        crate::extract::queue::ask_file(svc, file, crate::extract::queue::Priority::Index, false);
    }

    let mut progress = state.progress();
    // A document that has changed or is no longer wanted is not given up on.
    progress.failed.retain(|id, failure| wanted.get(id) == Some(&failure.0));
    progress.indexed = Some((indexed.len() - plan.remove.len()) as u64);
    Ok(plan)
}

/// Sort one recording, film or picture into the plan: indexed as it is, to
/// be indexed (its kept words are all there), given up on (a kept failure),
/// or to be asked of the queue.
#[allow(clippy::too_many_arguments)]
fn plan_media(
    state: &DocumentsState,
    settings: &jatayu_core::files::FilesSettings,
    indexed: &HashMap<FileId, String>,
    failed: &std::collections::BTreeMap<FileId, (String, String)>,
    wanted: &mut HashMap<FileId, String>,
    plan: &mut Plan,
    file: FileEntry,
    format: DocFormat,
) {
    // Not read by the catalog yet: nothing to name its words by.
    if file.hash.is_empty() {
        return;
    }
    plan.hashes.insert(file.hash.clone());
    if !settings.indexes(&file) {
        return;
    }
    let version = state.version_of(&file);
    plan.media.push((file.id, format, version.clone()));
    if indexed.get(&file.id) == Some(&version) {
        // Music indexed by its tags, since asked to be transcribed too.
        if settings.transcribe_music
            && version.ends_with(":tags")
            && state.kept().failure(&file.hash).is_none()
        {
            plan.asks.push(file.clone());
        }
        wanted.insert(file.id, version);
        return;
    }
    // An older version of this file is in the index. Until the new one has
    // words to put there, the old words would answer for it, so the file is
    // not wanted and the sweep takes the old entry out.
    let older = indexed.contains_key(&file.id);
    let want = |wanted: &mut HashMap<FileId, String>, version: &String| {
        if !older {
            wanted.insert(file.id, version.clone());
        }
    };
    if failed.get(&file.id).is_some_and(|(was, _)| *was == version) {
        want(wanted, &version);
        return;
    }
    if let Some(reason) = state.kept().failure(&file.hash) {
        want(wanted, &version);
        state.progress().failed.insert(file.id, (version, reason));
        return;
    }
    match state.kept().get(&file.hash) {
        Some(text)
            if crate::extract::is_final(&text)
                && !(settings.transcribe_music && super::read_by_tags(&text)) =>
        {
            wanted.insert(file.id, version);
            plan.work.push(file);
        }
        // Music read by its tags, with "Music too" on since: the tags are
        // indexed now, and the queue is asked for the words as well.
        Some(text) if crate::extract::is_final(&text) => {
            wanted.insert(file.id, version);
            plan.work.push(file.clone());
            plan.asks.push(file);
        }
        _ => {
            want(wanted, &version);
            plan.asks.push(file);
        }
    }
}

/// Every document of the catalog -- any state, any storage, Health's left
/// out -- one at a time.
fn each_document(vault: &Vault, mut each: impl FnMut(FileEntry)) -> CoreResult<()> {
    let mut offset = 0;
    loop {
        let page = vault.files(&FileQuery {
            filter: FileFilter {
                kinds: vec![FileKind::Document, FileKind::Audio, FileKind::Video, FileKind::Image],
                status: StatusFilter::All,
                exclude_origins: vec![FileOrigin::Health],
                include_hidden: true,
                sort: FileSort::Added,
                limit: Some(CATALOG_PAGE),
                offset,
                ..FileFilter::default()
            },
            ..FileQuery::default()
        })?;
        let got = page.files.len();
        let documents = page.files.into_iter().filter(|file| DocFormat::of_file(file).is_some());
        documents.for_each(&mut each);
        if got < CATALOG_PAGE as usize {
            return Ok(());
        }
        offset += CATALOG_PAGE;
    }
}

/// The words a title search finds a document by: its own title and authors,
/// and the name of its file when that says something else -- a PDF's own
/// title is often "Microsoft Word - draft3", and its file's name is what
/// somebody remembers it by.
pub(crate) fn title_of(text: &DocText, file: &FileEntry) -> String {
    let stem = file.name.rsplit_once('.').map_or(file.name.as_str(), |(stem, _)| stem).trim();
    let own = text.meta.title.trim();
    let authors =
        text.meta.authors.iter().map(|a| a.trim()).filter(|a| !a.is_empty()).collect::<Vec<_>>();
    let mut parts: Vec<String> = Vec::new();
    parts.push(if own.is_empty() { stem.to_string() } else { own.to_string() });
    if !authors.is_empty() {
        parts.push(authors.join(", "));
    }
    if !own.is_empty() && !stem.is_empty() && !own.eq_ignore_ascii_case(stem) {
        parts.push(stem.to_string());
    }
    parts.join(" \u{2014} ")
}

/// A passage being made up.
struct Open {
    block: u32,
    page: u32,
    section: String,
    text: String,
    chars: usize,
    at_ms: Option<u64>,
}

/// A document as the passages the index holds: consecutive blocks of the
/// same section up to about [`PASSAGE_CHARS`], never across a section's start,
/// each carrying its first block's index and page and the innermost section's
/// title.
///
/// A block with no words (a picture with no description, a break between
/// scenes) is skipped. One longer than [`OVERSIZE_CHARS`] is cut into
/// passages of its own, which all name that block. A heading starts a
/// passage, so a search for a chapter's name lands on the chapter's start.
pub(crate) fn passages_of(doc: &DocText) -> Vec<Passage> {
    let starts: HashSet<usize> = doc.sections.iter().map(|s| s.block as usize).collect();
    let title_of_section = |section: Option<u32>| -> String {
        section
            .and_then(|at| doc.sections.get(at as usize))
            .map(|s| s.title.trim().to_string())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    let mut open: Option<Open> = None;
    let close = |open: &mut Option<Open>, out: &mut Vec<Passage>| {
        if let Some(done) = open.take() {
            out.push(Passage {
                block: done.block,
                page: done.page,
                section: done.section,
                text: done.text,
                at_ms: done.at_ms,
            });
        }
    };
    let mut current_section: Option<Option<u32>> = None;
    for (at, block) in doc.blocks.iter().enumerate() {
        let words = block.text.trim();
        if words.is_empty() {
            continue;
        }
        let first = u32::try_from(at).unwrap_or(u32::MAX);
        // A section's start closes the passage before it; so does the
        // innermost section changing, for a document whose parser left the
        // starts out.
        if starts.contains(&at) || current_section.is_some_and(|had| had != block.section) {
            close(&mut open, &mut out);
        }
        current_section = Some(block.section);
        let section = title_of_section(block.section);
        let chars = words.chars().count();
        if chars > OVERSIZE_CHARS {
            close(&mut open, &mut out);
            for piece in pieces_of(words, PASSAGE_CHARS) {
                out.push(Passage {
                    block: first,
                    page: block.page,
                    section: section.clone(),
                    text: piece,
                    at_ms: block.at_ms,
                });
            }
            continue;
        }
        match open.as_mut() {
            Some(passage) if passage.chars + 1 + chars <= PASSAGE_CHARS => {
                passage.text.push('\n');
                passage.text.push_str(words);
                passage.chars += 1 + chars;
            }
            _ => {
                close(&mut open, &mut out);
                open = Some(Open {
                    block: first,
                    page: block.page,
                    section,
                    text: words.to_string(),
                    chars,
                    at_ms: block.at_ms,
                });
            }
        }
    }
    close(&mut open, &mut out);
    out
}

/// `text` cut into pieces of at most `max` characters, between words where
/// there is a space to cut at and anywhere where there is not (a long run of
/// characters with no space in it).
fn pieces_of(text: &str, max: usize) -> Vec<String> {
    /// Finish the piece being made, if it has anything in it.
    fn finish(pieces: &mut Vec<String>, piece: &mut String, chars: &mut usize) {
        if !piece.is_empty() {
            pieces.push(std::mem::take(piece));
            *chars = 0;
        }
    }
    let mut pieces = Vec::new();
    let (mut piece, mut chars) = (String::new(), 0);
    for word in text.split_whitespace() {
        let (mut word, mut length) = (word, word.chars().count());
        while length > max {
            // One word longer than a passage: cut it where it must be.
            finish(&mut pieces, &mut piece, &mut chars);
            let cut = word.char_indices().nth(max).map_or(word.len(), |(at, _)| at);
            pieces.push(word[..cut].to_string());
            word = &word[cut..];
            length -= max;
        }
        if chars > 0 && chars + 1 + length > max {
            finish(&mut pieces, &mut piece, &mut chars);
        }
        if chars > 0 {
            piece.push(' ');
            chars += 1;
        }
        piece.push_str(word);
        chars += length;
    }
    finish(&mut pieces, &mut piece, &mut chars);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::cache::DocCache;
    use jatayu_core::VaultConfig;
    use jatayu_core::documents::{DocBlock, DocBlockKind, DocSection};
    use jatayu_core::files::ImportOptions;
    use jatayu_docindex::DocIndex;

    fn block(at_page: u32, section: Option<u32>, text: &str) -> DocBlock {
        DocBlock { page: at_page, section, text: text.into(), ..DocBlock::default() }
    }

    fn heading(page: u32, section: Option<u32>, text: &str) -> DocBlock {
        DocBlock { kind: DocBlockKind::Heading, level: 1, ..block(page, section, text) }
    }

    fn section(title: &str, at_block: u32) -> DocSection {
        DocSection {
            at_ms: None,
            title: title.into(),
            level: 1,
            page: 1,
            block: at_block,
            parent: None,
        }
    }

    // ---- passages ------------------------------------------------------------

    #[test]
    fn short_blocks_of_a_section_share_a_passage_and_a_section_start_opens_a_new_one() {
        let mut doc = DocText::new(DocFormat::Epub);
        doc.sections = vec![section("Arrival", 0), section("The Orchard", 3)];
        doc.blocks = vec![
            heading(1, Some(0), "Arrival"),
            block(1, Some(0), "Mortimer came down the hill."),
            block(2, Some(0), "The inn was shut."),
            heading(2, Some(1), "The Orchard"),
            block(3, Some(1), "In the orchard he found it."),
        ];
        let passages = passages_of(&doc);
        assert_eq!(passages.len(), 2, "{passages:?}");
        assert_eq!(
            (passages[0].block, passages[0].page, passages[0].section.as_str()),
            (0, 1, "Arrival")
        );
        assert_eq!(passages[0].text, "Arrival\nMortimer came down the hill.\nThe inn was shut.");
        assert_eq!(
            (passages[1].block, passages[1].page, passages[1].section.as_str()),
            (3, 2, "The Orchard")
        );
        assert_eq!(passages[1].text, "The Orchard\nIn the orchard he found it.");
    }

    #[test]
    fn a_section_start_closes_a_passage_even_where_the_blocks_do_not_name_their_sections() {
        let mut doc = DocText::new(DocFormat::Pdf);
        doc.sections = vec![section("One", 0), section("Two", 2)];
        doc.blocks =
            vec![block(1, None, "first"), block(1, None, "second"), block(2, None, "third")];
        let passages = passages_of(&doc);
        assert_eq!(passages.iter().map(|p| p.block).collect::<Vec<_>>(), vec![0, 2]);
        assert_eq!(passages[0].text, "first\nsecond");
        // Not told which section the blocks are in: no title, but still apart.
        assert!(passages.iter().all(|p| p.section.is_empty()));
    }

    #[test]
    fn a_passage_is_closed_when_the_next_block_would_make_it_too_long() {
        let mut doc = DocText::new(DocFormat::Text);
        let paragraph = "word ".repeat(100); // 499 characters once trimmed
        doc.blocks = vec![
            block(1, None, &paragraph),
            block(1, None, &paragraph),
            block(1, None, &paragraph),
        ];
        let passages = passages_of(&doc);
        assert_eq!(passages.len(), 2, "two fit in one, the third starts another");
        assert_eq!((passages[0].block, passages[1].block), (0, 2));
        assert!(passages.iter().all(|p| p.text.chars().count() <= PASSAGE_CHARS));
    }

    #[test]
    fn blocks_with_no_words_are_skipped_and_a_huge_block_is_cut_at_the_same_address() {
        let mut doc = DocText::new(DocFormat::Text);
        doc.blocks = vec![
            DocBlock { kind: DocBlockKind::Image, src: "a.png".into(), ..block(1, None, "") },
            DocBlock { kind: DocBlockKind::Rule, ..block(1, None, "  ") },
            block(1, None, "before"),
            block(2, None, &"long ".repeat(2_000)),
            block(3, None, "after"),
        ];
        let passages = passages_of(&doc);
        // "before", then the long block alone in several, then "after".
        assert_eq!(passages[0].text, "before");
        assert_eq!(passages[0].block, 2, "the address is the block's, empty ones counted");
        let long: Vec<_> = passages.iter().filter(|p| p.block == 3).collect();
        assert!(long.len() >= 8, "{}", long.len());
        assert!(long.iter().all(|p| p.page == 2 && p.text.chars().count() <= PASSAGE_CHARS));
        assert_eq!(long.iter().map(|p| p.text.split(' ').count()).sum::<usize>(), 2_000);
        let last = passages.last().unwrap();
        assert_eq!((last.block, last.text.as_str()), (4, "after"));
        assert!(passages.iter().all(|p| !p.text.trim().is_empty()));
    }

    #[test]
    fn a_word_longer_than_a_passage_is_cut_where_it_must_be() {
        let pieces = pieces_of(&"x".repeat(2_500), 1_000);
        let lengths =
            |pieces: &[String]| pieces.iter().map(|p| p.chars().count()).collect::<Vec<_>>();
        assert_eq!(lengths(&pieces), [1_000, 1_000, 500]);
        // Between words where it can be.
        let pieces = pieces_of("aaa bbb ccc ddd", 7);
        assert_eq!(pieces, ["aaa bbb", "ccc ddd"]);
        assert!(pieces_of("   ", 10).is_empty());
        // Cut on characters, not bytes.
        let pieces = pieces_of(&"\u{e9}".repeat(25), 10);
        assert_eq!(lengths(&pieces), [10, 10, 5]);
    }

    #[test]
    fn a_document_with_no_text_has_no_passages() {
        assert!(passages_of(&DocText::new(DocFormat::Pdf)).is_empty());
    }

    #[test]
    fn a_title_is_the_documents_own_with_its_authors_and_the_name_it_is_filed_under() {
        let (_home, _folder, _svc, vault) = with_folder();
        let file = plain(&vault, "dune_herbert_2011.epub", b"x");
        let mut text = DocText::new(DocFormat::Epub);
        // Nothing said: the file's name without its extension.
        assert_eq!(title_of(&text, &file), "dune_herbert_2011");
        text.meta.title = "Dune".into();
        text.meta.authors = vec!["Frank Herbert".into(), " ".into()];
        let full = "Dune \u{2014} Frank Herbert \u{2014} dune_herbert_2011";
        assert_eq!(title_of(&text, &file), full);
        // The name is not said twice.
        text.meta.title = "DUNE_HERBERT_2011".into();
        text.meta.authors.clear();
        assert_eq!(title_of(&text, &file), "DUNE_HERBERT_2011");
    }

    // ---- planning and passes ---------------------------------------------------

    fn open(home: &std::path::Path) -> (Arc<Service>, Arc<Vault>) {
        let config = VaultConfig { password: None, ..Default::default() };
        let vault = jatayu_vault::create(home, config).unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        (svc, vault)
    }

    fn with_folder() -> (tempfile::TempDir, tempfile::TempDir, Arc<Service>, Arc<Vault>) {
        let (home, folder) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (svc, vault) = open(home.path());
        vault.set_up_files_folder(Some(folder.path())).unwrap();
        (home, folder, svc, vault)
    }

    fn plain(vault: &Vault, name: &str, bytes: &[u8]) -> FileEntry {
        vault.import_bytes(bytes, name, &ImportOptions::new(FileOrigin::Files)).unwrap()
    }

    /// A pass over `vault`, as the task would run one, to its end.
    async fn run_pass(svc: &Arc<Service>, vault: &Arc<Vault>) -> End {
        let (_keep, stop) = watch::channel(false);
        pass(svc, vault, &stop, true).await
    }

    fn hits(state: &DocumentsState, vault: &Vault, query: &str) -> Vec<FileId> {
        let search = jatayu_core::documents::DocSearch {
            text: query.into(),
            limit: 20,
            ..Default::default()
        };
        let mut files: Vec<FileId> = Vec::new();
        for hit in state.search(vault, &search).unwrap().hits {
            // A title and a passage can both match: one file, once.
            if !files.contains(&hit.file) {
                files.push(hit.file);
            }
        }
        files
    }

    #[tokio::test]
    async fn a_pass_indexes_what_is_new_and_changed_and_forgets_what_is_gone() {
        let (_home, folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let (dune, kite) = (
            plain(&vault, "dune.txt", b"The spice must flow on Arrakis."),
            plain(&vault, "kite.md", b"# Kites\n\nThe kite rose over the hills."),
        );
        plain(&vault, "photo.png", b"\x89PNG\r\n\x1a\n not a document");

        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        let indexed = state.index().unwrap().indexed().unwrap();
        assert_eq!(indexed.len(), 2, "the picture is not a document: {indexed:?}");
        assert_eq!(indexed.get(&dune.id), Some(&state.version_of(&dune)));
        assert_eq!(hits(&state, &vault, "arrakis"), vec![dune.id]);
        assert_eq!(hits(&state, &vault, "kite"), vec![kite.id]);

        let status = state.status(&vault);
        assert_eq!((status.enabled, status.indexed, status.pending), (true, 2, 0));
        assert!(!status.running && status.last_pass.is_some() && status.failed.is_empty());

        // Nothing changed: nothing is read again.
        let before = state.cache().len();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert_eq!(state.cache().len(), before);

        // Changed on disk and found by the reconciler: its new words, not its old.
        std::fs::write(folder.path().join("dune.txt"), b"Sandworms under Arrakeen sand.").unwrap();
        crate::files::task::scan_now(&svc, &vault);
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert!(hits(&state, &vault, "arrakis").is_empty());
        assert_eq!(hits(&state, &vault, "sandworms"), vec![dune.id]);

        // Trashed: out of the index at the next pass.
        vault.trash_files(&[kite.id]).unwrap();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert!(hits(&state, &vault, "kite").is_empty());
        let indexed = state.index().unwrap().indexed().unwrap();
        assert_eq!(indexed.keys().copied().collect::<Vec<_>>(), vec![dune.id]);
    }

    #[tokio::test]
    async fn only_the_chosen_folders_are_indexed_and_choosing_again_changes_the_index() {
        let (_home, folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        for dir in ["Books", "Receipts"] {
            std::fs::create_dir(folder.path().join(dir)).unwrap();
        }
        let write = |path: &str, words: &[u8]| std::fs::write(folder.path().join(path), words);
        write("Books/novel.txt", b"A novel about a lighthouse.").unwrap();
        write("Receipts/till.txt", b"A till receipt for a lighthouse.").unwrap();
        crate::files::task::scan_now(&svc, &vault);

        let mut settings = vault.files_settings().unwrap();
        settings.index_folders = vec!["Books".into()];
        vault.save_files_settings(&settings).unwrap();
        run_pass(&svc, &vault).await;
        assert_eq!(hits(&state, &vault, "lighthouse").len(), 1);

        // Both chosen, one skipped.
        settings.index_folders = vec!["Books".into(), "Receipts".into()];
        settings.skip_folders = vec!["Books".into()];
        vault.save_files_settings(&settings).unwrap();
        run_pass(&svc, &vault).await;
        let found = hits(&state, &vault, "lighthouse");
        assert_eq!(found.len(), 1);
        let till = vault.file(found[0]).unwrap();
        assert_eq!(till.path(), Some("Receipts/till.txt"));
    }

    #[tokio::test]
    async fn switched_off_the_index_is_emptied_once_and_left_empty() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        plain(&vault, "notes.txt", b"some words to find");
        run_pass(&svc, &vault).await;
        assert_eq!(state.index().unwrap().indexed().unwrap().len(), 1);

        let mut settings = vault.files_settings().unwrap();
        settings.index_documents = false;
        vault.save_files_settings(&settings).unwrap();
        run_pass(&svc, &vault).await;
        assert!(state.index().unwrap().indexed().unwrap().is_empty());
        let status = state.status(&vault);
        assert_eq!((status.enabled, status.indexed), (false, 0));

        // On again: filled again.
        settings.index_documents = true;
        vault.save_files_settings(&settings).unwrap();
        run_pass(&svc, &vault).await;
        assert_eq!(state.index().unwrap().indexed().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_listed_once_and_not_tried_again_until_it_changes() {
        let (_home, folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        // A "PDF" that is not one.
        let bad = plain(&vault, "broken.pdf", b"this is not a pdf at all");
        let good = plain(&vault, "fine.txt", b"readable words");

        run_pass(&svc, &vault).await;
        let status = state.status(&vault);
        assert_eq!(status.failed.len(), 1, "{:?}", status.failed);
        assert_eq!(status.failed[0].file, bad.id);
        assert!(status.failed[0].reason.contains("broken.pdf"), "{}", status.failed[0].reason);
        let indexed = state.index().unwrap().indexed().unwrap();
        assert_eq!(indexed.keys().copied().collect::<Vec<_>>(), vec![good.id]);

        // The same version again: the plan has no work for it.
        let planned = plan(&svc, &state, &vault).unwrap();
        assert!(planned.work.iter().all(|f| f.id != bad.id));
        assert!(planned.work.is_empty());

        // New contents: tried again (and fails again, for a new reason to give).
        let changed = b"still not a pdf, but different";
        std::fs::write(folder.path().join("broken.pdf"), changed).unwrap();
        crate::files::task::scan_now(&svc, &vault);
        let planned = plan(&svc, &state, &vault).unwrap();
        assert_eq!(planned.work.iter().map(|f| f.id).collect::<Vec<_>>(), vec![bad.id]);

        // A reindex forgets what failed, and asks for everything.
        state.reindex();
        assert!(state.status(&vault).failed.is_empty());
        let planned = plan(&svc, &state, &vault).unwrap();
        assert_eq!(planned.work.len(), 2);
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_not_tried_again_after_a_restart_either() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let bad = plain(&vault, "broken.pdf", b"this is not a pdf at all");
        run_pass(&svc, &vault).await;
        assert_eq!(state.status(&vault).failed.len(), 1);

        // A restart: what was in memory is gone.
        state.progress().failed.clear();
        let planned = plan(&svc, &state, &vault).unwrap();
        assert!(planned.work.is_empty(), "the sealed record says it was tried");
        let status = state.status(&vault);
        assert_eq!(status.failed.len(), 1);
        assert_eq!(status.failed[0].file, bad.id);
        assert!(
            planned.names.contains(&failure_name(&state, &state.version_of(&bad))),
            "the sweep keeps the record as long as the file's version"
        );

        // A reindex asks for everything again, the record notwithstanding.
        state.reindex();
        assert_eq!(plan(&svc, &state, &vault).unwrap().work.len(), 1);
    }

    #[tokio::test]
    async fn a_pass_that_is_told_to_stop_stops_between_documents_and_keeps_what_it_did() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        plain(&vault, "a.txt", b"alpha words");
        plain(&vault, "b.txt", b"beta words");
        let (tx, stop) = watch::channel(true);
        assert_eq!(pass(&svc, &vault, &stop, false).await, End::Stopped);
        assert!(!state.status(&vault).running, "no longer running once it has stopped");
        drop(tx);
    }

    #[tokio::test]
    async fn a_pass_that_cannot_take_the_writer_waits_and_gets_it_when_the_other_has_gone() {
        let (_home, _folder, svc, vault) = with_folder();
        // The last session's handle, still alive when this session opens its own.
        let cache = DocCache::open(&vault).unwrap();
        let old = DocIndex::open(cache.index_dir(), cache.index_cipher(), 1 << 20).unwrap();
        let state = svc.documents().unwrap();
        assert!(!state.index().unwrap().can_write());
        let file = plain(&vault, "notes.txt", b"some words to find");

        assert_eq!(run_pass(&svc, &vault).await, End::Busy);
        assert!(hits(&state, &vault, "words").is_empty());
        assert!(!state.status(&vault).running);

        // It is let go of: the next pass has the writer and does the work.
        drop(old);
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert_eq!(hits(&state, &vault, "words"), vec![file.id]);
    }

    #[tokio::test]
    async fn a_reindex_that_could_not_empty_the_index_is_done_by_the_pass_that_gets_the_writer() {
        let (_home, _folder, svc, vault) = with_folder();
        let cache = DocCache::open(&vault).unwrap();
        let old = DocIndex::open(cache.index_dir(), cache.index_cipher(), 1 << 20).unwrap();
        let state = svc.documents().unwrap();
        let file = plain(&vault, "notes.txt", b"some words to find");
        // Indexed at its current version, but with nothing in it to find.
        old.put(file.id, &state.version_of(&file), "notes", &[]).unwrap();
        old.commit().unwrap();

        state.reindex();
        drop(old);
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert_eq!(hits(&state, &vault, "words"), vec![file.id], "emptied, then read again");
    }

    // ---- recordings, films and pictures -----------------------------------------

    /// A transcript as a listener would leave it: one paragraph said ninety
    /// seconds in.
    fn transcript(words: &str, complete: bool) -> DocText {
        let mut text = DocText::new(DocFormat::Audio);
        text.blocks.push(DocBlock {
            text: words.into(),
            at_ms: Some(90_000),
            ..DocBlock::default()
        });
        text.media = Some(jatayu_core::documents::MediaFacts { complete, ..Default::default() });
        text
    }

    #[tokio::test]
    async fn a_pass_indexes_a_kept_transcript_with_its_time_and_asks_for_what_has_none() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let heard = plain(&vault, "talk.mp3", b"the first sound");
        let unheard = plain(&vault, "later.mp3", b"the second sound");
        let partway = plain(&vault, "long.mp3", b"the third sound");
        let picture = plain(&vault, "view.png", b"\x89PNG\r\n\x1a\n a picture");
        assert!(!heard.hash.is_empty(), "the catalog hashes what it imports");
        state.kept().put(&heard.hash, &transcript("the quokka crossed the road", true)).unwrap();
        state.kept().put(&partway.hash, &transcript("a quokka again", false)).unwrap();

        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        let indexed = state.index().unwrap().indexed().unwrap();
        assert_eq!(indexed.get(&heard.id), Some(&state.version_of(&heard)));
        assert!(!indexed.contains_key(&unheard.id), "nothing to index until it is heard");
        assert!(!indexed.contains_key(&partway.id), "saved partway is not indexed");

        let search = jatayu_core::documents::DocSearch {
            text: "quokka".into(),
            limit: 20,
            ..Default::default()
        };
        let found = state.search(&vault, &search).unwrap().hits;
        assert!(found.iter().all(|hit| hit.file == heard.id), "{found:?}");
        assert!(found.iter().any(|hit| hit.at_ms == Some(90_000)), "{found:?}");

        // What has no words is in the queue, not counted as pending, and the
        // status says how many wait and how many are done.
        let status = crate::extract::queue::status(&svc, &vault);
        assert_eq!((status.transcribed, status.described), (1, 0));
        assert_eq!((status.waiting_recordings, status.waiting_pictures), (2, 1));
        for id in [unheard.id, partway.id, picture.id] {
            assert_eq!(
                crate::extract::queue::state_of(&svc, id).map(|s| s.0),
                Some(jatayu_core::documents::ContentsState::Waiting)
            );
        }
        assert_eq!(state.status(&vault).pending, 0);
    }

    #[tokio::test]
    async fn music_read_by_its_tags_is_indexed_and_asked_for_again_when_music_is_on() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let song = plain(&vault, "song.mp3", b"a song");
        let mut tags = transcript("Title: Waltzing Matilda", true);
        if let Some(media) = tags.media.as_mut() {
            media.kind = jatayu_core::documents::ContentKind::Music;
            // As `extract::media::transcribe::music_text` writes it.
            media.source = "The tags and lyrics in the file".into();
        }
        state.kept().put(&song.hash, &tags).unwrap();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        let indexed = state.index().unwrap().indexed().unwrap();
        assert_eq!(indexed.get(&song.id), Some(&state.version_of(&song)));
        assert!(crate::extract::queue::state_of(&svc, song.id).is_none(), "music is off");

        let mut settings = vault.files_settings().unwrap();
        settings.transcribe_music = true;
        vault.save_files_settings(&settings).unwrap();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert!(
            crate::extract::queue::state_of(&svc, song.id).is_some(),
            "tags are not the last word once music is on"
        );

        // Its words landing is a new version of what the index holds.
        let before = state.version_of(&song);
        let mut words = transcript("Once a jolly swagman", true);
        if let Some(media) = words.media.as_mut() {
            media.kind = jatayu_core::documents::ContentKind::Music;
            media.source = "Transcribed by Test".into();
        }
        state.kept().put(&song.hash, &words).unwrap();
        assert_ne!(state.version_of(&song), before);
    }

    #[tokio::test]
    async fn a_kept_failure_is_a_failure_and_is_not_asked_for_again() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let broken = plain(&vault, "broken.mp3", b"not sound at all");
        state.kept().remember_failure(&broken.hash, "It has no sound track.").unwrap();

        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        let status = state.status(&vault);
        assert_eq!(status.failed.len(), 1);
        assert_eq!(status.failed[0].reason, "It has no sound track.");
        assert_eq!(status.media.failed, 1);
        assert!(crate::extract::queue::state_of(&svc, broken.id).is_none());
    }

    #[tokio::test]
    async fn media_the_settings_do_not_index_are_not_asked_for_and_leave_the_index() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let talk = plain(&vault, "talk.mp3", b"some sound");
        state.kept().put(&talk.hash, &transcript("a wombat spoke", true)).unwrap();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert!(state.index().unwrap().indexed().unwrap().contains_key(&talk.id));

        let mut settings = vault.files_settings().unwrap();
        settings.transcribe_recordings = false;
        settings.describe_pictures = false;
        vault.save_files_settings(&settings).unwrap();
        assert_eq!(run_pass(&svc, &vault).await, End::Done { swept: true });
        assert!(!state.index().unwrap().indexed().unwrap().contains_key(&talk.id));
    }

    #[tokio::test]
    async fn a_recording_changed_in_place_leaves_its_old_words_until_new_ones_exist() {
        let (_home, _folder, svc, vault) = with_folder();
        let state = svc.documents().unwrap();
        let talk = plain(&vault, "talk.mp3", b"some sound");
        let settings = vault.files_settings().unwrap();
        let format = DocFormat::of_file(&talk).unwrap();
        let indexed = HashMap::from([(talk.id, "an older version".to_string())]);
        let failed = std::collections::BTreeMap::new();

        // The new version has no words yet: it is asked for, and not wanted,
        // so the sweep takes the old words out of the index.
        let mut wanted = HashMap::new();
        let mut plan = Plan::default();
        plan_media(
            &state,
            &settings,
            &indexed,
            &failed,
            &mut wanted,
            &mut plan,
            talk.clone(),
            format,
        );
        assert_eq!(plan.asks.len(), 1);
        assert!(!wanted.contains_key(&talk.id));

        // Once its words are all there it is indexed over the old ones.
        state.kept().put(&talk.hash, &transcript("a numbat spoke", true)).unwrap();
        let mut wanted = HashMap::new();
        let mut plan = Plan::default();
        plan_media(
            &state,
            &settings,
            &indexed,
            &failed,
            &mut wanted,
            &mut plan,
            talk.clone(),
            format,
        );
        assert_eq!(plan.work.len(), 1);
        assert!(wanted.contains_key(&talk.id));
    }
}
