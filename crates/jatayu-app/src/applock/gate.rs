//! Locked or not: the whole of the decision, and the setting it goes by.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The setting's file, in the config directory: this device's, never the
/// vault's. Not in `phone.json`, which the sync writes every few minutes and
/// which reads as "nothing on" when it cannot be read -- the wrong way round
/// for a lock.
pub(crate) const FILE: &str = "app-lock.json";

/// How long the app may be away before it asks again, until the person says.
/// Long enough to copy something from another app and come back.
const AFTER_SECONDS: u32 = 60;

/// The longest that can be chosen, which is the longest the settings page
/// offers. Choosing it does not ask who is there, as turning the lock off
/// does, so it must not come to the same thing.
const MOST_SECONDS: u32 = 15 * 60;

/// `app-lock.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Settings {
    pub on: bool,
    /// Ask again after this long away; 0 asks every time.
    pub after_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self { on: false, after_seconds: AFTER_SECONDS }
    }
}

impl Settings {
    pub(crate) fn new(on: bool, after_seconds: u32) -> Self {
        Self { on, after_seconds: after_seconds.min(MOST_SECONDS) }
    }

    /// What is kept at `path`. No file is a lock never turned on. A file that
    /// cannot be read, or makes no sense, is one that is on and asks every
    /// time: the person had turned it on or the file would not be there, and
    /// the phone's passcode always opens it.
    pub(crate) fn load(path: &Path) -> Self {
        let strictest = Self { on: true, after_seconds: 0 };
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "app lock: settings make no sense; locking every time");
                strictest
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                tracing::warn!(error = %e, "app lock: settings not read; locking every time");
                strictest
            }
        }
    }
}

/// Whether the app is locked, now.
#[derive(Debug)]
pub(crate) struct Gate {
    settings: Settings,
    locked: bool,
    /// The prompt on screen, by number; none when there is none. A new one
    /// ends the one before it, whose answer is then nobody's.
    asking: Option<u64>,
    asked: u64,
    /// How many times the person has shown who they are: see [`Gate::opened`].
    opened: u64,
}

impl Gate {
    /// As the app starts: locked, if the lock is on.
    pub(crate) fn new(settings: Settings) -> Self {
        Self { settings, locked: settings.on, asking: None, asked: 0, opened: 0 }
    }

    pub(crate) fn settings(&self) -> Settings {
        self.settings
    }

    pub(crate) fn locked(&self) -> bool {
        self.locked
    }

    /// New settings, saved. Turned off, nothing is locked. Turned on, the
    /// person has just shown who they are, so nothing is yet.
    pub(crate) fn set(&mut self, settings: Settings) {
        self.settings = settings;
        if !settings.on {
            self.locked = false;
        }
    }

    /// Lock now, if the lock is on.
    pub(crate) fn lock(&mut self) {
        self.locked |= self.settings.on;
    }

    /// How many times it was opened, for [`Gate::returned`].
    pub(crate) fn opened(&self) -> u64 {
        self.opened
    }

    /// The app is back in front after `away`, nothing if it had not left.
    /// `opened` is what [`Gate::opened`] said before the phone was asked how
    /// long it was: a yes given since is newer than any time away. An older
    /// Android asks for the passcode on a screen of the system's own, which
    /// puts the app away itself, so the two do come together. The other way
    /// round, locked here with the prompt still up, its yes opens it.
    pub(crate) fn returned(&mut self, away: Duration, opened: u64) {
        if away.is_zero() || opened != self.opened {
            return;
        }
        if away >= Duration::from_secs(self.settings.after_seconds.into()) {
            self.lock();
        }
    }

    /// The prompt is about to be shown. Answers its number, for
    /// [`Gate::answered`].
    pub(crate) fn asking(&mut self) -> u64 {
        self.asked += 1;
        self.asking = Some(self.asked);
        self.asked
    }

