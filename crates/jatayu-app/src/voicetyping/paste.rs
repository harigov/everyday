//! Typing a dictation into the field that has the keyboard.
//!
//! Writing help's paste, without writing help's popup: the text goes on the
//! clipboard, Ctrl+V (Cmd+V) is pressed, and the clipboard is put back.
//!
//! The difference is that nothing of ours should have the keyboard.
//! Everywhere but Wayland that does not matter -- any application may set the
//! clipboard and press a key. On Wayland only the focused window may set the
//! clipboard, and there are two ways round that.
//!
//! The first way is tried first: the RemoteDesktop session that presses
//! Ctrl+V also asks for the clipboard (the `Clipboard` portal,
//! [`crate::portal::paste_text`]), offers the text as its contents and hands
//! it over when the focused application asks. No window of ours is shown, so
//! no activation token is needed -- which matters, because a conversation the
//! wake word began has none (no key was pressed), and GNOME does not give the
//! keyboard to a window shown without one.
//!
//! The second, for a desktop with no clipboard portal, is the helper window
//! ([`super::pill`]: transparent, drawing nothing, made hidden when the
//! dictation began): shown for that moment, it asks for the keyboard, with the
//! activation token the key press brought, sets the clipboard, and goes,
//! handing the keyboard back to the field; then Ctrl+V is pressed through the
//! RemoteDesktop portal, as writing help does. It is used only when the first
//! way was unavailable: never after it pressed Ctrl+V and no application took
//! the text, because an application that was only slow would then type it
//! twice.
//!
//! What the person sees meanwhile is the panel's card, which never has the
//! keyboard.
//!
//! Reading what is selected, for "improve this" said in a conversation, is the
//! same problem the other way round and is solved the same way. X11 reads the
//! PRIMARY selection and Windows and macOS press a copy, as writing help does
//! ([`crate::writing::desktop::selection_for_voice`]): Ctrl+Insert on Windows,
//! because nobody pressed a key to ask and Ctrl+C interrupts a console with
//! nothing selected, Cmd+C on macOS. Wayland has no PRIMARY to read
//! without the keyboard, so the RemoteDesktop session asks for the clipboard
//! again, presses Ctrl+Insert in the field that has the keyboard, and reads
//! what the field copied ([`crate::portal::copy_selection`]); the field keeps
//! its selection, so the paste that follows goes over it.

use tauri::AppHandle;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(target_os = "linux"))]
mod other;
#[cfg(not(target_os = "linux"))]
use other as platform;

/// Type `text` into whatever has the keyboard. `token` is the latest
/// activation token the dictation key brought (Wayland). An error says why it
/// could not be typed, in words for the card.
///
/// On Wayland the clipboard portal is tried first; the text is the session's
/// clipboard while it lasts and does not stay on it, and what the clipboard
/// held before is not put back. Without a clipboard portal the helper window
/// is shown and hidden again, and the clipboard is left holding the text, as
/// after writing help's paste: putting the old contents back would need the
/// keyboard again.
pub async fn paste(app: &AppHandle, text: &str, token: Option<String>) -> Result<(), String> {
    platform::paste(app, text, token).await
}

/// What is selected in whatever has the keyboard, without taking the
/// keyboard from it -- see `jatayu_service::agent::Typist::selected_text`.
/// Empty when nothing is selected; an error says why it could not be read, in
/// words for the card.
///
/// Nothing is shown and no activation token is needed, so it works from a
/// conversation the wake word began. On Wayland the selection is copied
/// through the portal, which leaves the clipboard holding it; elsewhere it is
/// read without touching the clipboard (X11) or with it put back (Windows and
/// macOS).
pub async fn selected_text(app: &AppHandle) -> Result<String, String> {
    platform::selected_text(app).await
}

/// Put `text` on the clipboard, for a Copy button whose card could not do it
/// itself (the card does, where it can: on Wayland it is the window that was
/// clicked, so it has the keyboard, and says so -- see
/// [`crate::panel::Action::copy`]).
pub async fn copy(app: &AppHandle, text: &str) -> Result<(), String> {
    platform::copy(app, text).await
}
