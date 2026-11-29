//! What the person chose about each connection's mirror, kept on this
//! computer only.
//!
//! A file beside the application's other settings, `mirror.json`, written the
//! way `remotes.rs` writes its own: atomically, in a private folder. Keyed by
//! the connection's id, because a mirror is a feature of a *connection* (the
//! person on one server from this computer), not of the vault on the other end:
//! it is never sent to the server and never shows in the vault.
//!
//! Off by default. A mirror puts a plain copy of the person's files on this
//! computer's disk, which is a choice about this computer, so it is the person's
//! to make and nothing turns it on for them.
//!
//! Beside it, `mirror-state.json` remembers which root a connection has synced
//! before. It is the one fact that tells a folder that has *lost* its marker --
//! a drive not mounted -- from one that never had it, and it cannot live in the
//! folder it is about.

use super::manifest;
use super::plan::clean_label;
use jatayu_core::files::disk;
use jatayu_server::client::Connection;
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FILE: &str = "mirror.json";
const MEMORY: &str = "mirror-state.json";

/// One writer at a time: both files are read, changed and written whole.
static WRITING: Mutex<()> = Mutex::new(());

/// What one connection's mirror is set to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MirrorSettings {
    /// Whether a copy of the files is kept on this computer.
    pub enabled: bool,
    /// Where, as an absolute path. `None` is [`default_root`].
    pub root: Option<String>,
    /// Folders to keep, relative to the root. Empty is all of them.
    pub include: Vec<String>,
    /// Folders to leave out. Podcast downloads can be huge, so `Feed` is left
    /// out until the person says otherwise.
    pub exclude: Vec<String>,
    /// Files over this many megabytes are neither fetched nor sent.
    pub max_mb: Option<u64>,
}

impl Default for MirrorSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            root: None,
            include: Vec::new(),
            exclude: vec!["Feed".to_string()],
            max_mb: None,
        }
    }
}

