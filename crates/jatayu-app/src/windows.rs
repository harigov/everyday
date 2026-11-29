//! An app in a window of its own.
//!
//! The todo list beside the editor you are writing in, the notes next to a
//! call: one app of the window's, opened again by itself in a second window,
//! while the main window goes on showing every app as it always did.
//!
//! A second window is a second webview, with its own copy of the interface
//! and its own stores, talking to the same service over the same commands as
//! the main window does -- the interface finds out which app it is pinned to
//! from its window's label (`app-todo`), see `ui/src/lib/appwindow.ts`. What
//! keeps the two in step is what already kept a phone and a laptop in step:
//! every write is announced, and a window reloads what somebody else
//! changed. That is why a window here calls with [`Ctx::window`] rather than
//! [`Ctx::local`]: the main window drops `local` changes as its own, so a
//! task added here has to be stamped as somebody else's to reach it.
//!
//! The same holds for a vault on another computer. Each call names its window
//! to the server (the shell sends `ctx_for`'s origin as a header, and the
//! server stamps the write `"<device>#<window>"`), the server's stream sends
//! that back to this shell, and `remote::localize_origin` turns it into the
//! window's own name -- so the windows hear one another's writes exactly as
//! they do on a vault in this process. What does not carry over is the
//! windows themselves: whenever this shell starts looking at a different
//! vault -- connecting, disconnecting, opening, creating -- every app window
//! is closed first, after saving (`commands::close_app_windows`), so none is
//! left drawing the old vault's stores.
//!
//! What stays the main window's alone: the tray, the badge, notifications,
//! the palette's hotkey, meeting offers, Settings. Each is one thing per
//! process, and two webviews each pushing a tray menu or posting the same
//! notification is two of it. A window here asks the main window to show
//! anything that is not its own app -- see [`show_in_main`] -- and, where it
//! can say which, the thing in it to open: a mail thread, a note (see
//! [`OpenItem`]). The panel's cards hand things over the same way
//! ([`open_item`]): "Open" on a new message is that thread in the main
//! window.
//!
//! Closing one of these closes it, never the application: it saves first,
//! through the same handshake as the main window's, and nothing is locked
//! or hidden. Closing the main window hides it when it can (see `lib.rs`'s
//! close handler: with the tray up, or with work to do and the hotkey to
//! come back by), and these stay. When the application quits instead --
//! from the tray, or because closing the main window had to -- these close
//! too, after they have saved; see `commands::ready_to_close`.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::Duration;

use jatayu_service::ctx::Ctx;
use jatayu_service::error::{CommandError, CommandResult};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};

use crate::SAVE_AND_CLOSE;

/// Every app window's label starts with this, and nothing else's does.
const PREFIX: &str = "app-";

/// The main window's label, from `tauri.conf.json`.
pub(crate) use crate::MAIN_WINDOW as MAIN;

/// Asks the main window to show an app, or Settings. Its other half is
/// `onShowInMain` in `ui/src/lib/api.ts`.
pub const SHOW_IN_MAIN_EVENT: &str = "jatayu://show-in-main";

/// The apps a window may be opened on, with the name its title bar gives it.
///
/// The interface's `APP_ORDER` in `ui/src/lib/apps.ts`, copied rather than
/// trusted: a label -- and so a window -- is never made from whatever string
/// arrived.
const APPS: &[(&str, &str)] = &[
    ("overview", "Overview"),
    ("notes", "Notes"),
    ("todo", "Todo"),
    ("calendar", "Calendar"),
    ("library", "Library"),
    ("mail", "Mail"),
    ("feed", "Feed"),
    ("money", "Money"),
    ("screentime", "Screen time"),
    ("files", "Files"),
    ("health", "Health"),
    ("assistant", "Assistant"),
    ("journal", "Journal"),
];

