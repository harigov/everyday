//! Linux: Wayland's paste through the portals or the helper window, and the
//! plain desktop's everywhere else.

use tauri::AppHandle;

pub async fn paste(app: &AppHandle, text: &str, token: Option<String>) -> Result<(), String> {
    if crate::writing::wayland_session(app) {
        return wayland::paste(app, text, token).await;
    }
    crate::writing::desktop::paste(app, None, text).await
}

pub async fn selected_text(app: &AppHandle) -> Result<String, String> {
    if crate::writing::wayland_session(app) {
        return wayland::selected_text().await;
    }
    Ok(crate::writing::desktop::selection_for_voice(app).await.unwrap_or_default())
}

pub async fn copy(app: &AppHandle, text: &str) -> Result<(), String> {
    if crate::writing::wayland_session(app) {
        return wayland::copy(app, text).await;
    }
    crate::writing::desktop::set_clipboard_text(app, text).await
}

/// The Wayland paste: the helper window takes the keyboard for a moment, sets
/// the clipboard, and goes.
mod wayland {
    use std::time::{Duration, Instant};

    use gtk::prelude::*;
    use tauri::{AppHandle, WebviewWindow};

    use crate::writing::on_main;

    use crate::voicetyping::pill;

    /// How long to wait for the desktop to give the helper window the
    /// keyboard before a paste. Writing help waits as long for its overlay.
    const FOCUS_TIMEOUT: Duration = Duration::from_millis(1500);

    /// The same, for a copy. Nothing was clicked and there is no token, so
    /// this is only a try: the card's own Copy button is what normally does it.
    const COPY_FOCUS_TIMEOUT: Duration = Duration::from_millis(1000);

    /// How long to give the keyboard to find its way back to the field once the
    /// window is gone, before pressing Ctrl+V. As in writing help.
    const SETTLE: Duration = Duration::from_millis(200);

    /// The same, for the paste through the clipboard portal. No window was
    /// shown, so the keyboard never left the field: this is only the time for
    /// the desktop to tell it the clipboard is new.
    const PORTAL_SETTLE: Duration = Duration::from_millis(100);

    const REFUSED: &str = "the desktop would not let Jatayu type here";
    const REFUSED_COPY: &str = "the desktop would not let Jatayu copy it";

    /// The helper window, or an error in words for the card.
    fn helper_window(app: &AppHandle) -> Result<WebviewWindow, String> {
        pill::existing(app)
            .ok_or_else(|| "voice typing's paste window has not been made".to_string())
    }

