//! The Windows badge: an overlay icon on the taskbar button, with the number
//! drawn into it by [`super::overlay_rgba`].

use tauri::{AppHandle, Manager};

use super::{OVERLAY_SIZE, label, overlay_rgba};

/// Nothing is kept: the taskbar holds the overlay.
#[derive(Default)]
pub(super) struct Native;

pub(super) fn apply(_native: &Native, app: &AppHandle, count: u64) {
    if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
        let icon = label(count).map(|text| {
            tauri::image::Image::new_owned(overlay_rgba(&text), OVERLAY_SIZE, OVERLAY_SIZE)
        });
        if let Err(e) = window.set_overlay_icon(icon) {
            tracing::warn!(error = %e, "could not set the taskbar badge");
        }
    }
}
