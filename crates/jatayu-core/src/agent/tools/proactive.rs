//! The assistant's own tools -- see [`crate::agent::proactive`] and
//! `docs/plans/behaviour-change.md`: keeping the picture, the person's
//! priorities, when to look next, what came of its contacts, how each habit
//! is going, Karma, what is stuck, and preparing stuck work.
//!
//! Tools that need the service -- what the assistant senses right now, and
//! reaching the person -- are declared in `jatayu_service::agent::own_tools`.

use std::collections::HashMap;

use jiff::civil::{Date, Weekday};
use jiff::{Span, Timestamp};
use serde_json::{Value, json};

use super::trackers::is_out_of_reach;
use super::{Args, Domain, Hears, Keeps, Tool, ToolContext, day, number, one_of, schema, text};
use crate::agent::ASSISTANT_NAME;
use crate::agent::proactive::{
    Horizon, MAX_PAUSE_WHY_CHARS, MAX_PICTURE_CHARS, MAX_PRIORITY_CHARS, MAX_WAKE_REASON_CHARS,
    NextWake, Pause, reply_rates, validate_pauses,
};
use crate::error::{Error, Result};
use crate::habit::habit_stats;
use crate::id::TaskId;
use crate::karma::Rank;
use crate::store::tasks::TaskQuery;
use crate::store::trackers::{ReadingQuery, TrackerDay};
use crate::task::{Task, TaskStatus};
use crate::tracker::Tracker;

