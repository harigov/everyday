//! One pass of the mirror: read the server's index, look at the disk, work out
//! what to do ([`super::plan`]), and do it.
//!
//! The pass talks to the server only through [`Session::Remote`] and the
//! connection's own client, as a window does: every request carries the window
//! name `mirror`, so the changes it makes arrive back stamped `window:mirror` and
//! are not mistaken for somebody else's (`super::on_change`).
//!
//! # What makes it safe to run unattended
//!
//! * The root is checked before anything is read ([`manifest::check`]): an
//!   unmounted drive aborts the pass, and an empty-looking folder is never read
//!   as "everything deleted".
//! * The server's index is read whole or not at all. A page that fails aborts the
//!   pass; a partial index is never planned against, because "not in the index"
//!   means "removed".
//! * Nothing is deleted. A file removed on the server goes to `.jatayu/trash`
//!   here for thirty days; a file removed here goes to the server's trash.
//! * A download is written to `.jatayu/tmp`, checked against the index's size and
//!   hash, and only then moved over the file it replaces -- after looking again
//!   at that file, in case somebody has been editing it.
//! * An upload that replaces a file says which version it was based on
//!   (`replace_file_content`'s `baseHash`); if the server's has moved on, the
//!   server refuses (`conflict`) and the next pass keeps both.
//! * What was agreed is written to the manifest every few hundred actions and at
//!   the end, so a pass that stops half way is picked up again, and anything
//!   half-done plans again the same way.

use super::manifest::{self, Manifest, RootState};
use super::plan::{
    self, Action, Base, HeldBack, Local, PathKey, PlanOpts, Remote as RemoteFile, Skipped,
    TopFolder,
};
use super::scan;
use super::settings::{self, MirrorSettings};
use crate::files as shell_files;
use crate::remote::{Placement, Remote, Session};
use futures_util::StreamExt;
use jatayu_core::files::disk::{self, Folder};
use jatayu_core::files::{FileEntry, FileOrigin, INTERNAL_DIR, MirrorPage, MirrorRow};
use jatayu_core::id::FileId;
use jatayu_server::client::Connection;
use jatayu_service::blocking;
use jatayu_service::ctx::Ctx;
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Files fetched or sent at once.
const TRANSFERS: usize = 3;

/// How many rows of the index are asked for at a time.
const PAGE: u32 = 5000;

/// The manifest is written after this many actions, or this long, and at the end.
const FLUSH_EVERY: u32 = 500;
const FLUSH_AFTER: Duration = Duration::from_secs(30);

/// Files sent to the server's trash in one request.
const TRASH_BATCH: usize = 100;

/// How long a file moved out of the mirror waits in `.jatayu/trash`.
const TRASH_KEEP: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What a pass lists of what it left alone and what went wrong, at most: a
/// folder of ten thousand over-large files must not make a ten-thousand-line
/// report.
const MAX_SKIPPED: usize = 200;
const MAX_ERRORS: usize = 20;

/// Whether this disk treats `A.txt` and `a.txt` as one name.
const CASE_INSENSITIVE: bool = cfg!(any(target_os = "macos", windows));

/// A file kept both ways: the server's version at `path`, ours beside it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub path: String,
    pub conflict_path: String,
}

/// A file a pass left alone, and why.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedFile {
    pub path: String,
    pub why: Skipped,
}

/// What one pass did.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassReport {
    pub downloaded: u32,
    pub uploaded: u32,
    pub moved: u32,
    pub trashed_remote: u32,
    pub deleted_local: u32,
    pub adopted: u32,
    pub conflicts: Vec<Conflict>,
    pub skipped: Vec<SkippedFile>,
    /// Removals withheld until the person confirms.
    pub held_back: Option<HeldBack>,
    /// Things that went wrong, in words, never more than a few.
    pub errors: Vec<String>,
}

/// What a pass needs.
pub(crate) struct PassInput {
    pub remote: Arc<Remote>,
    pub connection: Connection,
    pub settings: MirrorSettings,
    pub root: PathBuf,
    /// Whether the person has said to go ahead with removals held back.
    pub confirm_held_back: bool,
}

/// What a finished pass leaves to be shown.
pub(crate) struct PassOutput {
    pub report: PassReport,
    pub files: u64,
    pub bytes: u64,
    pub top_folders: Vec<TopFolder>,
    pub include_sealed: bool,
    pub finished: jiff::Timestamp,
}

/// Why a pass did not finish.
pub(crate) enum PassFailure {
    /// The root, or the vault, is not there to be synced: nothing was changed.
    Unavailable(String),
    /// A request or a write failed, or the server answered something unusable.
    Failed(CommandError),
}

impl From<CommandError> for PassFailure {
    fn from(e: CommandError) -> Self {
        Self::Failed(e)
    }
}

/// Whether an error says the connection or the vault is gone, so that going on
/// with the next file would only fail the same way.
fn fatal(e: &CommandError) -> bool {
    matches!(
        e.code.as_str(),
        codes::LOCKED
            | codes::NETWORK
            | codes::UNREACHABLE
            | codes::TIMED_OUT
            | codes::UNKNOWN_COMMAND
            | "unauthorized"
    )
}

