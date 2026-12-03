//! `phone.json`: what the person turned on here, and where each feature had
//! got to.
//!
//! On the phone and not in the vault, for two reasons. Whether this phone
//! sends its app usage, guards its apps or sends its health data is a fact
//! about this phone, not about the vault: a second phone paired with the same
//! computer chooses for itself. And the cursors -- how far usage has been
//! read, which Health source the phone's data goes to -- are only meaningful
//! beside the native state they go with, which is on this phone too (Health
//! Connect's change tokens, HealthKit's anchors).
//!
//! Every field defaults, so a file from an older build, or none at all, reads
//! as "nothing on yet".

use std::path::Path;

use jatayu_core::screentime::MAX_DEVICE;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The file's name, in the app's config directory.
pub(crate) const FILE: &str = "phone.json";

/// One of the three things the phone does for the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Feature {
    /// Its app usage, sent to Screen time.
    Usage,
    /// Screen time's limits, enforced on it.
    Guard,
    /// Its health data, sent to Health.
    Health,
}

/// What became of a feature's last sync, for the settings page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Outcome {
    /// When it last worked. Not touched by a failure, so the page can say
    /// "last sent at ten, and failing since".
    pub at: Option<Timestamp>,
    /// Why the last attempt failed, in a sentence for a person; empty when
    /// it worked.
    pub error: String,
}

/// Why app usage or Health was turned off by a new pairing, for the settings
/// page.
pub(crate) const NEW_PAIRING: &str =
    "Paired with a different computer, so this was turned off. Turn it on again to send there";

/// [`Outcome`] for each feature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Last {
    pub usage: Outcome,
    pub guard: Outcome,
    pub health: Outcome,
}

/// `phone.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct PhoneConfig {
    /// Send this phone's app usage to Screen time.
    pub usage: bool,
    /// Enforce Screen time's limits on this phone.
    pub guard: bool,
    /// Send this phone's health data to Health.
    pub health: bool,
    /// The name this phone's usage is filed under in Screen time, as the
    /// person typed it. Empty: the phone's own name (`device_name`), which is
    /// what the computer lists it as among its paired devices too.
    pub device: String,
    /// Where the next usage read starts, in milliseconds since the epoch: the
    /// `now_ms` of the last read whose every batch the computer took. 0
    /// before the first one, which reads the last week.
    pub usage_cursor_ms: i64,
    /// Android: the earliest start of a run still open when that read was
    /// made, handed to the next read so it sees where the run began however
    /// long ago, and sends it whole. Moves with the cursor and only with it,
    /// so a read that failed is made again exactly as it was.
    pub usage_open_from_ms: Option<i64>,
    /// After a rename, where the usage sent under the old name ended: the
    /// next read's runs start no earlier, so that the overlap every read has
    /// with the one before is not sent again under the new name, which
    /// Screen time would count twice -- it never compares one device's time
    /// with another's. 0 when there is no rename to keep apart; cleared once
    /// a read after the rename was taken whole.
    pub usage_clip_ms: i64,
    /// The Health source this phone's data goes to on the computer, once
    /// `connect_phone_health` has bound one to it, and only once the native
    /// side's reading was started over for it when it is a different one.
    pub health_source: Option<String>,
    /// When the computer last took a batch of health data from this phone,
    /// an empty one included: an empty batch is sent every few hours when
    /// there is nothing new, so the computer does not take a phone that
    /// syncs for one that has gone quiet (see `phone::health`).
    pub health_heard_at: Option<Timestamp>,
    /// The computer refused the last batch because this phone's source is
    /// paused there. The timer's syncs then read nothing -- reading a batch
    /// only to have it refused would cost a read and an upload every ten
    /// minutes -- and a sync somebody asked for (Sync now, coming back to the
    /// app, turning Health on) tries again, which is how a source resumed on
    /// the computer is noticed.
    pub health_paused: bool,
    /// Which pairing the cursors above belong to: the connection's id,
    /// which is the device id the computer gave this phone when it paired.
    /// Not the computer's address or name, both of which can change under a
    /// pairing that is still the same. A new pairing -- with another
    /// computer, or with the same one again, which makes a new device there
    /// -- is a new id, and the computer at the other end has neither this
    /// phone's usage since the cursor nor a source bound to it, so both start
    /// over. See [`PhoneConfig::adopt_server`].
    pub server: String,
    /// What became of each feature's last sync.
    pub last: Last,
}

