//! Writing help on macOS: the plain desktop, with Cmd where Ctrl would be.

use enigo::Key;
use tauri::{AppHandle, WebviewWindow};

use super::{Captured, desktop};

/// What the popup says to press to paste by hand.
pub const PASTE_KEY: &str = "\u{2318}V";

/// Nothing to ask GDK.
pub fn detect() -> bool {
    false
}

pub fn label(_app: &AppHandle) -> &'static str {
    "macos"
}

pub async fn open(
    app: &AppHandle,
    window: &WebviewWindow,
    token: Option<String>,
) -> Result<Captured, String> {
    let _ = token;
    desktop::open(app, window).await
}

pub async fn paste(app: &AppHandle, window: &WebviewWindow, text: &str) -> Result<(), String> {
    desktop::paste(app, Some(window), text).await
}

pub fn hide(_app: &AppHandle, window: &WebviewWindow) {
    let _ = window.hide();
}

// ---- the plain desktop ---------------------------------------------------------

/// The modifier a copy and a paste are pressed with.
pub const COMMAND: Key = Key::Meta;

/// What is pressed with the command modifier to copy. macOS's Cmd+C
/// interrupts nothing, so `quietly` changes nothing.
pub fn copy_key(_quietly: bool) -> Key {
    Key::Unicode('c')
}

/// Hiding one window would hand the keyboard to the main window instead, so
/// the whole application steps back.
pub fn step_back(app: &AppHandle) {
    let _ = app.hide();
}

/// Show the popup and give it the keyboard.
pub async fn show_focused(_app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    window.show().map_err(|e| e.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

pub(super) use super::desktop::portable as clipboard;
