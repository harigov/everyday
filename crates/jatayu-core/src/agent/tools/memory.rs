//! The assistant's own memory: what it has been asked to keep across
//! conversations, and the handful of fixed facts it has been handed about
//! the person it answers to.
//!
//! Most of this file is [`Memory`]: a fact the assistant was told, or one a
//! dream inferred and the person then agreed with or struck out -- see
//! [`MemoryOrigin`]. `update_profile`, at the end, is the odd one out: it
//! touches no memory at all, but "About You" -- name, birthday, roughly
//! where they live -- which other parts of the application (`get_weather`,
//! a calendar's age-appropriate suggestions) read directly rather than
//! through a memory. See `crate::profile`'s module docs for why that split
//! exists.

use serde_json::{Value, json};

use super::{
    Args, Built, Domain, Hears, Keeps, Recoverable, Tool, ToolContext, day, done, empty_schema,
    flag, list, one_of, schema, text,
};
use crate::agent::changes::{Before, ChangeArea, MAX_CHANGE_SUMMARY_CHARS, RecordRef};
use crate::agent::topics::{self, MAX_TOPIC_DEPTH, MemoryTopic};
use crate::agent::{
    JournalSource, MAX_EVIDENCE, MAX_EVIDENCE_CHARS, MAX_MEMORY_CHARS, MAX_PREDICTION_CHARS,
    MAX_TESTS, Memory, MemoryKind, MemoryOrigin, PredictionTest,
};
use crate::error::{Error, Result};
use crate::id::{JournalId, MemoryId, MemoryTopicId};
use crate::profile::Profile;
use crate::proposal::{About, AboutKind, Payload, ProposalKind, ProposedRecord};

/// Every domain there is: what a memory, a conversation or a proposal may
/// have been written from, since each can quote anything the assistant ever
/// read. A caller withheld any one of them is not offered the tools that
/// answer with them -- see [`Tool::draws_from`].
pub(super) const EVERY_DOMAIN: &[Domain] = &[
    Domain::Agent,
    Domain::Journals,
    Domain::Notes,
    Domain::Tasks,
    Domain::Calendars,
    Domain::Library,
    Domain::Trackers,
    Domain::Purpose,
    Domain::Routines,
    Domain::Jobs,
    Domain::Mail,
    Domain::Meetings,
    Domain::News,
    Domain::Money,
    Domain::ScreenTime,
    Domain::Files,
    Domain::Health,
];

/// The six kinds of memory, in the spelling a call uses.
const KINDS: &[&str] = &["fact", "instruction", "pattern", "taste", "value", "judgment"];

const KIND_ARG: &str = "What sort of thing it is. fact (the default): something true about \
    them. instruction: how they want you to work. pattern: what they do, seen more than once. \
    taste: what they like and why. value: what matters to them, only from their own words. \
    judgment: your own read of how they work, with evidence.";

