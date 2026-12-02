//! The assistant's tools for giving feedback -- see
//! [`crate::agent::growth`] and `docs/plans/growth.md`: what it has offered
//! and what came of it (`feedback_record`), offering one note
//! (`offer_feedback`), looking back on one (`settle_feedback`), what the
//! person is working on (`set_growth_focus`), the week's theme
//! (`set_week_theme`) and the month looked back on (`write_month_review`).
//!
//! The rules -- how often, which sources, dropped themes, lengths -- live in
//! [`crate::agent::growth`]; these only translate a call into them and hand
//! the rules' own refusals back to the model as they are written.

use jiff::civil::{Date, Weekday};
use serde_json::{Value, json};

use super::{Args, Domain, Hears, Keeps, Tool, ToolContext, number, one_of, schema, text};
use crate::agent::growth::{
    GrowthAbout, GrowthSource, GrowthVerdict, MAX_CHECK_DAYS, MIN_CHECK_DAYS, NoteDraft,
};
use crate::agent::proactive::owner_day;
use crate::error::Result;
use crate::id::NoteId;

const VERDICTS: &[&str] = &["helped", "not_helpful", "still_trying"];
const FOCUS_ACTIONS: &[&str] = &["add", "remove"];
const SOURCES: &[&str] = &[
    "mail",
    "meetings",
    "reading",
    "people",
    "habits",
    "time",
    "journal",
    "health",
    "writing",
    "planning",
    "follow_through",
    "focus",
    "life",
];

