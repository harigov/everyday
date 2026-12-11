//! The assistant: what you asked it, what it did, and what it remembers.
//!
//! ```text
//!   assistant/
//!     conversations/2026-09-10-what-did-i-do-in-august.md
//!     routines/Morning-brief.md
//!     skills/Plan-a-trip.md
//!     memories.md
//! ```
//!
//! # This part does not import
//!
//! It is the one that answers no, and the reason is worth stating rather than
//! implying. A transcript is a record of something that happened: writing one
//! into a vault would be minuting a conversation nobody had there, and a
//! vault whose history could be authored from a file is a vault whose history
//! means nothing.
//!
//! Its standing work and its memories *could* come back, and deliberately do
//! not come back this way either. An export is for leaving with your writing;
//! restoring a working assistant -- its schedule, what it has learnt about
//! you, the key it talks to a model with -- is what `jatayu backup` is for,
//! and that copies the vault sealed rather than turning it into text. Two
//! verbs, two jobs.
//!
//! What is here is therefore a *reading* copy: a folder of transcripts you
//! can search with `grep`, and a page saying what the thing knows about you,
//! which is the question anybody wants answered about an assistant they have
//! been talking to for a year. That page groups its memories by
//! `MemoryOrigin` -- what it was told, what it has noticed (dated, since a
//! dream's guess is only as good as the day it was last supported), and what
//! it was asked not to assume -- because "the assistant thinks this" and "a
//! person said this" are different claims and the page should not blur them.
//!
//! Memories are also filed under topics -- "Tastes › Films" -- each with a
//! summary, the gist a prompt reads. The page says where each memory is filed,
//! what kind it is and what it rests on, and ends with the topics and their
//! summaries, so the tree can be read from it. Like the rest of this part it
//! is not read back in: the topics and their ids come back with `jatayu
//! backup`.

use crate::text::{FrontMatter, safe_name};
use crate::{Files, Options, Portable, Spec};
use jatayu_core::Result;
use jatayu_core::agent::topics::{self, MemoryTopic};
use jatayu_core::agent::{Memory, MemoryKind, MemoryOrigin, Role};
use jatayu_core::store::JournalStore;
use jatayu_core::store::agent::ConversationQuery;
use std::fmt::Write as _;

pub struct AssistantPart;
pub static ASSISTANT: AssistantPart = AssistantPart;

static SPEC: Spec = Spec {
    id: "assistant",
    label: "Assistant",
    summary: "Every conversation as a readable transcript, the standing work you set it, \
              the skills you wrote for it, and what it has been asked to remember. A \
              reading copy: this part is not read back in.",
    format: "Markdown, one file per conversation",
    media: false,
    imports: false,
};

