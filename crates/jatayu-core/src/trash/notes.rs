//! Payloads for notes, templates, writing help, journal entries and journals.
//!
//! Each payload holds the record a delete removed and everything that delete
//! took with it or rewrote, so putting it back restores the whole of what
//! went. Capture and restore live in `crate::vault::trash::notes`. A field
//! added here later needs `#[serde(default)]`, so an entry saved before it
//! still reads back.

use serde::{Deserialize, Serialize};

/// A note, the transcript its meeting left, and the recordings that pointed
/// at it. Deleting a note detaches those recordings (clears their `note_id`),
/// so they are kept as they were and written back as they were.
///
/// The files the note's pictures refer to are not in here: their references
/// are kept while the note sits in Recently deleted, so a clean-up cannot take
/// them, and are let go of only when the entry is deleted for good.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedNote {
    pub note: crate::note::Note,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transcript: Option<crate::meeting::Transcript>,
    /// Each recording that named the note, as it was before the delete.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recordings: Vec<crate::meeting::Recording>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedTemplate {
    pub template: crate::template::Template,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedWritingAssist {
    pub assist: crate::writing::WritingAssist,
}

/// A journal entry. Its file references stay while it is here, as a note's do.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedEntry {
    pub entry: crate::model::Entry,
    /// The readings filed under the entry, which its delete only detaches:
    /// putting the entry back files them under it again.
    #[serde(default)]
    pub readings: Vec<crate::id::ReadingId>,
}

/// A journal, every entry inside it, and the readings its delete only
/// detached (they survive the delete, unfiled; putting the journal back files
/// them under it again).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedJournal {
    pub journal: crate::model::Journal,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<crate::model::Entry>,
    /// Ids of the readings that were ticked on this journal's pages.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readings: Vec<crate::id::ReadingId>,
}
