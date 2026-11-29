//! The number on the application's icon: the Dock's badge on macOS, the
//! launcher's count on Linux, an overlay on the taskbar button on Windows.
//!
//! What it counts is the person's choice, made in Settings and off by
//! default -- `ui/src/lib/badge.svelte.ts` keeps the choice, and
//! `commands::set_badge` hands it here. Everything chosen is added up into
//! one number: an icon has room for one, and the question it answers is "how
//! much is waiting for me", not "how much of which kind".
//!
//! Counted by the service where the vault is (`jatayu_service::shellview`'s
//! `badge_count`, asked through the window's session, so a vault on another
//! computer shows the same number) rather than sent by the interface, for the
//! reason the tray's meeting line is (see `tray.rs`): the window can be hidden with the process
//! still resident, and mail arriving at three in the afternoon has to reach
//! the icon whether or not a webview is awake to count it. The same three
//! things keep it current as keep that line current: a change the service
//! announces (`events::WindowSink::changed`), a lock or an unlock
//! (`events::WindowSink::lock_state`), and `lib.rs`'s once-a-minute timer --
//! which is also what notices "due today" rolling over at midnight, and mail
//! a background sync wrote without announcing it.
//!
//! # Each count is one already on screen
//!
//! A badge that disagreed with the app it opens would be worse than none, so
//! every source is defined as a number the interface already draws:
//!
//! - **Tasks due today**: `TaskStats::due_today`, beside "Today" in the todo
//!   sidebar -- open tasks due today or already overdue.
//! - **Every open task**: `TaskStats::open_tasks`, beside "All tasks".
//! - **Unread mail**: unread messages in each mail account's inbox, leaving
//!   out threads snoozed away from it -- the mail sidebar's Inbox rows. See
//!   `Service::unread_inbox_count`, which the top bar's counts share.
//! - **The assistant**: unseen runs plus unseen proposals, the number on the
//!   assistant's button in the app bar.
//!
//! # Three platforms, three mechanisms
//!
//! macOS has the real thing, `NSDockTile`'s badge, and Tauri's
//! `set_badge_count` drives it. Windows gives a desktop application no count
//! at all, only an overlay icon on its taskbar button, so the number is drawn
//! here into a small image ([`overlay_rgba`]) -- the way chat clients on
//! Windows do it. Linux has the `com.canonical.Unity.LauncherEntry` D-Bus
//! signal, which Ubuntu's dock, Dash to Dock, KDE Plasma's task manager and
//! Plank listen for; see [`desktop_ids`] for why this sends it itself rather
//! than through Tauri.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Manager};

pub use jatayu_service::shellview::BadgeSources;
#[cfg(test)]
use jatayu_service::shellview::TaskCount;

/// The badge's choice of sources, and what it last put on the icon.
#[derive(Default)]
pub struct Badge {
    sources: Mutex<BadgeSources>,
    /// The number on the icon now, `None` before the first refresh.
    ///
    /// Held for the whole of [`Badge::refresh`], which is what stops two
    /// refreshes -- a scheduled one and a command's -- from interleaving and
    /// leaving the older count up.
    shown: Mutex<Option<u64>>,
    /// Put the number on the icon again even if it has not changed. Set by
    /// the minute's tick, so anything that lost the badge out from under us
    /// gets it back within a minute: a dock that restarted, or a Windows
    /// taskbar button rebuilt when a hidden window is shown again.
    reannounce: AtomicBool,
    /// Set while a [`Badge::schedule_refresh`] is queued and has not started,
    /// so a burst of changes -- a sync touching forty threads -- costs one
    /// recount rather than forty.
    refresh_queued: AtomicBool,
    /// The session bus, opened on first use and then kept for the life of
    /// the process. A dock forgets a badge when the connection that sent it
    /// goes away -- which is what clears it when Jatayu quits -- so a
    /// connection per signal would take the badge down as soon as it went
    /// up.
    #[cfg(target_os = "linux")]
    bus: Mutex<Option<zbus::blocking::Connection>>,
}

impl Badge {
    /// Replace what the badge counts, and show the result at once. The one
    /// caller is `commands::set_badge`, which runs this off the async
    /// runtime: it reads the vault.
    pub fn set_sources(&self, app: &AppHandle, sources: BadgeSources) {
        *self.sources.lock().unwrap() = sources;
        self.refresh(app);
    }

