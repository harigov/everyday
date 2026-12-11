//! Linux: GNOME says how a held key repeats.

use std::time::Duration;

use super::{REPEATS, Repeats};

/// Read GNOME's keyboard repeat setting, and read it again whenever it
/// changes. Called once, on the main thread, whose loop delivers the
/// changes. Elsewhere than GNOME the repeat stays [`Repeats::Unknown`].
pub fn watch_key_repeat() {
    use gtk::gio::prelude::*;

    const KEYS: [&str; 3] = ["repeat", "delay", "repeat-interval"];
    if !crate::gnome::running() {
        return;
    }
    let Some(settings) = crate::gnome::settings("org.gnome.desktop.peripherals.keyboard", &KEYS)
    else {
        return;
    };
    fn read(settings: &gtk::gio::Settings) {
        let repeats = if settings.boolean("repeat") {
            Repeats::Every {
                delay: Duration::from_millis(settings.uint("delay").into()),
                interval: Duration::from_millis(settings.uint("repeat-interval").into()),
            }
        } else {
            Repeats::Off
        };
        *REPEATS.lock().expect("key repeat lock") = repeats;
    }
    read(&settings);
    settings.connect_changed(None, |settings, key| {
        if KEYS.contains(&key) {
            read(settings);
        }
    });
    // Watched for the life of the process: the settings object must outlive
    // this call for its changes to be heard.
    std::mem::forget(settings);
}
