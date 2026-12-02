//! Payloads for library shelves, items and logs, and photo albums.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::library`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedShelf {
    pub shelf: crate::library::Kind,
    /// Everything that was on the shelf; deleting a shelf deletes it all.
    #[serde(default)]
    pub items: Vec<crate::library::Item>,
    /// Every log row those items had.
    #[serde(default)]
    pub logs: Vec<crate::library::LogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedItem {
    pub item: crate::library::Item,
    /// The item's whole log, which goes with it.
    #[serde(default)]
    pub logs: Vec<crate::library::LogEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedLog {
    pub log: crate::library::LogEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedAlbum {
    pub album: crate::files::Album,
    /// Which files were in it, in order. Only the membership is kept: the
    /// files themselves are untouched by deleting an album.
    #[serde(default)]
    pub files: Vec<crate::id::FileId>,
}