    /// Show the helper window and ask the desktop to give it the keyboard, and
    /// wait until it has, or `timeout` has passed. Whether it was given.
    ///
    /// The window is not shown at any other time (it was made hidden, and
    /// GNOME on Wayland hands every window it shows the keyboard, which is
    /// the one thing the person dictating must not lose); for this moment it
    /// is, and it accepts the keyboard. The activation token is what lets a
    /// window nobody clicked take the keyboard: without one, GNOME shows a
    /// "ready" notification and leaves focus where it was.
    async fn take_keyboard(
        app: &AppHandle,
        window: &WebviewWindow,
        token: Option<String>,
        timeout: Duration,
    ) -> Result<bool, String> {
        let shown = window.clone();
        on_main(app, move || -> Result<(), String> {
            let gtk_window = shown.gtk_window().map_err(|e| e.to_string())?;
            gtk_window.set_accept_focus(true);
            // Made hidden, and shown for the first time here: the keyboard on
            // mapping is wanted now, and the page is shown with the window.
            gtk_window.set_focus_on_map(true);
            if let Some(token) = token.as_deref() {
                gtk_window.set_startup_id(token);
            }
            gtk_window.show_all();
            gtk_window.present();
            Ok(())
        })
        .await??;
        // The window having the keyboard is not the page having it.
        let _ = AsRef::<tauri::Webview>::as_ref(window).set_focus();

        let started = Instant::now();
        while !window.is_focused().unwrap_or(false) {
            if started.elapsed() > timeout {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        Ok(true)
    }

    /// Put the helper window away again: hidden, which hands the keyboard back
    /// to the field it was taken from, and not accepting the keyboard.
    async fn refuse_keyboard(app: &AppHandle, window: &WebviewWindow) {
        let window = window.clone();
        let _ = on_main(app, move || {
            if let Ok(gtk_window) = window.gtk_window() {
                gtk_window.hide();
                gtk_window.set_accept_focus(false);
            }
        })
        .await;
    }

    /// What the field that has the keyboard has selected, copied through the
    /// clipboard portal. Writing help's restore token is used and kept, so the
    /// desktop is asked once for the paste and the copy both.
    pub async fn selected_text() -> Result<String, String> {
        let restore = crate::writing::load_config().restore_token;
        let copied = crate::portal::copy_selection(restore).await;
        // As in [`paste`]: kept whatever came of the copy, but never in place
        // of one with nothing.
        if copied.restore_token.is_some() {
            crate::writing::remember_restore_token(copied.restore_token);
        }
        if let Err(e) = &copied.result {
            tracing::info!(error = %e, "could not read what was selected through the portal");
        }
        copied.result
    }

    pub async fn paste(app: &AppHandle, text: &str, token: Option<String>) -> Result<(), String> {
        let restore = crate::writing::load_config().restore_token;
        let pasted = crate::portal::paste_text(text, restore, PORTAL_SETTLE).await;
        // The session's token is new whatever came of the paste, and the old
        // one may be spent: keep it, but never in place of one with nothing.
        if pasted.restore_token.is_some() {
            crate::writing::remember_restore_token(pasted.restore_token);
        }
        match pasted.result {
            Ok(()) => Ok(()),
            Err(e) if e.falls_back() => {
                tracing::info!(
                    error = %e,
                    "no clipboard portal to paste through; using voice typing's own window"
                );
                paste_through_window(app, text, token).await
            }
            // Pressed, and nothing took the text -- or the person said no.
            Err(e) => Err(e.message().to_string()),
        }
    }

    /// The paste for a desktop with no clipboard portal: the helper window
    /// takes the keyboard for a moment and sets the clipboard itself.
    async fn paste_through_window(
        app: &AppHandle,
        text: &str,
        token: Option<String>,
    ) -> Result<(), String> {
        let window = helper_window(app)?;
        if !take_keyboard(app, &window, token, FOCUS_TIMEOUT).await? {
            tracing::info!("voice typing's paste window was not given the keyboard; nothing typed");
            refuse_keyboard(app, &window).await;
            return Err(REFUSED.into());
        }
        // Set while the window has the keyboard, because Wayland accepts a new
        // clipboard only from the focused window; then hidden, which hands the
        // keyboard back to the field the person was typing in.
        let owned = text.to_string();
        let shown = window.clone();
        on_main(app, move || {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            clipboard.set_text(&owned);
            clipboard.store();
            if let Ok(gtk_window) = shown.gtk_window() {
                gtk_window.hide();
                gtk_window.set_accept_focus(false);
            }
        })
        .await?;

        let restore = crate::writing::load_config().restore_token;
        let token = crate::portal::paste(restore, SETTLE).await?;
        crate::writing::remember_restore_token(token);
        Ok(())
    }

    pub async fn copy(app: &AppHandle, text: &str) -> Result<(), String> {
        let window = helper_window(app)?;
        if !take_keyboard(app, &window, None, COPY_FOCUS_TIMEOUT).await? {
            refuse_keyboard(app, &window).await;
            return Err(REFUSED_COPY.into());
        }
        let owned = text.to_string();
        let shown = window.clone();
        // Nothing is typed afterwards, so the keyboard goes back at once.
        on_main(app, move || {
            let clipboard = gtk::Clipboard::get(&gtk::gdk::SELECTION_CLIPBOARD);
            clipboard.set_text(&owned);
            clipboard.store();
            if let Ok(gtk_window) = shown.gtk_window() {
                gtk_window.hide();
                gtk_window.set_accept_focus(false);
            }
        })
        .await
    }
}
