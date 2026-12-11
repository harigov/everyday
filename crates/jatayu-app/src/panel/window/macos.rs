//! A Mac's half of the panel's window: a non-activating panel made by
//! `overlay`, a keyboard taken by making it key, and a place in points. See
//! [`super`] for what each function is for; the other systems' files have the
//! same ones.

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow};

use super::LABEL;
use crate::panel::place::{Rect, Screen};

/// The panel is never handed to a child here.
pub(super) fn refresh_child(_app: &AppHandle) -> bool {
    false
}

pub(super) fn dismiss_child() {}

pub(super) fn reset_child_place() {}

pub(super) fn desktop_places_it(_app: &AppHandle) -> bool {
    false
}

/// The window made focusable -- which tao records in the instance variable
/// `overlay`'s panel class reads -- and then made key on the main thread,
/// never `set_focus`, which activates the whole app. Given back by
/// `overlay::give_back_key`: being made unable to take the keyboard does not
/// take it from a window that has it.
pub(super) fn focus(_app: &AppHandle, window: &WebviewWindow, want: bool) {
    let _ = window.set_focusable(want);
    if want {
        crate::overlay::make_key(window);
        let _ = AsRef::<tauri::Webview>::as_ref(window).set_focus();
    } else {
        crate::overlay::give_back_key(window);
    }
}

/// `at`, which tao gives in the pixels of the screen the window is on --
/// points times that screen's scale -- in points, the space the place is
/// worked out in on a Mac (see [`describe`]). Carried in a `PhysicalPosition`
/// all the same: to the place it is a pair of whole numbers.
pub(super) fn moved_at(app: &AppHandle, at: PhysicalPosition<i32>) -> PhysicalPosition<i32> {
    let scale = app
        .get_webview_window(LABEL)
        .and_then(|window| window.scale_factor().ok())
        .filter(|scale| scale.is_normal() && *scale > 0.0)
        .unwrap_or(1.0);
    let points = at.to_logical::<f64>(scale);
    PhysicalPosition::new(points.x.round() as i32, points.y.round() as i32)
}

/// Whether the button that drags windows is down now, where any thread may
/// ask and the answer is cheap.
pub(super) fn button_now() -> Option<bool> {
    Some(crate::overlay::primary_button_down())
}

pub(super) fn button_asked(_app: &AppHandle) -> Option<bool> {
    button_now()
}

pub(super) fn before_drag(_window: &WebviewWindow) {}

pub(super) fn after_drag(_app: &AppHandle) {}

/// The window is built the same everywhere here.
pub(super) fn build<'a>(
    _app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    builder
}

pub(super) async fn reveal(_app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    // Unable to take the keyboard before it is shown: a Mac makes a
    // window that may be key the key window by showing it.
    let _ = window.set_focusable(false);
    window.show().map_err(|e| e.to_string())
}

pub(super) fn set_height(window: &WebviewWindow, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(super::WIDTH, height));
}

/// Move the window to `x`, `y`, in points, which is how it is set here: tao
/// turns physical pixels into points with the scale of the screen the window
/// is on now, not of the one it is going to.
pub(super) fn set_position(window: &WebviewWindow, x: i32, y: i32) {
    let _ = window.set_position(tauri::LogicalPosition::new(f64::from(x), f64::from(y)));
}

/// A monitor in points ([`Screen::in_points`]).
pub(super) fn describe(monitor: Rect, work: Rect, scale: f64) -> Screen {
    Screen::in_points(monitor, work, scale)
}