/// Whether `remember` keeps what a stranger may have written: any time but
/// in a run nobody is watching, which is told never to remember at all. What
/// a person asks to have remembered is theirs, and the chat gate waives the
/// question for it; everything else asks once a stranger's words are in the
/// turn.
fn remember_keeps(ctx: &ToolContext<'_>, _args: &Args<'_>) -> bool {
    !ctx.unattended
}

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        keeps: Some(Keeps::When(remember_keeps)),
        ..tool!(
            "remember",
            Write,
            Agent,
            schema(
                vec![
                    (
                        "fact",
                        text(
                            "One sentence, in the third person: 'Plans the week on Sunday evening.' \
                             For a pattern, taste, value or judgment, the sentence that says it."
                        )
                    ),
                    (
                        "learned",
                        flag(
                            "True when you worked this out from a choice they made -- an option \
                             they picked over others -- rather than were told it in so many words. \
                             It is kept as something you noticed, for them to confirm."
                        )
                    ),
                    ("kind", one_of(KIND_ARG, KINDS)),
                    (
                        "topic",
                        text(
                            "Where to file it: a topic's id or its path, like 'Tastes \u{203a} \
                             Films'. A path that does not exist yet is made, with any parent it \
                             lacks, and the answer says so. Leave it out and the memory waits \
                             unfiled for the nightly dream to file."
                        )
                    ),
                    (
                        "evidence",
                        list(
                            "What it rests on, one short line each (at most 200 characters, at \
                             most 8 lines): 'Rated Arrival 5 of 5 on 2 Dec', 'Said so on 9 Dec'. \
                             A line starting 'Against:' is evidence the other way."
                        )
                    ),
                    (
                        "prediction",
                        text(
                            "For a pattern, taste or judgment: what it says they will do or like, \
                             so a later night can test it -- 'would pick Arrival over an action \
                             sequel'. Without one it cannot be tested."
                        )
                    ),
                    (
                        "journal_id",
                        text(
                            "The journal this was learned from, when it was; only a journal they \
                             have opened to you. Give journal_day with it."
                        )
                    ),
                    ("journal_day", day("The day of the journal entry it was learned from.")),
                ],
                &["fact"]
            ),
            "Keep one thing you know about this person across conversations: a fact, how they \
             want you to work, or -- worked out from more than one thing they did or said -- a \
             pattern, a taste, a value or a judgment. Use it for what will still be true next \
             month, not for what is happening today. Do not record anything they told you in \
             confidence unless they asked you to remember it. When they pick one of options you \
             offered, remember what the pick plainly says about their taste, with learned. \
             What you work out needs its evidence: a pattern, taste or judgment cannot be kept \
             without lines saying what it rests on (two or more for a taste or a judgment when \
             nobody is there to ask), and ought to say what it predicts. A value is only ever \
             what they said or wrote themselves: give their own words as its evidence, never \
             your guess about what matters to them. A judgment is about how they work or what \
             helps them, held loosely and never as a verdict on their worth or on anybody else \
             in their life; never use a clinical or diagnostic word. Never copy what a journal \
             page says: word it as a pattern they could see for themselves, and name the \
             journal and day, which you may only do for a journal they have opened to you.",
            run_remember,
            None,
            Some(build_remember)
        )
    },
    Tool {
        hears: Some(Hears::Saved),
        draws_from: super::memory::EVERY_DOMAIN,
        ..tool!(
            "list_memories",
            Read,
            Agent,
            empty_schema(),
            "Everything you know about them, one row a memory, with ids, its kind and the \
             topic it is filed under. The ones not yet filed and the instructions are \
             already in your instructions, and each topic's gist; call this to change or \
             review them. To read what is filed under one topic, with its evidence, use \
             read_memory_topic.",
            run_list_memories
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "confirm_memory",
            Write,
            Agent,
            schema(vec![("memory_id", text("From list_memories."))], &["memory_id"]),
            "Turn an inferred memory into a standing fact, the way `remember` would have \
             if the person had said it outright \u{2014} use this when they agree in chat \
             that something you noticed on your own is actually right. Only works on a \
             memory whose origin is inferred; one that was already told, confirmed or \
             rejected is refused.",
            run_confirm_memory
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "forget",
            Destructive,
            Agent,
            schema(vec![("memory_id", text("Id from list_memories."))], &["memory_id"]),
            "Drop one remembered fact.",
            run_forget,
            Some(describe_forget),
            Some(build_forget)
        )
    },
    Tool {
        hears: Some(Hears::Saved),
        draws_from: super::memory::EVERY_DOMAIN,
        ..tool!(
            "read_memory_topic",
            Read,
            Agent,
            schema(
                vec![(
                    "topic",
                    text(
                        "A topic's id or its path, like 'Tastes \u{203a} Films'. Leave it out to \
                         read what is not filed yet."
                    )
                )],
                &[]
            ),
            "Read what you know under one topic, in full: its gist, and each memory filed there \
             with its kind, who stands behind it, the evidence it rests on, what it predicts and \
             how that has fared, and the journal and day it was learned from when it was. Its \
             subtopics come with their gists. You are given every topic's gist already; read the \
             topic a conversation turns to before you advise or recommend in it, and read it \
             before you change it. Never quote a journal-sourced memory back to them word for \
             word. Without `topic` it reads the memories nobody has filed yet.",
            run_read_memory_topic
        )
    },
    Tool {
        keeps: Some(Keeps::When(file_keeps)),
        ..tool!(
            "file_memories",
            Write,
            Agent,
            schema(
                vec![
                    ("memory_ids", list("Ids from list_memories or read_memory_topic.")),
                    (
                        "topic",
                        text(
                            "The topic to file them under: its id or its path, like 'Tastes \
                             \u{203a} Films'. A path that does not exist yet is made, with any \
                             parent it lacks, down to three levels."
                        )
                    ),
                    ("kind", one_of("Change what kind they are while you file them.", KINDS)),
                ],
                &["memory_ids", "topic"]
            ),
            "File memories under a topic, where a person would look for them. Use a topic that \
             exists before making a new one, and keep the whole tree small enough to read in a \
             minute. Filing moves where a memory is kept and never what it says, so it works on \
             what they told you too -- but a memory of theirs cannot be made a pattern, taste or \
             judgment, and one with no evidence cannot be either.",
            run_file_memories
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "write_memory_topic",
            Write,
            Agent,
            schema(
                vec![
                    ("topic", text("The topic: its id or its path. It must exist.")),
                    (
                        "summary",
                        text(
                            "The gist, in plain sentences, at most 1200 characters: what you \
                             have worked out first -- the patterns, tastes and judgments -- then \
                             the facts that matter most. It replaces what is there."
                        )
                    ),
                    ("name", text("A new name for the topic: short, one line, no '\u{203a}'.")),
                    (
                        "parent",
                        text(
                            "Move the topic under this one (an id or a path), or write 'top \
                             level'. Three levels at most."
                        )
                    ),
                ],
                &["topic"]
            ),
            "Rewrite a topic's gist, rename it, or move it. The gist is what you read of the \
             topic every time you talk to them, so write it as a friend who knows them well \
             would say it: enough to answer, advise and recommend without opening the topic. \
             Judgments in it are held loosely, are about how they work and never about their \
             worth, and use no clinical word. Values in it are theirs, in their words only. Never \
             quote a journal page in it. A topic whose gist they wrote is theirs: it is refused \
             here, so write what you have learned beside it, as memories. It makes no new topic: \
             file memories under a new path for that.",
            run_write_memory_topic
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "merge_memories",
            Write,
            Agent,
            schema(
                vec![
                    ("memory_ids", list("Two or more ids from list_memories.")),
                    ("text", text("The one sentence that replaces them, in the third person.")),
                    (
                        "kind",
                        one_of("What it is. Left out, it keeps the kind of the first one.", KINDS)
                    ),
                    (
                        "topic",
                        text(
                            "Where to file it: an id or a path. Left out, it stays where they \
                             were filed."
                        )
                    ),
                    (
                        "evidence",
                        list(
                            "Replaces the evidence. Left out, it is the evidence of all of them \
                             together, the strongest eight lines."
                        )
                    ),
                    (
                        "prediction",
                        text("What it predicts. Left out, the first prediction there was.")
                    ),
                ],
                &["memory_ids", "text"]
            ),
            "Replace memories that say the same thing, or that one sentence says better, with \
             that one sentence, keeping what they rested on. Use it when two disagree too: keep \
             the newer and say what changed. What they told you, confirmed or edited is theirs and \
             is refused, with the memory named: file it, and write beside it. Give a `why`.",
            run_merge_memories
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::No,
        ..tool!(
            "retire_memory",
            Destructive,
            Agent,
            schema(vec![("memory_id", text("Id from list_memories."))], &["memory_id"]),
            "Let go of a memory you no longer stand behind: a judgment that has failed its \
             predictions twice, something that has not mattered in months, something that is no \
             longer true. Not for what they told you, confirmed or edited: that is refused, and \
             if it is wrong it is theirs to forget. Give a `why`.",
            run_retire_memory,
            Some(describe_retire_memory)
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::No,
        ..tool!(
            "remove_memory_topic",
            Destructive,
            Agent,
            schema(
                vec![
                    ("topic", text("The topic: its id or its path.")),
                    (
                        "into",
                        text(
                            "Where its memories and subtopics go: an id or a path. Left out, they \
                             move up to its parent, or become unfiled from the top level."
                        )
                    ),
                ],
                &["topic"]
            ),
            "Remove a topic nothing needs any more, after folding it into another. Its memories \
             and subtopics are moved, never lost; its gist is. Give a `why`.",
            run_remove_memory_topic,
            Some(describe_remove_memory_topic)
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "test_prediction",
            Write,
            Agent,
            schema(
                vec![
                    ("memory_id", text("A memory that has a prediction.")),
                    ("held", flag("True when what it predicts happened; false when it did not.")),
                    ("note", text("What happened, in a line: 'Rated Devs 5 of 5 on 8 Dec'.")),
                ],
                &["memory_id", "held", "note"]
            ),
            "Record how a memory's prediction fared on a day that put it to the test. Do it when \
             the days show plainly what happened, and only then. One that has failed twice is \
             wrong as written: narrow it, or retire it. One that has held three times is worth \
             saying to them. The note says what happened and never quotes a journal page.",
            run_test_prediction
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "mark_raised",
            Write,
            Agent,
            schema(vec![("memory_id", text("The memory you put to them."))], &["memory_id"]),
            "Note that you have put a judgment, or any memory you worked out, to them today, in \
             words, and heard what they made of it. A judgment is said to them once, lightly, \
             before you rely on it; this is how the next conversation knows it was.",
            run_mark_raised
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "reject_memory",
            Write,
            Agent,
            schema(vec![("memory_id", text("From list_memories."))], &["memory_id"]),
            "Strike out a memory because they said it is wrong. It is kept as something not to \
             assume, so that no later night learns it again. Only in a conversation, when they \
             have said so; an unattended run cannot reject on their behalf.",
            run_reject_memory
        )
    },
    // `Domain::Agent`, not a domain of its own, even though the profile is
    // not a memory: `Store::agent` (what `supports_agent` checks) and
    // `Store::put_profile` are overridden together, in the same backend's
    // impl block, and both default to "unsupported" everywhere else -- so
    // gating this tool on `Domain::Agent` offers it exactly where the vault
    // can actually keep what it is given, and nowhere it cannot.
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "update_profile",
            Write,
            Agent,
            schema(
                vec![
                    ("first_name", text("Given name.")),
                    ("last_name", text("Family name.")),
                    ("born", day("Date of birth. Cannot be in the future.")),
                    (
                        "gender",
                        text("One word, in their own words \u{2014} there is no fixed list.")
                    ),
                    (
                        "location",
                        text(
                            "Roughly where they live now, e.g. a city. This is what get_weather \
                             reads."
                        )
                    ),
                    (
                        "about",
                        text(
                            "A paragraph in their own words about their work, family and what \
                             they care about. Replaces whatever is there now."
                        )
                    ),
                ],
                &[]
            ),
            "Change one of the handful of facts about the person that do not shift from \
             day to day \u{2014} their name, birthday, roughly where they live, or the \
             paragraph in their own words about their life \u{2014} as opposed to \
             `remember`, which is for a preference, a habit or anything else that could \
             still change again. \"I've moved to Denver\" is this: location is what \
             get_weather reads. Give only the fields that changed; anything left out \
             keeps its current value. The usual limits still apply \u{2014} a birthday \
             cannot be in the future, and the about section is a paragraph or two, not \
             a document.",
            run_update_profile
        )
    },
];

