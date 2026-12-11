//! Writing help on a system with none.

use tauri::{AppHandle, WebviewWindow};

use super::Captured;

/// What the popup says to press to paste by hand.
pub const PASTE_KEY: &str = "Ctrl+V";

pub fn detect() -> bool {
    false
}

pub fn label(_app: &AppHandle) -> &'static str {
    "x11"
}

pub async fn open(
    _app: &AppHandle,
    _window: &WebviewWindow,
    _token: Option<String>,
) -> Result<Captured, String> {
    Err("writing help is not available on this platform".into())
}

pub async fn paste(_app: &AppHandle, _window: &WebviewWindow, _text: &str) -> Result<(), String> {
    Err("writing help is not available on this platform".into())
}

pub fn hide(_app: &AppHandle, window: &WebviewWindow) {
    let _ = window.hide();
}