impl PhoneConfig {
    /// The settings at `path`. A file that is missing is the defaults; one
    /// that cannot be read is too, with a warning, rather than a phone whose
    /// settings page cannot be opened.
    pub(crate) fn load(path: &Path) -> Self {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!(path = %path.display(), error = %e, "phone: settings unreadable; using the defaults");
                Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "phone: settings not read; using the defaults");
                Self::default()
            }
        }
    }

    /// Write the settings to `path`, whole or not at all: a scratch file
    /// beside it renamed over it, as every settings file of this app is
    /// written, so a phone that dies mid-write keeps the old settings rather
    /// than half of the new ones.
    pub(crate) fn save(&self, path: &Path) -> CommandResult<()> {
        if let Some(dir) = path.parent() {
            jatayu_core::fsutil::create_private_dir(dir)
                .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", dir.display())))?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?;
        jatayu_core::fsutil::write_atomic(path, text.as_bytes(), &jatayu_core::fsutil::unique_tag())
            .map_err(|e| CommandError::new(codes::IO, e.to_string()))
    }

    /// Whether the person turned `feature` on here.
    pub(crate) fn enabled(&self, feature: Feature) -> bool {
        match feature {
            Feature::Usage => self.usage,
            Feature::Guard => self.guard,
            Feature::Health => self.health,
        }
    }

    pub(crate) fn set_enabled(&mut self, feature: Feature, on: bool) {
        match feature {
            Feature::Usage => self.usage = on,
            Feature::Guard => self.guard = on,
            Feature::Health => self.health = on,
        }
    }

    fn outcome_mut(&mut self, feature: Feature) -> &mut Outcome {
        match feature {
            Feature::Usage => &mut self.last.usage,
            Feature::Guard => &mut self.last.guard,
            Feature::Health => &mut self.last.health,
        }
    }

    /// Note what became of `feature`'s sync at `now`: worked, or failed for
    /// the reason given.
    pub(crate) fn record(&mut self, feature: Feature, result: Result<(), String>, now: Timestamp) {
        let outcome = self.outcome_mut(feature);
        match result {
            Ok(()) => {
                outcome.at = Some(now);
                outcome.error.clear();
            }
            Err(error) => outcome.error = error,
        }
    }

    /// Make the cursors belong to `server` (a connection's id). Answers true
    /// when they belonged to another pairing and have been started over: the
    /// usage cursor at nothing, so the next read goes back a week, and no
    /// Health source, so the next sync binds one on this computer. The caller
    /// then tells the native side to forget where its health reading had got
    /// to, since the source it will send to has none of it.
    ///
    /// Pairing with another computer, or another person's vault on a server
    /// several people share, also turns app usage and Health off: the person
    /// agreed to send them to the vault they were turned on for, and a new
    /// pairing is somewhere else until they say otherwise. The guard stays as
    /// it is -- it sends nothing, and takes the new vault's limits.
    pub(crate) fn adopt_server(&mut self, server: &str) -> bool {
        if self.server == server {
            return false;
        }
        let elsewhere = !self.server.is_empty();
        self.server = server.to_string();
        self.usage_cursor_ms = 0;
        self.usage_open_from_ms = None;
        self.usage_clip_ms = 0;
        self.health_source = None;
        self.health_heard_at = None;
        self.health_paused = false;
        if elsewhere {
            for (on, last) in
                [(&mut self.usage, &mut self.last.usage), (&mut self.health, &mut self.last.health)]
            {
                if *on {
                    *on = false;
                    last.error = NEW_PAIRING.to_string();
                }
            }
        }
        true
    }

    /// The name this phone's usage is filed under: the one typed in the
    /// settings, or else `default`'s (the phone's own name, asked only when
    /// needed, since on Android it means running `getprop`).
    pub(crate) fn device_or(&self, default: impl FnOnce() -> String) -> String {
        let typed = self.device.trim();
        if typed.is_empty() { default() } else { typed.to_string() }
    }

    /// File this phone's usage under `device` from now on: a name from
    /// [`clean_device`], or empty for the phone's own, `own`. When that is a
    /// different name from the one it was filed under, the next read's runs
    /// start no earlier than the cursor ([`PhoneConfig::usage_clip_ms`]): up
    /// to there was sent under the old name.
    pub(crate) fn rename(&mut self, device: String, own: &str) {
        let before = self.device_or(|| own.to_string());
        self.device = device;
        if self.device_or(|| own.to_string()) != before {
            self.usage_clip_ms = self.usage_cursor_ms;
        }
    }

    /// A usage read the computer took whole: made for the pairing `server`,
    /// clipped at `clip_ms`, sent under the name `sent_as`, and answering
    /// `now_ms` and `open_from_ms`. The cursor moves -- only for the pairing
    /// it was read for, since one made meanwhile has started its cursor over
    /// -- and the clip is done with.
    ///
    /// Unless the phone was renamed while the read was out: its usage went
    /// under the name the read began with, up to `now_ms`, so the next read,
    /// under the new name, is clipped there. `name_now` is the name usage is
    /// filed under now.
    pub(crate) fn usage_sent(&mut self, read: UsageSent<'_>, name_now: &str) {
        if self.server != read.server {
            return;
        }
        self.usage_cursor_ms = read.now_ms;
        self.usage_open_from_ms = read.open_from_ms;
        if name_now != read.sent_as {
            self.usage_clip_ms = read.now_ms;
        } else if self.usage_clip_ms == read.clip_ms {
            self.usage_clip_ms = 0;
        }
    }
}