    /// Recount for a change the service announced, or a lock, off the
    /// caller's thread -- the event sink runs on the async runtime's
    /// workers -- and absorbed by a recount already queued.
    ///
    /// Nothing at all with no source chosen: the badge was cleared when the
    /// last one was switched off, and a lock has nothing to take off it.
    pub fn schedule_refresh(&self, app: &AppHandle) {
        if !self.sources.lock().unwrap().any() {
            return;
        }
        if self.refresh_queued.swap(true, Ordering::AcqRel) {
            return;
        }
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let badge = app.state::<Badge>();
            // Cleared before counting, so a change that lands mid-count
            // queues another rather than being lost.
            badge.refresh_queued.store(false, Ordering::Release);
            badge.refresh(&app);
        });
    }

    /// The minute's tick: recount, and put the number back on the icon even
    /// if it has not changed. See [`Badge::reannounce`].
    pub fn tick(&self, app: &AppHandle) {
        if !self.sources.lock().unwrap().any() {
            return;
        }
        self.reannounce.store(true, Ordering::Release);
        self.schedule_refresh(app);
    }

    fn refresh(&self, app: &AppHandle) {
        let mut shown = self.shown.lock().unwrap();
        let sources = *self.sources.lock().unwrap();
        // A vault that does not answer leaves the badge as it was: a number
        // that vanished for a network hiccup and came back is worse than one
        // a few seconds stale.
        let n = match app.try_state::<crate::state::AppState>() {
            Some(state) => match count(&state, sources) {
                Some(n) => n,
                None => return,
            },
            None => 0,
        };
        let again = self.reannounce.swap(false, Ordering::AcqRel);
        if *shown == Some(n) && !again {
            return;
        }
        self.apply(app, n);
        *shown = Some(n);
    }

    /// Put `count` on the icon, or take the badge off for zero.
    ///
    /// A failure is logged and otherwise ignored: the badge is a convenience,
    /// and nothing about the vault depends on it.
    fn apply(&self, app: &AppHandle, count: u64) {
        #[cfg(target_os = "macos")]
        if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
            let n = (count > 0).then(|| i64::try_from(count).unwrap_or(i64::MAX));
            if let Err(e) = window.set_badge_count(n) {
                tracing::warn!(error = %e, "could not set the Dock badge");
            }
        }

        #[cfg(target_os = "windows")]
        if let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) {
            let icon = label(count).map(|text| {
                tauri::image::Image::new_owned(overlay_rgba(&text), OVERLAY_SIZE, OVERLAY_SIZE)
            });
            if let Err(e) = window.set_overlay_icon(icon) {
                tracing::warn!(error = %e, "could not set the taskbar badge");
            }
        }

        #[cfg(target_os = "linux")]
        self.announce(app, count);
    }

    /// Send the LauncherEntry `Update` signal for every desktop file id this
    /// process might be known by. See [`desktop_ids`].
    #[cfg(target_os = "linux")]
    fn announce(&self, app: &AppHandle, count: u64) {
        use std::collections::HashMap;
        use zbus::zvariant::Value;

        let mut bus = self.bus.lock().unwrap();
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
            if let Err(e) = connection.emit_signal(
                None::<&str>,
                LAUNCHER_PATH,
                LAUNCHER_INTERFACE,
                "Update",
                &body,
            ) {
                tracing::debug!(error = %e, "could not announce the launcher badge");
                // Dropped, so the next refresh opens a fresh connection
                // rather than failing on this one forever.
                *bus = None;
                return;
            }
        }
    }
}

/// What the badge should say: `sources` added up, or 0 -- no badge -- with
/// nothing chosen, no vault open, the vault locked, or a vault that did not
/// answer. Counted where the vault is (`jatayu_service::shellview`, the
/// `badge_count` command), so a window on a vault on another computer shows
/// the same number a local one does.
///
/// Waits for the answer, which is why this is called from a blocking thread;
/// and keeps the last number if the vault was slow, rather than flashing the
/// badge off for a network hiccup -- see [`Badge::refresh`].
fn count(state: &crate::state::AppState, sources: BadgeSources) -> Option<u64> {
    if !sources.any() {
        return Some(0);
    }
    let args = serde_json::json!({ "sources": sources });
    let value =
        crate::remote::call_blocking(state.session().as_session(), "badge_count", args, WAIT)?;
    serde_json::from_value(value).ok()
}

/// How long a recount waits for the vault's answer.
const WAIT: std::time::Duration = std::time::Duration::from_secs(5);

// ---- Linux: the LauncherEntry signal ---------------------------------------

