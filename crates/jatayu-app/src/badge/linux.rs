//! The Linux badge: the `com.canonical.Unity.LauncherEntry` signal, sent
//! straight to the session bus. See [`super::desktop_ids`].

use std::collections::HashMap;
use std::sync::Mutex;

use tauri::AppHandle;
use zbus::zvariant::Value;

use super::desktop_ids;

const LAUNCHER_PATH: &str = "/app/jatayu/LauncherEntry";
const LAUNCHER_INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

/// The session bus, opened on first use and then kept for the life of
/// the process. A dock forgets a badge when the connection that sent it
/// goes away -- which is what clears it when Jatayu quits -- so a
/// connection per signal would take the badge down as soon as it went
/// up.
#[derive(Default)]
pub(super) struct Native {
    bus: Mutex<Option<zbus::blocking::Connection>>,
}

pub(super) fn apply(native: &Native, app: &AppHandle, count: u64) {
    announce(native, app, count);
}

/// Send the LauncherEntry `Update` signal for every desktop file id this
/// process might be known by. See [`desktop_ids`].
fn announce(native: &Native, app: &AppHandle, count: u64) {
    let mut bus = native.bus.lock().unwrap();
    if bus.is_none() {
        match zbus::blocking::Connection::session() {
            Ok(connection) => *bus = Some(connection),
            Err(e) => {
                tracing::debug!(error = %e, "no session bus to put a launcher badge on");
                return;
            }
        }
    }
    let Some(connection) = bus.as_ref() else {
        return;
    };

    let info = app.package_info();
    let launched = std::env::var("GIO_LAUNCHED_DESKTOP_FILE").ok();
    for id in desktop_ids(launched.as_deref(), &info.name, info.crate_name) {
        let properties: HashMap<&str, Value> = HashMap::from([
            ("count", Value::from(i64::try_from(count).unwrap_or(i64::MAX))),
            ("count-visible", Value::from(count > 0)),
        ]);
        let body = (format!("application://{id}"), properties);
        if let Err(e) =
            connection.emit_signal(None::<&str>, LAUNCHER_PATH, LAUNCHER_INTERFACE, "Update", &body)
        {
            tracing::debug!(error = %e, "could not announce the launcher badge");
            // Dropped, so the next refresh opens a fresh connection
            // rather than failing on this one forever.
            *bus = None;
            return;
        }
    }
}
