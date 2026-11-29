//! What one pass of the mirror should do, worked out from three lists and
//! nothing else.
//!
//! The three lists are what the last pass left ([`Base`]), what is on this
//! computer's disk now ([`Local`]) and what the server's index says ([`Remote`]).
//! [`plan`] pairs them and answers a list of [`Action`]s. It reads no file and
//! asks no server, because every rule in it is a decision about somebody's
//! files, and each one is tested here on lists and not on a disk.
//!
//! # The rule
//!
//! A file the last pass knew (`base`) is compared on each side against what it
//! was then. Changed on one side only: the other side follows. Changed on both,
//! with different bytes: **both are kept** -- the server's at the name, ours
//! beside it under a conflict name -- so nothing is ever lost to a guess about
//! who was right. Gone on one side and untouched on the other: the removal
//! follows, softly (the server's trash, this computer's `.jatayu/trash`), never
//! as a delete. Gone on one side and changed on the other: the change wins over
//! the delete.
//!
//! # What it will not do
//!
//! * On a first run (nothing in `base`) it removes nothing: there is nothing it
//!   could know to have been deleted.
//! * When a pass would remove a great many files at once -- more than half, and
//!   at least [`reconcile::HOLD_BACK_MIN`] -- it withholds those removals and
//!   says so, until the person confirms. A folder that lost half its files is far
//!   more likely an unmounted drive than a tidy-up.
//! * A settings change (a folder left out, a size cap) only ever makes it
//!   *forget* files, never delete them.
//! * It never overwrites a file it has not been told about: where an untracked
//!   file sits on a path it would write, it keeps both.
//! * It never acts on a file the server's folder has lost (`missing`): frozen,
//!   from both sides.

use jatayu_core::files::disk;
use jatayu_core::files::reconcile;
use jatayu_core::id::FileId;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// A file as the last pass left it: what was true on both sides when they
/// agreed. Kept in the manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Base {
    pub id: FileId,
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub mtime_us: i64,
}

/// A file on this computer's disk now. The hash is always filled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local {
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub mtime_us: i64,
}

/// A file as the server's index describes it, after [`normalize_remote`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub id: FileId,
    /// The path on this computer: the server's mirror path, made unique and
    /// checked against this system's rules.
    pub path: String,
    /// BLAKE3 hex; empty when the server has never read the file.
    pub hash: String,
    pub size: u64,
    pub sealed: bool,
    /// The server's folder has lost it: frozen, never acted on.
    pub missing: bool,
    /// Why this one is not synced, when it is not: filtered out by the
    /// settings, over the size cap, or not a name this system can hold.
    pub skip: Option<Skipped>,
}

/// One row of the server's index as [`normalize_remote`] reads it. A plain
/// struct rather than `jatayu_core::files::MirrorRow` so the rules in this file
/// are tested without a server's types; the two convert (`From`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirrorRowLike {
    pub id: FileId,
    pub path: String,
    pub size: u64,
    pub hash: String,
    pub sealed: bool,
    pub missing: bool,
}

impl From<jatayu_core::files::MirrorRow> for MirrorRowLike {
    fn from(row: jatayu_core::files::MirrorRow) -> Self {
        Self {
            id: row.id,
            path: row.path,
            size: row.size,
            hash: row.hash,
            sealed: row.sealed,
            missing: row.missing,
        }
    }
}

/// What the settings and this machine say about the pass.
pub struct PlanOpts<'a> {
    /// Folders to keep, relative to the root. Empty is all of them.
    pub include: &'a [String],
    /// Folders to leave out. Wins over `include`.
    pub exclude: &'a [String],
    /// Files over this many bytes are neither fetched nor sent.
    pub max_bytes: Option<u64>,
    /// Whether this disk treats `A.txt` and `a.txt` as one name (macOS and
    /// Windows do by default).
    pub case_insensitive: bool,
    /// Whether the person has said to go ahead with removals the pass held
    /// back.
    pub confirm_held_back: bool,
    /// What this computer is called in a conflict copy's name. Plain text with
    /// no path or bracket characters in it ([`clean_label`]).
    pub device: &'a str,
    /// Today as `YYYY-MM-DD`, for the same name.
    pub date: &'a str,
}

/// One thing to do. The executor re-checks the disk just before any that
/// overwrites or removes a file here, and skips the action if the file is not
/// what the plan saw: the next pass plans it again.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Fetch the server's file to `path`. `expect_local` is the hash of the
    /// file being overwritten, when there is one; `None` is "nothing is
    /// there".
    Download { id: FileId, path: String, expect_local: Option<String> },
    /// Send the file at `path`. `replace` is the file it replaces on the server
    /// and the hash the server's copy had when this side last agreed with it;
    /// `None` is a new file.
    Upload { path: String, replace: Option<(FileId, String)> },
    /// Rename the file here, because the server renamed it.
    MoveLocal { id: FileId, from: String, to: String },
    /// Rename the file on the server, because it was renamed here.
    MoveRemote { id: FileId, to_dir: String, to_name: String },
    /// Put the server's copy in its trash: it was removed here. Soft: never a
    /// delete.
    TrashRemote { id: FileId, expect_hash: String },
    /// Move the file here into `.jatayu/trash`, because the server's copy was
    /// removed. Never an unlink.
    DeleteLocal { path: String, expect_hash: String },
    /// Both sides changed: the server's version goes to `path`, the file here
    /// (at `local`) is renamed to `conflict_path` and sent as a new file.
    KeepBoth { id: FileId, local: String, path: String, conflict_path: String },
    /// The same bytes on both sides: only record it.
    Adopt { id: FileId, path: String },
    /// Stop tracking: drop it from the base and touch nothing.
    Forget { id: FileId },
    /// Not synced, and said so.
    Skip { id: Option<FileId>, path: String, why: Skipped },
}

/// Why a file is left alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Skipped {
    /// Over the size cap.
    TooLarge,
    /// A name this system cannot hold, or one the mirror never syncs (a
    /// dotted name, which the walk leaves out).
    UnsafeName,
    /// Outside the folders chosen.
    Excluded,
    /// The server's folder has lost the file; nothing is done either way.
    Frozen,
    /// Something of ours is already on the path it would be written to; the
    /// next pass tries again once that has moved.
    Occupied,
}