fn io_error(path: &Path, e: std::io::Error) -> CommandError {
    CommandError::new(codes::IO, format!("{}: {e}", path.display()))
}

/// Today in this computer's own time, as `YYYY-MM-DD`.
fn today() -> String {
    jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d").to_string()
}

/// What this computer is called, for the name of a conflict copy.
fn device_name() -> String {
    plan::clean_label(&gethostname::gethostname().to_string_lossy())
}

// ---- the server's index -----------------------------------------------------------

/// Every row of the server's index, page after page. Any page failing fails
/// the lot: see the module doc.
async fn fetch_index(session: &Session, ctx: &Ctx) -> CommandResult<(Vec<MirrorRow>, bool)> {
    let mut rows: Vec<MirrorRow> = Vec::new();
    let mut after: Option<FileId> = None;
    let mut include_sealed;
    loop {
        let value = session
            .call(ctx.clone(), "list_file_index", json!({ "after": after, "limit": PAGE }))
            .await?;
        let page: MirrorPage = shell_files::from_value(value)?;
        include_sealed = page.include_sealed;
        let advanced = page.rows.last().is_some();
        rows.extend(page.rows);
        match page.next {
            Some(next) if advanced && Some(next) != after => after = Some(next),
            Some(_) => {
                return Err(CommandError::new(
                    codes::INTERNAL,
                    "the server's list of files did not move on from a page",
                ));
            }
            None => break,
        }
    }
    // A personal server's sealed files are a deliberate choice, and stay out.
    if !include_sealed {
        rows.retain(|row| !row.sealed);
    }
    Ok((rows, include_sealed))
}

// ---- looking at one file ---------------------------------------------------------------

/// A file on disk as a re-check sees it.
struct Seen {
    hash: String,
}

/// What is at `path` now: `None` when nothing is, else its hash. Reads the file.
async fn seen(folder: &Folder, path: &str) -> CommandResult<Option<Seen>> {
    let (folder, path) = (folder.clone(), path.to_string());
    blocking(move || match folder.stat(&path)? {
        None => Ok(None),
        Some(_) => Ok(Some(Seen { hash: folder.hash(&path)? })),
    })
    .await
}

/// The same, with the size and time too, for a file about to be sent.
async fn seen_whole(folder: &Folder, path: &str) -> CommandResult<Option<Local>> {
    let (folder, path) = (folder.clone(), path.to_string());
    blocking(move || match folder.stat(&path)? {
        None => Ok(None),
        Some(stat) => Ok(Some(Local {
            hash: folder.hash(&path)?,
            size: stat.size,
            mtime_us: stat.modified_us,
            path,
        })),
    })
    .await
}

/// Whether what is at a path is what the plan expected there: nothing when it
/// expected nothing, the very bytes when it expected a file. Anything else -- a
/// file where there should be none, none where there should be one, another
/// file -- means somebody has been at it since the scan, and the action is left
/// for the next pass.
fn as_expected(found: Option<&str>, expect: Option<&str>) -> bool {
    found == expect
}

/// Take away empty folders above `rel`, stopping at the first that is not
/// empty and never touching the root. Not recursive: only the chain above one
/// file that has just left.
fn prune_empty(root: &Path, rel: &str) {
    let mut dir = disk::split(rel).0.to_string();
    while !dir.is_empty() {
        if std::fs::remove_dir(root.join(&dir)).is_err() {
            break;
        }
        dir = disk::split(&dir).0.to_string();
    }
}

/// Move the file at `rel` into `.jatayu/trash/<day>/`, keeping its place in the
/// tree and never taking the name of a file already there. The same
/// file system, so a rename, never a copy and never an unlink.
fn to_trash(folder: &Folder, root: &Path, rel: &str, day: &str) -> CommandResult<()> {
    let from = folder.resolve(rel)?;
    let wanted = root.join(INTERNAL_DIR).join("trash").join(day).join(rel);
    let name = wanted.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut dest = wanted.clone();
    let mut n = 1u32;
    while dest.symlink_metadata().is_ok() {
        n += 1;
        dest = wanted.with_file_name(format!("{name} ({n})"));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    }
    std::fs::rename(&from, &dest).map_err(|e| io_error(&from, e))?;
    prune_empty(root, rel);
    Ok(())
}

/// Take away what has waited in the trash longer than it is kept: a day's folder
/// at a time, by when it was last changed.
fn purge_trash(root: &Path) {
    let Ok(days) = std::fs::read_dir(root.join(INTERNAL_DIR).join("trash")) else { return };
    for day in days.flatten() {
        let old = day
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > TRASH_KEEP);
        if old {
            let _ = std::fs::remove_dir_all(day.path());
        }
    }
}

/// Check a finished download and move it into place. Blocking.
///
/// The bytes must be the size and the hash the index gave (the hash only when
/// the index had one), or the file changed on the server while it was being
/// fetched and nothing is touched. And the file about to be replaced is looked
/// at once more: the person may have been editing it since the pass began, and
/// then it is left for the next pass. Either way the staged file is gone
/// afterwards unless it was placed.
fn place(
    folder: &Folder,
    temp: &Path,
    id: FileId,
    path: &str,
    size: u64,
    hash: &str,
    expect_local: Option<&str>,
) -> CommandResult<Option<Base>> {
    let placed = place_checked(folder, temp, id, path, size, hash, expect_local);
    if !matches!(placed, Ok(Some(_))) {
        let _ = std::fs::remove_file(temp);
    }
    placed
}

