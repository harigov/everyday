//! Writing help on Linux: Wayland through [`wayland`], and X11 -- the plain
//! desktop -- through GTK's clipboard and the X server's own time.

mod wayland;

use enigo::Key;
use tauri::{AppHandle, WebviewWindow};

use super::{Captured, desktop, on_main, wayland_session};

/// What the popup says to press to paste by hand.
pub const PASTE_KEY: &str = "Ctrl+V";

/// Whether the webview is on Wayland. GDK is asked, so on the main thread.
pub fn detect() -> bool {
    use gtk::glib::object::ObjectExt;
    gtk::gdk::Display::default().is_some_and(|d| d.type_().name() == "GdkWaylandDisplay")
}

/// `wayland` or `x11`: what the pane says about how the selection is read
/// and the answer pasted.
pub fn label(app: &AppHandle) -> &'static str {
    if wayland_session(app) { "wayland" } else { "x11" }
}

pub async fn open(
    app: &AppHandle,
    window: &WebviewWindow,
    token: Option<String>,
) -> Result<Captured, String> {
    if wayland_session(app) {
        wayland::open(app, window, token).await
    } else {
        desktop::open(app, window).await
    }
}

pub async fn paste(app: &AppHandle, window: &WebviewWindow, text: &str) -> Result<(), String> {
    if wayland_session(app) {
        wayland::paste(app, window, text).await
    } else {
        desktop::paste(app, Some(window), text).await
    }
}

pub fn hide(app: &AppHandle, window: &WebviewWindow) {
    if wayland_session(app) {
        wayland::hide(app, window);
        return;
    }
    let _ = window.hide();
}

// ---- the plain desktop, here X11 -----------------------------------------------

/// The modifier a copy and a paste are pressed with.
pub const COMMAND: Key = Key::Control;

/// What is pressed with the command modifier to copy. Nothing is pressed to
/// interrupt anything here, so `quietly` changes nothing.
pub fn copy_key(_quietly: bool) -> Key {
    Key::Unicode('c')
}

/// Nothing to do: hiding the popup gives the keyboard back.
pub fn step_back(_app: &AppHandle) {}

/// Show the popup and give it the keyboard.
///
/// On X11, a window that asks for focus without proof of a recent user
/// action is refused it by focus-stealing prevention -- the popup appears
/// and the keys go on to the application behind it, so a "2" meant for the
/// popup replaces the selection with a 2. The X server's own current time is
/// that proof: it is later than anything the person did in the other
/// application.
pub async fn show_focused(app: &AppHandle, window: &WebviewWindow) -> Result<(), String> {
    let shown = window.clone();
    on_main(app, move || -> Result<(), String> {
        use gtk::glib::Cast;
        use gtk::prelude::*;
        let gtk_window = shown.gtk_window().map_err(|e| e.to_string())?;
        gtk_window.show_all();
        match gtk_window.window().and_then(|w| w.downcast::<gdkx11::X11Window>().ok()) {
            Some(x11) => gtk_window.present_with_time(gdkx11::functions::x11_get_server_time(&x11)),
            None => gtk_window.present(),
        }
        Ok(())
    })
    .await??;
    Ok(())
}

pub mod clipboard {
    use crate::writing::desktop::Saved;
    use crate::writing::{on_main, read_selection};
    use tauri::AppHandle;

    /// The text selected right now, wherever it is. Nothing is pressed, so
    /// there is no `quietly` to ask for.
    pub async fn selection(app: &AppHandle, _quietly: bool) -> Option<String> {
        read_selection(app, true).await.ok().flatten()
    }

    pub async fn save(app: &AppHandle) -> Saved {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let asked = app.run_on_main_thread(move || {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            clipboard.request_text(move |clipboard, text| match text {
                Some(text) => {
                    let _ = tx.send(Saved::Text(text.to_string()));
                }
                None => clipboard.request_image(move |_, image| {
                    let png = image.and_then(|p| p.save_to_bufferv("png", &[]).ok());
                    let _ = tx.send(png.map(Saved::Png).unwrap_or(Saved::Nothing));
                }),
            });
        });
        if asked.is_err() {
            return Saved::Nothing;
        }
        match tokio::time::timeout(std::time::Duration::from_secs(2), rx).await {
            Ok(Ok(saved)) => saved,
            _ => Saved::Nothing,
        }
    }

    pub async fn set_text(app: &AppHandle, text: String) -> Result<(), String> {
        on_main(app, move || {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            clipboard.set_text(&text);
            clipboard.store();
        })
        .await
    }

    pub async fn restore(app: &AppHandle, saved: Saved) {
        let _ = on_main(app, move || {
            use gtk::gdk_pixbuf::prelude::*;
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            match saved {
                Saved::Text(text) => clipboard.set_text(&text),
                Saved::Png(png) => {
                    let loader = gtk::gdk_pixbuf::PixbufLoader::new();
                    if loader.write(&png).is_ok()
                        && loader.close().is_ok()
                        && let Some(pixbuf) = loader.pixbuf()
                    {
                        clipboard.set_image(&pixbuf);
                    }
                }
                // Only ever made by `arboard`, which Linux does not use.
                Saved::Rgba(_) | Saved::Nothing => return,
            }
            clipboard.store();
        })
        .await;
    }
}
