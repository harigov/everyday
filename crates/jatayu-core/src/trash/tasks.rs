//! Payloads for projects, tasks, time blocks, goals, areas, trackers and readings.
//!
//! Each payload holds the record a delete removed and everything that delete
//! took with it, so putting it back restores the whole of what went. Capture
//! and restore live in `crate::vault::trash::tasks`. A field added here later
//! needs `#[serde(default)]`, so an entry saved before it still reads back.
//!
//! A record's purpose pointer is part of the record (`Task::purpose` and its
//! kin), and the side table the reports read is rebuilt from it each time the
//! record is written, so keeping the records keeps the purpose links too.

use serde::{Deserialize, Serialize};

/// A project, and what deleting it takes: every task under it and every
/// subtask nested beneath those (even one filed into another project), and
/// every time block booked on the project or on any of those tasks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedProject {
    pub project: crate::task::Project,
    #[serde(default)]
    pub tasks: Vec<crate::task::Task>,
    #[serde(default)]
    pub blocks: Vec<crate::task::TimeBlock>,
}

/// A task, and what deleting it takes: its subtasks at every depth and the
/// time blocks booked on any of them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedTask {
    pub task: crate::task::Task,
    #[serde(default)]
    pub subtasks: Vec<crate::task::Task>,
    #[serde(default)]
    pub blocks: Vec<crate::task::TimeBlock>,
}

/// One time block, or the whole run of a repeating series a "this and
/// following" or "all" delete removed -- one entry for the series, so
/// deleting a daily repeat does not bury Recently deleted under hundreds.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedBlock {
    pub blocks: Vec<crate::task::TimeBlock>,
}

/// A goal. Whatever pointed at it was left pointing (an unresolvable pointer
/// reads as no purpose), so putting it back is all that is needed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedGoal {
    pub goal: crate::purpose::Goal,
}

/// An area. Its delete is refused while goals sit under it, so it takes
/// nothing else with it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedArea {
    pub area: crate::purpose::Area,
}

/// A tracker and every reading it ever made.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedTracker {
    pub tracker: crate::tracker::Tracker,
    #[serde(default)]
    pub readings: Vec<crate::tracker::Reading>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedReading {
    pub reading: crate::tracker::Reading,
}