fn place_checked(
    folder: &Folder,
    temp: &Path,
    id: FileId,
    path: &str,
    size: u64,
    hash: &str,
    expect_local: Option<&str>,
) -> CommandResult<Option<Base>> {
    let file = std::fs::File::open(temp).map_err(|e| io_error(temp, e))?;
    let (length, got) = disk::hash_reader(file)?;
    if length != size || (!hash.is_empty() && got != hash) {
        return Err(CommandError::new(codes::IO, "that file changed while it was being copied"));
    }
    let found = match folder.stat(path)? {
        None => None,
        Some(_) => Some(folder.hash(path)?),
    };
    if !as_expected(found.as_deref(), expect_local) {
        return Ok(None);
    }
    let dest = folder.resolve(path)?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io_error(parent, e))?;
    }
    std::fs::rename(temp, &dest).map_err(|e| io_error(&dest, e))?;
    let stat = folder
        .stat(path)?
        .ok_or_else(|| CommandError::new(codes::IO, "the file did not stay where it was put"))?;
    Ok(Some(Base {
        id,
        path: path.to_string(),
        hash: got,
        size: stat.size,
        mtime_us: stat.modified_us,
    }))
}

// ---- moving bytes ----------------------------------------------------------------------

/// What a transfer needs, cloned into each one so they can run side by side.
#[derive(Clone)]
struct Env {
    remote: Arc<Remote>,
    ctx: Ctx,
    folder: Folder,
    root: PathBuf,
    include_sealed: bool,
}

impl Env {
    fn session(&self) -> Session {
        Session::Remote(self.remote.clone())
    }
}

/// Fetch the server's file `row` to `path`, if what is there is still what the
/// plan saw (`expect_local`). `None` means it was not, and the next pass plans
/// it again.
async fn download_one(
    env: &Env,
    id: FileId,
    path: &str,
    expect_local: Option<&str>,
    row: &RemoteFile,
) -> CommandResult<Option<Base>> {
    let found = seen(&env.folder, path).await?;
    if !as_expected(found.as_ref().map(|s| s.hash.as_str()), expect_local) {
        return Ok(None);
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let tmp_dir = env.root.join(INTERNAL_DIR).join("tmp");
    let temp = tmp_dir.join(format!(
        "{}-{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    {
        let dir = tmp_dir.clone();
        blocking(move || std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))).await?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|e| io_error(&temp, e))?;
    let copied = shell_files::copy_down(&env.remote, &id.to_string(), &mut file, &temp).await;
    let synced = copied.and_then(|()| file.sync_all().map_err(|e| io_error(&temp, e)));
    drop(file);
    if let Err(e) = synced {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }

    let (folder, temp_path) = (env.folder.clone(), temp);
    let (path, hash, expect) =
        (path.to_string(), row.hash.clone(), expect_local.map(str::to_string));
    let size = row.size;
    blocking(move || place(&folder, &temp_path, id, &path, size, &hash, expect.as_deref())).await
}

/// What sending a file came to.
enum Uploaded {
    /// The server has it. `server_path` is where it put it, when the entry says.
    Placed { base: Base, server_path: Option<String> },
    /// The server's copy had moved on from the one this replaces: nothing was
    /// changed, and the next pass sees both sides changed and keeps both.
    Conflict,
    /// The file was gone by the time it was read.
    Gone,
}

/// Send the file at `path`: as a new file, or as the next version of the one
/// `replace` names (its id, and the hash it had when this side last agreed).
async fn upload_one(
    env: &Env,
    path: &str,
    replace: Option<(FileId, String)>,
    sealed: bool,
) -> CommandResult<Uploaded> {
    let Some(before) = seen_whole(&env.folder, path).await? else { return Ok(Uploaded::Gone) };
    let absolute = env.folder.resolve(path)?;
    let session = env.session();
    let placement = Placement {
        // Always a folder, the top as `""`: left out, the server would choose
        // a folder of its own and the file would be moved into it.
        dir: Some(disk::split(path).0.to_string()),
        origin: Some(FileOrigin::Files),
        encrypted: match &replace {
            Some(_) => Some(sealed),
            // A server holding several people's vaults seals everything; a
            // personal one is asked for a plain file, which is what the mirror
            // can compare.
            None if env.include_sealed => None,
            None => Some(false),
        },
    };
    let ticket =
        shell_files::upload_staged(&session, &env.remote, &env.ctx, &absolute, &placement).await?;
    let finished = match &replace {
        Some((id, base_hash)) => {
            session
                .call(
                    env.ctx.clone(),
                    "replace_file_content",
                    json!({ "id": id, "upload": ticket.upload, "baseHash": base_hash }),
                )
                .await
        }
        None => {
            session.call(env.ctx.clone(), "finish_upload", json!({ "upload": ticket.upload })).await
        }
    };
    let value = match finished {
        Ok(value) => value,
        Err(e) => {
            shell_files::cancel_upload(&session, &env.ctx, &ticket.upload).await;
            if e.code == codes::CONFLICT {
                return Ok(Uploaded::Conflict);
            }
            return Err(e);
        }
    };
    let entry: FileEntry = shell_files::from_value(value)?;
    let server_path = entry.mirror_path();
    let path_now = match (&replace, &server_path) {
        (Some(_), _) => path.to_string(),
        (None, Some(server)) => server.clone(),
        (None, None) => {
            return Err(CommandError::new(
                codes::INTERNAL,
                "the server did not say where it put that file",
            ));
        }
    };
    // What was sent, as the server holds it. The time is the one the file had
    // *before* it was read: if the file changed while it went up, the next scan
    // sees a time that is not this one, reads it, and sends it again.
    let base = Base {
        id: entry.id,
        path: path_now,
        hash: if entry.hash.is_empty() { before.hash } else { entry.hash },
        size: entry.size,
        mtime_us: before.mtime_us,
    };
    Ok(Uploaded::Placed { base, server_path: if replace.is_some() { None } else { server_path } })
}