/// The removals a pass withheld, and how many files it was weighing them
/// against.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldBack {
    /// Files here that would have been moved to the trash.
    pub deletes_local: usize,
    /// Files on the server that would have gone to its trash.
    pub trashes_remote: usize,
    /// How many files the last pass had agreed on.
    pub present: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// In the order to run them: see [`Action::order`].
    pub actions: Vec<Action>,
    pub held_back: Option<HeldBack>,
}

impl Action {
    /// Where an action goes in a pass, then its path and id: a stable order
    /// whatever order the lists came in. Forgetting first, then what moves
    /// files, then what copies them, and removals last.
    pub fn order(&self) -> (u8, String, String) {
        let (rank, path, id) = match self {
            Action::Forget { id } => (0, String::new(), id.to_string()),
            Action::MoveLocal { id, to, .. } => (1, to.clone(), id.to_string()),
            Action::MoveRemote { id, to_name, .. } => (2, to_name.clone(), id.to_string()),
            Action::Adopt { id, path } => (3, path.clone(), id.to_string()),
            Action::Download { id, path, .. } => (4, path.clone(), id.to_string()),
            Action::Upload { path, .. } => (5, path.clone(), String::new()),
            Action::KeepBoth { id, path, .. } => (6, path.clone(), id.to_string()),
            Action::TrashRemote { id, .. } => (7, String::new(), id.to_string()),
            Action::DeleteLocal { path, .. } => (8, path.clone(), String::new()),
            Action::Skip { id, path, .. } => {
                (9, path.clone(), id.map(|i| i.to_string()).unwrap_or_default())
            }
        };
        (rank, path, id)
    }
}

// ---- names ----------------------------------------------------------------------

/// A path as this mirror compares them: composed (a name typed on one system
/// and listed by another differs only in how an accent is spelled), and folded
/// to lower case where the disk ignores case.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PathKey(String);

impl PathKey {
    pub fn new(path: &str, case_insensitive: bool) -> Self {
        let composed = compose(path);
        Self(if case_insensitive { composed.to_lowercase() } else { composed })
    }
}

/// `text` with the common combining accents joined to the letter before them
/// -- what macOS's file system lists a typed `é` as (`e` and a combining
/// acute) is the one `é` everyone else types. Covers the Latin-1 letters, which
/// is what names in practice differ in; anything beyond them is compared as it
/// is, which at worst treats two spellings of one name as two files.
fn compose(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if ('\u{0300}'..='\u{036f}').contains(&c)
            && let Some(letter) = out.chars().last().and_then(|base| joined(base, c))
        {
            out.pop();
            out.push(letter);
            continue;
        }
        out.push(c);
    }
    out
}

/// The Latin-1 letter that `base` and the combining mark `mark` make, if there
/// is one.
fn joined(base: char, mark: char) -> Option<char> {
    // Capital letters with the code of the one with the grave accent, by mark:
    // grave, acute, circumflex, tilde, diaeresis, ring.
    let upper = base.to_ascii_uppercase();
    let code: u32 = match (upper, mark) {
        ('A', '\u{300}') => 0xC0,
        ('A', '\u{301}') => 0xC1,
        ('A', '\u{302}') => 0xC2,
        ('A', '\u{303}') => 0xC3,
        ('A', '\u{308}') => 0xC4,
        ('A', '\u{30a}') => 0xC5,
        ('C', '\u{327}') => 0xC7,
        ('E', '\u{300}') => 0xC8,
        ('E', '\u{301}') => 0xC9,
        ('E', '\u{302}') => 0xCA,
        ('E', '\u{308}') => 0xCB,
        ('I', '\u{300}') => 0xCC,
        ('I', '\u{301}') => 0xCD,
        ('I', '\u{302}') => 0xCE,
        ('I', '\u{308}') => 0xCF,
        ('N', '\u{303}') => 0xD1,
        ('O', '\u{300}') => 0xD2,
        ('O', '\u{301}') => 0xD3,
        ('O', '\u{302}') => 0xD4,
        ('O', '\u{303}') => 0xD5,
        ('O', '\u{308}') => 0xD6,
        ('U', '\u{300}') => 0xD9,
        ('U', '\u{301}') => 0xDA,
        ('U', '\u{302}') => 0xDB,
        ('U', '\u{308}') => 0xDC,
        ('Y', '\u{301}') => 0xDD,
        _ => return None,
    };
    // The small letters are the capitals' codes plus 0x20.
    char::from_u32(if base.is_ascii_lowercase() { code + 0x20 } else { code })
}

/// Whether `path` is one this mirror can hold: not empty, a path this system
/// accepts, and no part of it a name the walk leaves out (a file there would
/// never be seen again, and would read as removed).
pub fn is_safe_path(path: &str) -> bool {
    !path.is_empty()
        && disk::validate_rel(path).is_ok()
        && path.split('/').all(|part| !disk::is_skipped(part))
}

/// `text` as a label inside a file name: letters, digits, spaces and a few
/// marks, nothing that could end the name or start a path.
pub fn clean_label(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '-' })
        .collect();
    let clean = clean.trim().trim_matches('.').to_string();
    if clean.is_empty() { "this computer".to_string() } else { clean }
}

/// `name` as its stem and its last extension with the dot: `a.tar.gz` is
/// `("a.tar", ".gz")`, `notes` is `("notes", "")`, `.rc` is `(".rc", "")`.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => (&name[..at], &name[at..]),
        _ => (name, ""),
    }
}

/// `folder` as a path prefix: no leading or trailing slash.
fn clean_folder(folder: &str) -> &str {
    folder.trim().trim_matches('/')
}

/// Whether `path` is `folder` or inside it.
fn within(path: &str, folder: &str, case_insensitive: bool) -> bool {
    let folder = clean_folder(folder);
    if folder.is_empty() {
        return false;
    }
    let path = PathKey::new(path, case_insensitive).0;
    let folder = PathKey::new(folder, case_insensitive).0;
    path == folder || path.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/'))
}

