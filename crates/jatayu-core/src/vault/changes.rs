//! The vault's side of [`crate::agent::changes`]: recording what the
//! assistant changed on its own, listing it, and undoing it.

use super::Vault;
use super::topics::quoted;
use crate::agent::Memory;
use crate::agent::changes::{
    Before, CHANGE_DAYS, Change, ChangeDraft, ChangeQuery, MAX_CHANGE_SUMMARY_CHARS, RecordRef,
    Stamp,
};
use crate::agent::topics::{self as topic_tree, MemoryTopic};
use crate::error::{Error, Result};
use crate::id::{ChangeId, MemoryTopicId, RoutineRunId};
use crate::record::RecordKind;
use crate::timestamped::Timestamped;
use jiff::Timestamp;
use std::collections::HashMap;

/// The longest the reason a change gives may be.
const MAX_CHANGE_WHY_CHARS: usize = 600;

/// Memories and topics, read at most once while one change is looked at.
#[derive(Default)]
struct Seen {
    memories: Option<Vec<Memory>>,
    topics: Option<Vec<MemoryTopic>>,
}

impl Vault {
    /// Records a change a tool has just made: stamps each record in
    /// `draft.before` and `draft.created` with its `updated_at` as it is now
    /// (`None` for one that is gone), and saves the [`Change`].
    pub fn record_change(
        &self,
        run_id: Option<RoutineRunId>,
        draft: ChangeDraft,
    ) -> Result<Change> {
        self.writable()?;
        let summary = clip(draft.summary.trim(), MAX_CHANGE_SUMMARY_CHARS);
        if summary.is_empty() {
            return Err(Error::Invalid("a change needs a summary".into()));
        }
        let mut seen = Seen::default();
        let mut after = Vec::new();
        let touched = draft.before.iter().map(Before::record).chain(draft.created.iter().copied());
        for record in touched {
            if after.iter().any(|s: &Stamp| s.record == record) {
                continue;
            }
            after.push(Stamp { record, updated_at: self.stamp_of(record, &mut seen)? });
        }
        let change = Change {
            id: ChangeId::new(),
            at: Timestamp::now(),
            run_id,
            tool: draft.tool,
            area: draft.area,
            summary,
            why: clip(draft.why.trim(), MAX_CHANGE_WHY_CHARS),
            before: draft.before,
            created: draft.created,
            after,
            undone_at: None,
        };
        self.with_agent(|a| a.put_change(&change))?;
        self.wrote(RecordKind::Change, change.id);
        Ok(change)
    }

    /// Changes, newest first.
    pub fn changes(&self, query: &ChangeQuery) -> Result<Vec<Change>> {
        self.with_agent(|a| a.list_changes(query))
    }

