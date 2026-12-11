//! The vault's side of [`crate::agent::topics`]: the topic tree, filing,
//! and the consolidation a dream does -- merging, retiring, testing a
//! prediction -- with the person's own words protected throughout.

use super::Vault;
use crate::agent::topics::{self, MAX_TOPIC_DEPTH, MAX_TOPICS, MemoryTopic};
use crate::agent::{MAX_TESTS, Memory, MemoryKind, MemoryOrigin, PredictionTest};
use crate::error::{Error, Result};
use crate::id::{MemoryId, MemoryTopicId};
use crate::record::RecordKind;
use crate::timestamped::Timestamped;

impl Vault {
    /// Every topic, in the order the tree is drawn.
    pub fn memory_topics(&self) -> Result<Vec<MemoryTopic>> {
        self.with_agent(|a| a.list_memory_topics())
    }

    /// Saves a topic after checking the tree's rules: the record's own
    /// ([`MemoryTopic::validate`]), the parent exists, no deeper than
    /// [`crate::agent::topics::MAX_TOPIC_DEPTH`], no cycle, a name unique
    /// among its siblings, at most [`crate::agent::topics::MAX_TOPICS`].
    pub fn save_memory_topic(&self, topic: &MemoryTopic) -> Result<()> {
        self.writable()?;
        topic.validate()?;
        let all = self.memory_topics()?;
        let is_new = !all.iter().any(|t| t.id == topic.id);
        if is_new && all.len() >= MAX_TOPICS {
            return Err(Error::Invalid(format!(
                "there are already {MAX_TOPICS} topics, which is as many as are kept; merge or \
                 remove some before adding another"
            )));
        }
        if let Some(parent) = topic.parent_id {
            if !all.iter().any(|t| t.id == parent) {
                return Err(Error::NotFound { kind: "memory topic", id: parent.to_string() });
            }
            // Walking up from the parent must never meet the topic itself.
            let mut at = Some(parent);
            for _ in 0..=MAX_TOPIC_DEPTH + 1 {
                let Some(here) = at.and_then(|id| all.iter().find(|t| t.id == id)) else { break };
                if here.id == topic.id {
                    return Err(Error::Invalid("a topic cannot sit under itself".into()));
                }
                at = here.parent_id;
            }
            // Its own subtree moves with it, so counts toward the depth.
            let below = subtree_height(&all, topic.id);
            if topics::depth(&all, parent) + 1 + below > MAX_TOPIC_DEPTH {
                return Err(Error::Invalid(format!(
                    "topics go {MAX_TOPIC_DEPTH} deep at most; keep this one nearer the top"
                )));
            }
        }
        check_sibling_name(&all, topic.id, topic.parent_id, &topic.name)?;
        self.with_agent(|a| a.put_memory_topic(topic))?;
        self.wrote(RecordKind::MemoryTopic, topic.id);
        Ok(())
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
        self.writable()?;
        let all = self.memory_topics()?;
        let topic = all
            .iter()
            .find(|t| t.id == id)
            .ok_or_else(|| Error::NotFound { kind: "memory topic", id: id.to_string() })?
            .clone();
        let target = match into {
            Some(into) => {
                if !all.iter().any(|t| t.id == into) {
                    return Err(Error::NotFound { kind: "memory topic", id: into.to_string() });
                }
                if is_under(&all, into, id) {
                    return Err(Error::Invalid(
                        "a topic's contents cannot move into the topic itself or under it".into(),
                    ));
                }
                Some(into)
            }
            None => topic.parent_id,
        };
        // Check everything that could refuse before writing anything.
        let children: Vec<&MemoryTopic> = all.iter().filter(|t| t.parent_id == Some(id)).collect();
        let target_depth = target.map_or(0, |t| topics::depth(&all, t));
        for (i, child) in children.iter().enumerate() {
            if target_depth + 1 + subtree_height(&all, child.id) > MAX_TOPIC_DEPTH {
                return Err(Error::Invalid(format!(
                    "{} cannot move up or across: topics go {MAX_TOPIC_DEPTH} deep at most",
                    topics::path(&all, child.id)
                )));
            }
            let clash = all
                .iter()
                .any(|t| t.id != id && t.parent_id == target && same_name(&t.name, &child.name))
                || children[..i].iter().any(|c| same_name(&c.name, &child.name));
            if clash {
                return Err(Error::Invalid(format!(
                    "{} cannot move there: a topic called \"{}\" is already there",
                    topics::path(&all, child.id),
                    child.name.trim()
                )));
            }
        }
        let mut moved = Vec::new();
        for m in self.memories()?.into_iter().filter(|m| m.topic_id == Some(id)) {
            moved.push(m);
        }
        for mut child in children.into_iter().cloned() {
            child.parent_id = target;
            child.touch();
            self.with_agent(|a| a.put_memory_topic(&child))?;
            self.wrote(RecordKind::MemoryTopic, child.id);
        }
        for m in &mut moved {
            m.topic_id = target;
            m.touch();
            self.put_memory_raw(m)?;
        }
        self.with_agent(|a| a.delete_memory_topic(id))?;
        self.wrote(RecordKind::MemoryTopic, id);
        Ok(moved)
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
        self.writable()?;
        if let Some(topic) = topic
            && !self.memory_topics()?.iter().any(|t| t.id == topic)
        {
            return Err(Error::NotFound { kind: "memory topic", id: topic.to_string() });
        }
        let mut found = self.find_memories(ids)?;
        if let Some(kind) = kind.filter(|k| k.is_worked_out())
            && let Some(m) = found.iter().find(|m| m.protected() && m.kind != kind)
        {
            return Err(Error::Invalid(format!(
                "{} is in your own words, so it cannot be made a pattern, a taste or a judgment; \
                 file it as it is",
                quoted(&m.text)
            )));
        }
        for m in &mut found {
            m.topic_id = topic;
            if let Some(kind) = kind {
                m.kind = kind;
            }
            m.touch();
            self.put_memory_raw(m)?;
        }
        Ok(found)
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
        mut merged: Memory,
    ) -> Result<(Memory, Vec<Memory>)> {
        self.writable()?;
        let originals = self.find_memories(ids)?;
        if originals.len() < 2 {
            return Err(Error::Invalid("merging takes two memories or more".into()));
        }
        if let Some(m) = originals.iter().find(|m| m.protected()) {
            return Err(Error::Invalid(format!(
                "{} is in your own words, so it cannot be merged away",
                quoted(&m.text)
            )));
        }
        if let Some(m) = originals.iter().find(|m| m.origin == MemoryOrigin::Rejected) {
            return Err(struck_out(m));
        }
        if let Some(topic) = merged.topic_id
            && !self.memory_topics()?.iter().any(|t| t.id == topic)
        {
            return Err(Error::NotFound { kind: "memory topic", id: topic.to_string() });
        }
        merged.origin = if originals.iter().all(|m| m.origin == MemoryOrigin::Confirmed) {
            MemoryOrigin::Confirmed
        } else {
            MemoryOrigin::Inferred
        };
        if merged.origin == MemoryOrigin::Inferred && merged.last_supported.is_none() {
            merged.last_supported = originals.iter().filter_map(|m| m.last_supported).max();
        }
        merged.touch();
        merged.validate()?;
        self.put_memory_raw(&merged)?;
        for m in originals.iter().filter(|m| m.id != merged.id) {
            self.with_agent(|a| a.delete_memory(m.id))?;
            self.wrote(RecordKind::Memory, m.id);
        }
        let removed = originals.into_iter().filter(|m| m.id != merged.id).collect();
        Ok((merged, removed))
    }