impl MirrorSettings {
    /// The size cap in bytes.
    pub fn max_bytes(&self) -> Option<u64> {
        self.max_mb.map(|mb| mb.saturating_mul(1024 * 1024))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    connections: BTreeMap<String, MirrorSettings>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Memory {
    /// The root each connection last finished a pass in.
    #[serde(default)]
    synced: BTreeMap<String, String>,
}

fn file_path() -> PathBuf {
    jatayu_vault::config_dir().join(FILE)
}

fn memory_path() -> PathBuf {
    jatayu_vault::config_dir().join(MEMORY)
}

fn read<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write<T: Serialize>(path: &Path, value: &T, tag: &str) -> CommandResult<()> {
    if let Some(parent) = path.parent() {
        jatayu_core::fsutil::create_private_dir(parent)
            .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", parent.display())))?;
    }
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?;
    jatayu_core::fsutil::write_atomic(path, text.as_bytes(), tag)
        .map_err(|e| CommandError::new(codes::IO, e.to_string()))
}

/// `connection`'s settings: what was saved, or the defaults (off).
pub fn load(connection: &str) -> MirrorSettings {
    read::<File>(&file_path()).connections.remove(connection).unwrap_or_default()
}

/// Save `settings` for `connection`.
pub fn save(connection: &str, settings: &MirrorSettings) -> CommandResult<()> {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = file_path();
    let mut file: File = read(&path);
    file.connections.insert(connection.to_string(), settings.clone());
    write(&path, &file, "mirror settings")
}

/// Drop everything kept for `connection`, when it is forgotten. The files in
/// the folder are the person's and stay.
#[allow(dead_code)]
pub fn forget(connection: &str) {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = file_path();
    let mut file: File = read(&path);
    if file.connections.remove(connection).is_some() {
        let _ = write(&path, &file, "mirror settings");
    }
    let path = memory_path();
    let mut memory: Memory = read(&path);
    if memory.synced.remove(connection).is_some() {
        let _ = write(&path, &memory, "mirror state");
    }
}

/// Note that `connection` finished a pass in `root`.
pub fn remember_synced(connection: &str, root: &Path) {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = memory_path();
    let mut memory: Memory = read(&path);
    let here = root.to_string_lossy().into_owned();
    if memory.synced.get(connection) != Some(&here) {
        memory.synced.insert(connection.to_string(), here);
        let _ = write(&path, &memory, "mirror state");
    }
}

/// Whether `connection` has finished a pass in `root` before.
pub fn synced_before(connection: &str, root: &Path) -> bool {
    read::<Memory>(&memory_path())
        .synced
        .get(connection)
        .is_some_and(|r| r == &root.to_string_lossy())
}

/// Where the mirror goes when the person has not chosen: `~/Jatayu`, the same
/// default the files folder has -- unless that already holds a vault's files
/// folder or another account's mirror, in which case `~/Jatayu (<connection
/// name>)`, so two accounts on one computer never share a folder.
pub fn default_root(connection: &Connection) -> PathBuf {
    let Some(preferred) = disk::default_folder() else {
        return PathBuf::from(jatayu_core::files::DEFAULT_FOLDER_NAME);
    };
    let taken = manifest::is_vault_folder(&preferred)
        || match manifest::read(&preferred) {
            Ok(Some(record)) => !manifest::belongs(&record, connection),
            Ok(None) => false,
            Err(_) => true,
        };
    if taken {
        preferred.with_file_name(format!(
            "{} ({})",
            jatayu_core::files::DEFAULT_FOLDER_NAME,
            clean_label(&connection.name)
        ))
    } else {
        preferred
    }
}

/// The folder `settings` mean for `connection`.
pub fn root_of(connection: &Connection, settings: &MirrorSettings) -> PathBuf {
    match settings.root.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(root) => PathBuf::from(root),
        None => default_root(connection),
    }
}

/// `settings` as they are kept: folder names without slashes or repeats, an
/// empty path or a zero cap meaning none.
pub fn tidy(mut settings: MirrorSettings) -> MirrorSettings {
    fn folders(list: Vec<String>) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for item in list {
            let item = item.trim().trim_matches('/').trim().to_string();
            if !item.is_empty() && !seen.contains(&item) {
                seen.push(item);
            }
        }
        seen
    }
    settings.include = folders(settings.include);
    settings.exclude = folders(settings.exclude);
    settings.root = settings.root.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    settings.max_mb = settings.max_mb.filter(|mb| *mb > 0);
    settings
}