/// One thing to fetch or send.
enum Job {
    Down { id: FileId, path: String, expect_local: Option<String>, row: RemoteFile },
    Up { path: String, replace: Option<(FileId, String)>, sealed: bool },
}

enum Finished {
    Down(Option<Base>),
    Up(Uploaded),
}

async fn run_job(env: &Env, job: &Job) -> CommandResult<Finished> {
    match job {
        Job::Down { id, path, expect_local, row } => {
            download_one(env, *id, path, expect_local.as_deref(), row).await.map(Finished::Down)
        }
        Job::Up { path, replace, sealed } => {
            upload_one(env, path, replace.clone(), *sealed).await.map(Finished::Up)
        }
    }
}

// ---- running a plan -------------------------------------------------------------------------

/// A pass in progress: what was agreed, what changed, and what to report.
struct Run {
    env: Env,
    base: BTreeMap<FileId, Base>,
    /// What is on disk, by path, kept right as files move.
    locals: HashMap<String, Local>,
    remote: HashMap<FileId, RemoteFile>,
    report: PassReport,
    manifest: Manifest,
    progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
    done: u64,
    total: u64,
    since_flush: u32,
    last_flush: Instant,
}

impl Run {
    /// Record that something went wrong with one file and carry on -- unless
    /// it says the connection or the vault is gone.
    fn note(&mut self, e: CommandError) -> Result<(), PassFailure> {
        if fatal(&e) {
            return Err(PassFailure::Failed(e));
        }
        if self.report.errors.len() < MAX_ERRORS {
            self.report.errors.push(e.message.chars().take(300).collect());
        }
        Ok(())
    }

    /// One action finished (or was dropped): report progress, keep the manifest
    /// current, and stop if the vault has locked meanwhile.
    async fn step(&mut self) -> Result<(), PassFailure> {
        self.done += 1;
        (self.progress)(self.done, self.total);
        self.since_flush += 1;
        if self.since_flush >= FLUSH_EVERY || self.last_flush.elapsed() >= FLUSH_AFTER {
            self.flush().await?;
        }
        if !self.env.remote.unlocked() {
            return Err(PassFailure::Unavailable("The vault is locked.".to_string()));
        }
        Ok(())
    }

    /// Write what has been agreed so far.
    async fn flush(&mut self) -> CommandResult<()> {
        self.manifest.base = self.base.values().cloned().collect();
        let (root, manifest) = (self.env.root.clone(), self.manifest.clone());
        blocking(move || manifest::write(&root, &manifest)).await?;
        self.since_flush = 0;
        self.last_flush = Instant::now();
        Ok(())
    }

    /// Note a file now on disk at `base.path` as agreed.
    fn agreed(&mut self, base: Base) {
        self.locals.insert(
            base.path.clone(),
            Local {
                path: base.path.clone(),
                hash: base.hash.clone(),
                size: base.size,
                mtime_us: base.mtime_us,
            },
        );
        self.base.insert(base.id, base);
    }

    async fn execute(&mut self, actions: Vec<Action>) -> Result<(), PassFailure> {
        self.total = actions.iter().filter(|a| !matches!(a, Action::Skip { .. })).count() as u64;
        (self.progress)(0, self.total);

        let mut transfers: Vec<Action> = Vec::new();
        let mut keeps: Vec<Action> = Vec::new();
        let mut trashes: Vec<(FileId, String)> = Vec::new();
        let mut deletes: Vec<(String, String)> = Vec::new();
        // In the plan's order: what only records, then what moves files, then
        // what copies them, and removals last.
        for action in actions {
            match action {
                Action::Forget { id } => {
                    self.base.remove(&id);
                    self.step().await?;
                }
                Action::Skip { .. } => {}
                Action::MoveLocal { id, from, to } => self.move_local(id, from, to).await?,
                Action::MoveRemote { id, to_dir, to_name } => {
                    self.move_remote(id, to_dir, to_name).await?;
                }
                Action::Adopt { id, path } => self.adopt(id, path).await?,
                action @ (Action::Download { .. } | Action::Upload { .. }) => {
                    transfers.push(action);
                }
                action @ Action::KeepBoth { .. } => keeps.push(action),
                Action::TrashRemote { id, expect_hash } => trashes.push((id, expect_hash)),
                Action::DeleteLocal { path, expect_hash } => deletes.push((path, expect_hash)),
            }
        }
        self.transfer(transfers).await?;
        for action in keeps {
            if let Action::KeepBoth { id, local, path, conflict_path } = action {
                self.keep_both(id, local, path, conflict_path).await?;
            }
        }
        self.trash_remote(trashes).await?;
        self.delete_local(deletes).await
    }