/// What [`PhoneConfig::usage_sent`] is told of a read the computer took.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UsageSent<'a> {
    /// The pairing it was read for.
    pub server: &'a str,
    /// The name its usage went under.
    pub sent_as: &'a str,
    /// The clip its runs were cut at.
    pub clip_ms: i64,
    /// What the native side answered.
    pub now_ms: i64,
    pub open_from_ms: Option<i64>,
}

/// A name for this phone typed in the settings: trimmed, one to
/// [`MAX_DEVICE`] characters, and no control characters. Refused rather than
/// cut, unlike the desktop's: a cut name would be a different name from the
/// one typed, and the phone's usage would go under a name the person never
/// chose. An empty name is refused here too; `phone_set_device` takes one
/// as the phone's own name before it gets here.
pub(crate) fn clean_device(raw: &str) -> CommandResult<String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err(CommandError::new(codes::INVALID, "a phone needs a name"));
    }
    if name.chars().count() > MAX_DEVICE {
        return Err(CommandError::new(
            codes::INVALID,
            format!("a phone's name can be at most {MAX_DEVICE} characters"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(CommandError::new(
            codes::INVALID,
            "a phone's name cannot hold control characters",
        ));
    }
    Ok(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn the_file_is_the_shape_the_plan_names() {
        let value = serde_json::to_value(PhoneConfig::default()).unwrap();
        let outcome = json!({ "at": null, "error": "" });
        assert_eq!(
            value,
            json!({
                "usage": false,
                "guard": false,
                "health": false,
                "device": "",
                "usageCursorMs": 0,
                "usageOpenFromMs": null,
                "usageClipMs": 0,
                "healthSource": null,
                "healthHeardAt": null,
                "healthPaused": false,
                "server": "",
                "last": { "usage": outcome, "guard": outcome, "health": outcome },
            })
        );
    }

    #[test]
    fn a_file_from_an_older_build_or_a_hand_edit_reads_with_the_rest_defaulted() {
        let config: PhoneConfig =
            serde_json::from_value(json!({ "usage": true, "device": "Pixel" })).unwrap();
        assert!(config.usage && !config.guard && !config.health);
        assert_eq!(config.device, "Pixel");
        assert_eq!(config.last, Last::default());
    }

    #[test]
    fn a_missing_or_unreadable_file_is_the_defaults_and_a_saved_one_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings").join(FILE);
        assert_eq!(PhoneConfig::load(&path), PhoneConfig::default());

        let mut config = PhoneConfig {
            usage: true,
            guard: true,
            device: "Hari's phone".into(),
            usage_cursor_ms: 1_764_000_000_000,
            usage_open_from_ms: Some(1_763_990_000_000),
            usage_clip_ms: 1_763_000_000_000,
            health_source: Some("hsrc_1".into()),
            health_heard_at: Some(at("2026-12-02T09:00:00Z")),
            server: "device-1".into(),
            ..PhoneConfig::default()
        };
        config.record(Feature::Usage, Ok(()), at("2026-12-02T10:00:00Z"));
        config.record(
            Feature::Health,
            Err("The vault on the computer is locked".into()),
            at("2026-12-02T10:00:00Z"),
        );
        config.save(&path).unwrap();
        assert_eq!(PhoneConfig::load(&path), config);

        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(PhoneConfig::load(&path), PhoneConfig::default());
    }

    #[test]
    fn a_failure_keeps_when_it_last_worked_and_a_success_clears_the_failure() {
        let mut config = PhoneConfig::default();
        config.record(Feature::Guard, Ok(()), at("2026-12-02T10:00:00Z"));
        config.record(Feature::Guard, Err("no".into()), at("2026-12-02T10:10:00Z"));
        assert_eq!(config.last.guard.at, Some(at("2026-12-02T10:00:00Z")));
        assert_eq!(config.last.guard.error, "no");
        config.record(Feature::Guard, Ok(()), at("2026-12-02T10:20:00Z"));
        assert_eq!(
            config.last.guard,
            Outcome { at: Some(at("2026-12-02T10:20:00Z")), error: String::new() }
        );
        assert_eq!(config.last.usage, Outcome::default(), "only the feature named changes");
    }

    #[test]
    fn another_pairing_starts_the_cursors_over_and_the_same_one_keeps_them() {
        let kept = PhoneConfig {
            usage_cursor_ms: 42,
            usage_open_from_ms: Some(40),
            usage_clip_ms: 41,
            health_source: Some("hsrc_1".into()),
            health_heard_at: Some(at("2026-12-02T09:00:00Z")),
            server: "device-1".into(),
            ..PhoneConfig::default()
        };
        let mut config = kept.clone();
        assert!(!config.adopt_server("device-1"));
        assert_eq!(config, kept);

        assert!(config.adopt_server("device-2"));
        assert_eq!(config.server, "device-2");
        assert_eq!((config.usage_cursor_ms, config.health_source.as_deref()), (0, None));
        assert_eq!((config.usage_open_from_ms, config.usage_clip_ms), (None, 0));
        assert_eq!(config.health_heard_at, None);
    }

    #[test]
    fn a_pairing_elsewhere_turns_sending_off_and_the_first_pairing_does_not() {
        let mut first = PhoneConfig { usage: true, health: true, ..PhoneConfig::default() };
        assert!(first.adopt_server("device-1"), "the first pairing starts the cursors");
        assert!(first.usage && first.health, "turned on for this pairing, and still on");
        assert!(first.last.usage.error.is_empty());

        let mut moved = PhoneConfig {
            usage: true,
            guard: true,
            health: true,
            health_paused: true,
            server: "device-1".into(),
            ..PhoneConfig::default()
        };
        assert!(moved.adopt_server("device-2"));
        assert!(!moved.usage && !moved.health, "nothing is sent to the new pairing unasked");
        assert!(moved.guard, "the guard sends nothing, and keeps going on the new limits");
        assert!(!moved.health_paused);
        assert_eq!(moved.last.usage.error, NEW_PAIRING);
        assert_eq!(moved.last.health.error, NEW_PAIRING);
        assert!(moved.last.guard.error.is_empty());
    }

    #[test]
    fn a_rename_clips_the_next_read_at_the_cursor_and_the_same_name_does_not() {
        let own = "Google Pixel 7";
        let mut config = PhoneConfig { usage_cursor_ms: 1_000, ..PhoneConfig::default() };
        config.rename("Google Pixel 7".into(), own);
        assert_eq!(config.usage_clip_ms, 0, "typing the name it already had is no rename");

        config.rename("Work phone".into(), own);
        assert_eq!((config.device.as_str(), config.usage_clip_ms), ("Work phone", 1_000));

        // Cleared, it is the phone's own name again: a rename too.
        config.usage_cursor_ms = 2_000;
        config.rename(String::new(), own);
        assert_eq!(config.device_or(|| own.into()), own);
        assert_eq!(config.usage_clip_ms, 2_000);
    }

    #[test]
    fn a_read_taken_whole_moves_the_cursor_and_ends_the_clip() {
        let mut config = PhoneConfig {
            usage_cursor_ms: 1_000,
            usage_clip_ms: 1_000,
            server: "device-1".into(),
            ..PhoneConfig::default()
        };
        let read = UsageSent {
            server: "device-1",
            sent_as: "Pixel",
            clip_ms: 1_000,
            now_ms: 5_000,
            open_from_ms: Some(4_000),
        };
        config.usage_sent(read, "Pixel");
        assert_eq!(config.usage_cursor_ms, 5_000);
        assert_eq!(config.usage_open_from_ms, Some(4_000));
        assert_eq!(config.usage_clip_ms, 0);

        // Another pairing meanwhile: not this read's cursor to move.
        config.usage_sent(UsageSent { server: "device-0", now_ms: 9_000, ..read }, "Pixel");
        assert_eq!(config.usage_cursor_ms, 5_000);

        // Renamed while the read was out: what it sent went under the old
        // name up to its now, so the next read starts there.
        config.usage_clip_ms = 5_000;
        let renamed = UsageSent { sent_as: "Pixel", clip_ms: 0, now_ms: 7_000, ..read };
        config.usage_sent(renamed, "Work phone");
        assert_eq!((config.usage_cursor_ms, config.usage_clip_ms), (7_000, 7_000));

        // Read with no clip; renamed and renamed back while it was out. The
        // clip that made keeps, rather than being ended by this read.
        config.usage_clip_ms = 0;
        config.rename("Work phone".into(), "Pixel");
        config.rename(String::new(), "Pixel");
        assert_eq!(config.usage_clip_ms, 7_000);
        config.usage_sent(UsageSent { clip_ms: 0, now_ms: 8_000, ..read }, "Pixel");
        assert_eq!((config.usage_cursor_ms, config.usage_clip_ms), (8_000, 7_000));
    }

    #[test]
    fn the_typed_name_wins_and_an_empty_one_falls_back_to_the_phones() {
        let mut config = PhoneConfig::default();
        assert_eq!(config.device_or(|| "Google Pixel 7".into()), "Google Pixel 7");
        config.device = "  Work phone ".into();
        assert_eq!(
            config.device_or(|| unreachable!("not asked when a name was typed")),
            "Work phone"
        );
    }

    #[test]
    fn a_typed_name_is_trimmed_and_must_be_one_to_a_hundred_characters() {
        assert_eq!(clean_device("  Pixel  ").unwrap(), "Pixel");
        assert_eq!(clean_device(&"é".repeat(100)).unwrap(), "é".repeat(100));
        for bad in ["", "   ", "two\nlines"] {
            assert_eq!(clean_device(bad).unwrap_err().code, codes::INVALID, "{bad:?}");
        }
        assert_eq!(clean_device(&"x".repeat(101)).unwrap_err().code, codes::INVALID);
    }

    #[test]
    fn a_feature_is_named_as_the_interface_names_it() {
        for (feature, name) in
            [(Feature::Usage, "usage"), (Feature::Guard, "guard"), (Feature::Health, "health")]
        {
            assert_eq!(serde_json::to_value(feature).unwrap(), json!(name));
            let mut config = PhoneConfig::default();
            config.set_enabled(feature, true);
            assert!(config.enabled(feature));
        }
    }
}