    /// Undoes a change: puts each before-image back and removes what it
    /// made. Refused as a whole, before anything is written, when one of its
    /// records has changed since (its `updated_at` is no longer the stamp)
    /// or it was already undone. Returns it, marked undone.
    pub fn undo_change(&self, id: ChangeId) -> Result<Change> {
        self.writable()?;
        let mut change = self.with_agent(|a| a.get_change(id))?;
        if change.undone_at.is_some() {
            return Err(Error::Invalid("this has already been undone".into()));
        }

        // Every record must still be as the change left it.
        let mut seen = Seen::default();
        for stamp in &change.after {
            let now = self.stamp_of(stamp.record, &mut seen)?;
            if now != stamp.updated_at {
                let name = self.name_of(&change, stamp.record, &mut seen);
                return Err(Error::Invalid(match (stamp.updated_at, now) {
                    (Some(_), None) => {
                        format!("{name} has been deleted since, so this cannot be undone.")
                    }
                    (None, Some(_)) => {
                        format!("{name} has been made again since, so this cannot be undone.")
                    }
                    _ => format!("{name} has changed since, so this cannot be undone."),
                }));
            }
        }

        // The topics as this leaves them, worked out and checked before a
        // thing is written: the dream, or the person, may have made another
        // of the same name since, or put something under one of these.
        let now = self.memory_topics()?;
        let tree = topics_after_undo(&now, &change)?;
        let known: Vec<MemoryTopicId> = tree.topics.iter().map(|t| t.id).collect();
        // Parents before the children under them, so a memory put back finds
        // its topic.
        let mut topics: Vec<&MemoryTopic> =
            tree.topics.iter().filter(|t| now.iter().find(|n| n.id == t.id) != Some(*t)).collect();
        topics.sort_by_key(|t| topic_tree::depth(&tree.topics, t.id));
        for t in topics {
            self.with_agent(|a| a.put_memory_topic(t))?;
            self.wrote(RecordKind::MemoryTopic, t.id);
        }
        for b in &change.before {
            match b {
                Before::MemoryTopic(_) => {}
                Before::Memory(m) => {
                    let mut m = (**m).clone();
                    // A topic that has gone since leaves it in the inbox.
                    if m.topic_id.is_some_and(|t| !known.contains(&t)) {
                        m.topic_id = None;
                    }
                    self.put_memory_raw(&m)?;
                }
                // Not `save_task`, which would count a date put back to a
                // later one as the task being put off again. A reminder that
                // has gone out since has still gone out.
                Before::Task(t) => {
                    let mut t = (**t).clone();
                    if let Ok(stored) = self.task(t.id) {
                        t.nudged_at = t.nudged_at.max(stored.nudged_at);
                    }
                    self.put_back_tasks(None, &[t], &[])?;
                }
                Before::Block(b) => self.save_block(b)?,
                Before::Note(n) => self.overwrite_note(n)?,
                // Not `save_goal`, which keeps the stored drive: the drive is
                // most of what the assistant changes on a goal.
                Before::Goal(g) => self.put_back_goal(g)?,
            }
        }

        // What it made goes: memories and the rest first, then topics, once
        // what is still filed under them has moved up out of them.
        for record in &change.created {
            match *record {
                RecordRef::Memory(id) => {
                    if self.memories()?.iter().any(|m| m.id == id) {
                        self.with_agent(|a| a.delete_memory(id))?;
                        self.wrote(RecordKind::Memory, id);
                    }
                }
                RecordRef::MemoryTopic(_) => {}
                RecordRef::Task(id) => {
                    if self.task(id).is_ok() {
                        self.delete_task(id)?;
                    }
                }
                RecordRef::Block(id) => {
                    if self.block(id).is_ok() {
                        self.delete_block(id)?;
                    }
                }
                RecordRef::Note(id) => {
                    if self.note(id).is_ok() {
                        self.delete_note(id)?;
                    }
                }
                RecordRef::Goal(id) => {
                    if self.goal(id).is_ok() {
                        self.delete_goal(id)?;
                    }
                }
            }
        }
        if !tree.gone.is_empty() {
            for mut m in self.memories()? {
                let Some(up) = m.topic_id.and_then(|t| tree.gone.get(&t)) else { continue };
                m.topic_id = *up;
                m.touch();
                self.put_memory_raw(&m)?;
            }
            for id in tree.gone.keys() {
                self.with_agent(|a| a.delete_memory_topic(*id))?;
                self.wrote(RecordKind::MemoryTopic, *id);
            }
        }

        change.undone_at = Some(Timestamp::now());
        self.with_agent(|a| a.put_change(&change))?;
        self.wrote(RecordKind::Change, change.id);
        Ok(change)
    }

    /// Removes changes older than [`crate::agent::changes::CHANGE_DAYS`];
    /// returns how many.
    pub fn purge_changes(&self, now: jiff::Timestamp) -> Result<u64> {
        self.writable()?;
        let before = now
            .checked_sub(jiff::SignedDuration::from_hours(CHANGE_DAYS * 24))
            .map_err(|e| Error::Invalid(e.to_string()))?;
        self.with_agent(|a| a.purge_changes(before))
    }