    async fn move_local(
        &mut self,
        id: FileId,
        from: String,
        to: String,
    ) -> Result<(), PassFailure> {
        let (folder, root) = (self.env.folder.clone(), self.env.root.clone());
        let (a, b) = (from.clone(), to.clone());
        let moved = blocking(move || {
            folder.rename(&a, &b)?;
            prune_empty(&root, &a);
            Ok(())
        })
        .await;
        match moved {
            Ok(()) => {
                self.report.moved += 1;
                let local = self.locals.remove(&from);
                if let Some(l) = &local {
                    self.locals.insert(to.clone(), Local { path: to.clone(), ..l.clone() });
                }
                if let Some(base) = self.base.get_mut(&id) {
                    base.path = to;
                    // Moved only to follow the server (or to follow a rename
                    // made here): the same bytes, so their size and time are
                    // what the file has now.
                    if let Some(l) = &local
                        && l.hash == base.hash
                    {
                        base.size = l.size;
                        base.mtime_us = l.mtime_us;
                    }
                }
            }
            // The place it should go is taken, or the file is not there:
            // nothing is overwritten, and the next pass plans it again.
            Err(e) => self.note(e)?,
        }
        self.step().await
    }

    async fn move_remote(
        &mut self,
        id: FileId,
        to_dir: String,
        to_name: String,
    ) -> Result<(), PassFailure> {
        let Some(row) = self.remote.get(&id).cloned() else { return self.step().await };
        let session = self.env.session();
        let (old_dir, old_name) = disk::split(&row.path);
        let mut landed: Option<String> = None;
        let mut failed: Option<CommandError> = None;
        if to_dir != old_dir {
            match session
                .call(self.env.ctx.clone(), "move_files", json!({ "ids": [id], "dir": to_dir }))
                .await
            {
                Ok(value) => {
                    landed = shell_files::from_value::<Vec<FileEntry>>(value)
                        .ok()
                        .and_then(|entries| entries.last().and_then(FileEntry::mirror_path));
                }
                Err(e) => failed = Some(e),
            }
        }
        if failed.is_none() && to_name != old_name {
            match session
                .call(self.env.ctx.clone(), "rename_file", json!({ "id": id, "name": to_name }))
                .await
            {
                Ok(value) => {
                    landed = shell_files::from_value::<FileEntry>(value)
                        .ok()
                        .and_then(|entry| entry.mirror_path());
                }
                Err(e) => failed = Some(e),
            }
        }
        if let Some(e) = failed {
            self.note(e)?;
            return self.step().await;
        }
        let path = landed.unwrap_or_else(|| disk::join(&to_dir, &to_name));
        if let Some(base) = self.base.get_mut(&id) {
            base.path = path.clone();
            if let Some(l) = self.locals.get(&path)
                && l.hash == base.hash
            {
                base.size = l.size;
                base.mtime_us = l.mtime_us;
            }
        }
        self.report.moved += 1;
        self.step().await
    }

    async fn adopt(&mut self, id: FileId, path: String) -> Result<(), PassFailure> {
        if let Some(l) = self.locals.get(&path).cloned() {
            self.base
                .insert(id, Base { id, path, hash: l.hash, size: l.size, mtime_us: l.mtime_us });
            self.report.adopted += 1;
        }
        self.step().await
    }

    /// Fetch and send, three at a time. What each one finds out is applied here,
    /// one at a time, so nothing but this loop changes the record of what was
    /// agreed.
    async fn transfer(&mut self, actions: Vec<Action>) -> Result<(), PassFailure> {
        let jobs: Vec<Job> = actions
            .into_iter()
            .filter_map(|action| match action {
                Action::Download { id, path, expect_local } => self
                    .remote
                    .get(&id)
                    .cloned()
                    .map(|row| Job::Down { id, path, expect_local, row }),
                Action::Upload { path, replace } => {
                    let sealed = replace
                        .as_ref()
                        .and_then(|(id, _)| self.remote.get(id))
                        .is_some_and(|row| row.sealed);
                    Some(Job::Up { path, replace, sealed })
                }
                _ => None,
            })
            .collect();
        let env = self.env.clone();
        let mut running = futures_util::stream::iter(jobs.into_iter().map(move |job| {
            let env = env.clone();
            async move {
                let outcome = run_job(&env, &job).await;
                (job, outcome)
            }
        }))
        .buffer_unordered(TRANSFERS);
        while let Some((job, outcome)) = running.next().await {
            match (job, outcome) {
                (_, Err(e)) => self.note(e)?,
                (Job::Down { .. }, Ok(Finished::Down(Some(base)))) => {
                    self.report.downloaded += 1;
                    self.agreed(base);
                }
                (
                    Job::Up { path, .. },
                    Ok(Finished::Up(Uploaded::Placed { base, server_path })),
                ) => {
                    self.report.uploaded += 1;
                    self.place_upload(&path, base, server_path).await;
                }
                // Left for the next pass: either somebody changed the file
                // under the plan, or the server's copy moved on.
                _ => {}
            }
            self.step().await?;
        }
        Ok(())
    }

