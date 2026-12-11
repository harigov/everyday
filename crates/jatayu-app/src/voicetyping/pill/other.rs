//! Windows and macOS: the helper window is never made, so this is only for
//! completeness.

use tauri::{AppHandle, WebviewWindow};

/// Hide `window`.
pub fn release(_app: &AppHandle, window: WebviewWindow) {
    let _ = window.hide();
}