    /// Removes a memory a dream no longer stands behind. Refused on a
    /// protected one. Returns it as it was.
    pub fn retire_memory(&self, id: MemoryId) -> Result<Memory> {
        self.writable()?;
        let memory = self.find_memories(&[id])?.remove(0);
        if memory.protected() {
            return Err(Error::Invalid(format!(
                "{} is in your own words, so it cannot be retired",
                quoted(&memory.text)
            )));
        }
        if memory.origin == MemoryOrigin::Rejected {
            return Err(struck_out(&memory));
        }
        self.with_agent(|a| a.delete_memory(id))?;
        self.wrote(RecordKind::Memory, id);
        Ok(memory)
    }

    /// Records one test of a memory's prediction, keeping the newest
    /// [`crate::agent::MAX_TESTS`]. A held test moves `last_supported` to its
    /// day.
    pub fn test_memory(&self, id: MemoryId, test: PredictionTest) -> Result<Memory> {
        self.writable()?;
        let mut memory = self.find_memories(&[id])?.remove(0);
        if test.held {
            memory.last_supported = memory.last_supported.max(Some(test.on));
        }
        memory.tests.push(test);
        let over = memory.tests.len().saturating_sub(MAX_TESTS);
        memory.tests.drain(..over);
        memory.touch();
        self.put_memory_raw(&memory)?;
        Ok(memory)
    }