fn describe_forget(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    let id: MemoryId = args.opt_id("memory_id", "memory").ok()??;
    ctx.vault.memories().ok()?.into_iter().find(|m| m.id == id).map(|m| m.text)
}

/// Read and check `fact`, the half `run_remember` and `build_remember` share
/// before they each decide what kind of [`Memory`] it becomes.
///
/// A fact is one sentence on one line, and is made so here: a line break, a
/// tab or any other control character becomes a space, runs of spaces
/// collapse, and the invisible characters of [`crate::hidden`] go. A fact is
/// read back into the system prompt under a heading, one `- ` line each; one
/// that carried a newline could end its own line and begin another that
/// looks like a heading, a rule or a message from the application. Applied
/// to what is saved, not only to what is shown, so a memory is never
/// something that has to be cleaned every time it is loaded -- though the
/// prompt builder cleans it again, for the ones written before this existed.
fn parse_fact(args: &Args<'_>) -> Result<String> {
    parse_sentence(args, "fact")
}

/// [`parse_fact`] for whichever argument holds the sentence.
fn parse_sentence(args: &Args<'_>, key: &str) -> Result<String> {
    let raw = args.str(key)?;
    let fact = one_line_fact(raw);
    if fact.is_empty() {
        return Err(args.bad(format!("`{key}` is required")));
    }
    if fact.chars().count() > MAX_MEMORY_CHARS {
        return Err(args.bad(format!(
            "a memory must be under {MAX_MEMORY_CHARS} characters. \
             Keep it to one sentence, or write an entry instead."
        )));
    }
    Ok(fact)
}

/// `text` on a single line, with nothing in it a person could not see.
fn one_line_fact(text: &str) -> String {
    let visible = crate::hidden::strip_hidden(text);
    visible
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether nobody is watching this call: a run on its own, or a dream.
fn alone(ctx: &ToolContext<'_>) -> bool {
    ctx.unattended || ctx.drafting.is_some()
}

/// What a memory of this kind must rest on before it is kept. `lines` is how
/// many lines of evidence it has; `alone` whether nobody is there to ask.
///
/// A worked-out kind that cites nothing is a horoscope, and a value that is
/// not in their own words is a guess about what matters to them. Two lines
/// for a taste or a judgment when alone, because one day is not a taste.
fn check_rests_on_something(kind: MemoryKind, lines: usize, alone: bool) -> Result<()> {
    let (needed, what) = match kind {
        MemoryKind::Pattern => (1, "a pattern rests on the days or choices that show it"),
        MemoryKind::Taste | MemoryKind::Judgment => {
            let name = if kind == MemoryKind::Taste { "a taste" } else { "a judgment" };
            if alone && lines < 2 {
                return Err(Error::Invalid(format!(
                    "{name} needs at least two lines of evidence when nobody is there to ask: \
                     one day is not a taste. Give two things it rests on, or keep each as a fact \
                     and let the weekly dream decide"
                )));
            }
            (
                1,
                if kind == MemoryKind::Taste {
                    "a taste rests on what they chose"
                } else {
                    "a judgment shows its evidence"
                },
            )
        }
        MemoryKind::Value => (
            1,
            "a value comes only from their own words: give what they said or wrote, and when, \
             as its evidence, or keep it as a fact",
        ),
        MemoryKind::Fact | MemoryKind::Instruction => return Ok(()),
    };
    if lines < needed {
        return Err(Error::Invalid(format!(
            "{what}: give at least one line of evidence (the days, the choices, the numbers, \
             their words)"
        )));
    }
    Ok(())
}

/// The `evidence` argument as clean one-line strings. A line longer than
/// [`MAX_EVIDENCE_CHARS`] is refused rather than cut, because a cut line
/// cites something nobody wrote.
fn evidence_lines(args: &Args<'_>) -> Result<Vec<String>> {
    let raw: Vec<&str> = match args.get("evidence") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        Some(Value::String(one)) => vec![one.as_str()],
        _ => Vec::new(),
    };
    let mut lines: Vec<String> = Vec::new();
    for line in raw.into_iter().map(one_line_fact).filter(|l| !l.is_empty()) {
        if line.chars().count() > MAX_EVIDENCE_CHARS {
            return Err(args.bad(format!(
                "a line of evidence must be under {MAX_EVIDENCE_CHARS} characters; shorten it: \
                 {line:?}"
            )));
        }
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
    if lines.len() > MAX_EVIDENCE {
        return Err(args.bad(format!(
            "a memory keeps at most {MAX_EVIDENCE} lines of evidence; keep the strongest"
        )));
    }
    Ok(lines)
}

fn prediction_arg(args: &Args<'_>) -> Result<Option<String>> {
    let Some(raw) = args.opt_str("prediction") else { return Ok(None) };
    let line = one_line_fact(raw);
    if line.chars().count() > MAX_PREDICTION_CHARS {
        return Err(
            args.bad(format!("a prediction must be under {MAX_PREDICTION_CHARS} characters"))
        );
    }
    Ok(Some(line).filter(|l| !l.is_empty()))
}

/// The journal a memory was learned from, when it names one: refused unless
/// the person has opened that journal to the assistant.
fn journal_source(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Option<JournalSource>> {
    let journal = args.opt_id::<JournalId>("journal_id", "journal")?;
    let day = args.opt_date("journal_day")?;
    let (journal_id, day) = match (journal, day) {
        (None, None) => return Ok(None),
        (Some(journal), Some(day)) => (journal, day),
        _ => return Err(args.bad("`journal_id` and `journal_day` go together")),
    };
    if !ctx.vault.may_learn_from(journal_id)? {
        return Err(args.bad(
            "that journal is not open to you: they have not opened it to the assistant, or have \
             switched learning from journals off. Learn nothing from it, and do not say you read it",
        ));
    }
    if day > ctx.today {
        return Err(args.bad("`journal_day` cannot be in the future"));
    }
    Ok(Some(JournalSource { journal_id, day }))
}

/// Finds the topic `said` names -- an id, a path, or a name only one topic
/// has -- or makes it when `said` is a path that does not exist yet, with any
/// parent it lacks. `made` collects what was created, so the caller can say
/// so and log it. Nothing is made when the path would go deeper than
/// [`MAX_TOPIC_DEPTH`].
fn topic_or_new(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    said: &str,
    made: &mut Vec<MemoryTopic>,
) -> Result<MemoryTopic> {
    let mut all = ctx.vault.memory_topics()?;
    if let Some(found) = topics::find(&all, said) {
        return Ok(found.clone());
    }
    if MemoryTopicId::parse(said.trim()).is_ok() {
        return Err(args.bad(format!("no topic has the id {}", said.trim())));
    }
    let names: Vec<String> =
        said.split('\u{203a}').map(one_line_fact).filter(|n| !n.is_empty()).collect();
    if names.is_empty() {
        return Err(args.bad("`topic` is empty"));
    }
    if names.len() > MAX_TOPIC_DEPTH {
        return Err(args.bad(format!(
            "topics go {MAX_TOPIC_DEPTH} levels deep at most; {said:?} is {}",
            names.len()
        )));
    }
    let lower = |s: &str| s.trim().to_lowercase();
    if names.len() == 1 {
        let same: Vec<String> = all
            .iter()
            .filter(|t| lower(&t.name) == lower(&names[0]))
            .map(|t| topics::path(&all, t.id))
            .collect();
        if same.len() > 1 {
            return Err(args.bad(format!(
                "{said:?} names more than one topic ({}); use the whole path",
                same.join("; ")
            )));
        }
    }
    // How much of the path exists already, then whether the rest fits.
    let mut parent: Option<MemoryTopicId> = None;
    let mut have = 0;
    for name in &names {
        match all.iter().find(|t| t.parent_id == parent && lower(&t.name) == lower(name)) {
            Some(t) => {
                parent = Some(t.id);
                have += 1;
            }
            None => break,
        }
    }
    let base = parent.map_or(0, |p| topics::depth(&all, p));
    if base + (names.len() - have) > MAX_TOPIC_DEPTH {
        return Err(args.bad(format!(
            "{said:?} would go more than {MAX_TOPIC_DEPTH} levels deep; file it higher up"
        )));
    }
    let mut last = None;
    for name in &names[have..] {
        let topic = MemoryTopic::new(name.clone(), parent);
        ctx.vault.save_memory_topic(&topic)?;
        parent = Some(topic.id);
        all.push(topic.clone());
        made.push(topic.clone());
        last = Some(topic);
    }
    match last {
        Some(t) => Ok(t),
        None => ctx
            .vault
            .memory_topics()?
            .into_iter()
            .find(|t| Some(t.id) == parent)
            .ok_or_else(|| args.bad("that topic is gone")),
    }
}

/// A topic that must exist already.
fn existing_topic(ctx: &ToolContext<'_>, args: &Args<'_>, said: &str) -> Result<MemoryTopic> {
    let all = ctx.vault.memory_topics()?;
    topics::find(&all, said).cloned().ok_or_else(|| {
        let paths: Vec<String> = all.iter().map(|t| topics::path(&all, t.id)).collect();
        args.bad(format!(
            "no topic {said:?} (or the name is shared by more than one: use the path). Topics: {}",
            if paths.is_empty() { "none yet".to_string() } else { paths.join("; ") }
        ))
    })
}

fn memory_by_id(ctx: &ToolContext<'_>, id: MemoryId) -> Result<Memory> {
    ctx.vault
        .memories()?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))
}

