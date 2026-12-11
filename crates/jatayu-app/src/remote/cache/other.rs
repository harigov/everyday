//! Linux, and the phones, which follow the XDG convention.

use super::from_env;
use std::path::PathBuf;

pub fn dir() -> Option<PathBuf> {
    from_env("XDG_CACHE_HOME").or_else(|| from_env("HOME").map(|h| h.join(".cache")))
}