/// The app called `section`, with its name -- or a refusal, for a name
/// that is not one.
fn app_named(section: &str) -> CommandResult<(&'static str, &'static str)> {
    APPS.iter()
        .find(|(s, _)| *s == section)
        .copied()
        .ok_or_else(|| CommandError::new("invalid", format!("there is no app called {section}")))
}

/// Is this one of the windows opened on a single app?
pub fn is_app_window(label: &str) -> bool {
    label.starts_with(PREFIX)
}

/// Who a call from the window labelled `label` comes from. See the module
/// doc for why it is not always [`Ctx::local`].
pub fn ctx_for(label: &str) -> Ctx {
    if is_app_window(label) { Ctx::window(label) } else { Ctx::local() }
}

/// The app windows that have been asked to save and close and have not gone
/// yet, by label.
///
/// One flag per window rather than `AppState`'s one for the main window: a
/// second close while the first is still saving is somebody who does not
/// want to wait, and is let through -- for that window, not for every other.
#[derive(Default)]
pub struct AppWindows {
    closing: Mutex<HashSet<String>>,
}

impl AppWindows {
    fn begin_closing(&self, label: &str) -> bool {
        self.closing.lock().unwrap().insert(label.to_string())
    }

    fn closed(&self, label: &str) {
        self.closing.lock().unwrap().remove(label);
    }

    fn is_closing(&self, label: &str) -> bool {
        self.closing.lock().unwrap().contains(label)
    }
}

/// Open `section` in a window of its own, or bring forward the one already
/// showing it.
#[tauri::command]
pub async fn open_app_window(app: AppHandle, section: String) -> CommandResult<()> {
    let (section, name) = app_named(&section)?;
    let label = format!("{PREFIX}{section}");
    // One that was closed a moment ago may still be saving, and is going
    // whatever happens next: bringing it forward would show a window about to
    // vanish. Its replacement waits for it, which is never longer than the
    // close's own grace.
    if app.state::<AppWindows>().is_closing(&label) {
        let deadline =
            tokio::time::Instant::now() + crate::CLOSE_GRACE + Duration::from_millis(500);
        while app.get_webview_window(&label).is_some() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    // The main window's settings, less the ones that are about being the
    // main window: no centring over it, and a size for one app rather than
    // for an app bar, a sidebar and an app. Not a smaller minimum than the
    // main window's, though: every app's layout was made to fit that, and
    // without an app bar beside it there is only a little more room.
    let builder = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
        .title(format!("{name} \u{2014} Jatayu"))
        .inner_size(960.0, 720.0)
        .min_inner_size(720.0, 520.0)
        .resizable(true)
        // Without the system's title bar off macOS, as the main window is --
        // the interface draws its own controls. See `lib.rs`'s setup.
        .decorations(cfg!(target_os = "macos"))
        // The main window's `dragDropEnabled: false`: a picture dropped on a
        // message is the interface's to take, not the webview's to open.
        .disable_drag_drop_handler()
        .on_navigation(crate::navigation::guard(crate::navigation::dev_url(&app)))
        .on_new_window(crate::navigation::new_window(app.clone()));
    #[cfg(target_os = "macos")]
    let builder = builder.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
    builder.build().map_err(|e| CommandError::new("window_failed", e.to_string()))?;
    Ok(())
}

/// What [`SHOW_IN_MAIN_EVENT`] carries: an app to switch to, or a tab of
/// Settings to open, and perhaps a thing in that app to open. The interface
/// checks the tab against its own list, and looks the thing up itself.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShowInMain {
    section: Option<&'static str>,
    settings: Option<String>,
    /// A part of that tab to open at ("sharing" in Vault), passed through.
    part: Option<String>,
    /// The thing to open in the app, where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<OpenItem>,
}

/// One thing to open in the main window: a mail thread (`kind: "thread"`), a
/// note, a task, an event, by its id. Passed through to the interface, which
/// opens it if it can find it and otherwise shows its app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenItem {
    pub kind: String,
    pub id: String,
}

