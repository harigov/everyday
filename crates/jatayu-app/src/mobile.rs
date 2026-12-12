//! The phone shell.
//!
//! Always a remote client. The vault, its search index, the models and every
//! background task -- mail sync, the routines, the briefs -- stay on the
//! computer this phone has paired with; this process holds a connection to it
//! and one full-screen window. So the setup screen offers the vaults it has
//! paired with and a box for a pairing link, never a vault of its own, and
//! every command the interface runs goes to the other computer through
//! [`crate::remote`], exactly as it does for a desktop window looking at a
//! vault elsewhere.
//!
//! What the desktop shell has and this does not: the tray, the OS-wide keys,
//! the small windows that work over other applications, a second instance to
//! turn away, app windows, serving a vault, the desktop's screen time
//! collectors, recording a meeting. The interface is told
//! (`Bootstrap::mobile`) and leaves them alone.
//!
//! What it does have of the desktop's: talking to the assistant. The voice
//! transport (`voice`, `audio`) is the desktop's own, on this phone's
//! microphone and speaker, with the session at the other end of the
//! connection -- and, when the person chooses it here, with the phone's own
//! recogniser and voice (`device_speech`).
//!
//! And what only a phone has: its own app usage sent to Screen time, Screen
//! time's limits enforced on it, and its health data sent to Health -- the
//! `jatayu-phone` plugin reading and applying natively, and [`crate::phone`]
//! syncing with the computer over this same connection. And Face ID or a
//! fingerprint before the app shows anything ([`crate::applock`]).
//!
//! See `docs/mobile.md` for building and testing it.

// What only this system's window needs, picked once: the Android context cpal
// asks for, or an iPhone's edge-to-edge layout.
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
use self::android as platform;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
use self::ios as platform;
#[cfg(target_os = "android")]
pub use android::Logcat;

use std::sync::Arc;
use tauri::Manager;

use crate::state::AppState;
use crate::{applock, commands, device_speech, events, navigation, notice, phone, protocol, voice};

/// The one window's label: the desktop's main window's, so the interface and
/// `capabilities/` need not tell them apart.
pub(crate) use crate::MAIN_WINDOW as MAIN;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        // The phone's own half, native: app usage, the focus guard, health
        // data. Called from Rust only (`phone`), never from the page.
        .plugin(jatayu_phone::init())
        .manage(AppState::new())
        .setup(|app| {
            // Before anything reads a setting: the paired computers and their
            // tokens live in the app's private storage, which only the
            // platform can name. See `jatayu_vault::set_app_dirs`.
            let path = app.path();
            jatayu_vault::set_app_dirs(path.app_config_dir()?, path.app_data_dir()?);

            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == MAIN)
                .cloned()
                .ok_or("tauri.conf.json has no main window")?;
            let window = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                // Never anywhere but the interface itself -- see `navigation`.
                .on_navigation(navigation::guard(navigation::dev_url(app.handle())))
                .on_new_window(navigation::new_window(app.handle().clone()))
                .build()?;
            platform::window_built(&window);

            // The connection's events task re-raises the server's remarks
            // through this, as the desktop's does. See `remote`.
            app.state::<AppState>()
                .set_sink(Arc::new(events::WindowSink::new(app.handle().clone())));
            // Whether the app starts locked, before the page can ask. See
            // `applock`.
            applock::start(app.handle());
            // What this phone hears and speaks with, when that is its own
            // choice, and the recogniser and voices it came with. See
            // `device_speech`.
            device_speech::install(app.handle());
            // The phone's own half: its settings, and the sync that sends
            // what it saw to the computer and hands the guard its limits --
            // the first shortly, then every ten minutes. See `phone`.
            phone::start(app.handle());
            // The number on the app's icon, as the desktop's Dock has it.
            // See `phone::badge`.
            phone::badge::start(app.handle());
            // A test script's way in, where no WebDriver reaches: the iOS
            // simulator. See `drive`.
            #[cfg(feature = "drive")]
            crate::drive::start(app.handle());
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol("jatayu", |ctx, request, responder| {
            protocol::handle(ctx.app_handle(), request, responder);
        })
        .invoke_handler(tauri::generate_handler![
            commands::bootstrap,
            commands::call,
            commands::list_remotes,
            commands::connect_remote,
            commands::reconnect_remote,
            commands::disconnect_remote,
            commands::forget_remote,
            // A server holding several people: signing in by name, joining
            // with an invitation, and this phone's half of the key that opens
            // the vault after the server restarts (kept in the private
            // tokens file, see `remotes`).
            commands::connect_remote_login,
            commands::enroll_remote,
            commands::enable_remote_unlock,
            commands::disable_remote_unlock,
            // When the server restarts: how it reaches this person while
            // their vault is locked -- the phone's gap, since a closed app is
            // told nothing. The server answers these itself.
            commands::get_wake_contact,
            commands::set_wake_contact,
            commands::rotate_wake_topic,
            commands::test_wake_contact,
            commands::put_blob,
            commands::send_message,
            notice::post_notification,
            // Talking to the assistant: this phone's microphone and speaker,
            // the computer's models and turn. See `voice` and
            // `jatayu_server::voice`.
            voice::voice_start,
            voice::voice_stop,
            voice::voice_set_muted,
            voice::voice_set_screen,
            // What this phone hears and speaks with. See `device_speech`.
            device_speech::device_speech,
            device_speech::set_device_speech,
            device_speech::say_on_device,
            // The phone's own half, for its settings page: its app usage,
            // the focus guard and its health data. A phone's alone -- see
            // `PHONE_COMMANDS` in `build.rs` -- and `phone`.
            phone::commands::phone_status,
            phone::commands::phone_enable,
            phone::commands::phone_permission,
            phone::commands::phone_sync,
            phone::commands::phone_pick_apps,
            phone::commands::phone_set_device,
            // The icon's badge: the desktop's command of the same name, for
            // the Home Screen. See `phone::badge`.
            phone::badge::set_badge,
            // Who is holding the phone, asked before anything is shown. See
            // `applock`.
            applock::commands::app_lock_status,
            applock::commands::app_lock_unlock,
            applock::commands::app_lock_returned,
            applock::commands::app_lock_now,
            applock::commands::app_lock_set,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start Jatayu");
}