#[cfg(target_os = "linux")]
const LAUNCHER_PATH: &str = "/app/jatayu/LauncherEntry";
#[cfg(target_os = "linux")]
const LAUNCHER_INTERFACE: &str = "com.canonical.Unity.LauncherEntry";

/// The desktop file ids this process might be known to a dock by. All of
/// them are told: a dock ignores an id it has no icon for.
///
/// There are three ways Jatayu gets onto a desktop, and each names its
/// desktop file differently: whatever launched it, if the launcher said so
/// (`GIO_LAUNCHED_DESKTOP_FILE`, which GLib sets for anything started through
/// a `GDesktopAppInfo` -- GNOME Shell's launchers among them); the `.deb`,
/// whose file `tauri-bundler` names after the product (`Jatayu.desktop`);
/// and `make desktop-entry`, which names it after the binary
/// (`jatayu-app.desktop`) for a build run from the checkout.
///
/// Tauri's own `set_badge_count` names only the second, which is one reason
/// this sends the signal itself. The other is that Tauri sends it through
/// libunity, loaded at run time, which few distributions besides Ubuntu
/// install. The signal needs neither: it is one D-Bus message.
#[cfg(any(target_os = "linux", test))]
fn desktop_ids(launched: Option<&str>, product: &str, binary: &str) -> Vec<String> {
    let mut ids = Vec::new();
    if let Some(name) =
        launched.and_then(|path| std::path::Path::new(path).file_name()).and_then(|n| n.to_str())
        && name.ends_with(".desktop")
    {
        ids.push(name.to_string());
    }
    for id in [format!("{product}.desktop"), format!("{binary}.desktop")] {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

// ---- Windows: drawing the number --------------------------------------------

/// The side of the overlay image, in pixels. Windows shows an overlay at 16
/// logical pixels; drawing at twice that keeps it sharp on a high-density
/// screen, and the glyphs below are bold enough to survive being halved.
#[cfg(any(target_os = "windows", test))]
const OVERLAY_SIZE: u32 = 32;

/// `--accent` from `ui/src/styles/theme.css`, the app bar badge's own
/// colour, so the taskbar's badge is the same as the one inside the window.
#[cfg(any(target_os = "windows", test))]
const BADGE_RGB: [u8; 3] = [0xb4, 0x53, 0x0f];

/// The text an overlay carries: the count up to nine, then "9+" -- the app
/// bar's own rule (`AppBar.svelte`), and all a 16-pixel disc has room for.
#[cfg(any(target_os = "windows", test))]
fn label(count: u64) -> Option<String> {
    match count {
        0 => None,
        1..=9 => Some(count.to_string()),
        _ => Some("9+".into()),
    }
}

/// Digits and "+" on a 3x5 grid, one row per byte, leftmost pixel in the
/// highest of the three bits. Drawn at a whole multiple of a pixel, so every
/// stroke stays a solid square however far it is scaled.
#[cfg(any(target_os = "windows", test))]
fn glyph(c: char) -> Option<[u8; 5]> {
    Some(match c {
        '0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        '1' => [0b010, 0b110, 0b010, 0b010, 0b111],
        '2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        '3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        '4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        '5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        '6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        '7' => [0b111, 0b001, 0b001, 0b001, 0b001],
        '8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        '9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        '+' => [0b000, 0b010, 0b111, 0b010, 0b000],
        _ => return None,
    })
}

/// `text` in white on an accent-coloured disc, as [`OVERLAY_SIZE`]-square
/// straight (not premultiplied) RGBA -- what `tauri::image::Image` takes.
#[cfg(any(target_os = "windows", test))]
fn overlay_rgba(text: &str) -> Vec<u8> {
    let size = OVERLAY_SIZE as usize;
    let mut px = vec![0u8; size * size * 4];

    // The disc, its edge anti-aliased by how much of each pixel it covers.
    let radius = OVERLAY_SIZE as f32 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 + 0.5 - radius;
            let dy = y as f32 + 0.5 - radius;
            let cover = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let i = (y * size + x) * 4;
            px[i..i + 3].copy_from_slice(&BADGE_RGB);
            px[i + 3] = (cover * 255.0).round() as u8;
        }
    }

    // The text, centred. Larger for one character than for two, which have
    // to share the disc; one font pixel of space between characters.
    let glyphs: Vec<[u8; 5]> = text.chars().filter_map(glyph).collect();
    let scale = if glyphs.len() > 1 { 3 } else { 4 };
    let advance = 4 * scale;
    let width = (glyphs.len() * advance).saturating_sub(scale);
    let left = size.saturating_sub(width) / 2;
    let top = size.saturating_sub(5 * scale) / 2;
    for (n, rows) in glyphs.iter().enumerate() {
        for (row, bits) in rows.iter().enumerate() {
            for col in (0..3).filter(|col| bits & (0b100 >> col) != 0) {
                let x0 = left + n * advance + col * scale;
                let y0 = top + row * scale;
                for y in y0..(y0 + scale).min(size) {
                    for x in x0..(x0 + scale).min(size) {
                        let i = (y * size + x) * 4;
                        px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
                    }
                }
            }
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- the choice, as Settings sends it ----------------------------------

    #[test]
    fn nothing_chosen_is_the_default_and_counts_nothing() {
        let sources: BadgeSources = serde_json::from_str("{}").unwrap();
        assert_eq!(sources, BadgeSources::default());
        assert!(!sources.any());
    }

    #[test]
    fn the_interfaces_shape_parses() {
        let sources: BadgeSources =
            serde_json::from_str(r#"{"tasks":"due","mail":true,"assistant":false}"#).unwrap();
        assert_eq!(sources, BadgeSources { tasks: TaskCount::Due, mail: true, assistant: false });
        assert!(sources.any());
    }

    #[test]
    fn both_installed_names_are_told_when_the_launcher_said_nothing() {
        assert_eq!(
            desktop_ids(None, "Jatayu", "jatayu-app"),
            ["Jatayu.desktop", "jatayu-app.desktop"],
        );
    }

    #[test]
    fn the_launching_desktop_file_comes_first_and_is_not_repeated() {
        assert_eq!(
            desktop_ids(Some("/usr/share/applications/Jatayu.desktop"), "Jatayu", "jatayu-app"),
            ["Jatayu.desktop", "jatayu-app.desktop"],
        );
        assert_eq!(
            desktop_ids(
                Some("/home/sam/.local/share/applications/my-jatayu.desktop"),
                "Jatayu",
                "jatayu-app"
            ),
            ["my-jatayu.desktop", "Jatayu.desktop", "jatayu-app.desktop"],
        );
    }

    #[test]
    fn a_launch_path_that_is_not_a_desktop_file_is_ignored() {
        assert_eq!(
            desktop_ids(Some("/usr/bin/jatayu-app"), "Jatayu", "jatayu-app"),
            ["Jatayu.desktop", "jatayu-app.desktop"],
        );
    }

    // ---- Windows's drawn overlay ----------------------------------------------

    #[test]
    fn the_label_stops_at_nine_like_the_app_bar() {
        assert_eq!(label(0), None);
        assert_eq!(label(1).as_deref(), Some("1"));
        assert_eq!(label(9).as_deref(), Some("9"));
        assert_eq!(label(10).as_deref(), Some("9+"));
        assert_eq!(label(u64::MAX).as_deref(), Some("9+"));
    }

    fn alpha(px: &[u8], x: usize, y: usize) -> u8 {
        px[(y * OVERLAY_SIZE as usize + x) * 4 + 3]
    }

    fn white(px: &[u8]) -> Vec<(usize, usize)> {
        let size = OVERLAY_SIZE as usize;
        (0..size * size)
            .filter(|i| px[i * 4..i * 4 + 4] == [255, 255, 255, 255])
            .map(|i| (i % size, i / size))
            .collect()
    }

    #[test]
    fn the_overlay_is_a_disc_in_a_transparent_square() {
        let px = overlay_rgba("1");
        let size = OVERLAY_SIZE as usize;
        assert_eq!(px.len(), size * size * 4);
        assert_eq!(alpha(&px, 0, 0), 0);
        assert_eq!(alpha(&px, size - 1, size - 1), 0);
        assert_eq!(alpha(&px, size / 2, size / 2), 255);
    }

    #[test]
    fn a_single_digit_is_drawn_at_four_times_its_grid() {
        // "1" has eight pixels set on its 3x5 grid, each drawn 4x4.
        assert_eq!(white(&overlay_rgba("1")).len(), 8 * 16);
    }

    #[test]
    fn two_characters_stay_inside_the_disc() {
        let radius = OVERLAY_SIZE as f32 / 2.0;
        let drawn = white(&overlay_rgba("9+"));
        // "9" has twelve pixels set and "+" five, each drawn 3x3.
        assert_eq!(drawn.len(), (12 + 5) * 9);
        for (x, y) in drawn {
            let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
            assert!((dx * dx + dy * dy).sqrt() < radius - 1.0, "({x}, {y}) spills off the disc");
        }
    }
}
