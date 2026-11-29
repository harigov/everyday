//! Where a server holding several people's vaults keeps everything.
//!
//! ```text
//! <root>/                    the service's state directory, owner-only
//!   server/
//!     users.json             the directory of people (no secrets)
//!     devices.json           paired devices, each naming its person
//!     tls/                   the server's certificate
//!     system/                the system vault: the server's own key
//!     server.json            listeners, policies, public OAuth ids
//!     limits.json            monthly caps on the shared models, by person
//!     usage/<month>.json     what each person used of them, counts only
//!     notify.json            the administrator's restart-notice settings
//!     wake.json              which restart notices went out, and when
//!     backup-status.json     when each person's backup last ran, no content
//!   models/                  downloaded models, shared by everybody
//!   users/<id>/
//!     vault/                 that person's vault, sealed under their key
//!     files/                 their Files folder (sealed files only)
//!     backup-cache/          their backup manifest cache
//! <runtime>/users/<id>/      memory-backed scratch, wiped at lock
//! ```
//!
//! A personal installation never makes one of these: it keeps using
//! [`crate::data_dir`] and [`crate::config_dir`] exactly as before.

use jatayu_core::error::Result;
use jatayu_core::fsutil::create_private_dir;
use jatayu_core::host::UserLayout;
use jatayu_core::id::UserId;
use std::path::{Path, PathBuf};

/// What a person takes on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageUse {
    pub vault_bytes: u64,
    pub files_bytes: u64,
}

/// The bytes under `dir`, counted by file length. A link is counted as the
/// link, not followed, so a loop or a link out of the tree cannot inflate or
/// hang it; anything unreadable counts as nothing.
pub fn dir_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// See the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLayout {
    root: PathBuf,
    runtime: PathBuf,
}

