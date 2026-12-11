//! Linux's half of the panel's window: X11, and Wayland where the desktop, not
//! this program, decides where a window goes. See [`super`] for what each
//! function is for; the other systems' files have the same ones.

use std::sync::mpsc::channel;
use std::time::Duration;

use tauri::{AppHandle, WebviewWindow};

use super::WIDTH;
use crate::panel::child;

/// Hand the panel to its child, on Wayland where the child can draw it:
/// true if that is done and this process's window has nothing to do.
pub(super) fn refresh_child(app: &AppHandle) -> bool {
    if !child::is_child() && crate::writing::wayland_session(app) && child::available() {
        child::refresh(app);
        return true;
    }
    false
}

/// Take the panel's child down too.
pub(super) fn dismiss_child() {
    child::dismiss();
}

/// Tell the child the place was forgotten.
pub(super) fn reset_child_place() {
    if !child::is_child() {
        child::reset_place();
    }
}

/// Whether the desktop, not this program, decides where the window is: on
/// Wayland, in the app (the child is on X11 even there).
pub(super) fn desktop_places_it(app: &AppHandle) -> bool {
    !child::is_child() && crate::writing::wayland_session(app)
}

/// How long the saver waits for the main thread to say where the button is.
const ASK_WAIT: Duration = Duration::from_millis(200);

/// The window's keyboard, as the page asks for it (see [`super::focus`]).
pub(super) fn focus(app: &AppHandle, window: &WebviewWindow, want: bool) {
    if desktop_places_it(app) {
        if want {
            let _ = AsRef::<tauri::Webview>::as_ref(window).set_focus();
        }
        return;
    }
    let shown = window.clone();
    let _ = app.run_on_main_thread(move || {
        use gtk::glib::Cast;
        use gtk::prelude::*;
        let Ok(gtk_window) = shown.gtk_window() else { return };
        gtk_window.set_accept_focus(want);
        if !want {
            return;
        }
        match gtk_window.window().and_then(|w| w.downcast::<gdkx11::X11Window>().ok()) {
            Some(x11) => gtk_window.present_with_time(gdkx11::functions::x11_get_server_time(&x11)),
            None => gtk_window.present(),
        }
        let _ = AsRef::<tauri::Webview>::as_ref(&shown).set_focus();
    });
}

/// Where the window says it is, in the space the place is kept in: here the
/// pixels it was given.
pub(super) fn moved_at(
    _app: &AppHandle,
    at: tauri::PhysicalPosition<i32>,
) -> tauri::PhysicalPosition<i32> {
    at
}

/// Whether the button that drags windows is down now, where any thread may
/// ask and the answer is cheap. None here: X11 has to be asked on the main
/// thread ([`button_asked`]).
pub(super) fn button_now() -> Option<bool> {
    None
}

/// Whether the button that drags windows is down now, asked wherever it can
/// be: on X11 (in the app or the child) of the X server, on the main thread,
/// waiting [`ASK_WAIT`] at most. For the saver's thread, never the main one.
pub(super) fn button_asked(app: &AppHandle) -> Option<bool> {
    let (tx, rx) = channel::<Option<bool>>();
    let asked = app.run_on_main_thread(move || {
        use gtk::prelude::*;
        let down = gtk::gdk::Display::default().and_then(|display| {
            let pointer = display.default_seat()?.pointer()?;
            let root = display.default_screen().root_window()?;
            let (_, _, _, mask) = root.device_position(&pointer);
            Some(mask.contains(gtk::gdk::ModifierType::BUTTON1_MASK))
        });
        let _ = tx.send(down);
    });
    asked.ok()?;
    rx.recv_timeout(ASK_WAIT).ok().flatten()
}

/// Nothing is taken from the window in front when a grip is pressed.
pub(super) fn before_drag(_window: &WebviewWindow) {}

/// A drag, or a press that might have begun one, is over: nothing to give back.
pub(super) fn after_drag(_app: &AppHandle) {}

/// In the child its webview keeps what a webview keeps -- in memory only,
/// and in a folder of its own -- rather than share the app's, which the app
/// has open.
pub(super) fn build<'a>(
    app: &AppHandle,
    builder: tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    match child::webview_dir(app) {
        Some(dir) if child::is_child() => builder.data_directory(dir).incognito(true),
        _ => builder,
    }
}

/// Show the window where it is, without the keyboard. On X11 the window
/// manager decides who gets the keyboard from hints on the window, so it is
/// told twice -- not on mapping, not at all -- before the window appears.
///
/// The child's window is also told it is a utility window that belongs on
/// every workspace and in no taskbar or pager: there are no other windows in
/// that program for the window manager to judge it by. A utility window, not
/// a notification -- Mutter never gives a notification the keyboard, and a
/// reply box on a card needs it.
pub(super) async fn reveal(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    let shown = window.clone();
    let child = child::is_child();
    crate::writing::on_main(app, move || -> Result<(), String> {
        use gtk::prelude::*;
        let gtk_window = shown.gtk_window().map_err(|e| e.to_string())?;
        gtk_window.set_accept_focus(false);
        gtk_window.set_focus_on_map(false);
        gtk_window.set_keep_above(true);
        if child {
            gtk_window.stick();
            gtk_window.set_skip_taskbar_hint(true);
            gtk_window.set_skip_pager_hint(true);
            gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Utility);
        }
        gtk_window.show_all();
        Ok(())
    })
    .await??;
    Ok(())
}

/// Make the window `height` tall.
///
/// On Linux this is the window's size request, not a resize. GTK holds a
/// window that cannot be resized by the person to what its contents ask for
/// and ignores a resize once it is up -- the window is built that way so that
/// its edges are not drag handles -- and a size request is what it does heed.
pub(super) fn set_height(window: &WebviewWindow, height: f64) {
    let shown = window.clone();
    let size = (WIDTH as i32, height.ceil() as i32);
    let _ = window.run_on_main_thread(move || {
        use gtk::prelude::*;
        if let Ok(gtk_window) = shown.gtk_window() {
            gtk_window.set_size_request(size.0, size.1);
        }
    });
}

/// Move the window to `x`, `y`, physical pixels.
pub(super) fn set_position(window: &WebviewWindow, x: i32, y: i32) {
    let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
}

/// A monitor as the place is worked out over it: its own pixels.
pub(super) fn describe(
    monitor: crate::panel::place::Rect,
    work: crate::panel::place::Rect,
    scale: f64,
) -> crate::panel::place::Screen {
    crate::panel::place::Screen::new(monitor, work, scale)
}
