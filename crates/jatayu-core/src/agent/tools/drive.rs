//! Tools for a goal the assistant drives -- see [`crate::purpose::Drive`]
//! and `docs/plans/understanding.md`.
//!
//! Starting or stopping a drive and changing its push are the person's to
//! say, so those two tools are refused in any run nobody is watching. The
//! plan note and the weekly review are the assistant's own work: a dream
//! writes them directly (named in its `Drafting::direct`), each logged as a
//! [`Change`](crate::agent::changes::Change) with the goal -- and the plan --
//! as they were.

use serde_json::{Value, json};

use super::{Args, Hears, Keeps, Tool, ToolContext, flag, log_change, one_of, schema, text};
use crate::agent::changes::{Before, ChangeArea, RecordRef};
use crate::agent::proactive::Push;
use crate::error::{Error, Result};
use crate::id::{GoalId, TrackerId};
use crate::purpose::{
    Drive, DriveStage, Forecast, Goal, GoalReview, MAX_DRIVE_TEXT_CHARS, MAX_PLAN_CHARS,
    MAX_REVIEW_CHARS,
};
use crate::store::purpose::GoalQuery;
use crate::tracker::{MAX_QUESTION_CHARS, Tracker, TrackerSource};

const PUSHES: [&str; 4] = ["gentle", "steady", "firm", "default"];
const STAGES: [&str; 4] = ["kickoff", "under_way", "paused", "finished"];
const FORECASTS: [&str; 3] = ["on_track", "at_risk", "off_track"];

const GOAL_ARG: &str = "A goal's id, or its exact title.";

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "drive_goal",
            Write,
            Purpose,
            schema(
                vec![
                    ("goal", text(GOAL_ARG)),
                    (
                        "on",
                        flag(
                            "True (the default) to start driving it, or to take it up again \
                             after it was finished or paused; false to stop."
                        )
                    ),
                    ("why", text("Why it matters to them, in their own words.")),
                    ("rhythm", text("How they agreed to work on it: the sessions, the check-ins.")),
                    (
                        "push",
                        one_of(
                            "How hard to push on this goal; 'default' follows your own setting.",
                            &PUSHES
                        )
                    ),
                    ("skill", text("The name of the skill that knows this kind of goal.")),
                ],
                &["goal"]
            ),
            "Take on a goal they handed to you ('you drive this'), or let one go. Starting \
             it puts it at kickoff -- no plan yet, so have the kickoff conversation -- or, if \
             it was driven before, back where it was with its plan and reviews kept. Stopping \
             finishes it and keeps everything. Only when they said so in a conversation; a \
             run nobody is watching cannot start or stop one. Give the why, rhythm, push and \
             skill when you already have them, or set them afterwards with set_goal_drive.",
            run_drive_goal
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_goal_drive",
            Write,
            Purpose,
            schema(
                vec![
                    ("goal", text(GOAL_ARG)),
                    ("why", text("Why it matters to them, in their own words.")),
                    ("rhythm", text("How they agreed to work on it: the sessions, the check-ins.")),
                    (
                        "push",
                        one_of(
                            "How hard to push on this goal; 'default' follows your own setting.",
                            &PUSHES
                        )
                    ),
                    ("skill", text("The name of the skill that knows this kind of goal.")),
                    ("stage", one_of("Where the drive is.", &STAGES)),
                ],
                &["goal"]
            ),
            "Change what you know about a goal you drive: their why (in their words), the \
             rhythm you agreed, how hard to push, the skill to follow, or its stage -- \
             under_way once the plan is agreed, paused when they are ill or away, finished \
             when it is reached or let go. Give only what changed. Only in a conversation \
             with them, except that a goal at kickoff with a plan may be moved under way by \
             itself.",
            run_set_goal_drive
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "write_goal_plan",
            Write,
            Purpose,
            schema(
                vec![
                    ("goal", text(GOAL_ARG)),
                    (
                        "markdown",
                        text(
                            "The whole plan, as Markdown: why, the rhythm, the next milestones \
                             with dates, this week, and what to do when it slips. It replaces \
                             the plan that was there, so keep what still holds."
                        )
                    ),
                ],
                &["goal", "markdown"]
            ),
            "Write the plan of a goal you drive: one note, 'Plan: <goal>', filed under the \
             goal, made the first time and rewritten after (never a second one). Read what is \
             there first with goal_progress. A goal at kickoff goes under way once it has a \
             plan. At most 8,000 characters.",
            run_write_goal_plan
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "review_goal",
            Write,
            Purpose,
            schema(
                vec![
                    ("goal", text(GOAL_ARG)),
                    (
                        "forecast",
                        one_of("Will they make it, honestly, against the time left.", &FORECASTS)
                    ),
                    ("summary", text("What the week showed against the plan, with the numbers.")),
                    ("next", text("What changes next week, if anything.")),
                ],
                &["goal", "forecast", "summary"]
            ),
            "Add this week's review to a goal you drive: an honest forecast (on track, at \
             risk, off track), what happened with the numbers, and what changes. A second \
             review on the same day replaces the first. Read goal_progress first. Weekly, \
             not daily.",
            run_review_goal
        )
    },
    Tool {
        hears: Some(Hears::Saved),
        ..tool!(
            "goal_progress",
            Read,
            Purpose,
            schema(vec![("goal", text(GOAL_ARG))], &["goal"]),
            "Where a goal stands, in words: its stage, why and rhythm, each measure filed \
             under it against its targets (with the check-in question where it has one), this \
             week's sessions planned and done with their minutes, its open tasks and those \
             finished this week, the weeks left, the plan itself and the last three reviews. \
             Weeks run Monday to Sunday. Read it before advising on a goal, changing its \
             plan or reviewing it.",
            run_goal_progress
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_check_in",
            Write,
            Trackers,
            schema(
                vec![
                    ("tracker", text("A tracker's id, or its exact name. From list_trackers.")),
                    (
                        "question",
                        text(
                            "What to ask to take a reading, in one line, e.g. 'How present \
                             were you with the kids this week, 1 to 5?'."
                        )
                    ),
                    ("clear", flag("Take the question off instead of setting one.")),
                ],
                &["tracker"]
            ),
            "Give a tracker you record by hand a question to ask, for what nothing measures: \
             the answer is logged with log_reading. Only a tracker whose source is 'manual' -- \
             one worked out from time, tasks, workouts or Health already counts itself. A new \
             one is made with create_tracker, a 'scale' kind and its question.",
            run_set_check_in
        )
    },
];