impl ServerLayout {
    /// The layout under `root`, with scratch under `runtime` -- a memory-backed
    /// directory (systemd's `RuntimeDirectory`) when there is one, else
    /// `<root>/run`.
    pub fn new(root: impl Into<PathBuf>, runtime: Option<PathBuf>) -> Self {
        let root = root.into();
        let runtime = runtime.unwrap_or_else(|| root.join("run"));
        Self { root, runtime }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directory scratch and the administrator's socket live under.
    pub fn runtime(&self) -> &Path {
        &self.runtime
    }

    /// Whether the runtime directory is on memory (tmpfs or ramfs): `Some`
    /// where this can be told (Linux, from `/proc/self/mounts`), `None`
    /// elsewhere or when the mount table cannot be read. `Some(false)` means
    /// decrypted scratch would reach the disk.
    pub fn scratch_in_memory(&self) -> Option<bool> {
        let mounts = std::fs::read_to_string("/proc/self/mounts").ok()?;
        let kind = filesystem_of(&self.runtime, &mounts)?;
        Some(matches!(kind.as_str(), "tmpfs" | "ramfs"))
    }

    /// The server's own directory: directory, devices, certificate, system
    /// vault, settings.
    pub fn server_dir(&self) -> PathBuf {
        self.root.join("server")
    }

    /// The directory of people.
    pub fn users_file(&self) -> PathBuf {
        self.server_dir().join("users.json")
    }

    /// Monthly caps on the shared models: the default, and any one person's
    /// own. Outside every vault, because the administrator sets them.
    pub fn limits_file(&self) -> PathBuf {
        self.server_dir().join("limits.json")
    }

    /// What each person has used of the shared models, one file a month.
    /// Counts and dates only, never a prompt: see [`crate::usage`].
    pub fn usage_dir(&self) -> PathBuf {
        self.server_dir().join("usage")
    }

    /// The administrator's settings for the notice sent when the server
    /// restarts and somebody's vault is shut. Holds a token, so owner-only,
    /// and kept outside the system vault, which may itself be shut then.
    pub fn notify_file(&self) -> PathBuf {
        self.server_dir().join("notify.json")
    }

    /// Which restart notices have gone out, and when, so a crash loop does
    /// not send one a second.
    pub fn wake_ledger(&self) -> PathBuf {
        self.server_dir().join("wake.json")
    }

    /// When each person's backup last ran and whether it failed: times and
    /// counts, readable by the administrator without opening a vault.
    pub fn backup_status_file(&self) -> PathBuf {
        self.server_dir().join("backup-status.json")
    }

    /// How much room `user`'s vault and files take on disk. Sizes of files,
    /// never their names or contents, so it works while the vault is shut.
    pub fn storage_use(&self, user: &UserId) -> StorageUse {
        let layout = self.user(user);
        StorageUse { vault_bytes: dir_bytes(&layout.vault), files_bytes: dir_bytes(&layout.files) }
    }

    /// The system vault: an ordinary vault whose key is the server's.
    pub fn system_vault(&self) -> PathBuf {
        self.server_dir().join("system")
    }

    /// Where the server's TLS identity lives.
    pub fn tls_dir(&self) -> PathBuf {
        self.server_dir().join("tls")
    }

    /// Downloaded models, shared by everybody.
    pub fn models_dir(&self) -> PathBuf {
        self.root.join("models")
    }

    /// The administrator's socket.
    pub fn admin_socket(&self) -> PathBuf {
        self.runtime.join("admin.sock")
    }

    /// Where `user`'s things live.
    pub fn user(&self, user: &UserId) -> UserLayout {
        let root = self.root.join("users").join(user.to_string());
        UserLayout {
            vault: root.join("vault"),
            files: root.join("files"),
            backup_cache: root.join("backup-cache"),
            scratch: self.runtime.join("users").join(user.to_string()),
            root,
        }
    }

    /// Make the server's own directories, owner-only: the root, `server/`,
    /// `models/` and `users/`. Directories that are already there keep the
    /// mode somebody gave them.
    pub fn ensure(&self) -> Result<()> {
        create_private_dir(&self.root)?;
        create_private_dir(&self.server_dir())?;
        create_private_dir(&self.models_dir())?;
        create_private_dir(&self.root.join("users"))
    }

    /// Make `user`'s directories, owner-only, scratch included, and give
    /// back where they are. The scratch directory is under the runtime
    /// directory, which is memory-backed on a server: nothing decrypted
    /// reaches the disk the vault is on.
    pub fn user_dirs(&self, user: &UserId) -> Result<UserLayout> {
        self.ensure()?;
        let layout = self.user(user);
        create_private_dir(&layout.root)?;
        create_private_dir(&layout.vault)?;
        create_private_dir(&layout.files)?;
        create_private_dir(&layout.backup_cache)?;
        create_private_dir(&self.runtime)?;
        create_private_dir(&self.runtime.join("users"))?;
        create_private_dir(&layout.scratch)?;
        Ok(layout)
    }
}

/// `/proc/self/mounts` writes a space, tab, newline or backslash in a mount
/// point as an octal escape.
fn unescape_mount(field: &str) -> String {
    field.replace("\\040", " ").replace("\\011", "\t").replace("\\012", "\n").replace("\\134", "\\")
}

/// The type of the filesystem `path` is on, from the text of a mount table:
/// the entry with the longest mount point that `path` is under. A path that
/// does not exist yet is judged by its nearest ancestor that does.
fn filesystem_of(path: &Path, mounts: &str) -> Option<String> {
    let mut probe = path.to_path_buf();
    let mut tail = Vec::new();
    let mut resolved = loop {
        match std::fs::canonicalize(&probe) {
            Ok(real) => break real,
            Err(_) => {
                let name = probe.file_name()?.to_os_string();
                tail.push(name);
                if !probe.pop() {
                    return None;
                }
            }
        }
    };
    for name in tail.into_iter().rev() {
        resolved.push(name);
    }
    let mut best: Option<(usize, String)> = None;
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let (Some(_), Some(point), Some(kind)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let point = PathBuf::from(unescape_mount(point));
        if resolved.starts_with(&point) {
            let depth = point.components().count();
            if best.as_ref().is_none_or(|(d, _)| depth >= *d) {
                best = Some((depth, kind.to_string()));
            }
        }
    }
    best.map(|(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_mount_point_decides_the_filesystem() {
        let mounts =
            "/dev/sda1 / ext4 rw 0 0\ntmpfs /tmp tmpfs rw 0 0\ntmpfs /tmp/disk\\040x ext4 rw 0 0\n";
        assert_eq!(filesystem_of(Path::new("/usr"), mounts).as_deref(), Some("ext4"));
        assert_eq!(
            filesystem_of(Path::new("/tmp/not-yet-made/x"), mounts).as_deref(),
            Some("tmpfs")
        );
        assert_eq!(filesystem_of(Path::new("/"), ""), None);
    }

    #[test]
    fn the_new_paths_sit_in_the_server_directory() {
        let layout = ServerLayout::new("/srv/j", Some(PathBuf::from("/run/j")));
        for path in [
            layout.limits_file(),
            layout.usage_dir(),
            layout.notify_file(),
            layout.wake_ledger(),
            layout.backup_status_file(),
        ] {
            assert_eq!(path.parent(), Some(layout.server_dir().as_path()));
        }
    }

    #[test]
    fn storage_counts_file_sizes_below_a_directory_and_a_missing_one_as_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = ServerLayout::new(tmp.path(), Some(tmp.path().join("run")));
        let user = UserId::new();
        assert_eq!(layout.storage_use(&user), StorageUse::default());
        let dirs = layout.user_dirs(&user).unwrap();
        std::fs::create_dir_all(dirs.vault.join("a/b")).unwrap();
        std::fs::write(dirs.vault.join("one"), [0u8; 10]).unwrap();
        std::fs::write(dirs.vault.join("a/b/two"), [0u8; 5]).unwrap();
        std::fs::write(dirs.files.join("three"), [0u8; 7]).unwrap();
        assert_eq!(layout.storage_use(&user), StorageUse { vault_bytes: 15, files_bytes: 7 });
    }
}
