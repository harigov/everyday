use super::from_env;
use std::path::PathBuf;

pub fn dir() -> Option<PathBuf> {
    from_env("LOCALAPPDATA")
}