/// The app a thing of `kind` is opened in: mail for a thread, and so on. A
/// kind that is not one of those but is an app's own name is that app; any
/// other is no app, and the main window stays on what it shows.
fn section_for(kind: &str) -> Option<&'static str> {
    match kind {
        "thread" => Some("mail"),
        "note" => Some("notes"),
        "task" => Some("todo"),
        "event" => Some("calendar"),
        other => app_named(other).ok().map(|(section, _)| section),
    }
}

/// Bring the main window forward showing `section`, or Settings at the tab
/// named `settings` -- and, with `open`, a thing in it.
///
/// What a window of one app does with anything that is not that app: a
/// link to an event from a task, "Go to Mail" from the palette, the key for
/// Settings. It cannot show them itself without becoming a second main
/// window, so it hands them over. With `open` and no `section`, the app is
/// the one the thing is opened in.
#[tauri::command]
pub async fn show_in_main(
    app: AppHandle,
    section: Option<String>,
    settings: Option<String>,
    part: Option<String>,
    open: Option<OpenItem>,
) -> CommandResult<()> {
    let section = match section {
        Some(asked) => Some(app_named(&asked)?.0),
        None => open.as_ref().and_then(|item| section_for(&item.kind)),
    };
    raise_main(&app, ShowInMain { section, settings, part, open })
}

/// Bring the main window forward with the thing of `kind` (`thread`, `note`,
/// `task`, `event`) called `id` open in its app: what "Open" does on a card
/// on the panel, which has no interface of its own to open anything in.
pub fn open_item(app: &AppHandle, kind: &str, id: &str) -> CommandResult<()> {
    raise_main(
        app,
        ShowInMain {
            section: section_for(kind),
            settings: None,
            part: None,
            open: Some(OpenItem { kind: kind.to_string(), id: id.to_string() }),
        },
    )
}

/// Bring the main window forward showing the app called `section`: what
/// [`show_in_main`] does for a window of one app, for the assistant opening
/// "Mail" or "Files" for somebody at this computer (`crate::desk`).
///
/// A refusal for a name that is not one of [`APPS`], so what the model
/// supplies is checked here and not trusted.
pub fn show_section(app: &AppHandle, section: &str) -> CommandResult<()> {
    let (section, _) = app_named(section)?;
    raise_main(app, ShowInMain { section: Some(section), settings: None, part: None, open: None })
}

/// The two halves of showing something in the main window: lift it, and
/// tell its interface what to switch to.
fn raise_main(app: &AppHandle, show: ShowInMain) -> CommandResult<()> {
    crate::tray::raise_window(app);
    app.emit_to(MAIN, SHOW_IN_MAIN_EVENT, show)
        .map_err(|e| CommandError::new("internal", e.to_string()))
}

/// An app window's own events: the save before it closes, and forgetting it
/// once it has.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let Some(windows) = window.try_state::<AppWindows>() else { return };
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            if windows.begin_closing(window.label()) {
                api.prevent_close();
                ask_to_close(window);
            }
        }
        WindowEvent::Destroyed => windows.closed(window.label()),
        _ => {}
    }
}

/// Ask every app window to save and close: the application is quitting, or is
/// about to look at a vault on another computer.
pub fn close_all(app: &AppHandle) {
    let Some(windows) = app.try_state::<AppWindows>() else { return };
    for (label, window) in app.webview_windows() {
        if is_app_window(&label) && windows.begin_closing(&label) {
            ask_to_close(&window.as_ref().window());
        }
    }
}

