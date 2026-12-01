//! Payloads for notes, templates, writing help, journal entries and journals.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::notes`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedNote {
    pub note: crate::note::Note,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedEntry {
    pub entry: crate::model::Entry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedJournal {
    pub journal: crate::model::Journal,
}
