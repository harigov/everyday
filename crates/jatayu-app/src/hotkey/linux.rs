//! Linux: the `GlobalShortcuts` portal, which Wayland needs, and the names
//! keys have on a PC keyboard.

use tauri::{AppHandle, Manager};

use super::{Binding, Hotkeys, Inner, KeyStatus, activate};

pub const CONTROL: &str = "Ctrl";
pub const ALT: &str = "Alt";
pub const SHIFT: &str = "Shift";
pub const SUPER: &str = "Super";
pub const JOIN: &str = "+";
pub const PALETTE: &str = "Ctrl Shift Space";

/// What the portal is doing, kept with the rest of the state.
#[derive(Default)]
pub struct Portal {
    /// Set once `install` has found a GlobalShortcuts portal; every claim
    /// goes through it from then on.
    shortcuts: Option<crate::portal::Shortcuts>,
    /// Whether the portal has been asked for the keys yet. It is asked once
    /// per process, for both -- see `plan`.
    asked: bool,
}

impl Portal {
    /// Whether the portal still has to be asked for the keys: never asked
    /// yet, or asked and refused -- the dialog cancelled, say -- in which
    /// case the next switch in Settings is the person asking again.
    fn needs_asking(&self) -> bool {
        let refused = self.shortcuts.as_ref().is_some_and(|p| matches!(p.bound(), Some(Err(_))));
        !self.asked || refused
    }
}

/// What the desktop's shortcut dialog says `binding` does.
fn description(binding: Binding) -> &'static str {
    match binding {
        Binding::Palette => "Open Jatayu's command palette",
        Binding::Writing => "Improve, correct or shorten the selected text",
        Binding::VoiceTyping => "Type what you say into the focused text field",
        Binding::Talk => "Talk to the assistant",
    }
}

pub fn status(inner: &Inner, binding: Binding) -> Option<KeyStatus> {
    let portal = inner.portal.shortcuts.as_ref()?;
    let on = inner.wanted(binding);
    let fallback = inner.described(binding);
    let (registered, shortcut, problem) = match portal.bound() {
        None if on => (false, fallback, Some("waiting for the desktop to confirm the key".into())),
        None => (false, fallback, None),
        Some(Err(e)) => (false, fallback, on.then_some(e)),
        Some(Ok(bound)) => match bound.iter().find(|(id, _)| id == binding.id()) {
            // Registered only while it is also switched on: a key that
            // is switched off stays bound -- see `plan` -- but does
            // nothing, and nothing should count on it as a way back.
            Some((_, trigger)) if trigger.trim().is_empty() => (
                false,
                "no key".into(),
                on.then(|| "the desktop has this shortcut with no key assigned".into()),
            ),
            Some((_, trigger)) => (on, crate::portal::readable_trigger(trigger), None),
            None => (false, fallback, on.then(|| "the desktop did not bind it".into())),
        },
    };
    Some(KeyStatus { on, registered, shortcut, desktop_managed: true, problem })
}

/// Wait -- briefly -- for the desktop to answer whatever the next `set_*`
/// call asks of it. The portal's side of [`Hotkeys::answer`].
pub fn answer(portal: &Portal) -> impl std::future::Future<Output = ()> + Send + 'static + use<> {
    // Asked already: a switch now only changes what a press does.
    let waiter = if portal.needs_asking() {
        portal.shortcuts.as_ref().map(crate::portal::Shortcuts::next_answer)
    } else {
        None
    };
    async move {
        if let Some(mut waiter) = waiter {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), waiter.changed()).await;
        }
    }
}

/// Whether a key being let go is reported: through the portal where the
/// desktop sends `Deactivated`, and always through the plugin.
pub fn reports_releases(portal: &Portal) -> bool {
    portal.shortcuts.as_ref().is_none_or(crate::portal::Shortcuts::reports_releases)
}

/// Whether keys are claimed through the plugin: not when a portal has them.
pub fn through_plugin(portal: &Portal) -> bool {
    portal.shortcuts.is_none()
}

