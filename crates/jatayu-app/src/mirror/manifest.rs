//! The mirror folder's own record: whose it is, and what the last pass agreed.
//!
//! One file, `<root>/.jatayu/mirror.json`, is both the *marker* that says this
//! folder is a mirror and for whom, and the *manifest* of what each side held
//! the last time they agreed. It sits under [`INTERNAL_DIR`], which the walk and
//! the file watcher already leave out, and it is written whole and atomically
//! with the owner's permissions only.
//!
//! # An unmounted drive is not an empty folder
//!
//! The risk this file exists to cover is a root that is not what it was: a drive
//! not mounted, an encrypted volume still locked, a folder somebody emptied. To
//! a pass that took any of those at face value, "everything is gone" reads as
//! "the person deleted everything", and the server's copies would follow. So
//! [`check`] refuses before anything is scanned -- a root that is missing, not a
//! folder or unreadable; a root whose marker is for another account; a root
//! whose marker is *gone* when this computer has synced it before -- and a pass
//! that is refused does nothing at all.
//!
//! The marker is not the vault's own: a folder that holds `.jatayu/folder.json`
//! is a vault's files folder and is never a mirror ([`is_vault_folder`]), because
//! the vault's reconciler would take the mirror's files for its own.

use super::plan::Base;
use jatayu_core::files::{INTERNAL_DIR, disk};
use jatayu_server::client::Connection;
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file's name under [`INTERNAL_DIR`].
pub const FILE: &str = "mirror.json";

/// The format written. A file with another number is refused, not guessed at.
pub const VERSION: u32 = 1;

/// What is kept in the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub mirror: u32,
    /// The connection that made it, by id.
    pub connection: String,
    /// The server it is for (its certificate's fingerprint, or its address),
    /// so a computer paired again -- a new connection id -- still owns it.
    #[serde(default)]
    pub server: String,
    /// The person on that server; empty on a personal one.
    #[serde(default)]
    pub user: String,
    pub created_at: jiff::Timestamp,
    #[serde(default)]
    pub last_pass: Option<jiff::Timestamp>,
    #[serde(default)]
    pub base: Vec<Base>,
}

impl Manifest {
    /// An empty record for `connection`, to be written on a first pass.
    pub fn new(connection: &Connection) -> Self {
        Self {
            mirror: VERSION,
            connection: connection.id.clone(),
            server: server_of(connection),
            user: connection.user.clone(),
            created_at: jiff::Timestamp::now(),
            last_pass: None,
            base: Vec::new(),
        }
    }
}

/// The server `connection` is to: the certificate it pinned, or where nothing
/// was pinned, its address.
pub fn server_of(connection: &Connection) -> String {
    if connection.fingerprint.is_empty() {
        connection.host.clone()
    } else {
        connection.fingerprint.clone()
    }
}

/// Whether `manifest` is `connection`'s: the same person, on the same
/// connection or on the same server under another connection id.
pub fn belongs(manifest: &Manifest, connection: &Connection) -> bool {
    manifest.user == connection.user
        && (manifest.connection == connection.id
            || (!manifest.server.is_empty() && manifest.server == server_of(connection)))
}

/// Where the file is.
pub fn path(root: &Path) -> PathBuf {
    root.join(INTERNAL_DIR).join(FILE)
}

/// Whether `root` is a vault's files folder, which is never a mirror.
pub fn is_vault_folder(root: &Path) -> bool {
    root.join(INTERNAL_DIR).join(disk::MARKER).exists()
}

/// Read `root`'s record. `None` when there is none; an error when there is one
/// this version cannot read, which is never overwritten.
pub fn read(root: &Path) -> CommandResult<Option<Manifest>> {
    let file = path(root);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(CommandError::new(codes::IO, format!("{}: {e}", file.display())));
        }
    };
    #[derive(Deserialize)]
    struct Probe {
        mirror: u32,
    }
    let probe: Probe = serde_json::from_str(&text).map_err(|e| {
        CommandError::new(codes::SERDE, format!("{} is not a mirror record: {e}", file.display()))
    })?;
    if probe.mirror != VERSION {
        return Err(CommandError::new(
            codes::UNSUPPORTED_VERSION,
            "This folder's record was written by another version of Jatayu, so it is left alone.",
        ));
    }
    serde_json::from_str(&text).map(Some).map_err(|e| {
        CommandError::new(codes::SERDE, format!("{} did not read: {e}", file.display()))
    })
}

/// Write `manifest` to `root`, whole and atomically, creating the internal
/// folder if need be.
pub fn write(root: &Path, manifest: &Manifest) -> CommandResult<()> {
    let dir = root.join(INTERNAL_DIR);
    jatayu_core::fsutil::create_private_dir(&dir)
        .map_err(|e| CommandError::new(codes::IO, e.to_string()))?;
    let text = serde_json::to_vec(manifest)
        .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?;
    jatayu_core::fsutil::write_atomic_private(&dir.join(FILE), &text, "mirror")
        .map_err(|e| CommandError::new(codes::IO, e.to_string()))
}

/// What the root is, before a pass looks inside it.
#[derive(Debug, PartialEq, Eq)]
pub enum RootState {
    /// Marked as `connection`'s, with what the last pass agreed.
    Ready(Manifest),
    /// Nothing marks it yet and this computer has not synced it before: a first
    /// pass, which marks it.
    Fresh,
    /// Not to be touched, and why, in words a person can act on.
    Unavailable(String),
}