    /// Prompt `number` was answered: `yes`, it is the person; otherwise not,
    /// or not now.
    pub(crate) fn answered(&mut self, number: u64, yes: bool) {
        if self.asking != Some(number) {
            return;
        }
        self.asking = None;
        if yes {
            self.opened += 1;
            self.locked = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn gate(after_seconds: u32) -> Gate {
        Gate::new(Settings::new(true, after_seconds))
    }

    fn open(after_seconds: u32) -> Gate {
        let mut gate = gate(after_seconds);
        let ask = gate.asking();
        gate.answered(ask, true);
        assert!(!gate.locked());
        gate
    }

    #[test]
    fn it_starts_locked_only_when_it_is_on() {
        assert!(gate(60).locked());
        assert!(!Gate::new(Settings::default()).locked());
    }

    #[test]
    fn only_a_yes_opens_it() {
        let mut gate = gate(60);
        let ask = gate.asking();
        gate.answered(ask, false);
        assert!(gate.locked());
        let ask = gate.asking();
        gate.answered(ask, true);
        assert!(!gate.locked());
    }

    #[test]
    fn an_answer_to_a_prompt_that_was_replaced_is_nobodys() {
        let mut gate = gate(60);
        let first = gate.asking();
        let second = gate.asking();
        gate.answered(first, true);
        assert!(gate.locked());
        gate.answered(second, true);
        assert!(!gate.locked());
        gate.lock();
        gate.answered(second, true);
        assert!(gate.locked(), "answered once already");
    }

    #[test]
    fn it_locks_after_long_enough_away() {
        let mut gate = open(60);
        gate.returned(MINUTE - Duration::from_millis(1), gate.opened());
        assert!(!gate.locked());
        gate.returned(MINUTE, gate.opened());
        assert!(gate.locked());
    }

    #[test]
    fn every_time_means_every_time_it_was_away_and_no_other() {
        let mut gate = open(0);
        gate.returned(Duration::ZERO, gate.opened());
        assert!(!gate.locked(), "the page came back, the app had never left");
        gate.returned(Duration::from_millis(1), gate.opened());
        assert!(gate.locked());
    }

    #[test]
    fn a_prompt_that_puts_the_app_away_does_not_lock_it_again() {
        let mut gate = open(0);
        gate.lock();
        let ask = gate.asking();
        // Back before the answer is here.
        gate.returned(Duration::from_secs(4), gate.opened());
        assert!(gate.locked());
        gate.answered(ask, true);
        assert!(!gate.locked());
        // And the answer here before the phone has said how long it was.
        gate.lock();
        let ask = gate.asking();
        let before = gate.opened();
        gate.answered(ask, true);
        gate.returned(Duration::from_secs(4), before);
        assert!(!gate.locked());
    }

    #[test]
    fn leaving_by_way_of_a_prompt_still_counts_as_away() {
        // Turning the lock off asks; the app is left there and somebody else
        // comes back to it.
        let mut gate = open(60);
        let ask = gate.asking();
        gate.returned(MINUTE, gate.opened());
        gate.answered(ask, false);
        assert!(gate.locked());
    }

    #[test]
    fn a_prompt_that_never_answers_does_not_keep_it_open() {
        let mut gate = open(60);
        gate.asking();
        gate.returned(MINUTE, gate.opened());
        assert!(gate.locked());
        let ask = gate.asking();
        gate.answered(ask, true);
        assert!(!gate.locked());
    }

    #[test]
    fn off_it_never_locks() {
        let mut gate = open(0);
        gate.set(Settings::new(false, 0));
        gate.lock();
        gate.returned(MINUTE, gate.opened());
        assert!(!gate.locked());
    }

    #[test]
    fn turning_it_off_opens_it_and_on_does_not_lock_the_person_out() {
        let mut gate = gate(60);
        gate.set(Settings::new(false, 60));
        assert!(!gate.locked());
        gate.set(Settings::new(true, 60));
        assert!(!gate.locked());
    }

    #[test]
    fn a_wait_is_at_most_a_quarter_of_an_hour() {
        assert_eq!(Settings::new(true, u32::MAX).after_seconds, MOST_SECONDS);
    }

    #[test]
    fn settings_that_cannot_be_read_are_the_strictest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        assert_eq!(Settings::load(&path), Settings::default());
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(&path), Settings::new(true, 0));
        // A folder in its place is there and cannot be read.
        assert_eq!(Settings::load(dir.path()), Settings::new(true, 0));
        std::fs::write(&path, r#"{"on":true,"afterSeconds":300}"#).unwrap();
        assert_eq!(Settings::load(&path), Settings::new(true, 300));
        std::fs::write(&path, r#"{"on":true}"#).unwrap();
        assert_eq!(Settings::load(&path), Settings::new(true, AFTER_SECONDS));
    }
}