/// Whether `root` may be a mirror for `connection`, before anything is turned
/// on there.
///
/// A vault's files folder is refused outright. A folder that already syncs with
/// another account is too. A folder with things in it and no mirror record needs
/// `adopt_existing`: those files would be uploaded, and that is the person's to
/// say yes to. (A folder that is not there yet is fine; it is made when the
/// mirror is switched on.)
pub fn validate_root(
    root: &Path,
    connection: &Connection,
    adopt_existing: bool,
) -> CommandResult<()> {
    if !root.is_absolute() || root.parent().is_none() {
        return Err(CommandError::new(
            codes::INVALID,
            "Choose a folder by its full path, and not the top of a drive.",
        ));
    }
    if manifest::is_vault_folder(root) {
        return Err(CommandError::new(
            codes::INVALID,
            "That is the files folder of a vault on this computer. Mixing the two would have the \
             vault take the mirror's files for its own. Choose another folder.",
        ));
    }
    match manifest::read(root)? {
        Some(record) if manifest::belongs(&record, connection) => Ok(()),
        Some(_) => Err(CommandError::new(
            codes::INVALID,
            "This folder already syncs with another account. Choose another folder.",
        )),
        None => match std::fs::read_dir(root) {
            Ok(entries) => {
                let present = entries
                    .flatten()
                    .filter(|e| e.file_name().to_str().is_none_or(|n| !disk::is_skipped(n)))
                    .count();
                if present > 0 && !adopt_existing {
                    Err(CommandError::new(
                        codes::CONFIRM_REQUIRED,
                        format!(
                            "{present} items are already in that folder. Everything in it will \
                             be uploaded to your account."
                        ),
                    ))
                } else {
                    Ok(())
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CommandError::new(codes::IO, format!("{}: {e}", root.display()))),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection() -> Connection {
        Connection {
            id: "dev1".into(),
            name: "Home".into(),
            host: "10.0.0.2:7397".into(),
            fingerprint: "ab12".into(),
            cert_pem: String::new(),
            paired: jiff::Timestamp::UNIX_EPOCH,
            user: "asha".into(),
        }
    }

    #[test]
    fn a_mirror_is_off_and_leaves_podcasts_out_until_the_person_says_otherwise() {
        let settings = MirrorSettings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.exclude, ["Feed"]);
        assert!(settings.include.is_empty());
        // A settings file with nothing in it reads as those defaults.
        let read: MirrorSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(read, settings);
        // And the camel-case names the interface uses.
        let json = serde_json::to_value(&settings).unwrap();
        assert!(json.get("maxMb").is_some());
    }

    #[test]
    fn settings_are_tidied_as_they_are_kept() {
        let tidied = tidy(MirrorSettings {
            enabled: true,
            root: Some("  ".into()),
            include: vec!["/Docs/".into(), " Docs".into(), "".into(), "Photos".into()],
            exclude: vec!["Feed/".into()],
            max_mb: Some(0),
        });
        assert_eq!(tidied.include, ["Docs", "Photos"]);
        assert_eq!(tidied.exclude, ["Feed"]);
        assert_eq!(tidied.root, None);
        assert_eq!(tidied.max_mb, None);
        assert_eq!(
            MirrorSettings { max_mb: Some(2), ..Default::default() }.max_bytes(),
            Some(2 << 20)
        );
    }

    #[test]
    fn a_relative_root_or_the_top_of_a_drive_is_refused() {
        let me = connection();
        assert!(validate_root(Path::new("Jatayu"), &me, false).is_err());
        assert!(validate_root(Path::new("/"), &me, false).is_err());
    }

    #[test]
    fn a_folder_with_files_needs_a_yes_and_an_empty_or_new_one_does_not() {
        let me = connection();
        let dir = tempfile::tempdir().unwrap();
        // Empty.
        assert!(validate_root(dir.path(), &me, false).is_ok());
        // Not there yet.
        assert!(validate_root(&dir.path().join("new"), &me, false).is_ok());
        // Dotted names do not count.
        std::fs::write(dir.path().join(".hidden"), b"x").unwrap();
        assert!(validate_root(dir.path(), &me, false).is_ok());
        // Something in it.
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let asked = validate_root(dir.path(), &me, false).unwrap_err();
        assert_eq!(asked.code, codes::CONFIRM_REQUIRED);
        assert!(asked.message.starts_with("1 items"));
        assert!(validate_root(dir.path(), &me, true).is_ok());
    }

    #[test]
    fn a_vault_folder_and_another_accounts_folder_are_refused() {
        let me = connection();
        let vault = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(vault.path().join(".jatayu")).unwrap();
        std::fs::write(vault.path().join(".jatayu").join(disk::MARKER), b"{}").unwrap();
        assert!(validate_root(vault.path(), &me, true).is_err());

        let theirs = tempfile::tempdir().unwrap();
        let mut other = connection();
        other.id = "dev2".into();
        other.user = "ravi".into();
        manifest::write(theirs.path(), &manifest::Manifest::new(&other)).unwrap();
        assert!(validate_root(theirs.path(), &me, true).is_err());
        // The owner may choose it again.
        assert!(validate_root(theirs.path(), &other, false).is_ok());
    }
}
