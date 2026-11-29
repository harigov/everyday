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

    /// The server's own directory: directory, devices, certificate, system
    /// vault, settings.
    pub fn server_dir(&self) -> PathBuf {
        self.root.join("server")
    }

    /// The directory of people.
    pub fn users_file(&self) -> PathBuf {
        self.server_dir().join("users.json")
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
