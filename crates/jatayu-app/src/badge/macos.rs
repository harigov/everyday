//! The macOS badge: `NSDockTile`'s own, which Tauri's `set_badge_count`
//! drives.

use tauri::{AppHandle, Manager};

/// Nothing is kept: the Dock holds the badge.
#[derive(Default)]
pub(super) struct Native;

pub(super) fn apply(_native: &Native, app: &AppHandle, count: u64) {
    if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
        let n = (count > 0).then(|| i64::try_from(count).unwrap_or(i64::MAX));
        if let Err(e) = window.set_badge_count(n) {
            tracing::warn!(error = %e, "could not set the Dock badge");
        }
    }
}
