//! Writing help everywhere but Wayland: X11, Windows and macOS.
//!
//! All three let an application find the pointer, place a window and press
//! keys in another application's window, so this is the plain version: a
//! small window opened beside the pointer, and Ctrl+V (Cmd+V on macOS)
//! pressed into the application the text came from, with the clipboard put
//! back afterwards.
//!
//! Reading the selection differs. On X11 the PRIMARY selection already holds
//! it, and is read without pressing anything. Windows and macOS have no such
//! thing, so Ctrl+C is pressed instead -- after letting go of the modifiers
//! the shortcut itself is still holding down -- and the clipboard put back
//! once the copy is read.
//!
//! macOS asks once, in System Settings → Privacy & Security →
//! Accessibility, before it lets an application press keys anywhere.

use std::time::Duration;

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use tauri::{AppHandle, LogicalSize, PhysicalPosition, WebviewWindow};

use super::platform::{self, clipboard};
use super::{Captured, Mode, desktop_size, on_main};

// The clipboard through `arboard`, for Windows and macOS. Compiled on Linux
// too, unused there, so that it is at least built where it is developed.
#[allow(dead_code)]
pub(super) mod portable;

/// Press `key` with the command modifier, having first let go of every
/// modifier the shortcut may still be holding.
fn press_with_command(key: Key) -> Result<(), String> {
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| e.to_string())?;
    for held in [Key::Shift, Key::Control, Key::Alt, Key::Meta] {
        let _ = enigo.key(held, Direction::Release);
    }
    enigo.key(platform::COMMAND, Direction::Press).map_err(|e| e.to_string())?;
    let typed = enigo.key(key, Direction::Click).map_err(|e| e.to_string());
    let _ = enigo.key(platform::COMMAND, Direction::Release);
    typed
}

/// Press the shortcut that copies the selection.
///
/// Ctrl+C where somebody has just asked for writing help by pressing its key;
/// but a voice conversation reaches this without a key press, and in a Windows
/// console Ctrl+C with nothing selected is an interrupt. With `quietly` it is
/// Ctrl+Insert there instead: copy in everything that has a copy, and nothing
/// at all in a console with nothing selected. macOS's Cmd+C interrupts nothing.
fn press_copy(quietly: bool) -> Result<(), String> {
    press_with_command(platform::copy_key(quietly))
}

// ---- the clipboard ----------------------------------------------------------
//
// What was on the clipboard is put back after the answer has been pasted --
// text or an image. Anything else (files, say) cannot be read back, and is
// replaced: on X11 by the answer, on Windows and macOS already by the copy
// that read the selection, which no application can avoid.

/// What was on the clipboard, kept to be put back.
pub(crate) enum Saved {
    Text(String),
    /// An image, as GTK hands it over: PNG. Only Linux makes one.
    #[allow(dead_code)]
    Png(Vec<u8>),
    /// An image, as `arboard` hands it over on Windows and macOS.
    Rgba(arboard::ImageData<'static>),
    /// Empty, or nothing that can be read back.
    Nothing,
}

impl Saved {
    fn restorable(&self) -> bool {
        !matches!(self, Saved::Nothing)
    }
}

/// The text selected right now, wherever it is -- the PRIMARY selection on
/// X11, a pressed Ctrl+Insert (Cmd+C) on Windows and macOS -- for a caller
/// with no popup of its own to read it for and no key press of the person's
/// to follow (voice mode's "improve this"): Ctrl+Insert rather than Ctrl+C,
/// which interrupts a Windows console with nothing selected. `None` when
/// nothing is selected, or it could not be read.
pub(crate) async fn selection_for_voice(app: &AppHandle) -> Option<String> {
    clipboard::selection(app, true).await
}

// ---- open and paste ------------------------------------------------------------

pub(super) async fn open(app: &AppHandle, window: &WebviewWindow) -> Result<Captured, String> {
    let pointer = app.cursor_position().ok();
    let text = clipboard::selection(app, false).await;

    let (w, h) = desktop_size();
    let _ = window.set_size(LogicalSize::new(w, h));
    if let Some(at) = pointer {
        let _ = window.set_position(place(app, window, at, (w, h)));
    } else {
        let _ = window.center();
    }
    platform::show_focused(app, window).await?;
    // The page, as well as the window, or keys never reach it.
    let _ = AsRef::<tauri::Webview>::as_ref(window).set_focus();
    Ok(Captured { text, app: None, mode: Mode::Window, at: None })
}

/// Just below and right of the pointer, kept on the screen the pointer is
/// on.
fn place(
    app: &AppHandle,
    window: &WebviewWindow,
    at: PhysicalPosition<f64>,
    (w, h): (f64, f64),
) -> PhysicalPosition<i32> {
    let monitor = app.monitor_from_point(at.x, at.y).ok().flatten();
    let scale = monitor
        .as_ref()
        .map(|m| m.scale_factor())
        .or_else(|| window.scale_factor().ok())
        .unwrap_or(1.0);
    let (pw, ph) = ((w * scale) as i32, (h * scale) as i32);
    let gap = (12.0 * scale) as i32;
    let (mut x, mut y) = (at.x as i32 + gap, at.y as i32 + gap);
    if let Some(m) = monitor {
        let (mx, my) = (m.position().x, m.position().y);
        let (mw, mh) = (m.size().width as i32, m.size().height as i32);
        if x + pw > mx + mw {
            x = (at.x as i32 - gap - pw).max(mx);
        }
        if y + ph > my + mh {
            y = (at.y as i32 - gap - ph).max(my);
        }
    }
    PhysicalPosition::new(x, y)
}

/// Paste `text` into whatever has the keyboard, and put the clipboard back
/// once the key has gone through.
///
/// `window` is the popup holding the keyboard, hidden first to hand the
/// keyboard back to the application the text came from. `None` for a caller
/// with no window holding it (dictation): there is nothing to give back, and
/// only a short wait for the clipboard to settle.
pub(crate) async fn paste(
    app: &AppHandle,
    window: Option<&WebviewWindow>,
    text: &str,
) -> Result<(), String> {
    let before = clipboard::save(app).await;
    clipboard::set_text(app, text.to_string()).await?;

    // Give the keyboard back to the application the text is in. On macOS
    // hiding one window would hand it to the main window instead, so the
    // whole application steps back.
    let settle = match window {
        Some(window) => {
            let _ = window.hide();
            platform::step_back(app);
            150
        }
        None => 60,
    };
    tokio::time::sleep(Duration::from_millis(settle)).await;

    let pressed = on_main(app, || press_with_command(Key::Unicode('v'))).await?;
    // The application reads the clipboard when it handles the key, which is
    // not necessarily straight away.
    tokio::time::sleep(Duration::from_millis(350)).await;
    if pressed.is_ok() {
        clipboard::restore(app, before).await;
    }
    pressed
}

/// Put `text` on the clipboard and leave it there.
pub(crate) async fn set_clipboard_text(app: &AppHandle, text: &str) -> Result<(), String> {
    clipboard::set_text(app, text.to_string()).await
}