const HORIZONS: &[&str] = &["month", "week", "day"];
/// How far back a habit's days are read: enough for a true best streak.
const HABIT_HISTORY_DAYS: i64 = 120;
/// The most a prepared set of steps may run to, in characters.
const MAX_STEPS_CHARS: usize = 2_000;

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "write_picture",
            Write,
            Agent,
            schema(
                vec![(
                    "markdown",
                    text(
                        "The whole picture, in Markdown. It replaces the last one, so keep what \
                         is still true."
                    )
                )],
                &["markdown"]
            ),
            "Write your own standing notes on this person's life -- the picture. What is true \
             now, what matters to them, the efforts under way, guesses you have not yet \
             checked, what you want to ask them, and the plan for tomorrow. You read it back \
             at the start of every pass, so write it for yourself: plain, dated where a date \
             matters, and short enough to stay true. It rewrites the whole note each time, so \
             begin from what you were given and change it rather than starting empty.",
            run_write_picture
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_priority",
            Write,
            Agent,
            schema(
                vec![
                    ("horizon", one_of("Which one: this month, this week or today.", HORIZONS)),
                    (
                        "text",
                        text(
                            "What matters, in their words. Leave it empty to clear it -- when they \
                             say it no longer applies."
                        )
                    ),
                ],
                &["horizon"]
            ),
            "Record what the person says matters this month, this week or today, in their own \
             words. Use it only when they tell you -- 'this month it is the launch', 'today I \
             just need to get the taxes done' -- never to write down what you think should \
             matter. It is read into every conversation after it, and when it goes stale you \
             will be told so and should ask again. Returns all three as they read now.",
            run_set_priority
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_next_wake",
            Write,
            Agent,
            schema(
                vec![
                    (
                        "minutes",
                        number("Minutes from now, 5 to 1440. Give this or `at`, not both.")
                    ),
                    (
                        "at",
                        text(
                            "A time of day like 14:40 -- today, or tomorrow if that has passed -- \
                             or a full date and time like 2026-09-09T09:00:00-07:00."
                        )
                    ),
                    (
                        "reason",
                        text(
                            "Why then, in a sentence: 'when his 2pm ends', 'at 9:40 if he still \
                             has not answered'."
                        )
                    ),
                ],
                &["reason"]
            ),
            "Say when you mean to look in on them next, and why -- 'when his 2pm ends', 'at \
             9:40 if he still hasn't answered'. Replaces the last time you set. It is a \
             promise to yourself, not to them: nothing is sent when it comes, you wake and \
             decide. Give minutes from now, or a clock time.",
            run_set_next_wake
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "add_pause",
            Write,
            Agent,
            schema(
                vec![
                    ("from", day("First day of the pause.")),
                    ("to", day("Last day of the pause, inclusive.")),
                    ("why", text("Sick, travelling, on holiday -- in a few words.")),
                ],
                &["from", "to"]
            ),
            "Record that the person is away from their habits -- sick, travelling, on \
             holiday -- when they tell you so. Habits are not expected on those days: they \
             drop out of streaks and consistency, and you leave them be. Work the dates out \
             from today's date yourself.",
            run_add_pause
        )
    },
    Tool {
        hears: Some(Hears::Saved),
        draws_from: super::growth::OUTREACH_SOURCES,
        ..tool!(
            "outreach_record",
            Read,
            Agent,
            schema(vec![("days", number("How many days back, 1 to 14. Defaults to 3."))], &[]),
            "What you have said to this person lately, why, and what came of it: each contact \
             with its time, where it went, the words, why you chose that moment, and whether \
             it was answered, with their answer; how often each channel is answered over the \
             last two weeks; and when you meant to look next. Read it before you reach out, so \
             you do not repeat yourself or lean on a channel that is going unanswered.",
            run_outreach_record
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "habit_stats",
            Read,
            Trackers,
            schema(
                vec![(
                    "tracker_id",
                    text("From list_trackers. Leave out to read every habit that has a target.")
                )],
                &[]
            ),
            "How each habit is going, counted the way the person sees it in the app: kept on \
             how many of the last 14 days (or 8 weeks for a weekly one), the streak with the \
             shields that protect it, the best run, how many times they came back after a \
             miss, and when it was last kept. Days inside a pause count for nothing either way. \
             Use these numbers when you say how something is going -- 'kept 9 of the last 14' \
             -- rather than a feeling.",
            run_habit_stats
        )
    },
    Tool {
        hears: Some(Hears::Own),
        draws_from: &[Domain::Agent],
        ..tool!(
            "read_karma",
            Read,
            Agent,
            schema(vec![("days", number("Days back, 1 to 90. Defaults to 14."))], &[]),
            "Their Karma: the total, today, this week, where they stand (the rank, the next, \
             and how far it is), the Siddhis they have earned, and each day's net over the \
             window. Karma is earned by real things -- habits kept, tasks finished, writing -- \
             and lost by slips. Quote it only with the numbers; never to scold.",
            run_read_karma
        )
    },
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "stuck_tasks",
            Read,
            Tasks,
            schema(vec![("limit", number("Most to return, 1 to 20. Defaults to 8."))], &[]),
            "Their open tasks that are stuck, worst first: how many times the due date has \
             been put back (the strongest sign), how many days overdue, and how long it has \
             sat untouched, with the estimate, what it is filed under and the start of its \
             notes. Use it to find the one thing worth a conversation or a smaller first \
             step -- not a list to read out.",
            run_stuck_tasks
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "prepare_task",
            Write,
            Tasks,
            schema(
                vec![
                    ("task_id", text("From stuck_tasks or list_tasks.")),
                    (
                        "steps",
                        text(
                            "The steps in Markdown, short and concrete, the first one small enough \
                             to start in two minutes. At most 2,000 characters."
                        )
                    ),
                    ("minutes", number("About how long it takes, once started.")),
                ],
                &["task_id", "steps"]
            ),
            "When you have worked out how something they keep putting off is actually done, \
             write it onto the task so it is easy to start: the steps are added to the task's \
             notes under a line saying you prepared them (nothing already there is removed), \
             and the estimate is set if it had none. Do the thinking first -- find the phone \
             number, the form, the first command -- so the steps are things to do, not things \
             to find out.",
            run_prepare_task
        )
    },
];

// ---- local time ---------------------------------------------------------------

fn local(ctx: &ToolContext<'_>, at: Timestamp) -> String {
    at.to_zoned(ctx.zone()).strftime("%Y-%m-%d %H:%M").to_string()
}

/// A moment the way a person says it: "Tuesday 9 September, 14:40".
fn in_words(ctx: &ToolContext<'_>, at: Timestamp) -> String {
    at.to_zoned(ctx.zone()).strftime("%A %-d %B, %H:%M").to_string()
}

fn too_long(args: &Args<'_>, what: &str, chars: usize, max: usize) -> Error {
    args.bad(format!("{what} is {chars} characters; the most is {max}. Make it shorter."))
}