/// The main window's half of the handshake, for one of these: ask the
/// interface to write what it holds and close itself, and close it anyway if
/// it has not after `CLOSE_GRACE` -- a wedged interface must not leave a
/// window that will not shut.
fn ask_to_close(window: &Window) {
    // To this window alone. The interface listens on its own window -- see
    // `onSaveAndClose` -- so the main window does not hear it and close too.
    let _ = window.emit_to(window.label(), SAVE_AND_CLOSE, ());
    // This window, not whichever has its label in three seconds: one closed
    // and opened again in that time is a new window, and is not to go.
    let window = window.clone();
    std::thread::spawn(move || {
        std::thread::sleep(crate::CLOSE_GRACE);
        let _ = window.destroy();
    });
}

/// Destroy what is left of the app windows, unasked: the main window has
/// gone, and the application with it.
pub fn destroy_all(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if is_app_window(&label) {
            let _ = window.destroy();
        }
    }
}

/// Wait, a little, for the app windows to finish closing.
///
/// What the main window's close does before it locks the vault: each app
/// window is writing out what was typed in it, and dropping the key under
/// those writes would lose them. Bounded, because a wedged window is closed
/// on its own timer anyway and quitting must not wait on it.
pub async fn settle(app: &AppHandle, at_most: Duration) {
    let deadline = tokio::time::Instant::now() + at_most;
    while app.webview_windows().keys().any(|label| is_app_window(label))
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_app_window_calls_as_a_window_of_its_own() {
        assert_eq!(ctx_for("app-todo").caller.origin(), Some("window:app-todo"));
        assert_eq!(ctx_for(MAIN).caller.origin(), Some("local"));
        // Writing help's popup calls as the process, as it always has.
        assert_eq!(ctx_for(crate::writing::LABEL).caller.origin(), Some("local"));
    }

    /// The assistant is told these are the apps it can show
    /// (`jatayu_service::desk::SECTIONS`); every one has to be one this
    /// file can raise, or "open Health" would be a promise the shell breaks.
    #[test]
    fn every_section_the_assistant_may_show_is_an_app() {
        for section in jatayu_service::desk::SECTIONS {
            assert!(app_named(section).is_ok(), "{section}");
        }
        assert!(app_named("settings").is_err());
    }

    #[test]
    fn each_kind_of_thing_opens_in_its_app() {
        assert_eq!(section_for("thread"), Some("mail"));
        assert_eq!(section_for("note"), Some("notes"));
        assert_eq!(section_for("task"), Some("todo"));
        assert_eq!(section_for("event"), Some("calendar"));
        assert_eq!(section_for("files"), Some("files"), "an app's own name is that app");
        assert_eq!(section_for("settings"), None);
        assert_eq!(section_for(""), None);
        for kind in ["thread", "note", "task", "event"] {
            let section = section_for(kind).unwrap();
            assert!(app_named(section).is_ok(), "{kind} opens in {section}, which is no app");
        }
    }

    #[test]
    fn what_the_main_window_is_told_to_open_uses_the_names_it_reads() {
        let show = ShowInMain {
            section: Some("mail"),
            settings: None,
            part: None,
            open: Some(OpenItem { kind: "thread".into(), id: "t-1".into() }),
        };
        let json = serde_json::to_value(&show).unwrap();
        assert_eq!(json["section"], "mail");
        assert_eq!(json["open"], serde_json::json!({ "kind": "thread", "id": "t-1" }));
        let nothing = ShowInMain { section: Some("todo"), settings: None, part: None, open: None };
        let json = serde_json::to_value(&nothing).unwrap();
        assert!(json.get("open").is_none(), "absent, not null");
        assert!(json.get("section").is_some(), "the others are as they always were");
        let read: OpenItem =
            serde_json::from_value(serde_json::json!({ "kind": "note", "id": "n" })).unwrap();
        assert_eq!(read, OpenItem { kind: "note".into(), id: "n".into() });
    }

    #[test]
    fn every_app_makes_an_app_window_label() {
        for (section, _) in APPS {
            assert!(is_app_window(&format!("{PREFIX}{section}")));
        }
        assert!(!is_app_window(MAIN));
        assert!(!is_app_window(crate::writing::LABEL));
    }
}
