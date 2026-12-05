//! The vault folder as a whole: checks before anything is written, carrying
//! what is not rewritten, and the final swap.

use crate::files::{self, DirKind};
use crate::{Result, fail};
use jatayu_core::lockfile::{self, VaultLock};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What `preflight` found.
#[derive(Debug, Clone)]
pub struct Preflight {
    /// Bytes the new tree will need, roughly.
    pub needed: u64,
    /// Bytes free where the new tree goes.
    pub free: u64,
    /// Things worth telling the person (dropped indexes, extracts...).
    pub notes: Vec<String>,
    /// The new tree is on the vault's filesystem: hard links and the final
    /// renames work. A real upgrade needs it; a dry run elsewhere copies.
    pub same_filesystem: bool,
}

/// Where `swap` keeps the original: `<vault>.pre-1.0`.
pub fn kept_path(old_root: &Path) -> PathBuf {
    let mut name = old_root.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "vault".into());
    name.push(".pre-1.0");
    old_root.with_file_name(name)
}

/// The first regular file under `dir`, if any (links are not followed):
/// what makes a spool hold a recording. Empty folders -- the app leaves
/// `spool/recordings/` behind once a recording is done -- are nothing.
fn first_file(dir: &Path) -> Result<Option<PathBuf>> {
    for entry in std::fs::read_dir(dir).map_err(|e| fail!("cannot read {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| fail!("cannot read {}: {e}", dir.display()))?;
        let kind =
            entry.file_type().map_err(|e| fail!("cannot stat {}: {e}", entry.path().display()))?;
        if kind.is_dir() {
            if let Some(found) = first_file(&entry.path())? {
                return Ok(Some(found));
            }
        } else {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The device a path lives on (its parent's, for a path not made yet).
#[cfg(unix)]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().map(|m| m.dev())
}
#[cfg(not(unix))]
fn device(_path: &Path) -> Option<u64> {
    None
}

/// Entries of the vault folder this tool has a rule for. `vault.checked` is
/// the integrity check's stamp after a clean close, `vault.checked.open` the
/// same stamp while (or since) a process had the store open.
const ROOT_FILES: &[&str] =
    &["vault.json", "vault.json.bak", "vault.lock", "vault.checked", "vault.checked.open"];
const ROOT_DIRS: &[&str] = &["store", "mail-index", "spool", "models"];
/// What is not carried into the new tree (rebuilt, scratch, or per-process).
const NOT_CARRIED: &[&str] = &[
    "vault.json",
    "vault.json.bak",
    "vault.lock",
    // The new database has never been checked: its first opening checks it.
    "vault.checked",
    "vault.checked.open",
    "store",
    "mail-index",
    "spool",
];

/// The vault locks this process holds, kept for the whole run: dropping one
/// would let the app open the vault between the checks and the swap.
static LOCKS: Mutex<Vec<(PathBuf, VaultLock)>> = Mutex::new(Vec::new());

/// Take the vault's write lock exclusively and keep it until the process ends.
fn hold_lock(old_root: &Path) -> Result<()> {
    let key = old_root.canonicalize().unwrap_or_else(|_| old_root.to_path_buf());
    let mut held = LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    if held.iter().any(|(p, _)| *p == key) {
        return Ok(());
    }
    match lockfile::acquire(old_root)
        .map_err(|e| fail!("cannot lock {}: {e}", old_root.display()))?
    {
        Some(lock) => {
            held.push((key, lock));
            Ok(())
        }
        None => Err(fail!(
            "the vault is open ({}); quit Jatayu (and its service, tray and any `jatayu serve`) and run this again",
            lockfile::holder(old_root)
                .map_or_else(|| "another process holds its lock".to_string(), |h| h.to_string())
        )),
    }
}

/// Total bytes of the regular files under `path` (links are not followed).
fn tree_size(path: &Path) -> Result<u64> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| fail!("cannot stat {}: {e}", path.display()))?;
    if meta.is_dir() {
        let mut total = 0;
        for entry in
            std::fs::read_dir(path).map_err(|e| fail!("cannot read {}: {e}", path.display()))?
        {
            total += tree_size(
                &entry.map_err(|e| fail!("cannot read {}: {e}", path.display()))?.path(),
            )?;
        }
        Ok(total)
    } else {
        Ok(meta.len())
    }
}

/// Refuse to start unless the vault is closed (nothing holds its lock), no
/// recording is spooled, every entry under the vault folder and `store/` is
/// one this tool has a rule for, and there is room for the new tree at `new_root`.
///
/// Takes the vault's lock and keeps it for the rest of the process.
pub fn preflight(old_root: &Path, new_root: &Path) -> Result<Preflight> {
    if !old_root.join("vault.json").is_file() {
        return Err(fail!("{} is not a vault folder (no vault.json)", old_root.display()));
    }
    hold_lock(old_root)?;
    let mut notes = Vec::new();

    // Every entry of the vault folder is one this tool has a rule for.
    let mut unknown = Vec::new();
    for entry in
        std::fs::read_dir(old_root).map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?
    {
        let entry = entry.map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        let known = if is_dir {
            ROOT_DIRS.contains(&name.as_str())
        } else {
            ROOT_FILES.contains(&name.as_str())
        };
        if !known {
            unknown.push(name);
        }
    }
    let store = old_root.join("store");
    if store.is_dir() {
        for (name, kind) in files::store_entries(&store)? {
            if kind == DirKind::Unknown {
                unknown.push(format!("store/{name}"));
            }
        }
    }
    if !unknown.is_empty() {
        unknown.sort();
        return Err(fail!(
            "the vault holds {} this tool has no rule for, and will not guess: {}",
            if unknown.len() == 1 { "an entry" } else { "entries" },
            unknown.join(", ")
        ));
    }

    // A recording in progress (or one that was never finished) lives in the
    // spool as files; the empty folders a finished one leaves are nothing.
    let spool = old_root.join("spool");
    if spool.is_dir()
        && let Some(file) = first_file(&spool)?
    {
        return Err(fail!(
            "{} holds a meeting recording that was not finished ({}); open Jatayu once and let it finish or discard it first",
            spool.display(),
            file.display()
        ));
    }

    // Where the original will be kept must be free now, not after the build.
    let kept = kept_path(old_root);
    if std::fs::symlink_metadata(&kept).is_ok() {
        return Err(fail!(
            "{} already exists (an earlier upgrade's original?); move it away first",
            kept.display()
        ));
    }

    // The new tree goes into an empty place, beside the old one, not inside it.
    if new_root.exists() {
        let empty = new_root.is_dir()
            && std::fs::read_dir(new_root)
                .map_err(|e| fail!("cannot read {}: {e}", new_root.display()))?
                .next()
                .is_none();
        if !empty {
            return Err(fail!(
                "{} already exists and is not empty; remove it or choose another with --to",
                new_root.display()
            ));
        }
    }
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let parent = new_root.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !parent.is_dir() {
        return Err(fail!("{} does not exist", parent.display()));
    }
    if canon(parent).join(new_root.file_name().unwrap_or_default()).starts_with(canon(old_root)) {
        return Err(fail!("the new tree cannot go inside the vault folder"));
    }

    // Room: 1.1 x the bytes of store/ (the new tree rewrites everything in
    // it), plus whatever cannot be hard-linked when the new tree is on
    // another filesystem.
    let same_filesystem = match (device(old_root), device(parent)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    let mut needed = if store.is_dir() { tree_size(&store)? / 10 * 11 } else { 0 };
    if !same_filesystem {
        for entry in std::fs::read_dir(old_root)
            .map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?
        {
            let entry = entry.map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?;
            if !NOT_CARRIED.contains(&entry.file_name().to_string_lossy().as_ref()) {
                needed += tree_size(&entry.path())?;
            }
        }
        notes.push(format!(
            "{} is on another filesystem: everything is copied, and only a dry run can go there",
            parent.display()
        ));
    }
    let free = match jatayu_core::fsutil::available_space(parent) {
        Some(free) => free,
        None => {
            notes.push(format!("could not tell how much room {} has", parent.display()));
            u64::MAX
        }
    };
    if free < needed {
        return Err(fail!(
            "not enough room at {}: the new tree needs about {} MiB and {} MiB are free",
            parent.display(),
            needed / (1 << 20),
            free / (1 << 20)
        ));
    }

    // The database must be read with its write-ahead log.
    let wal = store.join("jatayu.db-wal");
    if std::fs::metadata(&wal).is_ok_and(|m| m.len() > 0) {
        notes.push(
            "the database has an un-checkpointed write-ahead log (the app did not close cleanly); it is read together \
             with the database, and the original files are left as they are"
                .into(),
        );
    }
    if old_root.join("mail-index").is_dir() {
        notes.push(
            "the mail search index is not carried over; it is rebuilt in the background".into(),
        );
    }
    if files::extracts_index_dir(&store).is_some() {
        notes.push("the documents search index is not carried over; it is rebuilt".into());
    }
    let temps = files::leftover_temp_files(&store)?;
    if !temps.is_empty() {
        notes.push(format!(
            "{} leftover scratch file(s) in the file stores are not carried over",
            temps.len()
        ));
    }
    Ok(Preflight { needed, free, notes, same_filesystem })
}

/// Copy a tree for real (symbolic links are recreated, not followed).
fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(from)
        .map_err(|e| fail!("cannot stat {}: {e}", from.display()))?;
    if meta.file_type().is_symlink() {
        #[cfg(unix)]
        {
            let target = std::fs::read_link(from)
                .map_err(|e| fail!("cannot read link {}: {e}", from.display()))?;
            return std::os::unix::fs::symlink(&target, to)
                .map_err(|e| fail!("cannot link {}: {e}", to.display()));
        }
        #[cfg(not(unix))]
        return Err(fail!("{} is a symbolic link", from.display()));
    }
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| fail!("cannot create {}: {e}", to.display()))?;
        for entry in
            std::fs::read_dir(from).map_err(|e| fail!("cannot read {}: {e}", from.display()))?
        {
            let entry = entry.map_err(|e| fail!("cannot read {}: {e}", from.display()))?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map_err(|e| fail!("cannot copy {}: {e}", from.display()))?;
        std::fs::File::open(to)
            .and_then(|f| f.sync_all())
            .map_err(|e| fail!("cannot sync {}: {e}", to.display()))
    }
}

/// Every regular file under `root`, by path relative to it, with its length.
fn listing(root: &Path) -> Result<std::collections::BTreeMap<PathBuf, u64>> {
    fn walk(
        root: &Path,
        dir: &Path,
        out: &mut std::collections::BTreeMap<PathBuf, u64>,
    ) -> Result<()> {
        for entry in
            std::fs::read_dir(dir).map_err(|e| fail!("cannot read {}: {e}", dir.display()))?
        {
            let entry = entry.map_err(|e| fail!("cannot read {}: {e}", dir.display()))?;
            let meta = std::fs::symlink_metadata(entry.path())
                .map_err(|e| fail!("cannot stat {}: {e}", entry.path().display()))?;
            if meta.is_dir() {
                walk(root, &entry.path(), out)?;
            } else if meta.is_file() {
                out.insert(
                    entry.path().strip_prefix(root).unwrap_or(&entry.path()).to_path_buf(),
                    meta.len(),
                );
            }
        }
        Ok(())
    }
    let mut out = std::collections::BTreeMap::new();
    walk(root, root, &mut out)?;
    Ok(out)
}

/// Hard-link a tree file by file, copying a file where a link is refused
/// (another filesystem).
fn link_tree(from: &Path, to: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(from)
        .map_err(|e| fail!("cannot stat {}: {e}", from.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(to).map_err(|e| fail!("cannot create {}: {e}", to.display()))?;
        for entry in
            std::fs::read_dir(from).map_err(|e| fail!("cannot read {}: {e}", from.display()))?
        {
            let entry = entry.map_err(|e| fail!("cannot read {}: {e}", from.display()))?;
            link_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else if meta.file_type().is_symlink() {
        copy_tree(from, to)
    } else if std::fs::hard_link(from, to).is_ok() {
        Ok(())
    } else {
        std::fs::copy(from, to)
            .map(|_| ())
            .map_err(|e| fail!("cannot copy {}: {e}", from.display()))
    }
}

/// Carry everything the upgrade does not rewrite from `old_root` to
/// `new_root`: the Matrix store (copied), downloaded models and other
/// non-vault folders (hard-linked when possible). Drops what is rebuilt
/// (mail-index/, extracts/index/) and the old database's links.
pub fn carry_unchanged(old_root: &Path, new_root: &Path) -> Result<()> {
    let chat = old_root.join("store").join("chat");
    if std::fs::symlink_metadata(&chat).is_ok() {
        let copy = new_root.join("store").join("chat");
        copy_tree(&chat, &copy)?;
        // The Matrix store holds the bot's device identity: the copy must be
        // the same files, byte count for byte count.
        if listing(&chat)? != listing(&copy)? {
            return Err(fail!("the copy of {} differs from the original", chat.display()));
        }
    }
    for entry in
        std::fs::read_dir(old_root).map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?
    {
        let entry = entry.map_err(|e| fail!("cannot read {}: {e}", old_root.display()))?;
        if NOT_CARRIED.contains(&entry.file_name().to_string_lossy().as_ref()) {
            continue;
        }
        link_tree(&entry.path(), &new_root.join(entry.file_name()))?;
    }
    let spool = new_root.join("spool");
    std::fs::create_dir_all(&spool).map_err(|e| fail!("cannot create {}: {e}", spool.display()))?;
    Ok(())
}

/// Put the new tree where the old one was: `old_root` -> `<old_root>.pre-1.0`,
/// `new_root` -> `old_root`. Returns where the original went.
pub fn swap(old_root: &Path, new_root: &Path) -> Result<PathBuf> {
    let kept = kept_path(old_root);
    if std::fs::symlink_metadata(&kept).is_ok() {
        return Err(fail!("{} already exists; move it away first", kept.display()));
    }
    std::fs::rename(old_root, &kept)
        .map_err(|e| fail!("cannot move {} to {}: {e}", old_root.display(), kept.display()))?;
    if let Err(e) = std::fs::rename(new_root, old_root) {
        // Put the original back so the vault is where it was.
        let outcome = match std::fs::rename(&kept, old_root) {
            Ok(()) => "the original was put back".to_string(),
            Err(_) => format!(
                "the original is at {kept} and NOT in its place: move it back by hand with `mv {kept} {old}`",
                kept = kept.display(),
                old = old_root.display()
            ),
        };
        return Err(fail!("cannot move {} into place: {e} ({outcome})", new_root.display()));
    }
    if let Some(parent) = old_root.parent().filter(|p| !p.as_os_str().is_empty())
        && let Ok(dir) = std::fs::File::open(parent)
    {
        let _ = dir.sync_all();
    }
    println!("  upgraded vault: {}", old_root.display());
    println!("  original:       {}", kept.display());
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault(root: &Path) {
        std::fs::create_dir_all(root.join("store/media")).unwrap();
        std::fs::create_dir_all(root.join("store/chat/sub")).unwrap();
        std::fs::create_dir_all(root.join("models/m")).unwrap();
        std::fs::create_dir_all(root.join("mail-index")).unwrap();
        std::fs::create_dir_all(root.join("spool")).unwrap();
        std::fs::write(root.join("vault.json"), b"{}").unwrap();
        // As a vault the app closed cleanly leaves it.
        std::fs::write(root.join("vault.checked"), b"1796400000").unwrap();
        std::fs::write(root.join("store/jatayu.db"), b"db").unwrap();
        std::fs::write(root.join("store/chat/sub/state"), b"matrix").unwrap();
        std::fs::write(root.join("models/m/weights"), b"weights").unwrap();
        std::fs::write(root.join("mail-index/seg"), b"index").unwrap();
    }

    #[test]
    fn preflight_passes_then_refuses_what_it_should() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        vault(&root);
        let new_root = dir.path().join("vault.upgrade-new");
        let found = preflight(&root, &new_root).unwrap();
        assert!(found.free > found.needed);
        assert!(found.notes.iter().any(|n| n.contains("mail search index")));

        // Held: a second claim from anywhere else is refused.
        assert!(lockfile::acquire(&root).unwrap().is_none());

        std::fs::write(root.join("spool/rec.chunk"), b"x").unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("recording"));
        std::fs::remove_file(root.join("spool/rec.chunk")).unwrap();

        // What a finished recording leaves -- empty folders -- is nothing; a
        // sealed chunk inside them is an unfinished recording.
        std::fs::create_dir_all(root.join("spool/recordings/0190")).unwrap();
        assert!(preflight(&root, &new_root).is_ok());
        std::fs::write(root.join("spool/recordings/0190/mic-0.sealed"), b"x").unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("recording"));
        std::fs::remove_dir_all(root.join("spool/recordings")).unwrap();

        // An earlier upgrade's original in the way is refused before any work.
        let kept = kept_path(&root);
        std::fs::create_dir(&kept).unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("pre-1.0"));
        std::fs::remove_dir(&kept).unwrap();

        std::fs::write(root.join("stray.txt"), b"x").unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("stray.txt"));
        std::fs::remove_file(root.join("stray.txt")).unwrap();
        std::fs::create_dir(root.join("store/odd")).unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("store/odd"));
        std::fs::remove_dir(root.join("store/odd")).unwrap();

        std::fs::create_dir_all(&new_root).unwrap();
        std::fs::write(new_root.join("something"), b"x").unwrap();
        assert!(preflight(&root, &new_root).unwrap_err().to_string().contains("not empty"));
        std::fs::remove_file(new_root.join("something")).unwrap();
        preflight(&root, &new_root).unwrap();
        assert!(preflight(&root, &root.join("inside")).unwrap_err().to_string().contains("inside"));
    }

    #[test]
    fn carry_and_swap() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        vault(&root);
        std::fs::write(root.join("vault.lock"), b"1 host").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("jatayu.db", root.join("store/everyday.db")).unwrap();
        let new_root = dir.path().join("vault.upgrade-new");
        std::fs::create_dir_all(new_root.join("store")).unwrap();
        std::fs::write(new_root.join("vault.json"), b"{\"format\":2}").unwrap();

        carry_unchanged(&root, &new_root).unwrap();
        assert_eq!(std::fs::read(new_root.join("store/chat/sub/state")).unwrap(), b"matrix");
        assert_eq!(std::fs::read(new_root.join("models/m/weights")).unwrap(), b"weights");
        assert!(new_root.join("spool").read_dir().unwrap().next().is_none());
        for gone in
            ["mail-index", "vault.lock", "vault.checked", "store/jatayu.db", "store/everyday.db"]
        {
            assert!(!new_root.join(gone).exists(), "{gone} must not be carried");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let (a, b) = (
                std::fs::metadata(root.join("models/m/weights")).unwrap(),
                std::fs::metadata(new_root.join("models/m/weights")).unwrap(),
            );
            assert_eq!(a.ino(), b.ino(), "models are hard-linked");
            let (a, b) = (
                std::fs::metadata(root.join("store/chat/sub/state")).unwrap(),
                std::fs::metadata(new_root.join("store/chat/sub/state")).unwrap(),
            );
            assert_ne!(a.ino(), b.ino(), "the chat store is a real copy");
        }

        let kept = swap(&root, &new_root).unwrap();
        assert_eq!(kept, dir.path().join("vault.pre-1.0"));
        assert_eq!(std::fs::read(root.join("vault.json")).unwrap(), b"{\"format\":2}");
        assert_eq!(std::fs::read(kept.join("store/jatayu.db")).unwrap(), b"db");
        assert!(!new_root.exists());

        // A second swap will not overwrite the kept original.
        let again = dir.path().join("vault.upgrade-new");
        std::fs::create_dir(&again).unwrap();
        assert!(swap(&root, &again).unwrap_err().to_string().contains("already exists"));
        assert!(again.exists() && root.join("vault.json").exists());
    }
}
