//! What is on this computer's disk under the mirror's root, with a hash for
//! each file.
//!
//! The walk is the files folder's own ([`disk::Folder::walk`]): every file,
//! depth first, leaving out dotted names, `.jatayu`, sync tools' scratch files
//! and system litter, and never following a symlink. Reading a whole library
//! every pass would be most of the pass, so a file whose size and modification
//! time are what the last pass recorded keeps the hash it had; only a file that
//! differs in either is read.

use super::plan::{Base, Local};
use jatayu_core::files::disk::{DiskFile, Folder};
use jatayu_service::error::CommandResult;
use std::collections::HashMap;

/// The hash the last pass recorded for `file`, if its size and time are still
/// what they were then.
pub fn known_hash<'a>(file: &DiskFile, known: &HashMap<&str, &'a Base>) -> Option<&'a str> {
    let base = known.get(file.path.as_str())?;
    (base.size == file.size && base.mtime_us == file.modified_us && !base.hash.is_empty())
        .then_some(base.hash.as_str())
}

/// Every file under `folder`, hashed. A file that cannot be read (it went away
/// between the walk and the read, or is locked by another program) is left out
/// of this pass.
///
/// Blocking: call it from [`jatayu_service::blocking`].
pub fn scan(folder: &Folder, base: &[Base]) -> CommandResult<Vec<Local>> {
    let known: HashMap<&str, &Base> = base.iter().map(|b| (b.path.as_str(), b)).collect();
    let mut found = Vec::new();
    for file in folder.walk()? {
        let hash = match known_hash(&file, &known) {
            Some(hash) => hash.to_string(),
            None => match folder.hash(&file.path) {
                Ok(hash) => hash,
                Err(e) => {
                    tracing::debug!(error = %e, "mirror: a file could not be read this pass");
                    continue;
                }
            },
        };
        found.push(Local { path: file.path, hash, size: file.size, mtime_us: file.modified_us });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::files::disk;
    use jatayu_core::id::FileId;

    fn base(path: &str, hash: &str, size: u64, mtime_us: i64) -> Base {
        Base {
            id: FileId::parse("00000000-0000-7000-8000-000000000001").unwrap(),
            path: path.into(),
            hash: hash.into(),
            size,
            mtime_us,
        }
    }

    #[test]
    fn a_file_that_looks_as_it_did_keeps_its_hash_and_one_that_does_not_is_read() {
        let file = DiskFile { path: "a.txt".into(), size: 5, modified_us: 100 };
        let same = base("a.txt", "known", 5, 100);
        let known: HashMap<&str, &Base> = HashMap::from([("a.txt", &same)]);
        assert_eq!(known_hash(&file, &known), Some("known"));

        let other_time = base("a.txt", "known", 5, 101);
        let known: HashMap<&str, &Base> = HashMap::from([("a.txt", &other_time)]);
        assert_eq!(known_hash(&file, &known), None);

        let other_size = base("a.txt", "known", 6, 100);
        let known: HashMap<&str, &Base> = HashMap::from([("a.txt", &other_size)]);
        assert_eq!(known_hash(&file, &known), None);

        // A record with no hash is not one to trust.
        let unhashed = base("a.txt", "", 5, 100);
        let known: HashMap<&str, &Base> = HashMap::from([("a.txt", &unhashed)]);
        assert_eq!(known_hash(&file, &known), None);

        assert_eq!(known_hash(&file, &HashMap::new()), None);
    }

    #[test]
    fn a_scan_finds_files_at_any_depth_hashed_and_leaves_out_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Docs/sub")).unwrap();
        std::fs::create_dir_all(dir.path().join(".jatayu")).unwrap();
        std::fs::write(dir.path().join("top.txt"), b"top").unwrap();
        std::fs::write(dir.path().join("Docs/sub/deep.txt"), b"deep").unwrap();
        std::fs::write(dir.path().join(".hidden"), b"x").unwrap();
        std::fs::write(dir.path().join(".jatayu/mirror.json"), b"{}").unwrap();
        std::fs::write(dir.path().join("half.part"), b"x").unwrap();

        let found = scan(&Folder::new(dir.path()), &[]).unwrap();
        let mut paths: Vec<&str> = found.iter().map(|l| l.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(paths, ["Docs/sub/deep.txt", "top.txt"]);
        let top = found.iter().find(|l| l.path == "top.txt").unwrap();
        assert_eq!(top.size, 3);
        assert_eq!(top.hash, disk::hash_reader(&b"top"[..]).unwrap().1);
    }
}
