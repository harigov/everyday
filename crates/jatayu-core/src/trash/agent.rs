//! Payloads for the assistant's memories, skills, routines and conversations.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::agent`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMemory {
    pub memory: crate::agent::Memory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedSkill {
    pub skill: crate::agent::Skill,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedRoutine {
    pub routine: crate::routine::Routine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedConversation {
    pub conversation: crate::agent::Conversation,
    /// The whole thread, oldest first: deleting a conversation deletes its
    /// messages with it.
    #[serde(default)]
    pub messages: Vec<crate::agent::Message>,
}