/// Whether the pass may go ahead. `synced_before` is whether this computer has
/// completed a pass here already (kept outside the folder, see
/// [`super::settings::synced_before`]), which is what makes a lost marker
/// different from a new folder.
///
/// Never creates anything.
pub fn check(root: &Path, connection: &Connection, synced_before: bool) -> RootState {
    const HELP: &str = "If it is on a drive or an encrypted volume, connect or unlock it.";
    match std::fs::metadata(root) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return RootState::Unavailable(format!(
                "There is a file where the folder should be, not a folder. {HELP}"
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return RootState::Unavailable(format!("The folder is not there. {HELP}"));
        }
        Err(e) => {
            return RootState::Unavailable(format!("The folder cannot be opened ({e}). {HELP}"));
        }
    }
    if let Err(e) = std::fs::read_dir(root) {
        return RootState::Unavailable(format!("The folder cannot be read ({e}). {HELP}"));
    }
    if is_vault_folder(root) {
        return RootState::Unavailable(
            "This is the files folder of a vault on this computer, and a mirror cannot share it. \
             Choose another folder."
                .to_string(),
        );
    }
    match read(root) {
        Err(e) => RootState::Unavailable(e.message),
        Ok(Some(manifest)) if belongs(&manifest, connection) => RootState::Ready(manifest),
        Ok(Some(_)) => RootState::Unavailable("This folder syncs with another account".to_string()),
        Ok(None) if synced_before => RootState::Unavailable(format!(
            "The folder is there, but none of Jatayu's own files are in it, as happens with a \
             drive that is not mounted or a volume that is locked. {HELP}"
        )),
        Ok(None) => RootState::Fresh,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::FileId;

    fn connection(id: &str, user: &str) -> Connection {
        Connection {
            id: id.into(),
            name: "Home".into(),
            host: "10.0.0.2:7397".into(),
            fingerprint: "ab12".into(),
            cert_pem: String::new(),
            paired: jiff::Timestamp::UNIX_EPOCH,
            user: user.into(),
        }
    }

    #[test]
    fn a_record_survives_being_written_and_read() {
        let dir = tempfile::tempdir().unwrap();
        let mut manifest = Manifest::new(&connection("dev1", "alma"));
        manifest.base.push(Base {
            id: FileId::parse("00000000-0000-7000-8000-000000000001").unwrap(),
            path: "a/b.txt".into(),
            hash: "abc".into(),
            size: 12,
            mtime_us: 1_700_000_000_000_000,
        });
        write(dir.path(), &manifest).unwrap();
        assert_eq!(read(dir.path()).unwrap(), Some(manifest));
    }

    #[test]
    fn a_record_from_another_version_is_refused_not_guessed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(INTERNAL_DIR)).unwrap();
        std::fs::write(path(dir.path()), br#"{"mirror":2,"connection":"x"}"#).unwrap();
        let refused = read(dir.path()).unwrap_err();
        assert_eq!(refused.code, codes::UNSUPPORTED_VERSION);
        assert!(matches!(
            check(dir.path(), &connection("dev1", ""), false),
            RootState::Unavailable(_)
        ));
    }

    #[test]
    fn a_folder_with_no_record_is_a_first_pass_unless_it_was_synced_before() {
        let dir = tempfile::tempdir().unwrap();
        let me = connection("dev1", "alma");
        assert_eq!(check(dir.path(), &me, false), RootState::Fresh);
        // The same folder, its record gone, on a computer that synced it: a
        // mount that is not there, not a person's deletion of everything.
        assert!(matches!(check(dir.path(), &me, true), RootState::Unavailable(_)));
    }

    #[test]
    fn a_missing_root_is_unavailable_and_nothing_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("not mounted");
        assert!(matches!(check(&gone, &connection("dev1", ""), false), RootState::Unavailable(_)));
        assert!(!gone.exists());
        // A file where the folder should be.
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(matches!(check(&file, &connection("dev1", ""), false), RootState::Unavailable(_)));
    }

    #[test]
    fn another_accounts_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &Manifest::new(&connection("dev1", "alma"))).unwrap();
        // The same person, the same server, paired again under a new id: theirs.
        assert!(matches!(
            check(dir.path(), &connection("dev2", "alma"), true),
            RootState::Ready(_)
        ));
        // Another person on that server.
        assert_eq!(
            check(dir.path(), &connection("dev3", "rafa"), true),
            RootState::Unavailable("This folder syncs with another account".to_string())
        );
        // Another server, another connection.
        let mut elsewhere = connection("dev9", "alma");
        elsewhere.fingerprint = "ff00".into();
        assert!(matches!(check(dir.path(), &elsewhere, true), RootState::Unavailable(_)));
    }

    #[test]
    fn a_vaults_files_folder_is_never_a_mirror() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(INTERNAL_DIR)).unwrap();
        std::fs::write(dir.path().join(INTERNAL_DIR).join(disk::MARKER), b"{}").unwrap();
        assert!(is_vault_folder(dir.path()));
        assert!(matches!(
            check(dir.path(), &connection("dev1", ""), false),
            RootState::Unavailable(_)
        ));
    }
}
