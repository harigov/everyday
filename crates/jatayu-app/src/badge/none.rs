//! No badge on this system (iOS and Android): there is nothing to put a
//! number on, so a refresh counts and shows nothing.

use tauri::AppHandle;

#[derive(Default)]
pub(super) struct Native;

pub(super) fn apply(_native: &Native, _app: &AppHandle, _count: u64) {}
