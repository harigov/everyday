//! What the assistant knows about the person, organised by topic.
//!
//! Memories used to be one flat list, every line of it read into every
//! prompt, capped at a few dozen so the prompt stayed a fixed size. A real
//! picture of somebody outgrows that within weeks: their films, their work,
//! their family, how they like to be pushed. So memories are filed into a
//! small tree of topics -- "Work", "Family", "Tastes › Films", "About you" --
//! the way a mind keeps what it knows: a gist on top, the details underneath.
//!
//! - **A topic's summary is what every prompt reads.** It is the gist: the
//!   generalizations and judgments first, then the facts that matter most.
//!   Its memories, with their evidence, are read in full only when a
//!   conversation turns to it (`read_memory_topic`).
//! - **The inbox** is every memory not yet filed (`topic_id` is `None`). It is
//!   read into every prompt until a dream files it, which the nightly one
//!   does.
//! - **Instructions** -- how they want the assistant to work -- are read into
//!   every prompt wherever they are filed. See
//!   [`MemoryKind::Instruction`](crate::agent::MemoryKind::Instruction).
//! - **Their own words win.** A topic whose summary the person wrote or
//!   edited is [`pinned`](MemoryTopic::pinned): a dream files memories under
//!   it but never rewrites it. A memory they told the assistant, confirmed or
//!   edited is never merged away or retired by a dream
//!   ([`Memory::protected`](crate::agent::Memory::protected)).
//!
//! Dreams keep the tree: the nightly one files the inbox; the weekly one
//! merges, resolves, generalizes and rewrites the summaries that changed; the
//! monthly one reshapes the tree and prunes. Every change a dream makes is
//! kept with what it replaced, so it can be undone -- see
//! [`crate::agent::changes`].

use crate::error::{Error, Result};
use crate::id::MemoryTopicId;
use crate::timestamped::Timestamped;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One topic in the tree.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTopic {
    pub id: MemoryTopicId,
    /// The topic this one sits under, or `None` at the top. At most
    /// [`MAX_TOPIC_DEPTH`] deep.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<MemoryTopicId>,
    /// "Films", "Work", "About you". Short, and unique among its siblings.
    pub name: String,
    /// The gist of what is filed here, in plain sentences: generalizations
    /// and judgments first, with the facts that matter most. Read into every
    /// prompt. At most [`MAX_TOPIC_SUMMARY_CHARS`].
    #[serde(default)]
    pub summary: String,
    /// Set when the person wrote or edited the summary. A dream then files
    /// memories under it but never rewrites it; they can clear it to let the
    /// assistant keep it up to date again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Order among its siblings; ties broken by name.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The most topics kept. A tree bigger than this is a filing cabinet, not a
/// mind, and every summary in it is read into every prompt.
pub const MAX_TOPICS: usize = 80;

/// How deep the tree may go: "Tastes › Films › Science fiction" and no
/// further.
pub const MAX_TOPIC_DEPTH: usize = 3;

/// The longest a topic's name may be.
pub const MAX_TOPIC_NAME_CHARS: usize = 60;

/// The longest a topic's summary may be.
pub const MAX_TOPIC_SUMMARY_CHARS: usize = 1_200;

/// The most of all the summaries read into one prompt, in characters. Past
/// it, the deepest and the least recently updated summaries are left out
/// and only their names are said -- `read_memory_topic` reads any of them.
pub const MAX_TOPICS_PROMPT_CHARS: usize = 10_000;

impl MemoryTopic {
    pub fn new(name: impl Into<String>, parent_id: Option<MemoryTopicId>) -> Self {
        let now = Timestamp::now();
        Self {
            id: MemoryTopicId::new(),
            parent_id,
            name: name.into(),
            summary: String::new(),
            pinned: false,
            sort_order: 0,
            created_at: now,
            updated_at: now,
        }
    }

    /// Checks what can be checked on the record alone. The tree's own rules
    /// -- the parent exists, the depth, unique names among siblings, the cap
    /// on topics -- are the vault's, which can see the others.
    pub fn validate(&self) -> Result<()> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("a topic needs a name".into()));
        }
        if name.chars().count() > MAX_TOPIC_NAME_CHARS {
            return Err(Error::Invalid(format!(
                "a topic's name is at most {MAX_TOPIC_NAME_CHARS} characters"
            )));
        }
        if name.contains('\n') || name.contains('›') {
            return Err(Error::Invalid("a topic's name is one line, without \"›\"".into()));
        }
        let chars = self.summary.chars().count();
        if chars > MAX_TOPIC_SUMMARY_CHARS {
            return Err(Error::Invalid(format!(
                "a topic's summary is at most {MAX_TOPIC_SUMMARY_CHARS} characters; this one is \
                 {chars}. Keep the gist there and the detail in its memories."
            )));
        }
        if self.parent_id == Some(self.id) {
            return Err(Error::Invalid("a topic cannot sit under itself".into()));
        }
        Ok(())
    }
}

