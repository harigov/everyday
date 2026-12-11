//! The user's cache directory, by each system's convention.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use self::macos as platform;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as platform;
#[cfg(not(any(target_os = "macos", windows)))]
mod other;
#[cfg(not(any(target_os = "macos", windows)))]
use self::other as platform;

use std::path::PathBuf;

/// The cache directory, when the system's usual variable names one.
pub(super) fn dir() -> Option<PathBuf> {
    platform::dir()
}

/// An environment variable that names an absolute path.
fn from_env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}