/// What the assistant's reads of its own outreach and feedback are written
/// from: its notes on mail, meetings, journal entries, health and the
/// calendar, as well as its own words. A caller withheld any of these is not
/// offered them -- see [`Tool::draws_from`].
pub(super) const OUTREACH_SOURCES: &[Domain] = &[
    Domain::Agent,
    Domain::Mail,
    Domain::Meetings,
    Domain::Journals,
    Domain::Health,
    Domain::Calendars,
];

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::Saved),
        draws_from: super::growth::OUTREACH_SOURCES,
        ..tool!(
            "feedback_record",
            Read,
            Agent,
            schema(vec![("days", number("Days back, 1 to 90. Defaults to 30."))], &[]),
            "Everything about the feedback you have given: what they are working on, how often \
             they allow it and which sources you may draw from, whether you may offer one today \
             (and if not, why), the themes dropped because they were turned down, today's note, \
             the ones being tried and any whose look back is due, the notes of the last days \
             newest first with their evidence, what came of them and how they were answered, \
             this week's theme and the last monthly review. The writing review, planning, \
             follow-through and focus figures are not in this record: they are in the Feedback \
             section of the digest. Read it before you offer a note or \
             settle one: it is how you avoid repeating yourself, and how you see what helped.",
            run_feedback_record
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "offer_feedback",
            Write,
            Agent,
            schema(
                vec![
                    (
                        "source",
                        one_of(
                            "What it was drawn from. writing is the nightly writing review; planning, \
                             follow_through and focus are those sections of the digest.",
                            SOURCES
                        )
                    ),
                    (
                        "theme",
                        text(
                            "The theme in a few words, 'concise replies'. The same theme is the same words each time."
                        )
                    ),
                    (
                        "observation",
                        text(
                            "The evidence, plainly: what you saw, with the numbers or the \
                             examples. At most 500 characters."
                        )
                    ),
                    (
                        "suggestion",
                        text(
                            "One small thing to try, asked rather than told, 'Try three lines in \
                             your next reply'. At most 300 characters."
                        )
                    ),
                    (
                        "about_email",
                        text("The person it is about, when it is: their email address.")
                    ),
                    ("about_name", text("Their name, with about_email.")),
                    (
                        "about_meeting",
                        text("The meeting it is about, when it is: the id of the meeting's note.")
                    ),
                    (
                        "about_story_key",
                        text("The story or episode it is about: its key in the Feed.")
                    ),
                    ("about_story_title", text("Its title, with about_story_key.")),
                    (
                        "focus",
                        text(
                            "The id of one of the things they are working on (from \
                             feedback_record), when this serves it."
                        )
                    ),
                    (
                        "check_days",
                        number(
                            "Days after they try it to look back on it, 2 to 21. Defaults to 7."
                        )
                    ),
                    (
                        "send_check",
                        text(
                            "For a note about how they write: a check before sending that would \
                             hold them to it, as a statement a message should meet -- 'The ask is \
                             in the first two lines'. Offered as one tap that adds it to their \
                             mail's checks before sending. At most 200 characters."
                        )
                    ),
                ],
                &["source", "theme", "observation", "suggestion"]
            ),
            "Offer one piece of feedback: the evidence first, then one small thing to try. It \
             shows on their Home as 'One thing to try', in the brief, and -- when you say what \
             it is about -- beside a reply to that person, on a brief for a meeting with them, \
             or on the meeting's own note. For a note about how they write, send_check can offer a \
             check before sending. At most one a day, and most days none: read \
             feedback_record first, say nothing when there is nothing worth their time, and \
             never repeat a theme they have turned down. Observe what they did, never what \
             they are; no grades, no comparisons, no scolding; nothing from the journal or \
             health unless they have allowed it. Give at most one 'about' (a person, a meeting \
             or a story). Their own words are never quoted back as leverage.",
            run_offer_feedback
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "settle_feedback",
            Write,
            Agent,
            schema(
                vec![
                    ("id", text("The note's id, from feedback_record.")),
                    (
                        "verdict",
                        one_of(
                            "helped: it stuck, the evidence shows it. not_helpful: it did not take \
                             or did not help. still_trying: too early; look again later.",
                            VERDICTS
                        )
                    ),
                    (
                        "outcome",
                        text(
                            "What the evidence since shows, in a sentence or two. At most 400 \
                             characters."
                        )
                    ),
                ],
                &["id", "verdict", "outcome"]
            ),
            "Look back on a note they have been trying, once its look back is due: read what \
             happened since in their mail, meetings or habits, then say what you found. It is \
             shown to them as what came of it. A note they settled themselves is left as they \
             left it. Be honest when it did not help; never claim a result the evidence does \
             not show.",
            run_settle_feedback
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_growth_focus",
            Write,
            Agent,
            schema(
                vec![
                    ("action", one_of("add one, or remove one.", FOCUS_ACTIONS)),
                    ("text", text("What they are working on, in their words (for add).")),
                    ("id", text("The id of the one to remove, from feedback_record.")),
                ],
                &["action"]
            ),
            "Record something the person says they are working on -- 'getting my replies \
             shorter', 'listening more in meetings' -- in their own words, or remove one they \
             say they are done with. Use it only when they tell you so in this conversation, \
             never to write down what you think they should work on. Up to five at a time. \
             Returns what they are working on now.",
            run_set_growth_focus
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_week_theme",
            Write,
            Agent,
            schema(
                vec![
                    (
                        "text",
                        text(
                            "The one theme for this week, a short phrase. At most 200 characters."
                        )
                    ),
                    (
                        "why",
                        text(
                            "Why this one, from the evidence, in a sentence or two. At most 400 characters."
                        )
                    ),
                ],
                &["text", "why"]
            ),
            "Choose the one theme for the week ahead -- the thing worth their attention among \
             everything you have noticed -- and say why. It replaces any earlier theme and is \
             shown in their weekly brief and About you. The week begins on Monday.",
            run_set_week_theme
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "write_month_review",
            Write,
            Agent,
            schema(
                vec![
                    (
                        "markdown",
                        text(
                            "The review in Markdown, short: what you offered, what they tried, \
                             what helped and what changed. At most 3,000 characters."
                        )
                    ),
                    (
                        "month",
                        text(
                            "The month it reviews, YYYY-MM. Defaults to the month before this one."
                        )
                    ),
                ],
                &["markdown"]
            ),
            "Write the review of a month's feedback: what you offered, what they tried, what \
             helped and what did not, and what changed for them. Plain and kind, with the \
             evidence; no scores. It is shown in About you and replaces the last review.",
            run_write_month_review
        )
    },
];

/// The owner's day, which turns over at four in the morning.
fn today(ctx: &ToolContext<'_>) -> Date {
    owner_day(ctx.now().timestamp(), &ctx.zone())
}