impl Timestamped for MemoryTopic {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

/// A topic's full name, from the top: "Tastes › Films". A topic whose parent
/// is missing is named on its own.
pub fn path(topics: &[MemoryTopic], id: MemoryTopicId) -> String {
    let mut names = Vec::new();
    let mut at = Some(id);
    // Bounded, so a cycle written by hand into a database cannot hang it.
    for _ in 0..=MAX_TOPIC_DEPTH + 1 {
        let Some(here) = at.and_then(|id| topics.iter().find(|t| t.id == id)) else { break };
        names.push(here.name.trim().to_string());
        at = here.parent_id;
    }
    names.reverse();
    names.join(" › ")
}

/// How deep `id` sits: 1 at the top. A missing topic is at depth 0.
pub fn depth(topics: &[MemoryTopic], id: MemoryTopicId) -> usize {
    let mut d = 0;
    let mut at = Some(id);
    for _ in 0..=MAX_TOPIC_DEPTH + 1 {
        let Some(here) = at.and_then(|id| topics.iter().find(|t| t.id == id)) else { break };
        d += 1;
        at = here.parent_id;
    }
    d
}

/// Finds a topic by id or by name -- a full path ("Tastes › Films"), or a
/// name that only one topic has. What the model writes is matched without
/// regard to case or surrounding space. `None` when nothing matches or a bare
/// name is ambiguous.
pub fn find<'a>(topics: &'a [MemoryTopic], said: &str) -> Option<&'a MemoryTopic> {
    let said = said.trim();
    if let Ok(id) = MemoryTopicId::parse(said) {
        return topics.iter().find(|t| t.id == id);
    }
    let norm =
        |s: &str| s.split('›').map(|p| p.trim().to_lowercase()).collect::<Vec<_>>().join(" › ");
    let wanted = norm(said);
    if let Some(t) = topics.iter().find(|t| norm(&path(topics, t.id)) == wanted) {
        return Some(t);
    }
    let mut by_name = topics.iter().filter(|t| t.name.trim().to_lowercase() == wanted);
    match (by_name.next(), by_name.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_lookups_follow_the_tree() {
        let tastes = MemoryTopic::new("Tastes", None);
        let films = MemoryTopic::new("Films", Some(tastes.id));
        let work = MemoryTopic::new("Work", None);
        let all = vec![tastes.clone(), films.clone(), work.clone()];
        assert_eq!(path(&all, films.id), "Tastes › Films");
        assert_eq!(depth(&all, films.id), 2);
        assert_eq!(find(&all, "tastes ›  films").map(|t| t.id), Some(films.id));
        assert_eq!(find(&all, "Films").map(|t| t.id), Some(films.id));
        assert_eq!(find(&all, &work.id.to_string()).map(|t| t.id), Some(work.id));
        assert!(find(&all, "Nope").is_none());
    }

    #[test]
    fn a_topic_needs_a_one_line_name_and_a_short_summary() {
        assert!(MemoryTopic::new(" ", None).validate().is_err());
        assert!(MemoryTopic::new("A › B", None).validate().is_err());
        let mut t = MemoryTopic::new("Films", None);
        t.summary = "x".repeat(MAX_TOPIC_SUMMARY_CHARS + 1);
        assert!(t.validate().is_err());
    }
}
