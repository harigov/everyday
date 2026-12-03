//! The background pass: what is new in the folder, put on the shelves.
//!
//! # What a pass does
//!
//! It reads Files' settings and, when
//! [`catalogue_files`](jatayu_core::files::FilesSettings::catalogue_files) is
//! on, lists the catalog and keeps the files the rules look at
//! ([`considers`] and [`needs_look`]): newest first, and at most
//! [`PER_PASS`] of them. Each is read ([`look`]), settled ([`Catalogue::plan`]
//! with [`How::Found`]) and written ([`Catalogue::apply`]) in one blocking
//! call, so a book becomes an item on Books, a track joins its album and a
//! file with no shelf is marked as seen and not looked at again until its
//! contents change.
//!
//! One file at a time, each on the blocking pool, with a short breath between
//! them and a check that the vault has not locked: a folder of a few hundred
//! recordings is minutes of tag reading that must not hold up the lock, nor
//! the window the person is in. A pass that found more than [`PER_PASS`]
//! files to look at says so ([`PassReport::more`]) and the next comes soon,
//! not in five minutes.
//!
//! When something was made or added the library is told
//! ([`Kind::Item`]), so an open shelf reloads.
//!
//! # When
//!
//! Shortly after unlock, then every few minutes, and soon after something
//! says there is work, by [`wake`]: a pass of the files reconciler that found
//! the folder changed, a file added or moved by hand, and Files' settings
//! saved. The five minutes are the backstop for whatever does not ring, and
//! a pass with nothing to do costs one read of the catalog.
//!
//! # What goes wrong
//!
//! A locked vault, or the task told to stop, ends the pass where it is: what
//! was done is kept and the rest is left for the next. A file that could not
//! be *reached* (the folder is away, the disk is busy) is left unmarked and is
//! tried again half an hour later, so that files that cannot be reached do
//! not take the pass's places from those that can. Any other error on one file is logged and
//! the file marked as seen and found to be nothing, so that a damaged file is
//! not read again every five minutes for ever; it is looked at once more when
//! its contents change.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jatayu_core::Vault;
use jatayu_core::documents::DocFormat;
use jatayu_core::files::{
    FileEntry, FileFilter, FileKind, FileQuery, FileSort, FileUpdate, PropValue, StatusFilter,
    StorageKind,
};
use jatayu_core::id::FileId;
use jatayu_core::library::Kind as Shelf;
use jatayu_core::library::catalogue::{
    CATALOGUED_PROPERTY, Shelving, WORK_PROPERTY, considers, needs_look, seen_mark, shelf_for,
    wanted_shelf,
};
use tokio::sync::watch;
use tokio::time::Instant;

use super::file::{Catalogue, How};
use super::look::{LookFor, look};
use crate::documents::DocumentsState;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Change, Kind, Op};
use crate::service::{Service, blocking};
use crate::supervisor::{Outcome, TaskResult};

/// The supervised task's key.
pub const TASK_KEY: &str = "catalogue";

/// How long after the vault unlocks the first pass starts: after the files
/// reconciler's first, and after the documents' index has begun on what that
/// found.
const FIRST: Duration = Duration::from_secs(40);

/// How often a pass runs when nothing prompts one.
const EVERY: Duration = Duration::from_secs(5 * 60);

/// How long after a [`wake`] the pass it brings forward starts: long enough
/// for a burst of files arriving to be one pass here.
const SOON: Duration = Duration::from_secs(5);

/// The breath between one file and the next.
const PAUSE: Duration = Duration::from_millis(25);

/// How many files one pass looks at; the rest wait for the next.
const PER_PASS: usize = 300;

/// How long a file that could not be reached is left before it is tried
/// again: files left for later must not take the pass's places, one pass
/// after another, from the files that can be placed.
const RETRY_AFTER: Duration = Duration::from_secs(30 * 60);

/// How many catalog rows are read at a time.
const CATALOG_PAGE: u32 = 500;

/// What one pass came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PassReport {
    /// Files read.
    pub looked: u32,
    /// New items made.
    pub made: u32,
    /// Files added to the item of the work they are a part of.
    pub added: u32,
    /// Files an item already held.
    pub held: u32,
    /// Files that are nothing for a shelf, now marked as seen.
    pub nothing: u32,
    /// There were more to look at than one pass takes.
    pub more: bool,
}

/// Ask for a pass soon: the folder changed, a file was added by hand, or the
/// settings changed.
pub fn wake(svc: &Service) {
    svc.state.catalogue_wake.notify_one();
}