impl Portable for AssistantPart {
    fn spec(&self) -> &'static Spec {
        &SPEC
    }

    fn tally(&self, store: &dyn JournalStore) -> Result<Option<u64>> {
        let Some(agent) = store.agent() else { return Ok(None) };
        let threads = agent.list_conversations(&ConversationQuery::default())?.len() as u64;
        Ok(Some(threads + agent.list_memories()?.len() as u64))
    }

    fn export(&self, store: &dyn JournalStore, out: &mut Files<'_>, _opts: &Options) -> Result<()> {
        let Some(agent) = store.agent() else { return Ok(()) };

        for conversation in agent.list_conversations(&ConversationQuery::default())? {
            let messages = agent.list_messages(conversation.id)?;
            let mut front = FrontMatter::new();
            front
                .set("title", &conversation.title)
                .always("id", conversation.id.to_string())
                .set("started", super::doc::stamp(conversation.created_at))
                .set("updated", super::doc::stamp(conversation.updated_at))
                .flag("routine", conversation.run_id.is_some());

            let mut body = front.render();
            let title = match conversation.title.trim() {
                "" => "Untitled conversation".to_string(),
                title => title.to_string(),
            };
            let _ = write!(body, "# {title}\n\n");

            for message in &messages {
                let who = match message.role {
                    Role::User => "You",
                    Role::Assistant => "Assistant",
                    Role::Tool => "Tool result",
                    Role::System => "Jatayu",
                };
                let _ = write!(body, "## {who}\n\n");
                if !message.content.trim().is_empty() {
                    let _ = write!(body, "{}\n\n", message.content.trim());
                }
                // What it did, rather than only what it said. A transcript
                // that showed the prose and hid the writes would be a
                // flattering record rather than an accurate one.
                for call in &message.tool_calls {
                    let _ = writeln!(body, "> ran `{}`", call.name);
                }
                if !message.tool_calls.is_empty() {
                    body.push('\n');
                }
                if message.failed {
                    body.push_str("> *that did not work*\n\n");
                }
            }

            let day = conversation.created_at.to_zoned(jiff::tz::TimeZone::system()).date();
            let name =
                format!("conversations/{day}-{}-{}.md", safe_name(&title), conversation.id.short());
            out.records(&name, body, 1)?;
        }

        if let Some(routines) = store.routines() {
            for routine in routines.list_routines()? {
                let mut front = FrontMatter::new();
                front
                    .always("routine", &routine.name)
                    .always("id", routine.id.to_string())
                    .always("when", routine.trigger.describe())
                    .always("enabled", routine.enabled.to_string())
                    .set_opt("last_run", routine.last_run_at)
                    .set("created", super::doc::stamp(routine.created_at));
                let body = format!(
                    "{}# {}\n\n*{}*\n\n## What it is asked to do\n\n{}\n",
                    front.render(),
                    routine.name,
                    routine.trigger.describe(),
                    routine.instructions.trim()
                );
                let name =
                    format!("routines/{}-{}.md", safe_name(&routine.name), routine.id.short());
                out.records(&name, body, 1)?;
            }
        }

        // The processes it was given, one page each, the way a routine is.
        // A skill is the person's own writing -- a method for planning a
        // trip, set out in their words -- which is exactly what an export is
        // for leaving with, whether or not it is switched on today.
        for skill in agent.list_skills()? {
            let mut front = FrontMatter::new();
            front
                .always("skill", &skill.name)
                .always("id", skill.id.to_string())
                .always("enabled", skill.enabled.to_string())
                .set("created", super::doc::stamp(skill.created_at));
            let body = format!(
                "{}# {}\n\n*{}*\n\n## The process\n\n{}\n",
                front.render(),
                skill.name,
                skill.description.trim(),
                skill.instructions.trim()
            );
            let name = format!("skills/{}-{}.md", safe_name(&skill.name), skill.id.short());
            out.records(&name, body, 1)?;
        }

        let memories = agent.list_memories()?;
        let topic_list = agent.list_memory_topics()?;
        if !memories.is_empty() || !topic_list.is_empty() {
            let mut body = String::from("# What the assistant remembers\n\n");

            // Told and confirmed read as one group -- both are things the
            // assistant stands behind, whether because it was told or
            // because a guess was agreed with. Inferred and rejected each
            // get their own heading, so a page you did not write yourself
            // still says plainly which of these it merely noticed and which
            // it was asked to hold.
            let told: Vec<_> = memories
                .iter()
                .filter(|m| matches!(m.origin, MemoryOrigin::Told | MemoryOrigin::Confirmed))
                .collect();
            if !told.is_empty() {
                let _ = writeln!(body, "## What it was told\n");
                for memory in told {
                    let pin = if memory.pinned { " *(yours)*" } else { "" };
                    let _ = writeln!(
                        body,
                        "- {}{pin}{}",
                        memory.text.trim(),
                        detail(memory, &topic_list)
                    );
                }
                body.push('\n');
            }

            let inferred: Vec<_> =
                memories.iter().filter(|m| m.origin == MemoryOrigin::Inferred).collect();
            if !inferred.is_empty() {
                let _ = writeln!(body, "## What it has noticed\n");
                for memory in inferred {
                    let as_of = memory
                        .last_supported
                        .map(|d| format!(" *(as of {d})*"))
                        .unwrap_or_default();
                    let _ = writeln!(
                        body,
                        "- {}{as_of}{}",
                        memory.text.trim(),
                        detail(memory, &topic_list)
                    );
                }
                body.push('\n');
            }

            let rejected: Vec<_> =
                memories.iter().filter(|m| m.origin == MemoryOrigin::Rejected).collect();
            if !rejected.is_empty() {
                let _ = writeln!(body, "## What not to assume\n");
                for memory in rejected {
                    let _ = writeln!(body, "- {}", memory.text.trim());
                }
                body.push('\n');
            }

            if !topic_list.is_empty() {
                let _ = writeln!(body, "## Topics\n");
                for topic in &topic_list {
                    let _ = writeln!(body, "### {}\n", topics::path(&topic_list, topic.id));
                    describe_topic(&mut body, topic);
                }
            }

            out.records("memories.md", body.trim_end().to_string() + "\n", memories.len() as u64)?;
        }
        Ok(())
    }
}

/// What follows a memory's line: its kind when it is not a plain fact, where
/// it is filed, and what it rests on.
fn detail(memory: &Memory, all: &[MemoryTopic]) -> String {
    let mut out = String::new();
    let mut marks = Vec::new();
    if memory.kind != MemoryKind::Fact {
        marks.push(format!("{:?}", memory.kind).to_lowercase());
    }
    if let Some(topic) = memory.topic_id.filter(|t| all.iter().any(|x| x.id == *t)) {
        marks.push(format!("filed under {}", topics::path(all, topic)));
    }
    if !marks.is_empty() {
        let _ = write!(out, " *({})*", marks.join("; "));
    }
    if let Some(prediction) = memory.prediction.as_deref().filter(|p| !p.trim().is_empty()) {
        let _ = write!(out, "\n  - Predicts: {}", prediction.trim());
    }
    for line in &memory.evidence {
        let _ = write!(out, "\n  - {}", line.trim());
    }
    out
}

fn describe_topic(body: &mut String, topic: &MemoryTopic) {
    let _ = writeln!(
        body,
        "id: {}{}\n",
        topic.id,
        if topic.pinned { " (summary is yours)" } else { "" }
    );
    if !topic.summary.trim().is_empty() {
        let _ = writeln!(body, "{}\n", topic.summary.trim());
    }
}