/// Why the settings leave a file out, if they do.
pub fn filtered(path: &str, size: u64, opts: &PlanOpts) -> Option<Skipped> {
    let ci = opts.case_insensitive;
    if opts.exclude.iter().any(|folder| within(path, folder, ci)) {
        return Some(Skipped::Excluded);
    }
    let any_included = opts.include.iter().any(|folder| !clean_folder(folder).is_empty());
    if any_included && !opts.include.iter().any(|folder| within(path, folder, ci)) {
        return Some(Skipped::Excluded);
    }
    match opts.max_bytes {
        Some(max) if size > max => Some(Skipped::TooLarge),
        _ => None,
    }
}

/// The server's index, ready to plan against: every name made unique, and each
/// row marked with why it is not synced when it is not.
///
/// The server does not hold sealed files to unique paths (they have no
/// path of their own there, only the folder and name the mirror shows), so two
/// rows can ask for one name. Every computer must settle that the same way, or
/// two of them would rename each other's files for ever: rows are taken oldest
/// first (ids are time-ordered), the oldest keeps the name, and each later one
/// gets its id's last four hex digits in brackets before the extension.
pub fn normalize_remote(mut rows: Vec<MirrorRowLike>, opts: &PlanOpts) -> Vec<Remote> {
    let ci = opts.case_insensitive;
    rows.sort_by_key(|row| row.id);
    let mut taken: HashSet<PathKey> = HashSet::with_capacity(rows.len());
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let safe = is_safe_path(&row.path);
        let mut path = row.path.clone();
        if safe && !taken.insert(PathKey::new(&path, ci)) {
            let (dir, name) = disk::split(&row.path);
            let (stem, extension) = split_extension(name);
            let short = row.id.short();
            let tag = &short[short.len().saturating_sub(4)..];
            let mut n = 1u32;
            loop {
                let label = if n == 1 {
                    format!("{stem} ({tag}){extension}")
                } else {
                    format!("{stem} ({tag} {n}){extension}")
                };
                let candidate = disk::join(dir, &label);
                if taken.insert(PathKey::new(&candidate, ci)) {
                    path = candidate;
                    break;
                }
                n += 1;
            }
        }
        let skip = if safe { filtered(&path, row.size, opts) } else { Some(Skipped::UnsafeName) };
        out.push(Remote {
            id: row.id,
            path,
            hash: row.hash,
            size: row.size,
            sealed: row.sealed,
            missing: row.missing,
            skip,
        });
    }
    out.sort_by(|a, b| (a.path.as_str(), a.id).cmp(&(b.path.as_str(), b.id)));
    out
}

/// A folder at the top of the tree, as the settings page lists them for the
/// person to choose from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopFolder {
    pub name: String,
    pub count: u64,
    pub bytes: u64,
}

/// The folders at the top of what the server holds, with how much is in each.
/// Files at the top level belong to no folder and are not listed. By name.
pub fn top_folders(remote: &[Remote]) -> Vec<TopFolder> {
    let mut by_name: HashMap<&str, (u64, u64)> = HashMap::new();
    for file in remote {
        if file.missing || matches!(file.skip, Some(Skipped::UnsafeName)) {
            continue;
        }
        if let Some((top, _)) = file.path.split_once('/') {
            let entry = by_name.entry(top).or_default();
            entry.0 += 1;
            entry.1 += file.size;
        }
    }
    let mut folders: Vec<TopFolder> = by_name
        .into_iter()
        .map(|(name, (count, bytes))| TopFolder { name: name.to_string(), count, bytes })
        .collect();
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    folders
}

// ---- the plan -------------------------------------------------------------------

/// Whether the server's copy differs from what was agreed. An index row with no
/// hash (the server has never read the file) and the size agreed is taken as
/// unchanged; with another size it is changed, and the download then computes
/// the true hash.
fn remote_changed(base: &Base, remote: &Remote) -> bool {
    if remote.hash.is_empty() { remote.size != base.size } else { remote.hash != base.hash }
}

/// A conflict copy's path beside `path`, not yet taken by anything: `a.txt`
/// becomes `a (conflict Laptop 2026-11-29).txt`, then `... 2).txt`.
fn conflict_path(path: &str, opts: &PlanOpts, taken: &mut HashSet<PathKey>) -> String {
    let (dir, name) = disk::split(path);
    let (stem, extension) = split_extension(name);
    let mut n = 1u32;
    loop {
        let label = if n == 1 {
            format!("{stem} (conflict {} {}){extension}", opts.device, opts.date)
        } else {
            format!("{stem} (conflict {} {} {n}){extension}", opts.device, opts.date)
        };
        let candidate = disk::join(dir, &label);
        if taken.insert(PathKey::new(&candidate, opts.case_insensitive)) {
            return candidate;
        }
        n += 1;
    }
}

/// How a file here compares with what was agreed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Here {
    Gone,
    Same,
    Changed,
}