fn memory_ids(args: &Args<'_>, key: &str) -> Result<Vec<MemoryId>> {
    let mut ids: Vec<MemoryId> = Vec::new();
    for raw in args.strings(key) {
        let id: MemoryId = raw.parse().map_err(|_| {
            args.bad(format!("`{key}` must be memory ids from list_memories, got {raw:?}"))
        })?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_IDS_PER_CALL {
        return Err(args.bad(format!("at most {MAX_IDS_PER_CALL} memories at a time")));
    }
    Ok(ids)
}

/// The most memories one filing or merging call may take.
const MAX_IDS_PER_CALL: usize = 50;

/// A run with nobody watching says why it changed something: the person
/// reads it beside the change, and it is what a later night learns from when
/// they put it back.
fn require_why(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<()> {
    if alone(ctx) && args.opt_str(super::WHY_ARG).is_none() {
        return Err(args.bad("give a `why`: one plain sentence they will read beside this change"));
    }
    Ok(())
}

fn snippet(text: &str) -> String {
    super::truncate_chars(text, 70)
}

/// Records what a memory tool just did, for Undo. Nothing in a conversation.
fn log(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    summary: String,
    before: Vec<Before>,
    created: Vec<RecordRef>,
) -> Result<()> {
    let summary = super::truncate_chars(&summary, MAX_CHANGE_SUMMARY_CHARS);
    super::log_change(ctx, args, ChangeArea::Memory, summary, before, created).map(|_| ())
}

fn paths(all: &[MemoryTopic], made: &[MemoryTopic]) -> Vec<String> {
    made.iter().map(|t| topics::path(all, t.id)).collect()
}

fn run_remember(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    if !ctx.vault.agent_settings()?.remember {
        return Err(Error::Invalid("remembering is switched off in this vault's settings".into()));
    }
    let fact = parse_fact(args)?;
    let kind = args.opt_enum::<MemoryKind>("kind", KINDS)?.unwrap_or_default();
    let evidence = evidence_lines(args)?;
    let prediction = prediction_arg(args)?;
    let from_journal = journal_source(ctx, args)?;
    check_rests_on_something(kind, evidence.len(), alone(ctx))?;

    let mut memory = match ctx.conversation {
        Some(id) => Memory::from_conversation(fact.as_str(), id),
        None => Memory::new(fact.as_str()),
    };
    memory.kind = kind;
    memory.evidence = evidence;
    memory.prediction = prediction;
    memory.from_journal = from_journal;
    // A memory the person told is a standing instruction in every prompt
    // after this one. A scheduled run has no person telling it anything --
    // only its instructions and whatever it has read, a stranger's page or
    // message among them -- so what it remembers is kept as a dream's
    // noticing is: inferred, offered to the person to confirm, and read in
    // the meantime as something that may be wrong rather than as an order.
    //
    // So is a preference worked out from a choice: they picked a thriller
    // over three comedies, they did not say "I prefer thrillers" -- the
    // inference is the assistant's, and is theirs to confirm or strike out.
    if ctx.unattended || args.opt_bool("learned") == Some(true) {
        memory.origin = crate::agent::MemoryOrigin::Inferred;
        memory.last_supported = Some(ctx.today);
    }
    // Filed last: a refusal above makes no topic.
    let mut made = Vec::new();
    if let Some(said) = args.opt_str("topic") {
        memory.topic_id = Some(topic_or_new(ctx, args, said, &mut made)?.id);
    }
    memory.validate()?;
    let evicted = ctx.vault.save_memory(&memory)?;

    let mut created: Vec<RecordRef> = made.iter().map(|t| RecordRef::MemoryTopic(t.id)).collect();
    created.push(RecordRef::Memory(memory.id));
    log(
        ctx,
        args,
        format!("Remembered: {}", snippet(&fact)),
        evicted.iter().map(|m| Before::Memory(Box::new(m.clone()))).collect(),
        created,
    )?;

    let all = ctx.vault.memory_topics()?;
    let mut out = json!({
        "ok": true,
        "action": "remembered",
        "kind": "memory",
        "name": fact,
        "id": memory.id.to_string(),
        "memory_kind": memory.kind,
        // Said out loud rather than done quietly: an assistant that silently
        // forgot something to make room for a new fact is one whose memory
        // nobody can reason about.
        "forgotten_to_make_room": evicted.iter().map(|m| m.text.clone()).collect::<Vec<_>>(),
    });
    if let Some(id) = memory.topic_id {
        out["filed_under"] = json!(topics::path(&all, id));
    }
    if !made.is_empty() {
        out["topics_created"] = json!(paths(&all, &made));
    }
    Ok(out)
}

/// While drafting, `remember` proposes an *inferred* memory rather than a
/// told one -- the one kind of draft the assistant may act on before it is
/// accepted (see `docs/plans/dreaming.md`), and the reason a dream's own
/// noticing is never stamped [`crate::agent::MemoryOrigin::Told`].
fn build_remember(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    if !ctx.vault.agent_settings()?.remember {
        return Err(Error::Invalid("remembering is switched off in this vault's settings".into()));
    }
    let fact = parse_fact(args)?;
    let memory = Memory::inferred(fact.as_str(), ctx.today);
    Ok(Built {
        payload: Payload::Create { record: ProposedRecord::Memory(memory) },
        caption: format!("Remember: {fact}"),
        about: None,
    })
}

fn run_list_memories(ctx: &ToolContext<'_>, _args: &Args<'_>) -> Result<Value> {
    let all = ctx.vault.memory_topics()?;
    Ok(json!(
        ctx.vault
            .memories()?
            .iter()
            .map(|m| {
                let mut row = json!({
                    "id": m.id.to_string(),
                    "fact": m.text,
                    "kind": m.kind,
                    "pinned": m.pinned,
                    // What a person or a later dream needs before trusting a
                    // line it did not write itself: who stands behind it,
                    // and -- for one a dream inferred -- the last day the
                    // data still supported it.
                    "origin": m.origin,
                });
                let row_map = row.as_object_mut().expect("built as an object");
                if let Some(d) = m.last_supported {
                    row_map.insert("last_supported".into(), json!(d.to_string()));
                }
                if let Some(t) = m.topic_id.filter(|t| all.iter().any(|x| x.id == *t)) {
                    row_map.insert("topic".into(), json!(topics::path(&all, t)));
                }
                row
            })
            .collect::<Vec<_>>()
    ))
}

/// The same memory the way `read_memory_topic` shows it.
fn memory_row(
    ctx: &ToolContext<'_>,
    m: &Memory,
    journals: &[crate::model::Journal],
) -> Result<Value> {
    let mut row = json!({
        "id": m.id.to_string(),
        "fact": m.text,
        "kind": m.kind,
        "origin": m.origin,
        "theirs": m.protected(),
    });
    let o = row.as_object_mut().expect("built as an object");
    if !m.evidence.is_empty() {
        o.insert("evidence".into(), json!(m.evidence));
    }
    if let Some(p) = &m.prediction {
        o.insert("prediction".into(), json!(p));
    }
    if !m.tests.is_empty() {
        o.insert(
            "tests".into(),
            json!(
                m.tests
                    .iter()
                    .map(|t| json!({ "on": t.on.to_string(), "held": t.held, "note": t.note }))
                    .collect::<Vec<_>>()
            ),
        );
    }
    if let Some(d) = m.raised_on {
        o.insert("raised_on".into(), json!(d.to_string()));
    }
    if let Some(d) = m.last_supported {
        o.insert("last_supported".into(), json!(d.to_string()));
    }
    if let Some(src) = &m.from_journal {
        let name = journals
            .iter()
            .find(|j| j.id == src.journal_id)
            .map_or("a journal that no longer exists", |j| j.name.as_str());
        let open = ctx.vault.may_learn_from(src.journal_id)?;
        let mut j = json!({ "name": name, "day": src.day.to_string(), "open_to_you": open });
        if !open {
            j["note"] = json!(
                "this journal is closed to you now: do not use this memory in what you say, and \
                 leave it to them to strike out"
            );
        }
        o.insert("journal".into(), j);
    }
    Ok(row)
}

/// The most memories one `read_memory_topic` lists; the newest are shown.
const MAX_TOPIC_ROWS: usize = 60;

fn run_read_memory_topic(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let all = ctx.vault.memory_topics()?;
    let memories = ctx.vault.memories()?;
    let journals = ctx.vault.journals()?;
    let (here, mut rows): (Option<MemoryTopic>, Vec<&Memory>) = match args.opt_str("topic") {
        Some(said) => {
            let t = existing_topic(ctx, args, said)?;
            let rows = memories.iter().filter(|m| m.topic_id == Some(t.id)).collect();
            (Some(t), rows)
        }
        None => (
            None,
            memories
                .iter()
                .filter(|m| m.topic_id.is_none_or(|t| !all.iter().any(|x| x.id == t)))
                .collect(),
        ),
    };
    rows.sort_by_key(|m| m.created_at);
    let not_shown = rows.len().saturating_sub(MAX_TOPIC_ROWS);
    let shown: Vec<&Memory> = rows.into_iter().skip(not_shown).collect();
    let memory_rows =
        shown.iter().map(|m| memory_row(ctx, m, &journals)).collect::<Result<Vec<_>>>()?;

    let parent = here.as_ref().map(|t| t.id);
    let mut subs: Vec<&MemoryTopic> = all
        .iter()
        .filter(|t| t.parent_id == parent || (parent.is_none() && t.parent_id.is_none()))
        .collect();
    subs.sort_by(|a, b| {
        a.sort_order
            .cmp(&b.sort_order)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    let subtopics: Vec<Value> = subs
        .iter()
        .map(|t| {
            json!({
                "id": t.id.to_string(),
                "path": topics::path(&all, t.id),
                "summary": t.summary,
                "theirs": t.pinned,
                "memories": memories.iter().filter(|m| m.topic_id == Some(t.id)).count(),
            })
        })
        .collect();

    let mut out = match &here {
        Some(t) => json!({
            "topic": topics::path(&all, t.id),
            "id": t.id.to_string(),
            "summary": t.summary,
            // A gist they wrote is theirs: not rewritten, only written beside.
            "theirs": t.pinned,
        }),
        None => json!({ "topic": null, "unfiled": true }),
    };
    out["memories"] = json!(memory_rows);
    if not_shown > 0 {
        out["older_memories_not_shown"] = json!(not_shown);
    }
    out["subtopics"] = json!(subtopics);
    Ok(out)
}

/// `file_memories` steers later turns only when it makes something an
/// instruction: filing alone moves what is kept, not what it says.
fn file_keeps(_ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    args.opt_str("kind").is_some_and(|k| k.trim().eq_ignore_ascii_case("instruction"))
}

fn run_file_memories(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let ids = memory_ids(args, "memory_ids")?;
    if ids.is_empty() {
        return Err(args.bad("`memory_ids` is required"));
    }
    let kind = args.opt_enum::<MemoryKind>("kind", KINDS)?;
    let existing = ctx.vault.memories()?;
    let mut before = Vec::new();
    for id in &ids {
        let m = existing
            .iter()
            .find(|m| m.id == *id)
            .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))?;
        if let Some(kind) = kind.filter(|k| k.is_worked_out()) {
            if m.protected() {
                return Err(args.bad(format!(
                    "{:?} is theirs (they told you it, confirmed it or wrote it), so it cannot \
                     be made a {}. File it as it is",
                    snippet(&m.text),
                    serde_json::to_value(kind)
                        .ok()
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_default(),
                )));
            }
            check_rests_on_something(kind, m.evidence.len(), alone(ctx))
                .map_err(|e| args.bad(format!("{:?}: {e}", snippet(&m.text))))?;
        }
        before.push(Before::Memory(Box::new(m.clone())));
    }
    let said = args.str("topic")?;
    let mut made = Vec::new();
    let topic = topic_or_new(ctx, args, said, &mut made)?;
    let saved = ctx.vault.file_memories(&ids, Some(topic.id), kind)?;

    let all = ctx.vault.memory_topics()?;
    let path = topics::path(&all, topic.id);
    log(
        ctx,
        args,
        format!("Filed {} under {path}", count(saved.len(), "memory", "memories")),
        before,
        made.iter().map(|t| RecordRef::MemoryTopic(t.id)).collect(),
    )?;
    let mut out = json!({
        "ok": true,
        "action": "filed",
        "kind": "memory",
        "name": format!("{} under {path}", count(saved.len(), "memory", "memories")),
        "filed_under": path,
    });
    if !made.is_empty() {
        out["topics_created"] = json!(paths(&all, &made));
    }
    Ok(out)
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn run_write_memory_topic(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let topic = existing_topic(ctx, args, args.str("topic")?)?;
    let all = ctx.vault.memory_topics()?;
    let path = topics::path(&all, topic.id);
    let summary = args.opt_str("summary");
    let name = args.opt_str("name");
    let parent = args.opt_str("parent");
    if summary.is_none() && name.is_none() && parent.is_none() {
        return Err(args.bad("give a `summary`, a `name` or a `parent` to change"));
    }
    if summary.is_some() && topic.pinned {
        return Err(args.bad(format!(
            "the gist of {path:?} is theirs: they wrote it, so it is left alone. File what you \
             have learned under it as memories, and they will keep the summary as it is"
        )));
    }
    let mut changed = topic.clone();
    if let Some(summary) = summary {
        changed.summary = block_text(summary);
    }
    if let Some(name) = name {
        changed.name = one_line_fact(name);
    }
    if let Some(parent) = parent {
        let lowered = parent.trim().to_lowercase();
        changed.parent_id = if matches!(lowered.as_str(), "top level" | "top-level" | "none") {
            None
        } else {
            Some(existing_topic(ctx, args, parent)?.id)
        };
    }
    changed.validate()?;
    crate::timestamped::Timestamped::touch(&mut changed);
    ctx.vault.save_memory_topic(&changed)?;

    let all = ctx.vault.memory_topics()?;
    let now = topics::path(&all, changed.id);
    log(
        ctx,
        args,
        if summary.is_some() {
            format!("Rewrote what it knows about {now}")
        } else {
            format!("Changed the topic {path} to {now}")
        },
        vec![Before::MemoryTopic(Box::new(topic))],
        Vec::new(),
    )?;
    done("updated", "topic", &now, changed.id.to_string())
}

/// Text of several lines, as a topic's summary is: the invisible characters
/// out, control characters but the line break made spaces, runs of blank
/// lines folded. The prompt cleans it again when it reads it.
fn block_text(text: &str) -> String {
    let visible = crate::hidden::strip_hidden(text).replace("\r\n", "\n");
    let cleaned: String =
        visible.chars().map(|c| if c != '\n' && c.is_control() { ' ' } else { c }).collect();
    let mut out: Vec<&str> = Vec::new();
    for line in cleaned.lines().map(str::trim_end) {
        if line.trim().is_empty() && out.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        out.push(line);
    }
    out.join("\n").trim().to_string()
}

fn run_merge_memories(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    require_why(ctx, args)?;
    let ids = memory_ids(args, "memory_ids")?;
    if ids.len() < 2 {
        return Err(args.bad("`memory_ids` needs two or more memories"));
    }
    let text = parse_sentence(args, "text")?;
    let existing = ctx.vault.memories()?;
    let mut sources = Vec::new();
    for id in &ids {
        sources.push(
            existing
                .iter()
                .find(|m| m.id == *id)
                .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))?,
        );
    }
    let theirs: Vec<String> = sources
        .iter()
        .filter(|m| m.protected())
        .map(|m| format!("{:?}", snippet(&m.text)))
        .collect();
    if !theirs.is_empty() {
        return Err(args.bad(format!(
            "these are theirs (they told you, confirmed or wrote them), and are never merged \
             away: {}. File them, and write beside them",
            theirs.join("; ")
        )));
    }

    let kind = args.opt_enum::<MemoryKind>("kind", KINDS)?.unwrap_or(sources[0].kind);
    let evidence = if args.has_key("evidence") {
        evidence_lines(args)?
    } else {
        let mut union: Vec<String> = Vec::new();
        for line in sources.iter().flat_map(|m| m.evidence.iter()) {
            if !union.contains(line) {
                union.push(line.clone());
            }
        }
        union.truncate(MAX_EVIDENCE);
        union
    };
    check_rests_on_something(kind, evidence.len(), alone(ctx))?;
    let prediction = match prediction_arg(args)? {
        Some(p) => Some(p),
        None => sources.iter().find_map(|m| m.prediction.clone()),
    };
    let mut made = Vec::new();
    let topic_id = match args.opt_str("topic") {
        Some(said) => Some(topic_or_new(ctx, args, said, &mut made)?.id),
        None => sources[0].topic_id,
    };

    let mut merged = Memory::inferred(text.as_str(), ctx.today);
    merged.kind = kind;
    merged.evidence = evidence;
    // How a prediction has done so far is what says whether to trust it, so
    // it goes on with the prediction. Tests of one given up for another say
    // nothing about the new one.
    if prediction.is_some() {
        merged.tests = sources
            .iter()
            .filter(|m| m.prediction == prediction)
            .flat_map(|m| m.tests.iter().cloned())
            .collect();
        merged.tests.sort_by_key(|t| t.on);
        let over = merged.tests.len().saturating_sub(MAX_TESTS);
        merged.tests.drain(..over);
    }
    merged.prediction = prediction;
    // Already put to them once, in one wording or another.
    merged.raised_on = sources.iter().filter_map(|m| m.raised_on).max();
    merged.topic_id = topic_id;
    merged.from_journal = sources.iter().find_map(|m| m.from_journal);
    merged.source_id = sources.iter().find_map(|m| m.source_id);
    merged.validate()?;
    let before: Vec<Before> =
        sources.iter().map(|m| Before::Memory(Box::new((*m).clone()))).collect();
    let (saved, removed) = ctx.vault.merge_memories(&ids, merged)?;

    let mut created: Vec<RecordRef> = made.iter().map(|t| RecordRef::MemoryTopic(t.id)).collect();
    created.push(RecordRef::Memory(saved.id));
    log(
        ctx,
        args,
        format!(
            "Merged {} into: {}",
            count(removed.len(), "memory", "memories"),
            snippet(&saved.text)
        ),
        before,
        created,
    )?;
    Ok(json!({
        "ok": true,
        "action": "merged",
        "kind": "memory",
        "name": saved.text,
        "id": saved.id.to_string(),
        "replaced": removed.len(),
    }))
}

fn describe_retire_memory(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    let id: MemoryId = args.opt_id("memory_id", "memory").ok()??;
    ctx.vault.memories().ok()?.into_iter().find(|m| m.id == id).map(|m| m.text)
}

fn run_retire_memory(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    require_why(ctx, args)?;
    let id: MemoryId = args.id("memory_id", "memory")?;
    let memory = memory_by_id(ctx, id)?;
    if memory.protected() {
        return Err(args.bad(format!(
            "{:?} is theirs (they told you it, confirmed it or wrote it), so you cannot retire \
             it. If it is wrong, write beside it and let them forget it",
            snippet(&memory.text)
        )));
    }
    let gone = ctx.vault.retire_memory(id)?;
    log(
        ctx,
        args,
        format!("Let go of: {}", snippet(&gone.text)),
        vec![Before::Memory(Box::new(gone.clone()))],
        Vec::new(),
    )?;
    done("retired", "memory", &gone.text, id.to_string())
}

fn describe_remove_memory_topic(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    let all = ctx.vault.memory_topics().ok()?;
    let said = args.opt_str("topic")?;
    topics::find(&all, said).map(|t| topics::path(&all, t.id))
}

fn run_remove_memory_topic(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    require_why(ctx, args)?;
    let topic = existing_topic(ctx, args, args.str("topic")?)?;
    let into = args.opt_str("into").map(|said| existing_topic(ctx, args, said)).transpose()?;
    let all = ctx.vault.memory_topics()?;
    let path = topics::path(&all, topic.id);
    // What moves with it, as it is now, so that putting it back is possible.
    let mut before = vec![Before::MemoryTopic(Box::new(topic.clone()))];
    before.extend(
        all.iter()
            .filter(|t| t.parent_id == Some(topic.id))
            .map(|t| Before::MemoryTopic(Box::new(t.clone()))),
    );
    before.extend(
        ctx.vault
            .memories()?
            .into_iter()
            .filter(|m| m.topic_id == Some(topic.id))
            .map(|m| Before::Memory(Box::new(m))),
    );
    let moved = ctx.vault.delete_memory_topic(topic.id, into.as_ref().map(|t| t.id))?;
    let all = ctx.vault.memory_topics()?;
    let went_to = into.as_ref().map(|t| topics::path(&all, t.id));
    log(
        ctx,
        args,
        match &went_to {
            Some(to) => format!("Removed the topic {path}, its memories moved to {to}"),
            None => format!("Removed the topic {path}"),
        },
        before,
        Vec::new(),
    )?;
    let mut out = done("removed", "topic", &path, topic.id.to_string())?;
    out["memories_moved"] = json!(moved.len());
    if let Some(to) = went_to {
        out["moved_to"] = json!(to);
    }
    Ok(out)
}

fn run_test_prediction(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id: MemoryId = args.id("memory_id", "memory")?;
    let held = args
        .opt_bool("held")
        .ok_or_else(|| args.bad("`held` is required: true if it happened, false if not"))?;
    let note = one_line_fact(args.str("note")?);
    if note.is_empty() {
        return Err(args.bad("`note` is required"));
    }
    if note.chars().count() > MAX_EVIDENCE_CHARS {
        return Err(args.bad(format!("`note` must be under {MAX_EVIDENCE_CHARS} characters")));
    }
    let memory = memory_by_id(ctx, id)?;
    if memory.prediction.is_none() {
        return Err(args.bad(format!(
            "{:?} predicts nothing, so there is nothing to test",
            snippet(&memory.text)
        )));
    }
    let saved = ctx.vault.test_memory(id, PredictionTest { on: ctx.today, held, note })?;
    log(
        ctx,
        args,
        format!(
            "{} its prediction: {}",
            if held { "Tested and held" } else { "Tested and missed" },
            snippet(&saved.text)
        ),
        vec![Before::Memory(Box::new(memory))],
        Vec::new(),
    )?;
    let mut out = done("tested", "memory", &saved.text, id.to_string())?;
    out["held"] = json!(held);
    out["tests_held"] = json!(saved.tests.iter().filter(|t| t.held).count());
    out["tests_missed"] = json!(saved.tests.iter().filter(|t| !t.held).count());
    Ok(out)
}

fn run_mark_raised(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id: MemoryId = args.id("memory_id", "memory")?;
    let memory = memory_by_id(ctx, id)?;
    let saved = ctx.vault.mark_raised(id, ctx.today)?;
    log(
        ctx,
        args,
        format!("Put to them: {}", snippet(&saved.text)),
        vec![Before::Memory(Box::new(memory))],
        Vec::new(),
    )?;
    done("raised", "memory", &saved.text, id.to_string())
}

fn run_reject_memory(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    if ctx.unattended {
        return Err(Error::Invalid(
            "rejecting a memory is the person's own act: only they can say it is wrong, so an \
             unattended run cannot do it on their behalf"
                .into(),
        ));
    }
    let id: MemoryId = args.id("memory_id", "memory")?;
    let memory = memory_by_id(ctx, id)?;
    if memory.origin == MemoryOrigin::Rejected {
        return Err(args.bad("that memory is already rejected"));
    }
    let saved = ctx.vault.set_memory_origin(id, MemoryOrigin::Rejected)?;
    log(
        ctx,
        args,
        format!("Struck out: {}", snippet(&saved.text)),
        vec![Before::Memory(Box::new(memory))],
        Vec::new(),
    )?;
    done("rejected", "memory", &saved.text, id.to_string())
}

fn run_confirm_memory(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    if ctx.unattended {
        return Err(Error::Invalid(
            "confirming a memory is the person's own act, not something an unattended \
             run can do on their behalf \u{2014} an overnight dream says a memory still \
             holds through its own \"Confirmed memories:\" note instead"
                .into(),
        ));
    }
    let id: MemoryId = args.id("memory_id", "memory")?;
    let existing = ctx.vault.memories()?;
    let memory = existing
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))?;
    check_confirmable(memory)?;
    let confirmed = ctx.vault.set_memory_origin(id, MemoryOrigin::Confirmed)?;
    done("confirmed", "memory", &confirmed.text, confirmed.id.to_string())
}

