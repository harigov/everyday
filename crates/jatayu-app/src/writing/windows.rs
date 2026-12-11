//! Writing help on Windows: the plain desktop.

use enigo::Key;
use tauri::{AppHandle, WebviewWindow};

use super::{Captured, desktop};

/// What the popup says to press to paste by hand.
pub const PASTE_KEY: &str = "Ctrl+V";

/// Nothing to ask GDK.
pub fn detect() -> bool {
    false
}

pub fn label(_app: &AppHandle) -> &'static str {
    "windows"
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
pub const COMMAND: Key = Key::Control;

/// What is pressed with the command modifier to copy.
///
/// Ctrl+C where somebody has just asked for writing help by pressing its key;
/// but in a Windows console Ctrl+C with nothing selected is an interrupt. With
/// `quietly` it is Ctrl+Insert instead: copy in everything that has a copy,
/// and nothing at all in a console with nothing selected.
pub fn copy_key(quietly: bool) -> Key {
    if quietly { Key::Insert } else { Key::Unicode('c') }
}

/// Nothing to do: hiding the popup gives the keyboard back.
pub fn step_back(_app: &AppHandle) {}

/// Show the popup and give it the keyboard.
pub async fn show_focused(_app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    window.show().map_err(|e| e.to_string())?;
    let _ = window.set_focus();
    Ok(())
}

pub(super) use super::desktop::portable as clipboard;