// ---- feedback_record ----------------------------------------------------------

fn run_feedback_record(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let days = args.opt_u32("days").unwrap_or(30).clamp(1, 90) as i32;
    let today = today(ctx);
    let settings = ctx.vault.agent_settings()?.growth;
    let book = ctx.vault.assistant_book()?;
    let g = &book.growth;
    let may = g.may_offer(&settings, today);
    let names = |allowed: bool| -> Vec<&'static str> {
        GrowthSource::ALL
            .into_iter()
            .filter(|s| settings.sources.allows(*s) == allowed)
            .map(GrowthSource::as_str)
            .collect()
    };
    let notes = |v: Vec<&crate::agent::growth::GrowthNote>| -> Vec<Value> {
        v.into_iter().map(note_json).collect()
    };
    Ok(json!({
        "today": today.to_string(),
        "focus": g.focus.iter().map(|f| json!({
            "id": f.id, "text": f.text, "setOn": f.set_on.to_string(),
        })).collect::<Vec<_>>(),
        "cadence": settings.cadence,
        "sourcesAllowed": names(true),
        "sourcesNotAllowed": names(false),
        "mayOfferToday": match may {
            Ok(()) => json!({ "ok": true }),
            Err(why) => json!({ "ok": false, "why": why }),
        },
        "droppedThemes": g.dropped_themes(today),
        "current": g.current(today).map(note_json),
        "dueLookBacks": notes(g.due(today)),
        "beingTried": notes(g.trying()),
        "recent": notes(g.recent(today, days)),
        "weekTheme": g.week_theme(today, Weekday::Monday),
        "latestReview": g.review,
    }))
}

fn note_json(n: &crate::agent::growth::GrowthNote) -> Value {
    json!({
        "id": n.id,
        "day": n.day.to_string(),
        "source": n.source.as_str(),
        "theme": n.theme,
        "observation": n.observation,
        "suggestion": n.suggestion,
        "about": n.about,
        "focus": n.focus,
        "status": n.status,
        "checkOn": n.check_on.map(|d| d.to_string()),
        "outcome": n.outcome,
    })
}

// ---- offer_feedback -----------------------------------------------------------

fn run_offer_feedback(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let source_word = args.str("source")?;
    let source = GrowthSource::parse(source_word).ok_or_else(|| {
        args.bad(format!("`source` must be one of {}, got {source_word:?}", SOURCES.join(", ")))
    })?;
    let forms = [
        args.opt_str("about_email").is_some(),
        args.opt_str("about_meeting").is_some(),
        args.opt_str("about_story_key").is_some(),
    ];
    if forms.iter().filter(|f| **f).count() > 1 {
        return Err(args.bad("say what it is about once: a person, a meeting or a story"));
    }
    let about = if let Some(email) = args.opt_str("about_email") {
        Some(GrowthAbout::Person {
            email: email.trim().to_lowercase(),
            name: args.opt_str("about_name").map(|n| n.trim().to_string()),
        })
    } else if args.opt_str("about_meeting").is_some() {
        let note_id: NoteId = args.id("about_meeting", "note")?;
        let note = ctx.vault.note(note_id).map_err(|_| {
            args.bad("`about_meeting` is not a note that exists; use the id of the meeting's note")
        })?;
        Some(GrowthAbout::Meeting { note_id, title: note.title })
    } else {
        args.opt_str("about_story_key").map(|key| GrowthAbout::Story {
            key: key.trim().to_string(),
            title: args.opt_str("about_story_title").unwrap_or(key).trim().to_string(),
        })
    };
    let check_days = args.opt_f64("check_days").map(|d| d.round().clamp(-1.0e6, 1.0e6) as i32);
    if let Some(d) = check_days
        && !(MIN_CHECK_DAYS..=MAX_CHECK_DAYS).contains(&d)
    {
        return Err(
            args.bad(format!("`check_days` must be {MIN_CHECK_DAYS} to {MAX_CHECK_DAYS}, got {d}"))
        );
    }
    let draft = NoteDraft {
        source,
        theme: args.str("theme")?.trim().to_string(),
        observation: args.str("observation")?.trim().to_string(),
        suggestion: args.str("suggestion")?.trim().to_string(),
        about,
        focus: args.opt_str("focus").map(|f| f.trim().to_string()),
        check_days,
        send_check: args.opt_str("send_check").map(|c| c.trim().to_string()),
    };
    let settings = ctx.vault.agent_settings()?.growth;
    let now = ctx.now().timestamp();
    let today = today(ctx);
    let (_, note) =
        ctx.vault.update_assistant_book(|b| b.growth.offer(draft, &settings, today, now))?;
    Ok(json!({
        "ok": true,
        "action": "offered",
        "kind": "feedback",
        "note": note_json(&note),
    }))
}

