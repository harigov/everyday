//! Linux: the helper window is GTK's, hidden through GTK.

use gtk::prelude::*;
use tauri::{AppHandle, WebviewWindow};

/// Hide `window` and stop it accepting the keyboard, without waiting for the
/// main thread.
pub fn release(app: &AppHandle, window: WebviewWindow) {
    let _ = app.run_on_main_thread(move || {
        if let Ok(gtk_window) = window.gtk_window() {
            gtk_window.hide();
            gtk_window.set_accept_focus(false);
        }
    });
}