/// Start the pass if it is not already running. Idempotent. Only a process
/// holding the vault's write claim runs it, and only for a vault that keeps
/// a catalog and a library.
pub fn ensure_task(svc: &Arc<Service>, vault: &Arc<Vault>) {
    if !runs_on(vault) {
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
                Some(vault) if runs_on(&vault) => run(svc, vault, stop).await,
                _ => Ok(Outcome::Done),
            }
        })
    });
}

/// Whether `vault` is one this task may work on.
fn runs_on(vault: &Vault) -> bool {
    vault.is_writable() && vault.supports_files() && vault.supports_library()
}

/// One pass on the open vault now, whatever the timer says, and still only
/// when Files' settings have the catalogue on. What the tests and the
/// callers that want the shelves up to date before they go on use.
pub async fn pass_now(svc: &Arc<Service>) -> CommandResult<PassReport> {
    let vault = svc.require_unlocked()?;
    if !runs_on(&vault) {
        return Ok(PassReport::default());
    }
    Ok(pass(svc, &vault, None, &mut HashMap::new()).await)
}

/// The supervised loop: a pass [`FIRST`] after it starts, then every
/// [`EVERY`], and sooner after a [`wake`]. Returns when `stop` turns `true`.
async fn run(svc: Arc<Service>, vault: Arc<Vault>, mut stop: watch::Receiver<bool>) -> TaskResult {
    let wake = svc.state.catalogue_wake.clone();
    let mut pass_at = Instant::now() + FIRST;
    // Files left for later, and when they may be tried again.
    let mut left: HashMap<FileId, Instant> = HashMap::new();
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
                let report = pass(&svc, &vault, Some(&stop), &mut left).await;
                // The interval is counted from when a pass ends, not from when
                // it began; and one that left files over carries on soon.
                pass_at = Instant::now() + if report.more { SOON } else { EVERY };
            }
        }
    }
}

/// What a pass found to look at.
struct Candidates {
    files: Vec<FileEntry>,
    more: bool,
    /// A few placed files of each work that has any, by work key: how the
    /// catalogue tells a work whose item was deleted from one never made.
    placed: HashMap<String, Vec<FileId>>,
}

/// How many placed files are kept of a work.
const PLACED_PER_WORK: usize = 3;

/// What came of one file.
enum Step {
    /// An item was made for it.
    Made,
    /// It joined an item.
    Added,
    /// An item held it already.
    Held,
    /// It is nothing for a shelf.
    Nothing,
    /// Left for the next pass: it could not be reached.
    Left,
    /// The vault locked.
    Locked,
    /// Changed since it was listed -- the catalogue switched off, the file
    /// moved or trashed -- and so not for this pass to place.
    Skipped,
    /// The files folder went away: the pass ends, and nothing is marked.
    Away,
}

/// One pass: see the module docs. `left` is the files an earlier pass left
/// for later and when they may be tried again; those not yet due are skipped
/// before the pass's places are counted out.
async fn pass(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    stop: Option<&watch::Receiver<bool>>,
    left: &mut HashMap<FileId, Instant>,
) -> PassReport {
    let mut report = PassReport::default();
    let stopped = || stop.is_some_and(|s| *s.borrow()) || !crate::files::still_open(svc, vault);

    let now = Instant::now();
    left.retain(|_, again| *again > now);
    let waiting: HashSet<FileId> = left.keys().copied().collect();
    let listing = vault.clone();
    let candidates = match blocking(move || candidates(&listing, &waiting)).await {
        Ok(found) => found,
        Err(e) => {
            tracing::debug!(error = %e, "catalogue: could not list the files to look at");
            return report;
        }
    };
    report.more = candidates.more;
    if candidates.files.is_empty() {
        return report;
    }

    // The documents' state opens the index and the cache: disk work. Without
    // it a document is read as nothing, which places it by its name only.
    let opening = svc.clone();
    let documents = match blocking(move || opening.documents()).await {
        Ok(state) => Some(state),
        Err(e) => {
            tracing::debug!(error = %e, "catalogue: reading documents is not possible now");
            None
        }
    };
    let opening = vault.clone();
    let shelves = match blocking(move || Catalogue::open(&opening)).await {
        Ok(mut shelves) => {
            shelves.remember_placed(candidates.placed);
            Arc::new(Mutex::new(shelves))
        }
        Err(e) => {
            tracing::debug!(error = %e, "catalogue: could not read the shelves");
            return report;
        }
    };

    for file in candidates.files {
        if stopped() {
            break;
        }
        let (vault, documents, shelves) = (vault.clone(), documents.clone(), shelves.clone());
        let id = file.id;
        let step = blocking(move || Ok(one(&vault, documents.as_deref(), &shelves, &file))).await;
        if !matches!(step, Ok(Step::Skipped)) {
            report.looked += 1;
        }
        match step {
            Ok(Step::Made) => report.made += 1,
            Ok(Step::Added) => report.added += 1,
            Ok(Step::Held) => report.held += 1,
            Ok(Step::Nothing) => report.nothing += 1,
            Ok(Step::Left) => {
                left.insert(id, Instant::now() + RETRY_AFTER);
            }
            Ok(Step::Skipped) => {}
            Ok(Step::Locked | Step::Away) | Err(_) => break,
        }
        // A breath, and a chance for the lock to be heard.
        tokio::time::sleep(PAUSE).await;
    }

    if report.made > 0 {
        svc.events().changed(Change::new(Kind::Item, Op::Created));
    } else if report.added > 0 {
        svc.events().changed(Change::new(Kind::Item, Op::Updated));
    }
    if report.looked > 0 {
        tracing::debug!(?report, "catalogue: a pass");
    }
    report
}

