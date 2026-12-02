//! The payload for a calendar event: one on a calendar of the vault's own, or one without guests.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::events`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedEvent {
    /// The occurrence as the vault held it. Only ever one occurrence, or a
    /// one-off: a whole recurring series is not kept, because its rule is not
    /// in the stored copy and a guess would put back something else.
    pub event: crate::calendar::Event,
}