/// With a portal, ask it for the keys and say so: nothing is left for the
/// plugin to do.
pub fn plan(inner: &mut Inner) -> bool {
    // Through the portal, all four keys are asked for once, whatever is
    // switched on, and switching one off only stops it doing anything.
    //
    // Because the desktop remembers the last set of keys it was asked
    // for and nothing else: binding the palette's alone forgets writing
    // help's and voice typing's -- and whatever key somebody chose for them
    // in the desktop's settings -- and asking for it again brings the desktop's dialog
    // back. A switch in this application should not do either. (Checked
    // against GNOME 50.) Asked again only if the last asking was
    // refused.
    if inner.portal.shortcuts.is_none() {
        return false;
    }
    if inner.portal.needs_asking()
        && let Some(portal) = inner.portal.shortcuts.as_ref()
    {
        let writing = crate::writing::load_config().shortcut;
        let voice_typing = crate::voicetyping::load_config().shortcut;
        let talk = crate::talk::load_config().shortcut;
        portal.want(vec![
            crate::portal::Wanted {
                id: Binding::Palette.id(),
                description: description(Binding::Palette),
                preferred: "CTRL+SHIFT+space".into(),
            },
            crate::portal::Wanted {
                id: Binding::Writing.id(),
                description: description(Binding::Writing),
                preferred: crate::portal::xdg_trigger(&writing),
            },
            crate::portal::Wanted {
                id: Binding::VoiceTyping.id(),
                description: description(Binding::VoiceTyping),
                preferred: crate::portal::xdg_trigger(&voice_typing),
            },
            crate::portal::Wanted {
                id: Binding::Talk.id(),
                description: description(Binding::Talk),
                preferred: crate::portal::xdg_trigger(&talk),
            },
        ]);
        inner.portal.asked = true;
    }
    true
}

/// Raise the main window, passing a portal's activation token on so the
/// desktop lets it take focus.
pub fn raise_main(app: &AppHandle, token: Option<String>) {
    if let Some(token) = token
        && let Some(window) = app.get_webview_window(crate::MAIN_WINDOW)
    {
        let _ = app.run_on_main_thread(move || {
            use gtk::prelude::GtkWindowExt;
            if let Ok(gtk_window) = window.gtk_window() {
                gtk_window.set_startup_id(&token);
            }
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        });
        return;
    }
    crate::tray::raise_window(app);
}

/// On Wayland, claim the keys through the portal; true when that is
/// under way, and nothing is left to do here.
pub fn install(
    app: &AppHandle,
    writing: Option<tauri_plugin_global_shortcut::Shortcut>,
    voice_typing: Option<tauri_plugin_global_shortcut::Shortcut>,
    talk: Option<tauri_plugin_global_shortcut::Shortcut>,
) -> bool {
    if !crate::writing::wayland_session(app) {
        return false;
    }
    let handle = app.clone();
    // Read here, on the main thread, where `setup` runs.
    let parent =
        app.get_webview_window(crate::MAIN_WINDOW).and_then(|w| crate::portal::parent_of(&w));
    tauri::async_runtime::spawn(async move {
        // The export's future holds the raw surface across its awaits,
        // so it is run to completion on a thread of its own.
        let parent = match parent {
            Some(p) => tauri::async_runtime::spawn_blocking(move || {
                tauri::async_runtime::block_on(p.export())
            })
            .await
            .ok()
            .flatten(),
            None => None,
        };
        let on_activate = {
            let handle = handle.clone();
            move |id: &str, pressed: bool, token: Option<String>, stamp| {
                let binding = match id {
                    "palette" => Binding::Palette,
                    "writing" => Binding::Writing,
                    "voice-typing" => Binding::VoiceTyping,
                    "talk" => Binding::Talk,
                    _ => return,
                };
                activate(&handle, binding, pressed, token, Some(stamp));
            }
        };
        let portal = crate::portal::Shortcuts::connect(parent, on_activate).await;
        let hotkeys = handle.state::<Hotkeys>();
        hotkeys.inner.lock().expect("hotkeys lock").portal.shortcuts = portal;
        let _ = hotkeys.set_palette(&handle, true);
        // Through the portal the line above asked for all three, and
        // these only record whether writing help and voice typing are on.
        // Without a portal -- a compositor with no GlobalShortcuts -- each
        // key is the plugin's to try, as on X11, however little that grab
        // is worth here.
        let _ = hotkeys.set_writing(&handle, writing);
        let _ = hotkeys.set_voice_typing(&handle, voice_typing);
        let _ = hotkeys.set_talk(&handle, talk);
    });
    true
}