    /// A record's `updated_at` as it is now; `None` when it is not there.
    fn stamp_of(&self, record: RecordRef, seen: &mut Seen) -> Result<Option<Timestamp>> {
        fn found<T>(read: Result<T>) -> Result<Option<T>> {
            match read {
                Ok(v) => Ok(Some(v)),
                Err(Error::NotFound { .. }) => Ok(None),
                Err(e) => Err(e),
            }
        }
        Ok(match record {
            RecordRef::Memory(id) => {
                let all = self.seen_memories(seen)?;
                all.iter().find(|m| m.id == id).map(|m| m.updated_at)
            }
            RecordRef::MemoryTopic(id) => {
                let all = self.seen_topics(seen)?;
                all.iter().find(|t| t.id == id).map(|t| t.updated_at)
            }
            RecordRef::Task(id) => found(self.task(id))?.map(|t| t.updated_at),
            RecordRef::Block(id) => found(self.block(id))?.map(|b| b.updated_at),
            RecordRef::Note(id) => found(self.note(id))?.map(|n| n.updated_at),
            RecordRef::Goal(id) => found(self.goal(id))?.map(|g| g.updated_at),
        })
    }

    fn seen_memories<'a>(&self, seen: &'a mut Seen) -> Result<&'a [Memory]> {
        if seen.memories.is_none() {
            seen.memories = Some(self.memories()?);
        }
        Ok(seen.memories.as_deref().unwrap_or_default())
    }

    fn seen_topics<'a>(&self, seen: &'a mut Seen) -> Result<&'a [MemoryTopic]> {
        if seen.topics.is_none() {
            seen.topics = Some(self.memory_topics()?);
        }
        Ok(seen.topics.as_deref().unwrap_or_default())
    }

    /// What to call a record in a sentence: its title as it is now, else as
    /// the change kept it, else the kind of thing it is.
    fn name_of(&self, change: &Change, record: RecordRef, seen: &mut Seen) -> String {
        let kept = change.before.iter().find(|b| b.record() == record);
        let name = match record {
            RecordRef::Memory(id) => self
                .seen_memories(seen)
                .ok()
                .and_then(|all| all.iter().find(|m| m.id == id).map(|m| m.text.clone()))
                .or_else(|| match kept {
                    Some(Before::Memory(m)) => Some(m.text.clone()),
                    _ => None,
                })
                .map(|t| quoted(&t)),
            RecordRef::MemoryTopic(id) => {
                let all = self.seen_topics(seen).ok();
                all.filter(|all| all.iter().any(|t| t.id == id))
                    .map(|all| topic_tree::path(all, id))
                    .or_else(|| match kept {
                        Some(Before::MemoryTopic(t)) => Some(t.name.clone()),
                        _ => None,
                    })
                    .map(|n| format!("\u{201c}{n}\u{201d}"))
            }
            RecordRef::Task(id) => self
                .task(id)
                .ok()
                .map(|t| t.title)
                .or_else(|| match kept {
                    Some(Before::Task(t)) => Some(t.title.clone()),
                    _ => None,
                })
                .map(|n| quoted(&n)),
            RecordRef::Block(id) => self
                .block(id)
                .ok()
                .map(|b| b.title)
                .or_else(|| match kept {
                    Some(Before::Block(b)) => Some(b.title.clone()),
                    _ => None,
                })
                .filter(|t| !t.trim().is_empty())
                .map(|n| quoted(&n)),
            RecordRef::Note(id) => self
                .note(id)
                .ok()
                .map(|n| n.title)
                .or_else(|| match kept {
                    Some(Before::Note(n)) => Some(n.title.clone()),
                    _ => None,
                })
                .filter(|t| !t.trim().is_empty())
                .map(|n| quoted(&n)),
            RecordRef::Goal(id) => self
                .goal(id)
                .ok()
                .map(|g| g.title)
                .or_else(|| match kept {
                    Some(Before::Goal(g)) => Some(g.title.clone()),
                    _ => None,
                })
                .map(|n| quoted(&n)),
        };
        name.unwrap_or_else(|| {
            match record {
                RecordRef::Memory(_) => "A memory it touched",
                RecordRef::MemoryTopic(_) => "A topic it touched",
                RecordRef::Task(_) => "A task it touched",
                RecordRef::Block(_) => "A time block it touched",
                RecordRef::Note(_) => "A note it touched",
                RecordRef::Goal(_) => "A goal it touched",
            }
            .to_string()
        })
    }
}