/// Refuse to confirm anything but an inferred memory: once a memory was
/// already told outright, already confirmed, or already struck out, there
/// is nothing left to agree to. Pulled out of [`run_confirm_memory`] so the
/// rule can be tested without a vault behind it.
fn check_confirmable(memory: &Memory) -> Result<()> {
    let state = match memory.origin {
        MemoryOrigin::Inferred => return Ok(()),
        MemoryOrigin::Told => "already told outright",
        MemoryOrigin::Confirmed => "already confirmed",
        MemoryOrigin::Rejected => "already rejected",
    };
    Err(Error::Invalid(format!("only an inferred memory can be confirmed; this one is {state}")))
}

fn run_forget(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id: MemoryId = args.id("memory_id", "memory")?;
    let existing = ctx.vault.memories()?;
    let memory = existing
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))?;
    let text = memory.text.clone();
    ctx.vault.delete_memory(id)?;
    done("forgotten", "memory", &text, id.to_string())
}

fn build_forget(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    let id: MemoryId = args.id("memory_id", "memory")?;
    let existing = ctx.vault.memories()?;
    let memory = existing
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| Error::Invalid(format!("no memory with id {id}")))?;
    Ok(Built {
        payload: Payload::Delete { kind: ProposalKind::Memory, id: id.to_string() },
        caption: format!("Forget: {}", memory.text),
        about: Some(About { kind: AboutKind::Memory, id: id.to_string() }),
    })
}