/// The files a pass looks at: what the rules consider and have not seen,
/// newest first, at most [`PER_PASS`], leaving out `waiting`, the files left
/// for later that may not be tried yet. Blocking.
fn candidates(vault: &Vault, waiting: &HashSet<FileId>) -> CommandResult<Candidates> {
    let settings = vault.files_settings()?;
    // A folder that is away (a disk unplugged, a share off) reads as an error
    // on every file, which must not be taken for what is in them.
    if !settings.catalogue_files || !folder_is_there(vault) {
        return Ok(Candidates { files: Vec::new(), more: false, placed: HashMap::new() });
    }
    let kinds = vault.kinds()?;
    let mut placed: HashMap<String, Vec<FileId>> = HashMap::new();
    let mut files = Vec::new();
    let mut offset = 0;
    loop {
        // Only what can be a thing for a shelf, plain and there: a library of
        // photographs is not read page by page every five minutes for the
        // books among it. A book told by its name may be listed as either a
        // document or nothing in particular.
        let page = vault.files(&FileQuery {
            filter: FileFilter {
                kinds: vec![FileKind::Document, FileKind::Audio, FileKind::Video, FileKind::Other],
                status: StatusFilter::Present,
                storage: Some(StorageKind::Plain),
                stack_tops_only: true,
                sort: FileSort::Added,
                limit: Some(CATALOG_PAGE),
                offset,
                ..FileFilter::default()
            },
            ..FileQuery::default()
        })?;
        let got = page.files.len();
        for f in &page.files {
            if let Some(key) = placed_work(f) {
                let held = placed.entry(key).or_default();
                if held.len() < PLACED_PER_WORK {
                    held.push(f.id);
                }
            }
        }
        files.extend(page.files.into_iter().filter(|f| {
            !waiting.contains(&f.id)
                && considers(&settings, f)
                && (needs_look(f) || shelf_is_there_now(&kinds, f))
        }));
        if got < CATALOG_PAGE as usize {
            break;
        }
        offset += CATALOG_PAGE;
    }
    files.sort_by_key(|file| std::cmp::Reverse((file.added_at, file.modified_at)));
    let more = files.len() > PER_PASS;
    files.truncate(PER_PASS);
    Ok(Candidates { files, more, placed })
}

/// Whether the files folder can be read now.
fn folder_is_there(vault: &Vault) -> bool {
    vault.folder_state().is_ok_and(|state| state.is_available())
}

/// The work a file that was placed is a part of.
fn placed_work(file: &FileEntry) -> Option<String> {
    let Some(PropValue::Text(mark)) = file.properties.get(CATALOGUED_PROPERTY) else {
        return None;
    };
    if !mark.ends_with(":placed") {
        return None;
    }
    match file.properties.get(WORK_PROPERTY) {
        Some(PropValue::Text(key)) if !key.is_empty() => Some(key.clone()),
        _ => None,
    }
}

/// Whether `file` waits for a shelf the library has, and shows, now.
fn shelf_is_there_now(kinds: &[Shelf], file: &FileEntry) -> bool {
    wanted_shelf(file).is_some_and(|shelf| shelf_for(kinds, shelf).is_some_and(|k| k.visible))
}

