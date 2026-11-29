//! What a desktop's furniture shows -- the app-icon badge and the tray's
//! lines -- worked out where the vault is.
//!
//! The desktop app used to read these straight out of the vault in its own
//! process, which meant a window looking at a vault on another computer
//! showed an empty tray and no badge. Here they are the service's, reached
//! through the `badge_count` and `tray_summary` commands, so the desktop asks
//! wherever the vault is (`jatayu-app`'s `Session::call`) and draws the same
//! thing either way.
//!
//! CONTRACT STUB (multi-user, wave 1b): the speech/voice owner ports the
//! counting and the lines from `jatayu-app/src/{badge,tray}.rs`.

use crate::service::Service;
use serde::{Deserialize, Serialize};

/// Which tasks the badge counts. Never both: a task due today is also open,
/// so it would be counted twice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskCount {
    #[default]
    Off,
    /// Open tasks due today or already overdue.
    Due,
    /// Every open task.
    Open,
}

/// What the badge adds up, as Settings sends it. Everything off -- the
/// default -- means no badge at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BadgeSources {
    pub tasks: TaskCount,
    pub mail: bool,
    pub assistant: bool,
}

impl BadgeSources {
    /// Whether anything is counted at all.
    pub fn any(&self) -> bool {
        self.tasks != TaskCount::Off || self.mail || self.assistant
    }
}

/// The current or next meeting worth naming in the tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingLine {
    /// "Standup · in 12 min": the title (truncated by the tray), the tooltip
    /// and the first menu entry.
    pub text: String,
    /// The event's own title, for the "Join" item's label.
    pub title: String,
    /// A meeting-host link found on the event: what adds the "Join" item.
    pub join_url: Option<String>,
}

/// The tray's lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraySummary {
    /// "Assistant: idle, 3 routines", "Assistant: waiting for the password".
    pub assistant: Option<String>,
    /// The meeting line, when asked for and there is one.
    pub meeting: Option<MeetingLine>,
}

impl Service {
    /// What the badge should say: `sources` added up, or 0 -- no badge -- with
    /// nothing chosen, no vault open, or the vault locked.
    pub fn badge_count(&self, sources: BadgeSources) -> u64 {
        let _ = sources;
        0
    }

    /// The tray's lines; the meeting line only when `meeting` is asked for.
    pub fn tray_summary(&self, meeting: bool) -> TraySummary {
        let _ = meeting;
        TraySummary::default()
    }
}
