//! The panel's window on a system with no code of its own for it: nothing
//! is handed to a child, the keyboard is not managed, and the button that
//! drags windows cannot be watched. See [`super`] for what each function is
//! for; the other systems' files have the same ones.

use tauri::{AppHandle, PhysicalPosition, WebviewWindow};

use crate::panel::place::{Rect, Screen};

pub(super) fn refresh_child(_app: &AppHandle) -> bool {
    false
}

pub(super) fn dismiss_child() {}

pub(super) fn reset_child_place() {}

pub(super) fn desktop_places_it(_app: &AppHandle) -> bool {
    false
}

pub(super) fn focus(_app: &AppHandle, _window: &WebviewWindow, _want: bool) {}

pub(super) fn moved_at(_app: &AppHandle, at: PhysicalPosition<i32>) -> PhysicalPosition<i32> {
    at
}

/// None: the button cannot be watched from any thread here.
pub(super) fn button_now() -> Option<bool> {
    None
}

pub(super) fn button_asked(_app: &AppHandle) -> Option<bool> {
    button_now()
}

pub(super) fn before_drag(_window: &WebviewWindow) {}

pub(super) fn after_drag(_app: &AppHandle) {}

pub(super) fn build<'a>(
    _app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    builder
}

pub(super) async fn reveal(_app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    // Unable to take the keyboard before it is shown.
    let _ = window.set_focusable(false);
    window.show().map_err(|e| e.to_string())
}

pub(super) fn set_height(window: &WebviewWindow, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(super::WIDTH, height));
}

pub(super) fn set_position(window: &WebviewWindow, x: i32, y: i32) {
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

pub(super) fn describe(monitor: Rect, work: Rect, scale: f64) -> Screen {
    Screen::new(monitor, work, scale)
}