/// Pair the three lists and say what to do. See the module doc for the rule
/// and its limits; the tests below are its table.
///
/// Deterministic: the same lists in any order give the same actions, in
/// [`Action::order`].
pub fn plan(base: &[Base], local: &[Local], remote: &[Remote], opts: &PlanOpts) -> Plan {
    let ci = opts.case_insensitive;
    let key = |path: &str| PathKey::new(path, ci);

    let mut base: Vec<&Base> = base.iter().collect();
    base.sort_by(|a, b| (a.path.as_str(), a.id).cmp(&(b.path.as_str(), b.id)));
    // Only the files the settings keep are looked at on this side: one left
    // out is not one that vanished.
    let mut local: Vec<&Local> =
        local.iter().filter(|l| filtered(&l.path, l.size, opts).is_none()).collect();
    local.sort_by(|a, b| a.path.cmp(&b.path));
    let mut remote: Vec<&Remote> = remote.iter().collect();
    remote.sort_by(|a, b| (a.path.as_str(), a.id).cmp(&(b.path.as_str(), b.id)));

    let mut local_at: HashMap<PathKey, &Local> = HashMap::with_capacity(local.len());
    for file in &local {
        local_at.entry(key(&file.path)).or_insert(*file);
    }
    let remote_of: HashMap<FileId, &Remote> = remote.iter().map(|r| (r.id, *r)).collect();
    let base_ids: HashSet<FileId> = base.iter().map(|b| b.id).collect();
    let base_paths: HashSet<PathKey> = base.iter().map(|b| key(&b.path)).collect();

    // Every path a conflict copy must not take.
    let mut taken: HashSet<PathKey> = HashSet::new();
    taken.extend(local_at.keys().cloned());
    taken.extend(base_paths.iter().cloned());
    taken.extend(remote.iter().map(|r| key(&r.path)));

    let mut actions: Vec<Action> = Vec::new();
    // Files here that are gone while the server's copy is untouched, for
    // spotting a rename.
    let mut vanished: Vec<(&Base, &Remote)> = Vec::new();
    // Files here that a new server file has been paired with.
    let mut consumed: HashSet<PathKey> = HashSet::new();

    for b in base.iter().copied() {
        // Left out by the settings (or grown past the cap): forgotten, never
        // deleted from either side.
        if filtered(&b.path, b.size, opts).is_some() {
            actions.push(Action::Forget { id: b.id });
            continue;
        }
        let here_file = local_at.get(&key(&b.path)).copied();
        let Some(r) = remote_of.get(&b.id).copied() else {
            // Not in the server's index any more: trashed there, forgotten, or
            // hidden.
            match here_file {
                Some(l) if l.hash == b.hash => actions.push(Action::DeleteLocal {
                    path: b.path.clone(),
                    expect_hash: b.hash.clone(),
                }),
                // An edit made here survives: it goes up as a new file.
                Some(_) => {
                    actions.push(Action::Forget { id: b.id });
                    actions.push(Action::Upload { path: b.path.clone(), replace: None });
                }
                None => actions.push(Action::Forget { id: b.id }),
            }
            continue;
        };
        if r.missing {
            actions.push(Action::Skip {
                id: Some(b.id),
                path: b.path.clone(),
                why: Skipped::Frozen,
            });
            continue;
        }
        if r.skip.is_some() {
            actions.push(Action::Forget { id: b.id });
            continue;
        }

        let changed_there = remote_changed(b, r);
        let moved_there = key(&r.path) != key(&b.path);
        let here = match here_file {
            None => Here::Gone,
            Some(l) if l.hash == b.hash => Here::Same,
            Some(_) => Here::Changed,
        };
        let move_here = || Action::MoveLocal { id: b.id, from: b.path.clone(), to: r.path.clone() };
        let now_at = if moved_there { r.path.clone() } else { b.path.clone() };
        match (here, changed_there) {
            (Here::Same, false) => {
                if moved_there {
                    actions.push(move_here());
                }
            }
            (Here::Same, true) => {
                if moved_there {
                    actions.push(move_here());
                }
                actions.push(Action::Download {
                    id: b.id,
                    path: r.path.clone(),
                    expect_local: Some(b.hash.clone()),
                });
            }
            (Here::Changed, false) => {
                if moved_there {
                    actions.push(move_here());
                }
                actions
                    .push(Action::Upload { path: now_at, replace: Some((b.id, b.hash.clone())) });
            }
            (Here::Changed, true) => {
                let l = here_file.expect("a changed file is there");
                if !r.hash.is_empty() && l.hash == r.hash {
                    if moved_there {
                        actions.push(move_here());
                    }
                    actions.push(Action::Adopt { id: b.id, path: now_at });
                } else {
                    let conflict = conflict_path(&r.path, opts, &mut taken);
                    actions.push(Action::KeepBoth {
                        id: b.id,
                        local: b.path.clone(),
                        path: r.path.clone(),
                        conflict_path: conflict,
                    });
                }
            }
            // The edit there wins over the delete here.
            (Here::Gone, true) => actions.push(Action::Download {
                id: b.id,
                path: r.path.clone(),
                expect_local: None,
            }),
            (Here::Gone, false) => vanished.push((b, r)),
        }
    }

    // Files the server has that the last pass did not know.
    for r in &remote {
        if base_ids.contains(&r.id) {
            continue;
        }
        if let Some(why) = r.skip {
            actions.push(Action::Skip { id: Some(r.id), path: r.path.clone(), why });
            continue;
        }
        if r.missing {
            actions.push(Action::Skip {
                id: Some(r.id),
                path: r.path.clone(),
                why: Skipped::Frozen,
            });
            continue;
        }
        let at = key(&r.path);
        if base_paths.contains(&at) {
            // A file we track sits there and has its own turn this pass.
            actions.push(Action::Skip {
                id: Some(r.id),
                path: r.path.clone(),
                why: Skipped::Occupied,
            });
            continue;
        }
        match local_at.get(&at) {
            None => actions.push(Action::Download {
                id: r.id,
                path: r.path.clone(),
                expect_local: None,
            }),
            Some(l) => {
                consumed.insert(at);
                if !r.hash.is_empty() && l.hash == r.hash {
                    actions.push(Action::Adopt { id: r.id, path: l.path.clone() });
                } else {
                    let conflict = conflict_path(&r.path, opts, &mut taken);
                    actions.push(Action::KeepBoth {
                        id: r.id,
                        local: l.path.clone(),
                        path: r.path.clone(),
                        conflict_path: conflict,
                    });
                }
            }
        }
    }

    // What is here and nobody knows: a rename of something that vanished, or new.
    let untracked: Vec<&Local> = local
        .iter()
        .copied()
        .filter(|l| !base_paths.contains(&key(&l.path)) && !consumed.contains(&key(&l.path)))
        .collect();
    let gone: Vec<(FileId, String, String)> =
        vanished.iter().map(|(b, _)| (b.id, b.hash.clone(), b.path.clone())).collect();
    let fresh: Vec<(String, String)> =
        untracked.iter().map(|l| (l.path.clone(), l.hash.clone())).collect();
    let moves = reconcile::match_moves(&gone, &fresh);
    let moved_to: HashMap<FileId, String> = moves.into_iter().collect();
    let mut renamed_paths: HashSet<PathKey> = HashSet::new();

    for (b, r) in &vanished {
        match moved_to.get(&b.id) {
            Some(new_path) => {
                renamed_paths.insert(key(new_path));
                if key(&r.path) == key(&b.path) {
                    let (dir, name) = disk::split(new_path);
                    actions.push(Action::MoveRemote {
                        id: b.id,
                        to_dir: dir.to_string(),
                        to_name: name.to_string(),
                    });
                } else if key(new_path) == key(&r.path) {
                    // Renamed to the same name on both sides.
                    actions.push(Action::Adopt { id: b.id, path: new_path.clone() });
                } else {
                    // Renamed on both sides, differently: the server wins.
                    actions.push(Action::MoveLocal {
                        id: b.id,
                        from: new_path.clone(),
                        to: r.path.clone(),
                    });
                }
            }
            None => actions.push(Action::TrashRemote { id: b.id, expect_hash: b.hash.clone() }),
        }
    }

    for l in &untracked {
        if !renamed_paths.contains(&key(&l.path)) {
            actions.push(Action::Upload { path: l.path.clone(), replace: None });
        }
    }

    // Removals in bulk are withheld until somebody says so.
    let present = base.len();
    let trashes = actions.iter().filter(|a| matches!(a, Action::TrashRemote { .. })).count();
    let deletes = actions.iter().filter(|a| matches!(a, Action::DeleteLocal { .. })).count();
    let hold_trashes = !opts.confirm_held_back && reconcile::held_back(present, trashes);
    let hold_deletes = !opts.confirm_held_back && reconcile::held_back(present, deletes);
    if hold_trashes {
        actions.retain(|a| !matches!(a, Action::TrashRemote { .. }));
    }
    if hold_deletes {
        actions.retain(|a| !matches!(a, Action::DeleteLocal { .. }));
    }
    let held_back = (hold_trashes || hold_deletes).then_some(HeldBack {
        deletes_local: if hold_deletes { deletes } else { 0 },
        trashes_remote: if hold_trashes { trashes } else { 0 },
        present,
    });

    actions.sort_by_key(Action::order);
    Plan { actions, held_back }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fid(n: u64) -> FileId {
        FileId::parse(&format!("00000000-0000-7000-8000-{n:012x}")).unwrap()
    }

    fn base(n: u64, path: &str, hash: &str) -> Base {
        Base { id: fid(n), path: path.into(), hash: hash.into(), size: 10, mtime_us: 1 }
    }

    fn here(path: &str, hash: &str) -> Local {
        Local { path: path.into(), hash: hash.into(), size: 10, mtime_us: 1 }
    }

    fn there(n: u64, path: &str, hash: &str) -> Remote {
        Remote {
            id: fid(n),
            path: path.into(),
            hash: hash.into(),
            size: 10,
            sealed: true,
            missing: false,
            skip: None,
        }
    }

    fn opts() -> PlanOpts<'static> {
        PlanOpts {
            include: &[],
            exclude: &[],
            max_bytes: None,
            case_insensitive: false,
            confirm_held_back: false,
            device: "Laptop",
            date: "2026-11-29",
        }
    }

    fn run(b: &[Base], l: &[Local], r: &[Remote]) -> Vec<Action> {
        plan(b, l, r, &opts()).actions
    }

    #[test]
    fn a_file_the_same_on_both_sides_needs_nothing() {
        assert!(
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h1")], &[there(1, "a.txt", "h1")])
                .is_empty()
        );
    }

    #[test]
    fn a_file_the_server_renamed_is_renamed_here() {
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h1")], &[there(1, "Docs/b.txt", "h1")]);
        assert_eq!(
            actions,
            [Action::MoveLocal { id: fid(1), from: "a.txt".into(), to: "Docs/b.txt".into() }]
        );
    }

    #[test]
    fn a_file_the_server_changed_is_downloaded_over_the_one_we_know() {
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h1")], &[there(1, "a.txt", "h2")]);
        assert_eq!(
            actions,
            [Action::Download {
                id: fid(1),
                path: "a.txt".into(),
                expect_local: Some("h1".into())
            }]
        );
        // Moved as well: moved first, then fetched into its new place.
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h1")], &[there(1, "b.txt", "h2")]);
        assert_eq!(actions.len(), 2);
        assert!(matches!(actions[0], Action::MoveLocal { .. }));
        assert!(matches!(&actions[1], Action::Download { path, .. } if path == "b.txt"));
    }

    #[test]
    fn a_file_changed_here_replaces_the_servers_if_it_is_still_what_we_knew() {
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h9")], &[there(1, "a.txt", "h1")]);
        assert_eq!(
            actions,
            [Action::Upload { path: "a.txt".into(), replace: Some((fid(1), "h1".into())) }]
        );
        // The server also moved it: ours is moved to follow, then sent.
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h9")], &[there(1, "b.txt", "h1")]);
        assert!(matches!(actions[0], Action::MoveLocal { .. }));
        assert_eq!(
            actions[1],
            Action::Upload { path: "b.txt".into(), replace: Some((fid(1), "h1".into())) }
        );
    }

    #[test]
    fn both_changed_to_the_same_bytes_is_only_recorded() {
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h2")], &[there(1, "a.txt", "h2")]);
        assert_eq!(actions, [Action::Adopt { id: fid(1), path: "a.txt".into() }]);
    }

    #[test]
    fn both_changed_to_different_bytes_keeps_both() {
        let actions =
            run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h2")], &[there(1, "a.txt", "h3")]);
        assert_eq!(
            actions,
            [Action::KeepBoth {
                id: fid(1),
                local: "a.txt".into(),
                path: "a.txt".into(),
                conflict_path: "a (conflict Laptop 2026-11-29).txt".into(),
            }]
        );
    }

    #[test]
    fn a_conflict_name_is_never_one_already_there() {
        let actions = run(
            &[base(1, "a.txt", "h1")],
            &[here("a.txt", "h2"), here("a (conflict Laptop 2026-11-29).txt", "x")],
            &[there(1, "a.txt", "h3")],
        );
        let kept = actions.iter().find_map(|a| match a {
            Action::KeepBoth { conflict_path, .. } => Some(conflict_path.clone()),
            _ => None,
        });
        assert_eq!(kept.as_deref(), Some("a (conflict Laptop 2026-11-29 2).txt"));
    }

    #[test]
    fn a_file_removed_here_goes_to_the_servers_trash_when_nothing_else_happened() {
        let actions = run(&[base(1, "a.txt", "h1")], &[], &[there(1, "a.txt", "h1")]);
        assert_eq!(actions, [Action::TrashRemote { id: fid(1), expect_hash: "h1".into() }]);
    }

    #[test]
    fn an_edit_on_the_server_wins_over_a_delete_here() {
        let actions = run(&[base(1, "a.txt", "h1")], &[], &[there(1, "a.txt", "h2")]);
        assert_eq!(
            actions,
            [Action::Download { id: fid(1), path: "a.txt".into(), expect_local: None }]
        );
    }

    #[test]
    fn a_file_renamed_here_is_renamed_on_the_server_not_deleted_and_sent_again() {
        let actions = run(
            &[base(1, "Docs/a.txt", "h1")],
            &[here("Docs/b.txt", "h1")],
            &[there(1, "Docs/a.txt", "h1")],
        );
        assert_eq!(
            actions,
            [Action::MoveRemote { id: fid(1), to_dir: "Docs".into(), to_name: "b.txt".into() }]
        );
        // Moved to another folder, same name.
        let actions = run(
            &[base(1, "Docs/a.txt", "h1")],
            &[here("Work/a.txt", "h1")],
            &[there(1, "Docs/a.txt", "h1")],
        );
        assert_eq!(
            actions,
            [Action::MoveRemote { id: fid(1), to_dir: "Work".into(), to_name: "a.txt".into() }]
        );
    }

    #[test]
    fn a_rename_is_matched_by_the_same_folder_then_the_same_name() {
        // Two copies of the same bytes appeared; the one beside the old place
        // is the rename.
        let actions = run(
            &[base(1, "Docs/a.txt", "h1")],
            &[here("Elsewhere/z.txt", "h1"), here("Docs/copy.txt", "h1")],
            &[there(1, "Docs/a.txt", "h1")],
        );
        assert!(actions.contains(&Action::MoveRemote {
            id: fid(1),
            to_dir: "Docs".into(),
            to_name: "copy.txt".into()
        }));
        assert!(
            actions.contains(&Action::Upload { path: "Elsewhere/z.txt".into(), replace: None })
        );
    }

    #[test]
    fn renamed_on_both_sides_the_server_wins() {
        let actions = run(
            &[base(1, "a.txt", "h1")],
            &[here("mine.txt", "h1")],
            &[there(1, "theirs.txt", "h1")],
        );
        assert_eq!(
            actions,
            [Action::MoveLocal { id: fid(1), from: "mine.txt".into(), to: "theirs.txt".into() }]
        );
        // The same new name on both: nothing to move.
        let actions = run(
            &[base(1, "a.txt", "h1")],
            &[here("same.txt", "h1")],
            &[there(1, "same.txt", "h1")],
        );
        assert_eq!(actions, [Action::Adopt { id: fid(1), path: "same.txt".into() }]);
    }

    #[test]
    fn a_file_gone_from_the_server_is_moved_to_the_trash_here_if_untouched() {
        let actions = run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h1")], &[]);
        assert_eq!(
            actions,
            [Action::DeleteLocal { path: "a.txt".into(), expect_hash: "h1".into() }]
        );
    }

    #[test]
    fn a_file_gone_from_the_server_but_edited_here_survives_as_a_new_file() {
        let actions = run(&[base(1, "a.txt", "h1")], &[here("a.txt", "h2")], &[]);
        assert_eq!(
            actions,
            [Action::Forget { id: fid(1) }, Action::Upload { path: "a.txt".into(), replace: None }]
        );
    }

    #[test]
    fn a_file_gone_from_both_sides_is_forgotten() {
        assert_eq!(run(&[base(1, "a.txt", "h1")], &[], &[]), [Action::Forget { id: fid(1) }]);
    }

    #[test]
    fn a_file_the_server_has_lost_is_frozen_from_both_sides() {
        let mut lost = there(1, "a.txt", "h1");
        lost.missing = true;
        for here_files in [vec![], vec![here("a.txt", "h1")], vec![here("a.txt", "h9")]] {
            let actions = run(&[base(1, "a.txt", "h1")], &here_files, &[lost.clone()]);
            assert_eq!(
                actions,
                [Action::Skip { id: Some(fid(1)), path: "a.txt".into(), why: Skipped::Frozen }]
            );
        }
    }

    #[test]
    fn a_new_file_on_the_server_is_downloaded_adopted_or_kept_beside_ours() {
        // Nothing here.
        assert_eq!(
            run(&[], &[], &[there(1, "a.txt", "h1")]),
            [Action::Download { id: fid(1), path: "a.txt".into(), expect_local: None }]
        );
        // The same bytes already here.
        assert_eq!(
            run(&[], &[here("a.txt", "h1")], &[there(1, "a.txt", "h1")]),
            [Action::Adopt { id: fid(1), path: "a.txt".into() }]
        );
        // Different bytes: both kept.
        assert_eq!(
            run(&[], &[here("a.txt", "h2")], &[there(1, "a.txt", "h1")]),
            [Action::KeepBoth {
                id: fid(1),
                local: "a.txt".into(),
                path: "a.txt".into(),
                conflict_path: "a (conflict Laptop 2026-11-29).txt".into(),
            }]
        );
        // The server has never read the file: nothing proves them the same.
        assert!(matches!(
            run(&[], &[here("a.txt", "h1")], &[there(1, "a.txt", "")])[0],
            Action::KeepBoth { .. }
        ));
    }

    #[test]
    fn a_new_file_here_is_uploaded() {
        assert_eq!(
            run(&[], &[here("new.txt", "h1")], &[]),
            [Action::Upload { path: "new.txt".into(), replace: None }]
        );
    }

    #[test]
    fn the_first_run_removes_nothing_whatever_the_two_sides_hold() {
        let local: Vec<Local> =
            (0..60).map(|n| here(&format!("l{n}.txt"), &format!("a{n}"))).collect();
        let remote: Vec<Remote> =
            (0..60).map(|n| there(n + 1, &format!("r{n}.txt"), &format!("b{n}"))).collect();
        let planned = plan(&[], &local, &remote, &opts());
        assert!(planned.held_back.is_none());
        assert!(!planned.actions.iter().any(|a| matches!(
            a,
            Action::TrashRemote { .. } | Action::DeleteLocal { .. } | Action::Forget { .. }
        )));
        assert_eq!(planned.actions.len(), 120);
    }

    fn many_gone(total: u64, gone: u64) -> Plan {
        let base_rows: Vec<Base> =
            (0..total).map(|n| base(n + 1, &format!("f{n}.txt"), &format!("h{n}"))).collect();
        let remote: Vec<Remote> =
            (0..total).map(|n| there(n + 1, &format!("f{n}.txt"), &format!("h{n}"))).collect();
        let local: Vec<Local> =
            (gone..total).map(|n| here(&format!("f{n}.txt"), &format!("h{n}"))).collect();
        plan(&base_rows, &local, &remote, &opts())
    }

    #[test]
    fn removals_in_bulk_are_held_back_until_confirmed() {
        // Below the minimum: not held, though all of them vanished.
        let small = many_gone(19, 19);
        assert!(small.held_back.is_none());
        assert_eq!(small.actions.len(), 19);

        // Twenty of thirty: held.
        let held = many_gone(30, 20);
        assert_eq!(
            held.held_back,
            Some(HeldBack { deletes_local: 0, trashes_remote: 20, present: 30 })
        );
        assert!(held.actions.is_empty());

        // Ten of thirty: not held.
        let few = many_gone(30, 10);
        assert!(few.held_back.is_none());
        assert_eq!(few.actions.len(), 10);
    }

    #[test]
    fn held_removals_run_once_the_person_confirms() {
        let base_rows: Vec<Base> =
            (0..30).map(|n| base(n + 1, &format!("f{n}.txt"), &format!("h{n}"))).collect();
        let confirmed = PlanOpts { confirm_held_back: true, ..opts() };
        let planned = plan(
            &base_rows,
            &[],
            &(0..30)
                .map(|n| there(n + 1, &format!("f{n}.txt"), &format!("h{n}")))
                .collect::<Vec<_>>(),
            &confirmed,
        );
        assert!(planned.held_back.is_none());
        assert_eq!(planned.actions.len(), 30);
    }

    #[test]
    fn removals_here_and_on_the_server_are_weighed_separately() {
        // Twenty-five files the server dropped, untouched here: held. Five
        // files removed here: not.
        let mut base_rows = Vec::new();
        let mut local = Vec::new();
        let mut remote = Vec::new();
        for n in 0..30u64 {
            base_rows.push(base(n + 1, &format!("f{n}.txt"), &format!("h{n}")));
            if n < 25 {
                local.push(here(&format!("f{n}.txt"), &format!("h{n}")));
            } else {
                remote.push(there(n + 1, &format!("f{n}.txt"), &format!("h{n}")));
            }
        }
        let planned = plan(&base_rows, &local, &remote, &opts());
        assert_eq!(
            planned.held_back,
            Some(HeldBack { deletes_local: 25, trashes_remote: 0, present: 30 })
        );
        // The five removed here, which are far fewer, go on.
        assert_eq!(
            planned.actions.iter().filter(|a| matches!(a, Action::TrashRemote { .. })).count(),
            5
        );
    }

    #[test]
    fn a_settings_change_forgets_and_never_deletes() {
        let exclude = ["Feed".to_string()];
        let opts = PlanOpts { exclude: &exclude, ..opts() };
        let mut feed = there(1, "Feed/ep.mp3", "h1");
        feed.skip = Some(Skipped::Excluded);
        let planned =
            plan(&[base(1, "Feed/ep.mp3", "h1")], &[here("Feed/ep.mp3", "h1")], &[feed], &opts);
        assert_eq!(planned.actions, [Action::Forget { id: fid(1) }]);

        // And a file left out is not uploaded from here either.
        let planned = plan(&[], &[here("Feed/new.mp3", "h2")], &[], &opts);
        assert!(planned.actions.is_empty());
    }

    #[test]
    fn the_include_list_and_the_size_cap_filter_both_sides() {
        let include = ["Docs".to_string()];
        let opts = PlanOpts { include: &include, max_bytes: Some(5), ..opts() };
        assert_eq!(filtered("Docs/a.txt", 3, &opts), None);
        assert_eq!(filtered("Docs", 3, &opts), None);
        assert_eq!(filtered("Docs/a.txt", 6, &opts), Some(Skipped::TooLarge));
        assert_eq!(filtered("Photos/a.jpg", 3, &opts), Some(Skipped::Excluded));
        assert_eq!(filtered("Documents/a.txt", 3, &opts), Some(Skipped::Excluded));
        assert_eq!(filtered("top.txt", 3, &opts), Some(Skipped::Excluded));
    }

    #[test]
    fn an_excluded_folder_beats_an_included_one() {
        let include = ["Docs".to_string()];
        let exclude = ["Docs/Big".to_string()];
        let opts = PlanOpts { include: &include, exclude: &exclude, ..opts() };
        assert_eq!(filtered("Docs/Big/a.bin", 1, &opts), Some(Skipped::Excluded));
        assert_eq!(filtered("Docs/Small/a.txt", 1, &opts), None);
    }

    #[test]
    fn the_same_lists_in_any_order_give_the_same_actions() {
        let base_rows = vec![
            base(1, "a.txt", "h1"),
            base(2, "b.txt", "h2"),
            base(3, "c.txt", "h3"),
            base(4, "d.txt", "h4"),
        ];
        let local = vec![here("a.txt", "h1"), here("b.txt", "x2"), here("new.txt", "n")];
        let remote = vec![
            there(1, "a.txt", "r1"),
            there(2, "b.txt", "r2"),
            there(3, "c.txt", "h3"),
            there(9, "other.txt", "o"),
        ];
        let forward = plan(&base_rows, &local, &remote, &opts());
        let mut base_rev = base_rows.clone();
        base_rev.reverse();
        let mut local_rev = local.clone();
        local_rev.reverse();
        let mut remote_rev = remote.clone();
        remote_rev.reverse();
        assert_eq!(forward, plan(&base_rev, &local_rev, &remote_rev, &opts()));
    }

    #[test]
    fn two_files_with_one_name_get_a_stable_suffix_oldest_keeps_the_name() {
        let row = |n: u64, path: &str| MirrorRowLike {
            id: fid(n),
            path: path.into(),
            size: 1,
            hash: "h".into(),
            sealed: true,
            missing: false,
        };
        let a = normalize_remote(vec![row(2, "Docs/a.txt"), row(1, "Docs/a.txt")], &opts());
        let b = normalize_remote(vec![row(1, "Docs/a.txt"), row(2, "Docs/a.txt")], &opts());
        assert_eq!(a, b);
        assert_eq!(a.len(), 2);
        let oldest = a.iter().find(|r| r.id == fid(1)).unwrap();
        let newer = a.iter().find(|r| r.id == fid(2)).unwrap();
        assert_eq!(oldest.path, "Docs/a.txt");
        // The last four hex digits of the id: 0002.
        assert_eq!(newer.path, "Docs/a (0002).txt");
    }

    #[test]
    fn names_that_differ_only_in_case_collide_where_the_disk_ignores_case() {
        let row = |n: u64, path: &str| MirrorRowLike {
            id: fid(n),
            path: path.into(),
            size: 1,
            hash: "h".into(),
            sealed: true,
            missing: false,
        };
        let strict = normalize_remote(vec![row(1, "A.txt"), row(2, "a.txt")], &opts());
        assert_eq!(strict.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), ["A.txt", "a.txt"]);
        let folding = PlanOpts { case_insensitive: true, ..opts() };
        let folded = normalize_remote(vec![row(1, "A.txt"), row(2, "a.txt")], &folding);
        assert!(folded.iter().any(|r| r.path == "A.txt"));
        assert!(folded.iter().any(|r| r.path == "a (0002).txt"));
    }

    #[test]
    fn a_name_spelled_two_ways_is_one_name() {
        // "é" as one character and as an "e" and a combining acute.
        let composed = "caf\u{e9}.txt";
        let decomposed = "cafe\u{301}.txt";
        assert_eq!(PathKey::new(composed, false), PathKey::new(decomposed, false));
        assert_ne!(PathKey::new("cafe.txt", false), PathKey::new(composed, false));
        assert_eq!(PathKey::new("CAF\u{c9}.txt", true), PathKey::new(decomposed, true));
        let row = |n: u64, path: &str| MirrorRowLike {
            id: fid(n),
            path: path.into(),
            size: 1,
            hash: "h".into(),
            sealed: true,
            missing: false,
        };
        let rows = normalize_remote(vec![row(1, composed), row(2, decomposed)], &opts());
        assert_ne!(rows[0].path, rows[1].path, "the two are told apart, and both kept");
    }

    #[test]
    fn a_name_this_computer_cannot_keep_is_skipped_not_synced() {
        let row = |path: &str| MirrorRowLike {
            id: fid(1),
            path: path.into(),
            size: 1,
            hash: "h".into(),
            sealed: true,
            missing: false,
        };
        for bad in ["", ".hidden", "Docs/.secret", "a//b", "../up.txt", "x/y.part", ".jatayu/a"] {
            let rows = normalize_remote(vec![row(bad)], &opts());
            assert_eq!(rows[0].skip, Some(Skipped::UnsafeName), "{bad:?}");
        }
        let rows = normalize_remote(vec![row("Docs/fine.txt")], &opts());
        assert_eq!(rows[0].skip, None);
    }

    #[test]
    fn rows_over_the_cap_or_outside_the_folders_are_marked() {
        let row = |n: u64, path: &str, size: u64| MirrorRowLike {
            id: fid(n),
            path: path.into(),
            size,
            hash: "h".into(),
            sealed: true,
            missing: false,
        };
        let exclude = ["Feed".to_string()];
        let opts = PlanOpts { exclude: &exclude, max_bytes: Some(100), ..opts() };
        let rows = normalize_remote(
            vec![row(1, "Feed/a.mp3", 1), row(2, "Docs/big.bin", 101), row(3, "Docs/ok.txt", 100)],
            &opts,
        );
        let skip = |id: u64| rows.iter().find(|r| r.id == fid(id)).unwrap().skip;
        assert_eq!(skip(1), Some(Skipped::Excluded));
        assert_eq!(skip(2), Some(Skipped::TooLarge));
        assert_eq!(skip(3), None);
    }

    #[test]
    fn the_top_folders_are_counted_by_name_and_loose_files_are_left_out() {
        let mut a = there(1, "Docs/a.txt", "h");
        a.size = 5;
        let mut b = there(2, "Docs/sub/b.txt", "h");
        b.size = 7;
        let loose = there(3, "loose.txt", "h");
        let mut gone = there(4, "Photos/p.jpg", "h");
        gone.missing = true;
        assert_eq!(
            top_folders(&[a, b, loose, gone]),
            [TopFolder { name: "Docs".into(), count: 2, bytes: 12 }]
        );
    }

    #[test]
    fn a_device_name_cannot_end_a_file_name() {
        assert_eq!(clean_label("Hari's MacBook/Pro"), "Hari-s MacBook-Pro");
        assert_eq!(clean_label("  "), "this computer");
        assert_eq!(clean_label("..."), "this computer");
    }
}
