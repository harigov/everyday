//! Whether this process serves one person or several.
//!
//! A personal installation -- the desktop app on its own vault, `jatayu
//! serve` on one vault, the command line -- is [`HostMode::Personal`], and
//! everything behaves exactly as it always has. `jatayu serve --multi-user`
//! sets [`HostMode::MultiUser`] once, before anything else runs, and the
//! behaviour that differs for a server holding several people's vaults
//! (files always sealed, scratch kept in memory, no keychain, model
//! downloads for the administrator only, and so on) reads it from here.
//!
//! A process-wide fact rather than a per-vault one on purpose: it describes
//! the machine, not anybody's data, and it never changes while the process
//! runs. Set it once; a second call is ignored, as `set_app_dirs`'s is.

use std::sync::OnceLock;

/// See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostMode {
    /// One person, as every installation was before servers held several.
    #[default]
    Personal,
    /// A server holding several people's vaults, each under its own key.
    MultiUser,
}

static MODE: OnceLock<HostMode> = OnceLock::new();

/// Fix this process's mode. The first call wins; later ones are ignored.
pub fn set_host_mode(mode: HostMode) {
    let _ = MODE.set(mode);
}

/// This process's mode: [`HostMode::Personal`] unless something set it.
pub fn host_mode() -> HostMode {
    MODE.get().copied().unwrap_or_default()
}

/// Shorthand for `host_mode() == HostMode::MultiUser`.
pub fn is_multi_user() -> bool {
    host_mode() == HostMode::MultiUser
}

/// Where one person's files live on a server holding several people's
/// vaults: handed to their vault ([`crate::Vault::set_layout`]) and service
/// before it opens. A personal installation never makes one, and everything
/// keeps reading the folders it always read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLayout {
    /// This person's own directory on the server (`<root>/users/<id>`).
    pub root: std::path::PathBuf,
    /// Their vault directory.
    pub vault: std::path::PathBuf,
    /// Their Files folder: sealed files only, on a multi-user server.
    pub files: std::path::PathBuf,
    /// Where decrypted copies, upload staging, downloads, transcripts,
    /// browser profiles and the like live while in use: memory-backed on a
    /// server (the service's runtime directory), owner-only, wiped at lock.
    pub scratch: std::path::PathBuf,
    /// The backup's local manifest cache.
    pub backup_cache: std::path::PathBuf,
}