// ---- finding what is named ---------------------------------------------

/// The goal an argument names: its id, or its title spelled any way in case.
/// A title that fits two goals is refused with both named.
fn find_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Goal> {
    let raw = args.str("goal")?.trim();
    if let Ok(id) = raw.parse::<GoalId>() {
        return ctx.vault.goal(id);
    }
    let wanted = raw.to_lowercase();
    let mut found: Vec<Goal> = ctx
        .vault
        .goals(&GoalQuery::default())?
        .into_iter()
        .filter(|g| g.title.trim().to_lowercase() == wanted)
        .collect();
    match found.len() {
        0 => Err(args.bad(format!(
            "no goal is called {raw:?}. list_goals names them; pass its id or its exact title"
        ))),
        1 => Ok(found.remove(0)),
        _ => Err(args.bad(format!(
            "{} goals are called {raw:?}: {}. Pass the id of the one meant.",
            found.len(),
            found
                .iter()
                .map(|g| format!("{} ({})", g.id, g.status.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// A goal being worked on now: driven, kickoff or under way.
fn live_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Goal> {
    let goal = find_goal(ctx, args)?;
    match &goal.drive {
        Some(d) if d.is_live() => Ok(goal),
        Some(d) => Err(args.bad(format!(
            "\u{201c}{}\u{201d} is {}, not being driven now. Only they can take it up again, \
             with drive_goal in a conversation.",
            goal.title,
            if d.stage == DriveStage::Paused { "paused" } else { "finished" }
        ))),
        None => Err(args.bad(format!(
            "\u{201c}{}\u{201d} is not a goal you drive. Only they can hand it over, with \
             drive_goal in a conversation.",
            goal.title
        ))),
    }
}

/// The start and stop of a drive, and its push, are theirs to say: nothing
/// that runs while they are away may do them.
fn refuse_unwatched(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<()> {
    if ctx.unattended || ctx.drafting.is_some() {
        return Err(args.bad(
            "starting, stopping or changing how a goal is driven is theirs to say, in a \
             conversation. Ask them with reach_owner, or note it for the next conversation.",
        ));
    }
    Ok(())
}

fn push_from(args: &Args<'_>) -> Result<Option<Option<Push>>> {
    Ok(match args.opt_str("push").map(|p| p.trim().to_lowercase()).as_deref() {
        None => None,
        Some("gentle") => Some(Some(Push::Gentle)),
        Some("steady") => Some(Some(Push::Steady)),
        Some("firm") => Some(Some(Push::Firm)),
        Some("default") => Some(None),
        Some(other) => {
            return Err(
                args.bad(format!("`push` must be gentle, steady, firm or default, not {other:?}"))
            );
        }
    })
}

fn stage_from(args: &Args<'_>) -> Result<Option<DriveStage>> {
    Ok(
        match args
            .opt_str("stage")
            .map(|s| s.trim().to_lowercase().replace([' ', '-'], "_"))
            .as_deref()
        {
            None => None,
            Some("kickoff") => Some(DriveStage::Kickoff),
            Some("under_way" | "underway") => Some(DriveStage::UnderWay),
            Some("paused") => Some(DriveStage::Paused),
            Some("finished") => Some(DriveStage::Finished),
            Some(other) => {
                return Err(args.bad(format!(
                    "`stage` must be kickoff, under_way, paused or finished, not {other:?}"
                )));
            }
        },
    )
}

/// The skill a name or id picks out.
fn skill_from(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Option<crate::id::SkillId>> {
    let Some(raw) = args.opt_str("skill").map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let skills = ctx.vault.skills()?;
    let wanted = raw.to_lowercase();
    skills
        .iter()
        .find(|s| s.id.to_string() == raw || s.name.trim().to_lowercase() == wanted)
        .map(|s| Some(s.id))
        .ok_or_else(|| {
            args.bad(format!(
                "no skill is called {raw:?}; they are: {}",
                skills.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
            ))
        })
}

fn limited(args: &Args<'_>, key: &str, text: &str) -> Result<String> {
    let text = text.trim();
    if text.chars().count() > MAX_DRIVE_TEXT_CHARS {
        return Err(args
            .bad(format!("`{key}` is at most {MAX_DRIVE_TEXT_CHARS} characters; say it shorter")));
    }
    Ok(text.to_string())
}

// ---- drive_goal, set_goal_drive ---------------------------------------

/// What `drive_goal` and `set_goal_drive` may set besides the stage.
struct DriveEdits {
    why: Option<String>,
    rhythm: Option<String>,
    push: Option<Option<Push>>,
    skill: Option<crate::id::SkillId>,
}

impl DriveEdits {
    /// Read from the call. `why` here is theirs, the goal's reason -- these
    /// tools are never run unattended, so there is no change log for it to
    /// be mistaken for.
    fn read(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Self> {
        Ok(Self {
            why: args.opt_str("why").map(|w| limited(args, "why", w)).transpose()?,
            rhythm: args.opt_str("rhythm").map(|w| limited(args, "rhythm", w)).transpose()?,
            push: push_from(args)?,
            skill: skill_from(ctx, args)?,
        })
    }

    fn apply(self, d: &mut Drive) {
        if let Some(why) = self.why {
            d.why = why;
        }
        if let Some(rhythm) = self.rhythm {
            d.rhythm = rhythm;
        }
        if let Some(push) = self.push {
            d.push = push;
        }
        if let Some(skill) = self.skill {
            d.skill_id = Some(skill);
        }
    }
}

fn run_drive_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    refuse_unwatched(ctx, args)?;
    let before = find_goal(ctx, args)?;
    let on = args.bool_or("on", true);
    let edits = DriveEdits::read(ctx, args)?;
    let goal = ctx.vault.drive_goal(before.id, on, ctx.today)?;
    let goal = if on {
        ctx.vault.update_drive(goal.id, |d| {
            edits.apply(d);
            Ok(())
        })?
    } else {
        goal
    };
    let stage = goal.drive.as_ref().map_or(DriveStage::Finished, |d| d.stage);
    log_change(
        ctx,
        args,
        ChangeArea::Goal,
        format!(
            "{} driving \u{201c}{}\u{201d}",
            if on { "Started" } else { "Stopped" },
            goal.title
        ),
        vec![Before::Goal(Box::new(before))],
        vec![],
    )?;
    Ok(json!({
        "ok": true,
        "action": if on { "driving" } else { "stopped driving" },
        "kind": "goal",
        "name": goal.title,
        "id": goal.id.to_string(),
        "stage": stage_word(stage),
        "next": if on && stage == DriveStage::Kickoff {
            "No plan yet: have the kickoff conversation, then write_goal_plan."
        } else {
            ""
        },
    }))
}

fn run_set_goal_drive(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let before = find_goal(ctx, args)?;
    let Some(current) = before.drive.clone() else {
        return Err(args.bad(format!(
            "\u{201c}{}\u{201d} is not being driven; drive_goal starts it",
            before.title
        )));
    };
    let stage = stage_from(args)?;
    // The one thing a run nobody watches may do here: move a goal whose plan
    // is written from kickoff to under way, by that alone.
    let only_under_way = stage == Some(DriveStage::UnderWay)
        && current.stage == DriveStage::Kickoff
        && current.plan_note_id.is_some()
        && ["rhythm", "push", "skill"].iter().all(|k| !args.has_key(k));
    if !only_under_way {
        refuse_unwatched(ctx, args)?;
    }
    let edits = if only_under_way && ctx.unattended {
        DriveEdits { why: None, rhythm: None, push: None, skill: None }
    } else {
        DriveEdits::read(ctx, args)?
    };
    if stage.is_none()
        && edits.why.is_none()
        && edits.rhythm.is_none()
        && edits.push.is_none()
        && edits.skill.is_none()
    {
        return Err(args.bad("give what to change: why, rhythm, push, skill or stage"));
    }
    if stage == Some(DriveStage::UnderWay) && current.plan_note_id.is_none() {
        return Err(args.bad(
            "there is no plan yet: write_goal_plan first, which sets the goal under way itself",
        ));
    }
    let goal = ctx.vault.update_drive(before.id, |d| {
        edits.apply(d);
        if let Some(stage) = stage {
            d.stage = stage;
        }
        Ok(())
    })?;
    log_change(
        ctx,
        args,
        ChangeArea::Goal,
        format!("Changed how \u{201c}{}\u{201d} is driven", goal.title),
        vec![Before::Goal(Box::new(before))],
        vec![],
    )?;
    let d = goal.drive.as_ref();
    Ok(json!({
        "ok": true,
        "action": "changed",
        "kind": "goal",
        "name": goal.title,
        "id": goal.id.to_string(),
        "stage": d.map(|d| stage_word(d.stage)),
        "push": d.map(|d| push_word(d.push)),
    }))
}

fn stage_word(stage: DriveStage) -> &'static str {
    match stage {
        DriveStage::Kickoff => "kickoff",
        DriveStage::UnderWay => "under way",
        DriveStage::Paused => "paused",
        DriveStage::Finished => "finished",
    }
}

fn push_word(push: Option<Push>) -> &'static str {
    match push {
        Some(Push::Gentle) => "gentle",
        Some(Push::Steady) => "steady",
        Some(Push::Firm) => "firm",
        None => "the usual",
    }
}

// ---- the plan and the review ----------------------------------------------

fn run_write_goal_plan(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let before = live_goal(ctx, args)?;
    let markdown = args.str("markdown")?;
    if markdown.trim().chars().count() > MAX_PLAN_CHARS {
        return Err(args.bad(format!(
            "the plan is at most {MAX_PLAN_CHARS} characters; keep what matters now"
        )));
    }
    let (note, old) = ctx.vault.write_goal_plan(before.id, markdown)?;
    let rewrote = old.is_some();
    let mut undo = vec![Before::Goal(Box::new(before.clone()))];
    let mut made = Vec::new();
    match old {
        Some(old) => undo.push(Before::Note(Box::new(old))),
        None => made.push(RecordRef::Note(note.id)),
    }
    log_change(
        ctx,
        args,
        ChangeArea::Goal,
        format!(
            "{} the plan for \u{201c}{}\u{201d}",
            if rewrote { "Rewrote" } else { "Wrote" },
            before.title
        ),
        undo,
        made,
    )?;
    let stage = ctx.vault.goal(before.id)?.drive.map(|d| stage_word(d.stage));
    Ok(json!({
        "ok": true,
        "action": if rewrote { "rewrote the plan" } else { "wrote the plan" },
        "kind": "note",
        "name": note.display_title(),
        "id": note.id.to_string(),
        "goal_stage": stage,
    }))
}

fn forecast_from(args: &Args<'_>) -> Result<Forecast> {
    let raw = args.str("forecast")?;
    match raw.trim().to_lowercase().replace([' ', '-', '_'], "").as_str() {
        "ontrack" => Ok(Forecast::OnTrack),
        "atrisk" => Ok(Forecast::AtRisk),
        "offtrack" => Ok(Forecast::OffTrack),
        _ => {
            Err(args.bad(format!("`forecast` must be on track, at risk or off track, not {raw:?}")))
        }
    }
}

fn run_review_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let before = live_goal(ctx, args)?;
    let forecast = forecast_from(args)?;
    let summary = args.str("summary")?.trim();
    let next = args.opt_str("next").unwrap_or_default().trim();
    if summary.is_empty() {
        return Err(args.bad("`summary` is what the week showed, with the numbers"));
    }
    if summary.chars().count() > MAX_REVIEW_CHARS || next.chars().count() > MAX_REVIEW_CHARS {
        return Err(args.bad(format!(
            "the summary and the next step are at most {MAX_REVIEW_CHARS} characters each"
        )));
    }
    let review = GoalReview {
        on: ctx.today,
        forecast,
        summary: summary.to_string(),
        next: next.to_string(),
    };
    let goal = ctx.vault.add_goal_review(before.id, review)?;
    log_change(
        ctx,
        args,
        ChangeArea::Goal,
        format!("Reviewed \u{201c}{}\u{201d}: {}", goal.title, forecast_word(forecast)),
        vec![Before::Goal(Box::new(before))],
        vec![],
    )?;
    Ok(json!({
        "ok": true,
        "action": "reviewed",
        "kind": "goal",
        "name": goal.title,
        "id": goal.id.to_string(),
        "forecast": forecast_word(forecast),
        "reviews": goal.drive.map_or(0, |d| d.reviews.len()),
    }))
}

fn forecast_word(forecast: Forecast) -> &'static str {
    match forecast {
        Forecast::OnTrack => "on track",
        Forecast::AtRisk => "at risk",
        Forecast::OffTrack => "off track",
    }
}

// ---- goal_progress ------------------------------------------------------------

fn run_goal_progress(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let goal = find_goal(ctx, args)?;
    let mut progress = ctx.vault.goal_progress(goal.id, ctx.today)?;
    // A measure read from Health stays out of reach of a caller kept from it,
    // as it does in list_trackers.
    if !ctx.withheld.is_empty() {
        let hidden: Vec<TrackerId> = ctx
            .vault
            .trackers()?
            .iter()
            .filter(|t| super::trackers::is_out_of_reach(ctx, t))
            .map(|t| t.id)
            .collect();
        progress.measures.retain(|m| !hidden.contains(&m.tracker_id));
    }
    let measures: Vec<Value> = progress
        .measures
        .iter()
        .map(|m| {
            let mut row =
                json!({ "tracker_id": m.tracker_id.to_string(), "name": m.name, "line": m.line });
            let o = row.as_object_mut().expect("an object");
            if let Some(s) = &m.standing {
                o.insert("standing".into(), json!(s));
            }
            if let Some(q) = &m.question {
                o.insert("check_in_question".into(), json!(q));
            }
            row
        })
        .collect();
    let reviews: Vec<Value> = goal
        .drive
        .as_ref()
        .map(|d| d.reviews.iter().rev().take(3).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .rev()
        .map(|r| {
            json!({ "on": r.on.to_string(), "forecast": forecast_word(r.forecast),
                    "summary": r.summary, "next": r.next })
        })
        .collect();
    let mut out = json!({
        "goal_id": goal.id.to_string(),
        "title": goal.title,
        "status": goal.status.as_str(),
        "horizon": goal.horizon.map(|h| h.to_string()),
        "weeks_left": progress.weeks_left,
        "measures": measures,
        "this_week": {
            "sessions_planned": progress.sessions_planned,
            "sessions_done": progress.sessions_done,
            "minutes_planned": progress.minutes_planned,
            "minutes_done": progress.minutes_done,
        },
        "open_tasks": progress.open_tasks,
        "tasks_done_this_week": progress.tasks_done_this_week,
    });
    let o = out.as_object_mut().expect("an object");
    match &goal.drive {
        Some(d) => {
            o.insert("driven".into(), json!(d.is_live()));
            o.insert("stage".into(), json!(stage_word(d.stage)));
            o.insert("since".into(), json!(d.since.to_string()));
            o.insert("why".into(), json!(d.why));
            o.insert("rhythm".into(), json!(d.rhythm));
            o.insert("push".into(), json!(push_word(d.push)));
            if let Some(note) = d.plan_note_id {
                o.insert("plan_note_id".into(), json!(note.to_string()));
            }
        }
        None => {
            o.insert("driven".into(), json!(false));
        }
    }
    // The plan and the reviews are the assistant's own words, which may rest
    // on records this caller cannot read.
    if ctx.hides_assistants_writing() {
        if progress.plan.is_some() || !reviews.is_empty() {
            o.insert("withheld".into(), json!(ctx.withheld_note()));
        }
    } else {
        o.insert("reviews".into(), json!(reviews));
        match &progress.plan {
            Some(plan) => o.insert("plan".into(), json!(plan)),
            None if goal.drive.as_ref().is_some_and(Drive::is_live) => {
                o.insert("plan".into(), json!("no plan yet"))
            }
            None => None,
        };
    }
    Ok(out)
}

// ---- set_check_in -----------------------------------------------------------------

/// The tracker an argument names: its id, or its exact name.
fn find_tracker(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Tracker> {
    let raw = args.str("tracker")?.trim();
    if let Ok(id) = raw.parse::<TrackerId>() {
        return ctx.vault.tracker(id);
    }
    let wanted = raw.to_lowercase();
    let mut found: Vec<Tracker> = ctx
        .vault
        .trackers()?
        .into_iter()
        .filter(|t| !t.archived && t.name.trim().to_lowercase() == wanted)
        .collect();
    match found.len() {
        0 => Err(args.bad(format!("no tracker is called {raw:?}; list_trackers names them"))),
        1 => Ok(found.remove(0)),
        _ => Err(args.bad(format!("more than one tracker is called {raw:?}; pass its id"))),
    }
}

/// What a tracker that is not recorded by hand already counts, in a phrase.
fn counts_words(source: &TrackerSource) -> &'static str {
    match source {
        TrackerSource::Manual => "what is recorded by hand",
        TrackerSource::Time => "the time logged under its goal or area",
        TrackerSource::Finished { .. } => "what is finished in the library",
        TrackerSource::ScreenTime { .. } => "screen time",
        TrackerSource::Health { .. } => "a measurement from the Health app",
        TrackerSource::Workouts { .. } => "workouts from the Health app",
        TrackerSource::TasksDone => "tasks finished",
    }
}

fn run_set_check_in(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut tracker = find_tracker(ctx, args)?;
    if super::trackers::is_out_of_reach(ctx, &tracker) {
        return Err(Error::NotFound { kind: "tracker", id: tracker.id.to_string() });
    }
    let clear = args.bool_or("clear", false);
    let question = args.opt_str("question").map(str::trim).filter(|q| !q.is_empty());
    if clear == question.is_some() {
        return Err(args.bad("give either `question` or `clear`"));
    }
    if !clear && !tracker.is_manual() {
        return Err(args.bad(format!(
            "\u{201c}{}\u{201d} already counts {} by itself, so there is nothing to ask. A \
             question is for a tracker recorded by hand: make one with create_tracker.",
            tracker.name,
            counts_words(&tracker.source)
        )));
    }
    if let Some(q) = question {
        if q.chars().count() > MAX_QUESTION_CHARS {
            return Err(args.bad(format!(
                "the question is at most {MAX_QUESTION_CHARS} characters; ask it shorter"
            )));
        }
        if q.contains(['\n', '\r']) {
            return Err(args.bad("the question is one line"));
        }
    }
    tracker.question = question.map(str::to_string);
    ctx.vault.save_tracker(&tracker)?;
    Ok(json!({
        "ok": true,
        "action": if clear { "cleared the question" } else { "set the question" },
        "kind": "tracker",
        "name": tracker.name,
        "id": tracker.id.to_string(),
        "question": tracker.question,
    }))
}
