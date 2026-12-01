//! Payloads for projects, tasks, time blocks, goals, areas, trackers and readings.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::tasks`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedProject {
    pub project: crate::task::Project,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedTask {
    pub task: crate::task::Task,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedBlock {
    pub block: crate::task::TimeBlock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedGoal {
    pub goal: crate::purpose::Goal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedArea {
    pub area: crate::purpose::Area,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedTracker {
    pub tracker: crate::tracker::Tracker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedReading {
    pub reading: crate::tracker::Reading,
}