    /// Record a file just sent. A server that put a new file somewhere else
    /// than it was -- a name already taken there -- is followed: the file here
    /// is renamed to match, if that place is free.
    async fn place_upload(
        &mut self,
        local_path: &str,
        mut base: Base,
        server_path: Option<String>,
    ) {
        let mut at = local_path.to_string();
        if let Some(server) = server_path
            && PathKey::new(&server, CASE_INSENSITIVE) != PathKey::new(local_path, CASE_INSENSITIVE)
        {
            let folder = self.env.folder.clone();
            let (from, to) = (local_path.to_string(), server.clone());
            if blocking(move || {
                folder.rename(&from, &to)?;
                Ok(())
            })
            .await
            .is_ok()
            {
                at = server;
            }
        }
        // What the file here is now, under whichever name it ended up with.
        let local = self.locals.remove(local_path);
        base.path = at.clone();
        self.base.insert(base.id, base.clone());
        let carried = local.map(|l| Local { path: at.clone(), ..l }).unwrap_or(Local {
            path: at.clone(),
            hash: base.hash.clone(),
            size: base.size,
            mtime_us: base.mtime_us,
        });
        self.locals.insert(at, carried);
    }

    /// Both sides changed: the server's version at the name, ours beside it as
    /// a new file.
    async fn keep_both(
        &mut self,
        id: FileId,
        local: String,
        path: String,
        conflict_path: String,
    ) -> Result<(), PassFailure> {
        let Some(row) = self.remote.get(&id).cloned() else { return self.step().await };
        let folder = self.env.folder.clone();
        let (a, b) = (local.clone(), conflict_path.clone());
        let aside = blocking(move || {
            folder.rename(&a, &b)?;
            Ok(())
        })
        .await;
        if let Err(e) = aside {
            self.note(e)?;
            return self.step().await;
        }
        if let Some(l) = self.locals.remove(&local) {
            self.locals.insert(conflict_path.clone(), Local { path: conflict_path.clone(), ..l });
        }
        match download_one(&self.env, id, &path, None, &row).await {
            Ok(Some(base)) => {
                self.report.downloaded += 1;
                self.agreed(base);
            }
            Ok(None) => {}
            Err(e) => self.note(e)?,
        }
        match upload_one(&self.env, &conflict_path, None, false).await {
            Ok(Uploaded::Placed { base, server_path }) => {
                self.report.uploaded += 1;
                self.place_upload(&conflict_path, base, server_path).await;
            }
            Ok(_) => {}
            Err(e) => self.note(e)?,
        }
        self.report.conflicts.push(Conflict { path, conflict_path });
        self.step().await
    }

    /// Put files removed here in the server's trash -- softly, and only those
    /// still not back.
    async fn trash_remote(&mut self, wanted: Vec<(FileId, String)>) -> Result<(), PassFailure> {
        let mut ids: Vec<FileId> = Vec::new();
        for (id, expect_hash) in wanted {
            let Some(base) = self.base.get(&id).cloned() else { continue };
            if base.hash != expect_hash {
                continue;
            }
            match seen(&self.env.folder, &base.path).await {
                Ok(None) => ids.push(id),
                // Put back since the scan.
                Ok(Some(_)) => {}
                Err(e) => self.note(e)?,
            }
        }
        for chunk in ids.chunks(TRASH_BATCH) {
            let session = self.env.session();
            match session.call(self.env.ctx.clone(), "trash_files", json!({ "ids": chunk })).await {
                Ok(_) => {
                    for id in chunk {
                        self.base.remove(id);
                        self.report.trashed_remote += 1;
                        self.step().await?;
                    }
                }
                Err(e) => self.note(e)?,
            }
        }
        Ok(())
    }

    /// Move files the server dropped into `.jatayu/trash`, if they are still as
    /// they were.
    async fn delete_local(&mut self, wanted: Vec<(String, String)>) -> Result<(), PassFailure> {
        let day = today();
        for (path, expect_hash) in wanted {
            let id = self.base.values().find(|b| b.path == path).map(|b| b.id);
            match seen(&self.env.folder, &path).await {
                // Already gone.
                Ok(None) => {
                    if let Some(id) = id {
                        self.base.remove(&id);
                    }
                }
                Ok(Some(found)) if found.hash == expect_hash => {
                    let (folder, root) = (self.env.folder.clone(), self.env.root.clone());
                    let (p, d) = (path.clone(), day.clone());
                    match blocking(move || to_trash(&folder, &root, &p, &d)).await {
                        Ok(()) => {
                            if let Some(id) = id {
                                self.base.remove(&id);
                            }
                            self.locals.remove(&path);
                            self.report.deleted_local += 1;
                        }
                        Err(e) => self.note(e)?,
                    }
                }
                // Edited since the scan: left alone, and the next pass sees it
                // changed.
                Ok(Some(_)) => {}
                Err(e) => self.note(e)?,
            }
            self.step().await?;
        }
        Ok(())
    }
}