    /// Marks a memory as put to the person on `on`.
    pub fn mark_raised(&self, id: MemoryId, on: jiff::civil::Date) -> Result<Memory> {
        self.writable()?;
        let mut memory = self.find_memories(&[id])?.remove(0);
        memory.raised_on = Some(on);
        memory.touch();
        self.put_memory_raw(&memory)?;
        Ok(memory)
    }

    /// Writes a memory as given: validated, but with none of
    /// [`Vault::save_memory`]'s trimming. For changes that move or edit
    /// memories already kept, which cannot make a group bigger.
    pub(super) fn put_memory_raw(&self, memory: &Memory) -> Result<()> {
        memory.validate()?;
        self.with_agent(|a| a.put_memory(memory))?;
        self.wrote(RecordKind::Memory, memory.id);
        Ok(())
    }

    /// The memories named, in the order named, each once; `NotFound` for the
    /// first that is not there.
    fn find_memories(&self, ids: &[MemoryId]) -> Result<Vec<Memory>> {
        let all = self.memories()?;
        let mut out: Vec<Memory> = Vec::new();
        for id in ids {
            if out.iter().any(|m| m.id == *id) {
                continue;
            }
            let m = all
                .iter()
                .find(|m| m.id == *id)
                .ok_or_else(|| Error::NotFound { kind: "memory", id: id.to_string() })?;
            out.push(m.clone());
        }
        Ok(out)
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Refuses a name a sibling under `parent` already has.
fn check_sibling_name(
    all: &[MemoryTopic],
    id: MemoryTopicId,
    parent: Option<MemoryTopicId>,
    name: &str,
) -> Result<()> {
    if all.iter().any(|t| t.id != id && t.parent_id == parent && same_name(&t.name, name)) {
        return Err(Error::Invalid(format!(
            "there is already a topic called \"{}\" there",
            name.trim()
        )));
    }
    Ok(())
}

/// How many levels sit below `id`: 0 for a topic with no children.
fn subtree_height(all: &[MemoryTopic], id: MemoryTopicId) -> usize {
    fn go(all: &[MemoryTopic], id: MemoryTopicId, left: usize) -> usize {
        if left == 0 {
            return 0;
        }
        all.iter()
            .filter(|t| t.parent_id == Some(id))
            .map(|t| 1 + go(all, t.id, left - 1))
            .max()
            .unwrap_or(0)
    }
    go(all, id, MAX_TOPIC_DEPTH + 1)
}

/// Whether `id` is `ancestor` or sits anywhere under it.
fn is_under(all: &[MemoryTopic], id: MemoryTopicId, ancestor: MemoryTopicId) -> bool {
    let mut at = Some(id);
    for _ in 0..=MAX_TOPIC_DEPTH + 1 {
        match at {
            Some(a) if a == ancestor => return true,
            Some(a) => at = all.iter().find(|t| t.id == a).and_then(|t| t.parent_id),
            None => return false,
        }
    }
    false
}

/// A memory they struck out is kept so that it is not worked out again, so
/// no dream merges it back in or lets it go.
fn struck_out(m: &Memory) -> Error {
    Error::Invalid(format!(
        "{} was struck out, and is kept so that it is not learned again",
        quoted(&m.text)
    ))
}

/// A memory's text, shortened and in quotes, for a sentence naming it.
pub(super) fn quoted(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= 60 {
        return format!("\u{201c}{flat}\u{201d}");
    }
    let cut: String = flat.chars().take(60).collect();
    format!("\u{201c}{}\u{2026}\u{201d}", cut.trim_end())
}
