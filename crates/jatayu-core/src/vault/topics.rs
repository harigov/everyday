//! The vault's side of [`crate::agent::topics`]: the topic tree, filing,
//! and the consolidation a dream does -- merging, retiring, testing a
//! prediction -- with the person's own words protected throughout.

use super::Vault;
use crate::agent::topics::MemoryTopic;
use crate::agent::{Memory, MemoryKind, PredictionTest};
use crate::error::{Error, Result};
use crate::id::{MemoryId, MemoryTopicId};

impl Vault {
    /// Every topic, in the order the tree is drawn.
    pub fn memory_topics(&self) -> Result<Vec<MemoryTopic>> {
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Saves a topic after checking the tree's rules: the record's own
    /// ([`MemoryTopic::validate`]), the parent exists, no deeper than
    /// [`crate::agent::topics::MAX_TOPIC_DEPTH`], no cycle, a name unique
    /// among its siblings, at most [`crate::agent::topics::MAX_TOPICS`].
    pub fn save_memory_topic(&self, topic: &MemoryTopic) -> Result<()> {
        let _ = topic;
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Deletes a topic. Its memories and child topics move to `into` (which
    /// must not be the topic itself or under it), or to its own parent when
    /// `into` is `None` -- the inbox and the top level for a top topic.
    /// Returns the memories that moved.
    pub fn delete_memory_topic(
        &self,
        id: MemoryTopicId,
        into: Option<MemoryTopicId>,
    ) -> Result<Vec<Memory>> {
        let _ = (id, into);
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Files memories under `topic` (`None` puts them back in the inbox),
    /// optionally setting their kind. Allowed on protected memories: filing
    /// changes where a memory is kept, never what it says. Returns them as
    /// saved.
    pub fn file_memories(
        &self,
        ids: &[MemoryId],
        topic: Option<MemoryTopicId>,
        kind: Option<MemoryKind>,
    ) -> Result<Vec<Memory>> {
        let _ = (ids, topic, kind);
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Replaces several memories with one: saves `merged` (a new memory,
    /// origin inferred unless every one merged was confirmed) and removes the
    /// rest. Refused when any of `ids` is
    /// [protected](crate::agent::Memory::protected) -- the person's own words
    /// are filed and summarised, never merged away. Returns the saved memory
    /// and the ones removed.
    pub fn merge_memories(
        &self,
        ids: &[MemoryId],
        merged: Memory,
    ) -> Result<(Memory, Vec<Memory>)> {
        let _ = (ids, merged);
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Removes a memory a dream no longer stands behind. Refused on a
    /// protected one. Returns it as it was.
    pub fn retire_memory(&self, id: MemoryId) -> Result<Memory> {
        let _ = id;
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Records one test of a memory's prediction, keeping the newest
    /// [`crate::agent::MAX_TESTS`]. A held test moves `last_supported` to its
    /// day.
    pub fn test_memory(&self, id: MemoryId, test: PredictionTest) -> Result<Memory> {
        let _ = (id, test);
        Err(Error::Invalid("memory topics are not built yet".into()))
    }

    /// Marks a memory as put to the person on `on`.
    pub fn mark_raised(&self, id: MemoryId, on: jiff::civil::Date) -> Result<Memory> {
        let _ = (id, on);
        Err(Error::Invalid("memory topics are not built yet".into()))
    }
}