// ---- the pass -----------------------------------------------------------------------------

/// Run one pass. `progress` is told `(done, total)` as actions finish.
pub(crate) async fn run_pass(
    input: PassInput,
    progress: Arc<dyn Fn(u64, u64) + Send + Sync>,
) -> Result<PassOutput, PassFailure> {
    let PassInput { remote, connection, settings, root, confirm_held_back } = input;
    let folder = Folder::new(&root);

    // The root first, before anything is read.
    let synced = settings::synced_before(&connection.id, &root);
    let state = {
        let (root, connection) = (root.clone(), connection.clone());
        blocking(move || Ok(manifest::check(&root, &connection, synced))).await?
    };
    let manifest = match state {
        RootState::Ready(manifest) => manifest,
        RootState::Fresh => {
            let manifest = Manifest::new(&connection);
            let (root, record) = (root.clone(), manifest.clone());
            blocking(move || manifest::write(&root, &record)).await?;
            manifest
        }
        RootState::Unavailable(reason) => return Err(PassFailure::Unavailable(reason)),
    };
    if !remote.unlocked() {
        return Err(PassFailure::Unavailable("The vault is locked.".to_string()));
    }

    let ctx = Ctx::window(super::WINDOW);
    let session = Session::Remote(remote.clone());
    let (rows, include_sealed) = fetch_index(&session, &ctx).await?;

    // Staged downloads from a pass that stopped are of no use to this one.
    {
        let tmp = root.join(INTERNAL_DIR).join("tmp");
        blocking(move || {
            let _ = std::fs::remove_dir_all(&tmp);
            Ok(())
        })
        .await?;
    }
    let local = {
        let (folder, base) = (folder.clone(), manifest.base.clone());
        blocking(move || scan::scan(&folder, &base)).await?
    };

    let device = device_name();
    let date = today();
    let opts = PlanOpts {
        include: &settings.include,
        exclude: &settings.exclude,
        max_bytes: settings.max_bytes(),
        case_insensitive: CASE_INSENSITIVE,
        confirm_held_back,
        device: &device,
        date: &date,
    };
    let remote_files = plan::normalize_remote(rows.into_iter().map(Into::into).collect(), &opts);
    let top_folders = plan::top_folders(&remote_files);
    let planned = plan::plan(&manifest.base, &local, &remote_files, &opts);

    let mut report = PassReport { held_back: planned.held_back, ..PassReport::default() };
    for action in &planned.actions {
        if let Action::Skip { path, why, .. } = action
            && report.skipped.len() < MAX_SKIPPED
        {
            report.skipped.push(SkippedFile { path: path.clone(), why: *why });
        }
    }

    let mut run = Run {
        env: Env { remote, ctx, folder, root: root.clone(), include_sealed },
        base: manifest.base.iter().map(|b| (b.id, b.clone())).collect(),
        locals: local.into_iter().map(|l| (l.path.clone(), l)).collect(),
        remote: remote_files.into_iter().map(|r| (r.id, r)).collect(),
        report,
        manifest,
        progress,
        done: 0,
        total: 0,
        since_flush: 0,
        last_flush: Instant::now(),
    };
    let executed = run.execute(planned.actions).await;
    let finished = jiff::Timestamp::now();
    if executed.is_ok() {
        run.manifest.last_pass = Some(finished);
    }
    // Whatever happened, what was agreed is kept.
    let flushed = run.flush().await;
    executed?;
    flushed?;

    let (connection_id, kept_root, any) =
        (connection.id.clone(), root.clone(), !run.base.is_empty());
    blocking(move || {
        if any {
            settings::remember_synced(&connection_id, &kept_root);
        }
        purge_trash(&kept_root);
        Ok(())
    })
    .await?;

    Ok(PassOutput {
        files: run.base.len() as u64,
        bytes: run.base.values().map(|b| b.size).sum(),
        report: run.report,
        top_folders,
        include_sealed,
        finished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> FileId {
        FileId::parse("00000000-0000-7000-8000-000000000001").unwrap()
    }

    fn staged(dir: &Path, bytes: &[u8]) -> PathBuf {
        std::fs::create_dir_all(dir.join(".jatayu/tmp")).unwrap();
        let temp = dir.join(".jatayu/tmp/1.part");
        std::fs::write(&temp, bytes).unwrap();
        temp
    }

    fn hash_of(bytes: &[u8]) -> String {
        disk::hash_reader(bytes).unwrap().1
    }

    #[test]
    fn a_download_is_placed_when_its_size_and_hash_are_the_indexs() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::new(dir.path());
        let temp = staged(dir.path(), b"hello");
        let placed = place(&folder, &temp, id(), "Docs/a.txt", 5, &hash_of(b"hello"), None)
            .unwrap()
            .unwrap();
        assert_eq!(placed.path, "Docs/a.txt");
        assert_eq!(placed.hash, hash_of(b"hello"));
        assert_eq!(placed.size, 5);
        assert_eq!(std::fs::read(dir.path().join("Docs/a.txt")).unwrap(), b"hello");
        assert!(!temp.exists(), "the staged file was moved, not copied");
    }

    #[test]
    fn a_download_that_is_not_what_the_index_said_is_thrown_away() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::new(dir.path());
        // The wrong size: the file changed on the server while it was fetched.
        let temp = staged(dir.path(), b"hello");
        assert!(place(&folder, &temp, id(), "a.txt", 6, &hash_of(b"hello"), None).is_err());
        assert!(!temp.exists());
        assert!(!dir.path().join("a.txt").exists());
        // The wrong hash.
        let temp = staged(dir.path(), b"hello");
        assert!(place(&folder, &temp, id(), "a.txt", 5, &hash_of(b"other"), None).is_err());
        assert!(!dir.path().join("a.txt").exists());
        // An index that never read the file has no hash to hold it to.
        let temp = staged(dir.path(), b"hello");
        let placed = place(&folder, &temp, id(), "a.txt", 5, "", None).unwrap().unwrap();
        assert_eq!(placed.hash, hash_of(b"hello"));
    }

    #[test]
    fn a_download_never_overwrites_a_file_that_is_not_the_one_the_plan_saw() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::new(dir.path());
        std::fs::write(dir.path().join("a.txt"), b"mine, edited").unwrap();
        let temp = staged(dir.path(), b"theirs");
        // The plan expected the file as it was before the edit.
        let kept = place(&folder, &temp, id(), "a.txt", 6, &hash_of(b"theirs"), Some("old"));
        assert!(kept.unwrap().is_none());
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"mine, edited");
        assert!(!temp.exists());
        // Expecting nothing where something has appeared.
        let temp = staged(dir.path(), b"theirs");
        assert!(
            place(&folder, &temp, id(), "a.txt", 6, &hash_of(b"theirs"), None).unwrap().is_none()
        );
        // Expecting the very bytes: replaced.
        let temp = staged(dir.path(), b"theirs");
        let mine = hash_of(b"mine, edited");
        assert!(
            place(&folder, &temp, id(), "a.txt", 6, &hash_of(b"theirs"), Some(mine.as_str()))
                .unwrap()
                .is_some()
        );
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"theirs");
    }

    #[test]
    fn a_file_removed_for_the_server_goes_to_the_dated_trash_and_nothing_is_unlinked() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::new(dir.path());
        std::fs::create_dir_all(dir.path().join("Docs/sub")).unwrap();
        std::fs::write(dir.path().join("Docs/sub/a.txt"), b"one").unwrap();
        to_trash(&folder, dir.path(), "Docs/sub/a.txt", "2026-11-29").unwrap();
        assert!(!dir.path().join("Docs/sub/a.txt").exists());
        // The emptied folders went with it, the root did not.
        assert!(!dir.path().join("Docs").exists());
        assert!(dir.path().exists());
        let kept = dir.path().join(".jatayu/trash/2026-11-29/Docs/sub/a.txt");
        assert_eq!(std::fs::read(&kept).unwrap(), b"one");

        // Another file of the same name the same day takes a free name.
        std::fs::create_dir_all(dir.path().join("Docs/sub")).unwrap();
        std::fs::write(dir.path().join("Docs/sub/a.txt"), b"two").unwrap();
        to_trash(&folder, dir.path(), "Docs/sub/a.txt", "2026-11-29").unwrap();
        assert_eq!(std::fs::read(&kept).unwrap(), b"one");
        let second = dir.path().join(".jatayu/trash/2026-11-29/Docs/sub/a.txt (2)");
        assert_eq!(std::fs::read(second).unwrap(), b"two");
    }

    #[test]
    fn emptied_folders_are_taken_away_up_to_the_first_that_is_not_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b/c")).unwrap();
        std::fs::write(dir.path().join("a/keep.txt"), b"x").unwrap();
        prune_empty(dir.path(), "a/b/c/gone.txt");
        assert!(!dir.path().join("a/b").exists());
        assert!(dir.path().join("a").exists());
        // A file at the top has no folder to take away.
        prune_empty(dir.path(), "top.txt");
        assert!(dir.path().exists());
    }

    #[test]
    fn a_check_before_changing_a_file_holds_only_for_the_very_state_expected() {
        assert!(as_expected(None, None));
        assert!(as_expected(Some("h"), Some("h")));
        assert!(!as_expected(Some("h"), None));
        assert!(!as_expected(None, Some("h")));
        assert!(!as_expected(Some("h"), Some("g")));
    }

    #[test]
    fn only_a_lost_connection_stops_a_pass_and_one_bad_file_does_not() {
        for code in [codes::LOCKED, codes::NETWORK, codes::UNREACHABLE, codes::UNKNOWN_COMMAND] {
            assert!(fatal(&CommandError::new(code, "x")), "{code}");
        }
        for code in [codes::IO, codes::INVALID, codes::NOT_FOUND, codes::CONFLICT] {
            assert!(!fatal(&CommandError::new(code, "x")), "{code}");
        }
    }
}
