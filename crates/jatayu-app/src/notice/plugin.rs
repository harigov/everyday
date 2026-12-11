//! Every system but Linux: the plain title-and-body notification of
//! `tauri-plugin-notification`, with no buttons. See the module doc of
//! [`super`] for why buttons are Linux-only.

use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

/// [`super::show`] with no buttons, answering whether the desktop took it.
pub(super) async fn deliver(app: &AppHandle, key: &str, summary: &str, body: &str) -> bool {
    let _ = key;
    app.notification().builder().title(summary).body(body).show().is_ok()
}

#[cfg(desktop)]
pub(super) fn show(
    app: &AppHandle,
    key: &str,
    summary: &str,
    body: &str,
    actions: &[(&str, &str)],
) {
    // No buttons to give: see the module doc. `key` and `actions` have
    // nothing to attach to.
    let _ = (key, actions);
    if let Err(e) = app.notification().builder().title(summary).body(body).show() {
        tracing::debug!(error = %e, "a notification could not be shown");
    }
}

#[cfg(desktop)]
pub(super) fn alarm(app: &AppHandle, key: &str, summary: &str, body: &str) {
    show(app, key, summary, body, &[]);
}

#[cfg(desktop)]
pub(super) fn withdraw(app: &AppHandle, key: &str) {
    let _ = (app, key);
}