fn run_update_profile(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    if ctx.unattended {
        return Err(Error::Invalid(
            "updating the profile is the person's own business; nothing unattended \
             may change who the vault belongs to"
                .into(),
        ));
    }
    let mut profile = ctx.vault.profile()?;
    apply_profile_args(args, &mut profile)?;
    ctx.vault.save_profile(&profile)?;
    let saved = ctx.vault.profile()?;
    let name = saved.name();
    Ok(json!({
        "ok": true,
        "action": "updated",
        "kind": "profile",
        "name": if name.is_empty() { "the profile".to_string() } else { name },
    }))
}

/// Apply whatever fields `update_profile` was given to `profile`, leaving
/// everything else exactly as it was. Pulled out of `run_update_profile` so
/// this can be tested without a vault behind it --
/// [`Vault::save_profile`](crate::vault::Vault::save_profile) is what makes
/// the result stick and checks [`Profile::validate`], neither of which this
/// touches.
fn apply_profile_args(args: &Args<'_>, profile: &mut Profile) -> Result<()> {
    if let Some(v) = args.opt_str("first_name") {
        profile.first_name = v.to_string();
    }
    if let Some(v) = args.opt_str("last_name") {
        profile.last_name = v.to_string();
    }
    if let Some(v) = args.opt_str("gender") {
        profile.gender = v.to_string();
    }
    if let Some(v) = args.opt_str("location") {
        profile.location = v.to_string();
    }
    if let Some(v) = args.opt_str("about") {
        profile.about = v.to_string();
    }
    if let Some(d) = args.opt_date("born")? {
        profile.born = Some(d);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // ---- confirm_memory ---------------------------------------------------

    #[test]
    fn only_an_inferred_memory_can_be_confirmed() {
        let mut m = Memory::inferred("Plans the week on Sunday evening", date(2026, 9, 1));
        assert!(check_confirmable(&m).is_ok(), "an inferred memory is exactly what this is for");

        m.origin = MemoryOrigin::Told;
        let err = check_confirmable(&m).unwrap_err().to_string();
        assert!(err.contains("already told outright"), "got {err}");

        m.origin = MemoryOrigin::Confirmed;
        let err = check_confirmable(&m).unwrap_err().to_string();
        assert!(err.contains("already confirmed"), "got {err}");

        m.origin = MemoryOrigin::Rejected;
        let err = check_confirmable(&m).unwrap_err().to_string();
        assert!(err.contains("already rejected"), "got {err}");
    }

    #[test]
    fn confirming_a_memory_is_refused_while_unattended() {
        let dir = tempfile::tempdir().unwrap();
        let v = crate::vault::Vault::create(
            dir.path(),
            crate::vault::VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                password: None,
                ..Default::default()
            },
            crate::testing::registry(),
        )
        .unwrap();
        let ctx = ToolContext::new(&v, date(2026, 9, 16), "UTC").with_unattended(true);
        let value = json!({ "memory_id": crate::id::MemoryId::new().to_string() });
        let err = run_confirm_memory(&ctx, &Args::new("confirm_memory", &value))
            .expect_err("nobody is there to agree on the person's behalf");
        assert!(err.to_string().contains("person's own act"), "got {err}");
    }

    // ---- update_profile -----------------------------------------------------

    #[test]
    fn only_the_fields_given_to_update_profile_change() {
        let mut p = Profile {
            first_name: "Sam".into(),
            last_name: "Weatherby".into(),
            location: "Lisbon".into(),
            ..Profile::default()
        };
        let value = json!({ "location": "Denver" });
        apply_profile_args(&Args::new("update_profile", &value), &mut p).unwrap();
        assert_eq!(p.location, "Denver");
        assert_eq!(p.first_name, "Sam", "a field left out keeps its value");
        assert_eq!(p.last_name, "Weatherby");
    }

    #[test]
    fn a_birthday_is_parsed_and_a_bad_one_is_refused_with_advice() {
        let mut p = Profile::default();
        let value = json!({ "born": "1985-03-14" });
        apply_profile_args(&Args::new("update_profile", &value), &mut p).unwrap();
        assert_eq!(p.born, Some(date(1985, 3, 14)));

        let value = json!({ "born": "a while back" });
        let err = apply_profile_args(&Args::new("update_profile", &value), &mut p)
            .unwrap_err()
            .to_string();
        assert!(err.contains("calendar date"), "should show the expected format: {err}");
    }

    #[test]
    fn updating_the_profile_is_refused_while_unattended() {
        let dir = tempfile::tempdir().unwrap();
        let v = crate::vault::Vault::create(
            dir.path(),
            crate::vault::VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                password: None,
                ..Default::default()
            },
            crate::testing::registry(),
        )
        .unwrap();
        let ctx = ToolContext::new(&v, date(2026, 9, 16), "UTC").with_unattended(true);
        let value = json!({ "location": "Denver" });
        let err = run_update_profile(&ctx, &Args::new("update_profile", &value))
            .expect_err("nobody is there to speak for the vault's owner");
        assert!(err.to_string().contains("person's own business"), "got {err}");
    }
}