// ---- settle_feedback ----------------------------------------------------------

fn run_settle_feedback(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id = args.str("id")?;
    let verdict = args
        .opt_enum::<String>("verdict", VERDICTS)?
        .map(|v| match v.as_str() {
            "helped" => GrowthVerdict::Helped,
            "not_helpful" => GrowthVerdict::NotHelpful,
            _ => GrowthVerdict::StillTrying,
        })
        .ok_or_else(|| args.bad("`verdict` is required: helped, not_helpful or still_trying"))?;
    let outcome = args.str("outcome")?;
    let now = ctx.now().timestamp();
    let today = today(ctx);
    let (_, note) =
        ctx.vault.update_assistant_book(|b| b.growth.settle(id, verdict, outcome, today, now))?;
    Ok(json!({
        "ok": true,
        "action": "settled",
        "kind": "feedback",
        "note": note_json(&note),
    }))
}

// ---- set_growth_focus ---------------------------------------------------------

fn run_set_growth_focus(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    // Only what the person has just said: a run on its own, or one reading a
    // stranger's page, must not put words in their mouth.
    if ctx.unattended || ctx.follow_up {
        return Err(args.bad(
            "this is only for what the person has just told you themselves. A run on your own \
             cannot set it: ask them in your next message, and they can say it then.",
        ));
    }
    let action = args
        .opt_enum::<String>("action", FOCUS_ACTIONS)?
        .ok_or_else(|| args.bad("`action` is required: add or remove"))?;
    let today = today(ctx);
    let (book, kept) = ctx.vault.update_assistant_book(|b| match action.as_str() {
        "add" => {
            let text = args.str("text")?;
            b.growth.add_focus(text, today).map(|_| true)
        }
        _ => Ok(b.growth.remove_focus(args.str("id")?)),
    })?;
    if !kept {
        return Err(args.bad("there is no such focus; read feedback_record for their ids"));
    }
    Ok(json!({
        "ok": true,
        "action": if action == "add" { "added" } else { "removed" },
        "kind": "focus",
        "focus": book.growth.focus,
    }))
}

// ---- set_week_theme -----------------------------------------------------------

fn run_set_week_theme(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let (text, why) = (args.str("text")?, args.str("why")?);
    let now = ctx.now().timestamp();
    let today = today(ctx);
    let (_, theme) = ctx
        .vault
        .update_assistant_book(|b| b.growth.set_week(text, why, today, Weekday::Monday, now))?;
    Ok(json!({ "ok": true, "action": "set", "kind": "week theme", "theme": theme }))
}

// ---- write_month_review -------------------------------------------------------

fn run_write_month_review(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let markdown = args.str("markdown")?;
    let today = today(ctx);
    let month = match args.opt_str("month") {
        Some(m) => format!("{}-01", m.trim())
            .parse::<Date>()
            .map_err(|_| args.bad(format!("`month` must be YYYY-MM, got {m:?}")))?,
        // The monthly dream runs on the 1st, looking back on the month before.
        None => today
            .first_of_month()
            .yesterday()
            .map_err(|_| args.bad("no month before this one"))?
            .first_of_month(),
    };
    let now = ctx.now().timestamp();
    let (_, review) =
        ctx.vault.update_assistant_book(|b| b.growth.set_review(markdown, month, now))?;
    Ok(json!({ "ok": true, "action": "wrote", "kind": "review", "review": review }))
}