/// What a tool the person alone may use says when a run nobody asked for tries
/// it: their priorities and pauses are theirs to state, and a model reading a
/// stranger's page, or running on its own, must not put words in their mouth.
fn only_the_person(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<()> {
    if ctx.unattended || ctx.follow_up {
        return Err(args.bad(
            "this is only for what the person has just told you themselves. A run on your own \
             cannot set it: ask them in your next message, and they can say it then.",
        ));
    }
    Ok(())
}

// ---- write_picture ------------------------------------------------------------

fn run_write_picture(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let markdown = args.str("markdown")?;
    let chars = markdown.chars().count();
    if chars > MAX_PICTURE_CHARS {
        return Err(too_long(args, "the picture", chars, MAX_PICTURE_CHARS));
    }
    let note = ctx.vault.write_picture(markdown)?;
    Ok(json!({
        "ok": true,
        "action": "wrote",
        "kind": "note",
        "name": note.title,
        "id": note.id.to_string(),
        "chars": chars,
    }))
}

// ---- set_priority -------------------------------------------------------------

fn run_set_priority(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    only_the_person(ctx, args)?;
    let horizon: Horizon = args
        .opt_enum("horizon", HORIZONS)?
        .ok_or_else(|| args.bad("`horizon` is required: month, week or day"))?;
    let words = args.opt_str("text").map(str::trim).unwrap_or_default();
    let chars = words.chars().count();
    if chars > MAX_PRIORITY_CHARS {
        return Err(too_long(args, "a priority", chars, MAX_PRIORITY_CHARS));
    }
    let now = ctx.now().timestamp();
    // The owner's day, which turns over at four in the morning, as every
    // day the assistant reckons is: "today's" said at half past midnight is the
    // day still being lived.
    let today = crate::agent::proactive::owner_day(now, &ctx.zone());
    let (book, ()) =
        ctx.vault.update_assistant_book(|b| b.priorities.set(horizon, words, today, now))?;
    let current = book.priorities.current(today, Weekday::Monday);
    Ok(json!({
        "ok": true,
        "action": if words.is_empty() { "cleared" } else { "set" },
        "kind": "priority",
        "horizon": format!("{horizon:?}").to_lowercase(),
        "priorities": current,
    }))
}

// ---- set_next_wake ------------------------------------------------------------

/// The moment `at` names: a clock time today (tomorrow once it has passed) or
/// a full RFC 3339 time.
fn wake_from_at(ctx: &ToolContext<'_>, args: &Args<'_>, raw: &str) -> Result<Timestamp> {
    let raw = raw.trim();
    let now = ctx.now();
    // "9:40" as well as "09:40": the parser wants two digits for the hour.
    let padded = match raw.split_once(':') {
        Some((h, rest)) if h.len() == 1 && h.chars().all(|c| c.is_ascii_digit()) => {
            format!("0{h}:{rest}")
        }
        _ => raw.to_string(),
    };
    let clock = padded
        .parse::<jiff::civil::Time>()
        .or_else(|_| format!("{padded}:00").parse::<jiff::civil::Time>());
    if let Ok(time) = clock {
        let zone = ctx.zone();
        let mut date = now.date();
        for _ in 0..2 {
            let at = zone
                .to_ambiguous_zoned(date.to_datetime(time))
                .later()
                .map_err(|e| args.bad(format!("{date} {time} does not exist in {}: {e}", ctx.tz)))?
                .timestamp();
            if at > now.timestamp() {
                return Ok(at);
            }
            date = date.tomorrow().map_err(|e| args.bad(e))?;
        }
        return Err(args.bad(format!("could not find a future {time}")));
    }
    raw.parse::<Timestamp>().map_err(|_| {
        args.bad(format!(
            "`at` must be a time like 14:40 or a full time like 2026-09-09T09:00:00-07:00, \
             got {raw:?}"
        ))
    })
}

fn run_set_next_wake(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let reason = args.str("reason")?.trim().to_string();
    let chars = reason.chars().count();
    if chars > MAX_WAKE_REASON_CHARS {
        return Err(too_long(args, "the reason", chars, MAX_WAKE_REASON_CHARS));
    }
    let now = ctx.now().timestamp();
    let at = match (args.opt_u32("minutes"), args.opt_str("at")) {
        (Some(_), Some(_)) => return Err(args.bad("give `minutes` or `at`, not both")),
        (None, None) => return Err(args.bad("give `minutes` from now, or `at` a time")),
        (Some(minutes), None) => {
            if !(5..=1440).contains(&minutes) {
                return Err(args.bad(format!(
                    "`minutes` must be between 5 and 1440, got {minutes}. For longer, give `at`."
                )));
            }
            now.checked_add(jiff::SignedDuration::from_mins(i64::from(minutes)))
                .map_err(|e| args.bad(e))?
        }
        (None, Some(raw)) => {
            let at = wake_from_at(ctx, args, raw)?;
            if at <= now {
                return Err(args.bad(format!("{} has already passed", local(ctx, at))));
            }
            if at > now + jiff::SignedDuration::from_hours(72) {
                return Err(args.bad(
                    "that is more than three days away. Look in sooner; you can always set it \
                     again then.",
                ));
            }
            at
        }
    };
    ctx.vault.update_assistant_book(|b| {
        b.next_wake = Some(NextWake { at, reason: reason.clone() });
        Ok(())
    })?;
    Ok(json!({
        "ok": true,
        "action": "set",
        "kind": "next_wake",
        "at": local(ctx, at),
        "when": in_words(ctx, at),
        "reason": reason,
    }))
}

// ---- add_pause ----------------------------------------------------------------

fn run_add_pause(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    only_the_person(ctx, args)?;
    let from = args.date("from")?;
    let to = args.date("to")?;
    if to < from {
        return Err(args.bad("`to` is before `from`"));
    }
    let why = args.opt_str("why").map(str::trim).unwrap_or_default().to_string();
    let chars = why.chars().count();
    if chars > MAX_PAUSE_WHY_CHARS {
        return Err(too_long(args, "`why`", chars, MAX_PAUSE_WHY_CHARS));
    }
    let pause = Pause { from, to, why };
    pause.validate().map_err(|e| args.bad(e))?;
    let (book, ()) = ctx.vault.update_assistant_book(|b| {
        b.pauses.push(pause.clone());
        validate_pauses(&b.pauses)
    })?;
    Ok(json!({
        "ok": true,
        "action": "added",
        "kind": "pause",
        "from": from.to_string(),
        "to": to.to_string(),
        "pauses": book.pauses.iter().map(|p| json!({
            "from": p.from.to_string(),
            "to": p.to.to_string(),
            "why": p.why,
        })).collect::<Vec<_>>(),
    }))
}

// ---- outreach_record -------------------------------------------------------------

/// A serde unit-variant enum as the word it is written as.
fn word<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

fn run_outreach_record(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let days = args.opt_u32("days").unwrap_or(3).clamp(1, 14);
    let book = ctx.vault.assistant_book()?;
    let now = ctx.now().timestamp();
    let since = now - jiff::SignedDuration::from_hours(24 * i64::from(days));
    let fortnight = now - jiff::SignedDuration::from_hours(24 * 14);

    let contacts: Vec<Value> = book
        .contacts
        .iter()
        .filter(|c| c.at >= since)
        .map(|c| {
            let mut row = json!({
                "time": local(ctx, c.at),
                "channel": word(&c.channel),
                "text": c.text,
                "why_now": c.why_now,
                "outcome": word(&c.outcome),
            });
            let m = row.as_object_mut().expect("an object");
            if let Some(about) = &c.about {
                m.insert("about".into(), json!(about));
            }
            if let Some(answer) = &c.answer {
                m.insert("answer".into(), json!(answer));
            }
            row
        })
        .collect();

    Ok(json!({
        "days": days,
        "count": contacts.len(),
        "contacts": contacts,
        "reply_rates": reply_rates(&book.contacts, fortnight)
            .iter()
            .map(|r| json!({ "channel": word(&r.channel), "sent": r.sent, "answered": r.answered }))
            .collect::<Vec<_>>(),
        "next_wake": book.next_wake.as_ref().map(|w| json!({
            "at": local(ctx, w.at),
            "reason": w.reason,
        })),
    }))
}

// ---- habit_stats --------------------------------------------------------------

use crate::habit::streak_target;

fn run_habit_stats(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let named = args.opt_id::<crate::id::TrackerId>("tracker_id", "tracker")?;
    let trackers: Vec<Tracker> = match named {
        Some(id) => {
            let tracker = ctx.vault.tracker(id)?;
            if is_out_of_reach(ctx, &tracker) {
                return Err(Error::NotFound { kind: "tracker", id: id.to_string() });
            }
            vec![tracker]
        }
        None => ctx
            .vault
            .trackers()?
            .into_iter()
            .filter(|t| !t.archived && !t.targets.is_empty() && !is_out_of_reach(ctx, t))
            .collect(),
    };
    if trackers.is_empty() {
        return Ok(json!({ "count": 0, "habits": [], "note": "no habit has a target yet" }));
    }

    let from = ctx.today.checked_sub(Span::new().days(HABIT_HISTORY_DAYS)).unwrap_or(ctx.today);
    let query = ReadingQuery {
        tracker_ids: trackers.iter().map(|t| t.id).collect(),
        ..ReadingQuery::between(from, ctx.today)
    };
    let mut by_tracker: HashMap<_, Vec<TrackerDay>> = HashMap::new();
    for day in ctx.vault.tracker_days(&query)? {
        by_tracker.entry(day.tracker_id).or_default().push(day);
    }
    let book = ctx.vault.assistant_book()?;
    let paused = |date: Date| book.paused_on(date);

    let mut rows = Vec::new();
    for tracker in &trackers {
        let mut row = json!({ "id": tracker.id.to_string(), "name": tracker.name });
        let m = row.as_object_mut().expect("an object");
        let Some(target) = streak_target(tracker) else {
            m.insert("note".into(), json!("it has no target, so there is no streak to read"));
            rows.push(row);
            continue;
        };
        m.insert("target".into(), json!(target.describe(&tracker.unit)));
        let days = by_tracker.remove(&tracker.id).unwrap_or_default();
        match habit_stats(tracker, target, &days, ctx.today, &paused) {
            Some(s) => {
                m.insert("kept".into(), json!(s.kept));
                m.insert("of".into(), json!(s.of));
                m.insert("unit".into(), json!(s.unit));
                m.insert("streak".into(), json!(s.streak));
                m.insert("best".into(), json!(s.best));
                m.insert("shields".into(), json!(s.shields));
                m.insert("returns".into(), json!(s.returns));
                m.insert("kept_now".into(), json!(s.kept_now));
                if let Some(last) = s.last_kept {
                    m.insert("last_kept".into(), json!(last.to_string()));
                }
            }
            None => {
                m.insert("note".into(), json!("there is nothing to count against yet"));
            }
        }
        rows.push(row);
    }
    Ok(json!({ "count": rows.len(), "habits": rows }))
}

// ---- read_karma ---------------------------------------------------------------

fn run_read_karma(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let days = i64::from(args.opt_u32("days").unwrap_or(14).clamp(1, 90));
    let today = ctx.today;
    let back = |n: i64| today.checked_sub(Span::new().days(n)).unwrap_or(today);
    let week_start = back(i64::from(today.weekday().to_monday_zero_offset()));
    let window_start = back(days);
    // Read far enough back to sum this week even for a short window.
    let report = ctx.vault.karma(window_start.min(week_start), today, today)?;

    let week: i64 =
        report.days.iter().filter(|d| d.date >= week_start).map(|d| i64::from(d.net)).sum();
    let standing = report.standing.clone().map(|s| {
        json!({
            "rank": s.rank.name(),
            "since": s.since.map(|d| d.to_string()),
            "next": s.next.map(Rank::name),
            "to_next": s.to_next,
        })
    });
    Ok(json!({
        "total": report.total,
        "today": report.today,
        "this_week": week,
        "since": report.since.to_string(),
        "standing": standing.unwrap_or_else(|| json!({ "rank": Rank::for_total(report.total).name() })),
        "siddhis": report.siddhis.iter().map(|s| json!({
            "title": s.siddhi.title(),
            "on": s.on.to_string(),
            "evidence": s.evidence,
        })).collect::<Vec<_>>(),
        "days": report
            .days
            .iter()
            .filter(|d| d.date >= window_start)
            .map(|d| json!({ "date": d.date.to_string(), "net": d.net }))
            .collect::<Vec<_>>(),
    }))
}

// ---- stuck_tasks --------------------------------------------------------------

/// How stuck an open task is. A task put off again and again is the clearest
/// sign, so each deferral outweighs a long overdue stretch, which outweighs
/// mere age.
fn stuck_score(deferrals: u32, overdue_days: i64, age_days: i64) -> i64 {
    i64::from(deferrals) * 100 + overdue_days.clamp(0, 60) * 3 + age_days.clamp(0, 365) / 7
}

fn days_between(from: Date, to: Date) -> i64 {
    from.until(to).map(|s| i64::from(s.get_days())).unwrap_or(0)
}

fn run_stuck_tasks(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let limit = args.opt_u32("limit").unwrap_or(8).clamp(1, 20) as usize;
    let zone = ctx.zone();
    let query = TaskQuery { limit: Some(2_000), ..TaskQuery::open() };

    let mut scored: Vec<(i64, Task, i64, i64)> = Vec::new();
    for task in ctx.vault.tasks(&query)? {
        // The assistant's own tasks are its to do, and a task not yet
        // startable is not stuck.
        if !task.assignee.is_owner()
            || !task.status.is_open()
            || task.start_date.is_some_and(|d| d > ctx.today)
        {
            continue;
        }
        let overdue = task.due_date.map_or(0, |d| days_between(d, ctx.today).max(0));
        let age = days_between(task.updated_at.to_zoned(zone.clone()).date(), ctx.today).max(0);
        let score = stuck_score(task.deferrals, overdue, age);
        if score > 0 {
            scored.push((score, task, overdue, age));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.created_at.cmp(&b.1.created_at)));
    scored.truncate(limit);

    let mut filed_cache: HashMap<String, Option<String>> = HashMap::new();
    let mut rows = Vec::new();
    for (_, task, overdue, age) in &scored {
        let mut row = json!({
            "id": task.id.to_string(),
            "title": task.title,
            "status": task.status.as_str(),
            "deferrals": task.deferrals,
            "overdue_days": overdue,
            "age_days": age,
        });
        let m = row.as_object_mut().expect("an object");
        if let Some(minutes) = task.estimate_minutes {
            m.insert("estimate_minutes".into(), json!(minutes));
        }
        if let Some(due) = task.due_date {
            m.insert("due_date".into(), json!(due.to_string()));
        }
        if let Some(id) = task.project_id {
            let name = filed_cache
                .entry(format!("project:{id}"))
                .or_insert_with(|| ctx.vault.project(id).ok().map(|p| p.name))
                .clone();
            if let Some(name) = name {
                m.insert("project".into(), json!(name));
            }
        }
        if let Some(purpose) = task.purpose {
            let name = match purpose {
                crate::purpose::Purpose::Goal { id } => ctx.vault.goal(id).ok().map(|g| g.title),
                crate::purpose::Purpose::Area { id } => ctx.vault.area(id).ok().map(|a| a.name),
            };
            if let Some(name) = name {
                m.insert("filed_under".into(), json!(name));
            }
        }
        let notes: String = task.notes.trim().chars().take(200).collect();
        if !notes.is_empty() {
            m.insert("notes".into(), json!(notes));
        }
        super::tasks::mark_origin(&mut row, task);
        rows.push(row);
    }
    Ok(json!({ "count": rows.len(), "tasks": rows }))
}

// ---- prepare_task -------------------------------------------------------------

fn run_prepare_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id: TaskId = args.id("task_id", "task")?;
    let steps = args.str("steps")?.trim();
    let chars = steps.chars().count();
    if chars > MAX_STEPS_CHARS {
        return Err(too_long(args, "`steps`", chars, MAX_STEPS_CHARS));
    }
    let minutes = match args.opt_u32("minutes") {
        Some(m) if !(1..=480).contains(&m) => {
            return Err(args.bad(format!("`minutes` must be between 1 and 480, got {m}")));
        }
        other => other,
    };

    let mut task = ctx.vault.task(id)?;
    if matches!(task.status, TaskStatus::Done | TaskStatus::Cancelled) {
        return Err(args.bad("that task is already closed: there is nothing to prepare"));
    }
    // What an assistant's own task says is what it will do when it comes
    // round, so a turn nobody asked for does not get to write there.
    if !task.assignee.is_owner() {
        return Err(
            args.bad("that task is one of the assistant's own; its notes are not changed here")
        );
    }

    // Signed with the assistant's name, which is always the same one.
    let by = ASSISTANT_NAME;
    let heading = match minutes {
        Some(m) => format!("Prepared by {by} on {}, about {m} minutes:", ctx.today),
        None => format!("Prepared by {by} on {}:", ctx.today),
    };
    let section = format!("{heading}\n\n{steps}");
    task.notes = if task.notes.trim().is_empty() {
        section
    } else {
        format!("{}\n\n{section}", task.notes.trim_end())
    };
    if task.estimate_minutes.is_none() {
        task.estimate_minutes = minutes;
    }
    ctx.vault.save_task(&task)?;
    Ok(json!({
        "ok": true,
        "action": "prepared",
        "kind": "task",
        "name": task.title,
        "id": task.id.to_string(),
        "estimate_minutes": task.estimate_minutes,
    }))
}
