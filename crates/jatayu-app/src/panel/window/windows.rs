//! Windows' half of the panel's window: the keyboard is lifted out of
//! `WS_EX_NOACTIVATE` to be taken, and handed back to the window that was in
//! front before. See [`super`] for what each function is for; the other
//! systems' files have the same ones.
//!
//! Handing the keyboard back means noting which window was in front before the
//! panel took it, and putting that one in front again -- which Windows allows
//! a program that is in front itself, as this one is while the panel has the
//! keyboard. And the state of the mouse's buttons, which any thread may ask
//! for.
//!
//! Declared here rather than through the `windows` crate, which this crate
//! does not otherwise need: five functions of `user32`, plain numbers in and
//! out.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use tauri::{AppHandle, Manager, PhysicalPosition, WebviewWindow};

use super::{KEYBOARD, LABEL};
use crate::panel::place::{Rect, Screen};

/// The window that was in front when the page took the keyboard, to give it
/// back to.
static BEFORE_KEYBOARD: Mutex<Option<isize>> = Mutex::new(None);

/// The window that was in front when a grip was pressed, while the page did
/// not have the keyboard: moving a window focuses its webview (wry does, as
/// the move begins), which takes the keyboard from it.
static BEFORE_DRAG: Mutex<Option<isize>> = Mutex::new(None);

#[link(name = "user32")]
unsafe extern "system" {
    fn GetForegroundWindow() -> *mut c_void;
    fn SetForegroundWindow(window: *mut c_void) -> i32;
    fn IsWindow(window: *mut c_void) -> i32;
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetSystemMetrics(index: i32) -> i32;
}

const VK_LBUTTON: i32 = 0x01;
const VK_RBUTTON: i32 = 0x02;
const SM_SWAPBUTTON: i32 = 23;

/// The panel's own window, as a number.
fn own(window: &WebviewWindow) -> Option<isize> {
    window.hwnd().ok().map(|hwnd| hwnd.0 as isize)
}

/// Note in `slot` the window in front now, unless that is the panel.
fn remember(slot: &Mutex<Option<isize>>, window: &WebviewWindow) {
    // SAFETY: takes nothing; answers a window, or null.
    let front = unsafe { GetForegroundWindow() } as isize;
    let before = (front != 0 && Some(front) != own(window)).then_some(front);
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = before;
}

/// Put the window noted in `slot` in front again, on the main thread --
/// if the panel is in front now, and only then: a person who has clicked
/// somewhere else since has put the keyboard there, and it stays.
fn give_back(app: &AppHandle, window: &WebviewWindow, slot: &'static Mutex<Option<isize>>) {
    let window = window.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(before) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let Some(panel) = own(&window) else { return };
        // SAFETY: plain handles. `IsWindow` answers for any number, and
        // `SetForegroundWindow` is only given one it vouched for.
        unsafe {
            if GetForegroundWindow() as isize == panel && IsWindow(before as *mut c_void) != 0 {
                SetForegroundWindow(before as *mut c_void);
            }
        }
    });
}

/// Whether the button that drags windows is down: the left, or the right
/// where the two are swapped -- `GetAsyncKeyState` reads the buttons as
/// they are, not as they are mapped.
fn button_down() -> bool {
    // SAFETY: plain numbers in and out.
    unsafe {
        let key = if GetSystemMetrics(SM_SWAPBUTTON) != 0 { VK_RBUTTON } else { VK_LBUTTON };
        GetAsyncKeyState(key) < 0
    }
}

pub(super) fn refresh_child(_app: &AppHandle) -> bool {
    false
}

pub(super) fn dismiss_child() {}

pub(super) fn reset_child_place() {}

pub(super) fn desktop_places_it(_app: &AppHandle) -> bool {
    false
}

/// Focusable (which lifts `WS_EX_NOACTIVATE`), then focused; the window that
/// was in front before is noted, and put in front again when the page is
/// done, if the panel still is.
pub(super) fn focus(app: &AppHandle, window: &WebviewWindow, want: bool) {
    if want {
        remember(&BEFORE_KEYBOARD, window);
        let _ = window.set_focusable(true);
        let _ = window.set_focus();
        let _ = AsRef::<tauri::Webview>::as_ref(window).set_focus();
    } else {
        let _ = window.set_focusable(false);
        give_back(app, window, &BEFORE_KEYBOARD);
    }
}

pub(super) fn moved_at(_app: &AppHandle, at: PhysicalPosition<i32>) -> PhysicalPosition<i32> {
    at
}

/// Whether the button that drags windows is down now, where any thread may
/// ask and the answer is cheap.
pub(super) fn button_now() -> Option<bool> {
    Some(button_down())
}

pub(super) fn button_asked(_app: &AppHandle) -> Option<bool> {
    button_now()
}

/// A grip is pressed: note the window in front, unless the page has the
/// keyboard. Called on the main thread.
pub(super) fn before_drag(window: &WebviewWindow) {
    if !KEYBOARD.load(Ordering::SeqCst) {
        remember(&BEFORE_DRAG, window);
    }
}

/// A drag, or a press that might have begun one, is over. The keyboard goes
/// back to the window that was in front at the press, if the panel took it
/// (see `BEFORE_DRAG`) and the page has not asked for it.
pub(super) fn after_drag(app: &AppHandle) {
    if !KEYBOARD.load(Ordering::SeqCst)
        && let Some(window) = app.get_webview_window(LABEL)
    {
        give_back(app, &window, &BEFORE_DRAG);
    }
}

pub(super) fn build<'a>(
    _app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    builder
}

pub(super) async fn reveal(_app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    // Unable to take the keyboard before it is shown: Windows brings forward
    // one without `WS_EX_NOACTIVATE`.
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