/// The topics as undoing a change leaves them.
struct TreeAfter {
    topics: Vec<MemoryTopic>,
    /// The topics the change made, which go, each with the topic its contents
    /// move up to: the nearest above it that stays, or none -- the inbox, and
    /// the top level.
    gone: HashMap<MemoryTopicId, Option<MemoryTopicId>>,
}

/// Works out [`TreeAfter`] from the topics as they are `now`, refusing an
/// undo that would break the tree's rules -- the ones
/// [`Vault::save_memory_topic`] keeps -- because of what has been done to it
/// since.
fn topics_after_undo(now: &[MemoryTopic], change: &Change) -> Result<TreeAfter> {
    let mut topics = now.to_vec();
    for b in &change.before {
        let Before::MemoryTopic(old) = b else { continue };
        match topics.iter_mut().find(|t| t.id == old.id) {
            Some(t) => *t = (**old).clone(),
            None => topics.push((**old).clone()),
        }
    }

    let made: Vec<MemoryTopicId> = change
        .created
        .iter()
        .filter_map(|r| if let RecordRef::MemoryTopic(id) = r { Some(*id) } else { None })
        .filter(|id| now.iter().any(|t| t.id == *id))
        .collect();
    let stays_above = |id: MemoryTopicId| {
        let mut at = Some(id);
        for _ in 0..=topics.len() {
            let here = at.and_then(|id| topics.iter().find(|t| t.id == id))?;
            if !made.contains(&here.id) {
                return Some(here.id);
            }
            at = here.parent_id;
        }
        None
    };
    let gone: HashMap<_, _> = made.iter().map(|id| (*id, stays_above(*id))).collect();
    // A parent that has gone since leaves the topic at the top.
    let parents: Vec<Option<MemoryTopicId>> =
        topics.iter().map(|t| t.parent_id.and_then(stays_above)).collect();
    for (t, parent) in topics.iter_mut().zip(parents) {
        t.parent_id = parent;
    }
    topics.retain(|t| !gone.contains_key(&t.id));

    let refused = |why: String| {
        Err(Error::Invalid(format!(
            "the topics have changed since, so this cannot be undone: {why}"
        )))
    };
    // What was already there was already within the rules, so whatever breaks
    // one now comes of putting these back.
    if topics.len() > topic_tree::MAX_TOPICS && topics.len() > now.len() {
        return refused(format!("there are already {} topics", topic_tree::MAX_TOPICS));
    }
    for (i, t) in topics.iter().enumerate() {
        if topic_tree::depth(&topics, t.id) > topic_tree::MAX_TOPIC_DEPTH {
            return refused(format!(
                "\u{201c}{}\u{201d} would be more than {} deep",
                t.name.trim(),
                topic_tree::MAX_TOPIC_DEPTH
            ));
        }
        let twin = topics[..i].iter().any(|other| {
            other.parent_id == t.parent_id
                && other.name.trim().to_lowercase() == t.name.trim().to_lowercase()
        });
        if twin {
            return refused(format!(
                "there is another topic called \u{201c}{}\u{201d} in the same place",
                t.name.trim()
            ));
        }
    }
    Ok(TreeAfter { topics, gone })
}

/// `s` cut to `max` characters, with an ellipsis when it was cut.
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max.saturating_sub(1)).collect();
    format!("{}\u{2026}", cut.trim_end())
}
