use super::from_env;
use std::path::PathBuf;

pub fn dir() -> Option<PathBuf> {
    from_env("HOME").map(|h| h.join("Library").join("Caches"))
}