/// Look at one file, settle it and write it; an error is dealt with here, as
/// the module docs say. Blocking.
fn one(
    vault: &Vault,
    documents: Option<&DocumentsState>,
    shelves: &Mutex<Catalogue>,
    file: &FileEntry,
) -> Step {
    // A PDF or an EPUB read without the documents' state would be judged by
    // its name alone and marked for good; it waits for a pass that can read
    // it.
    if documents.is_none()
        && matches!(DocFormat::of_file(file), Some(DocFormat::Pdf | DocFormat::Epub))
    {
        return Step::Left;
    }
    let done = || -> CommandResult<Step> {
        // What was true when the file was listed may not be now: a pass
        // already running must not shelve what has been switched off, moved
        // out of the folders that are read, or trashed since.
        if !folder_is_there(vault) {
            return Ok(Step::Away);
        }
        let settings = vault.files_settings()?;
        let fresh = match vault.file(file.id) {
            Ok(fresh) => fresh,
            Err(e) if e.code() == codes::NOT_FOUND => return Ok(Step::Skipped),
            Err(e) => return Err(e.into()),
        };
        if !considers(&settings, &fresh) || !(needs_look(&fresh) || wanted_shelf(&fresh).is_some())
        {
            return Ok(Step::Skipped);
        }
        let file = &fresh;
        let looked = look(vault, documents, file, LookFor::Pass)?;
        let mut shelves = shelves.lock().unwrap_or_else(|e| e.into_inner());
        let plan = shelves.plan(vault, looked, How::Found)?;
        Ok(match shelves.apply(vault, plan)? {
            None => Step::Nothing,
            Some(shelved) => match shelved.how {
                Shelving::Made => Step::Made,
                Shelving::Added => Step::Added,
                Shelving::Held => Step::Held,
            },
        })
    };
    match done() {
        Ok(step) => step,
        Err(e) if e.code == codes::LOCKED => Step::Locked,
        Err(e) if left_for_later(&e) => {
            tracing::debug!(error = %e, file = %file.name, "catalogue: could not reach a file");
            Step::Left
        }
        Err(e) => {
            tracing::debug!(error = %e, file = %file.name, "catalogue: could not place a file");
            let mark = FileUpdate {
                properties: BTreeMap::from([(
                    CATALOGUED_PROPERTY.to_string(),
                    Some(seen_mark(false, file)),
                )]),
                ..FileUpdate::default()
            };
            match vault.update_files(&[file.id], &mark) {
                Ok(_) => Step::Nothing,
                Err(e) if e.code() == codes::LOCKED => Step::Locked,
                Err(_) => Step::Left,
            }
        }
    }
}

/// Whether `error` is the file or the vault being out of reach for now --
/// not there, a busy disk or database, a folder that is away -- which the
/// next pass may find otherwise, and not something wrong with what is in it,
/// which would mark a good file as nothing for good.
fn left_for_later(error: &CommandError) -> bool {
    [codes::NOT_FOUND, codes::IO, codes::BACKEND, codes::BUSY, codes::INTERNAL, codes::UNREACHABLE]
        .contains(&error.code.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::files::{FileOrigin, ImportOptions};

    #[test]
    fn only_a_file_out_of_reach_is_left_for_later() {
        for code in [
            codes::NOT_FOUND,
            codes::IO,
            codes::BACKEND,
            codes::BUSY,
            codes::INTERNAL,
            codes::UNREACHABLE,
        ] {
            assert!(left_for_later(&CommandError::new(code, "no")), "{code}");
        }
        for code in [codes::INVALID, codes::UNREADABLE, codes::UNSUPPORTED] {
            assert!(!left_for_later(&CommandError::new(code, "no")), "{code}");
        }
    }

    #[test]
    fn files_left_for_later_do_not_take_the_places_of_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig { password: None, ..Default::default() },
        )
        .unwrap();
        vault.seed_library().unwrap();
        let folder = dir.path().join("files");
        assert!(vault.set_up_files_folder(Some(&folder)).unwrap().is_available());
        let opts =
            ImportOptions { encrypted: Some(false), ..ImportOptions::new(FileOrigin::Files) };
        let files: Vec<FileEntry> = ["a.epub", "b.epub", "c.epub"]
            .iter()
            .map(|name| vault.import_bytes(b"PK", name, &opts).unwrap())
            .collect();

        let all = candidates(&vault, &HashSet::new()).unwrap();
        assert_eq!(all.files.len(), 3);
        let waiting: HashSet<FileId> = [files[0].id, files[1].id].into();
        let some = candidates(&vault, &waiting).unwrap();
        assert_eq!(some.files.iter().map(|f| f.id).collect::<Vec<_>>(), vec![files[2].id]);
        assert!(!some.more);
    }
}
