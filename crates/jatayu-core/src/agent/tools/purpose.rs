//! Areas and goals: the shape of a life, and what any other record was
//! *for*.

use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{
    Args, Hears, Keeps, Recoverable, Tool, ToolContext, Window, day, describe_by_id, done,
    empty_schema, flag, limit_arg, load_by_id, one_of, run_delete, schema, text,
};
use crate::completable::Completable;
use crate::error::Result;
use crate::id::{AreaId, GoalId};
use crate::purpose::{Goal, GoalActivity, GoalStatus, Purpose};
use crate::store::purpose::{GoalQuery, PurposeWindow};
use crate::timestamped::Timestamped;

const GOAL_STATUSES: [&str; 4] = ["active", "paused", "done", "dropped"];

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_areas",
            Read,
            Purpose,
            empty_schema(),
            "The areas of a life this vault is organised around \u{2014} family, work, \
             health, yourself \u{2014} with how many goals sit under each.",
            run_list_areas
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_goals",
            Read,
            Purpose,
            schema(
                vec![
                    ("area_id", text("From list_areas. Omit for every area.")),
                    ("status", one_of("Only goals in this state.", &GOAL_STATUSES)),
                    ("include_activity", flag("Also say what has been recorded against each.")),
                    limit_arg(),
                ],
                &[]
            ),
            "What somebody has said they want, under which part of their life. With \
             include_activity, each goal also reports its hours, its open tasks and \
             when it was last touched \u{2014} which is how to find the ones that have \
             gone quiet \u{2014} and its targets: how it is measured (by the trackers \
             filed under it, e.g. 'between 60 and 120 min a week' of time on it, or \
             'at least 12 a year' books read) and where the current period stands, \
             with its dates, the value so far, short/within/over, and the pace an even \
             spread would have reached by today. Weeks run Monday to Sunday. To give a \
             goal a target, use set_target.",
            run_list_goals
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "create_goal",
            Write,
            Purpose,
            schema(
                vec![
                    ("area_id", text("From list_areas. Required: every goal sits under one.")),
                    ("title", text("What is wanted.")),
                    ("notes", text("What done would look like.")),
                    (
                        "horizon",
                        day("When it would ideally be true by. Soft; nothing is notified.")
                    ),
                ],
                &["area_id", "title"]
            ),
            "Add a goal under an area. To say how it will be measured \u{2014} an hour or \
             two a week, twelve a year \u{2014} follow with set_target.",
            run_create_goal
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "update_goal",
            Write,
            Purpose,
            schema(
                vec![
                    ("goal_id", text("From list_goals.")),
                    ("title", text("A new title.")),
                    ("notes", text("What done would look like.")),
                    ("status", one_of("Where it has got to.", &GOAL_STATUSES)),
                    ("horizon", day("When it would ideally be true by.")),
                    ("area_id", text("Move it under a different area.")),
                ],
                &["goal_id"]
            ),
            "Change a goal. Only the fields given are touched. Setting status to done \
             stamps when it was finished; dropped does not.",
            run_update_goal
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "delete_goal",
            Destructive,
            Purpose,
            schema(vec![("goal_id", text("From list_goals."))], &["goal_id"]),
            "Delete a goal; it goes to Recently deleted, where the person can put it back \
             for 30 days. Whatever was filed under it is kept but stops \
             being counted towards it. To record giving up on something, use \
             update_goal with status dropped.",
            run_delete_goal,
            Some(describe_delete_goal)
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_purpose",
            Write,
            Purpose,
            schema(
                vec![
                    (
                        "kind",
                        one_of(
                            "What sort of record to file.",
                            &["project", "task", "block", "entry", "item", "tracker"]
                        )
                    ),
                    ("id", text("The record's id, from whichever list tool found it.")),
                    ("goal_id", text("File it under this goal. From list_goals.")),
                    ("area_id", text("Or under this area directly. From list_areas.")),
                    ("clear", flag("Unfile it instead.")),
                ],
                &["kind", "id"]
            ),
            "Say what a record is for: a goal, or an area of a life directly. Filing a \
             project is worth more than filing its tasks \u{2014} everything under it \
             inherits, so one call attributes the lot, and time logged against it then \
             counts towards the goal's time targets. A tracker filed under a goal is \
             how that goal is measured. Pass exactly one of goal_id, area_id or clear.",
            run_set_purpose
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "time_by_area",
            Read,
            Purpose,
            schema(
                vec![
                    ("from", day("Start of the window, inclusive. Defaults to 7 days back.")),
                    ("to", day("End of the window, inclusive. Defaults to today.")),
                ],
                &[]
            ),
            "Where the hours went over a window, grouped by the area of a life they \
             served, planned beside recorded. Time filed against nothing is reported \
             as its own row rather than left out.",
            run_time_by_area
        )
    },
];

fn describe_delete_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    describe_by_id::<GoalId, Goal>(args, "goal_id", "goal", |id| ctx.vault.goal(id), |g| g.title)
}

fn run_list_areas(ctx: &ToolContext<'_>, _args: &Args<'_>) -> Result<Value> {
    let mut rows = Vec::new();
    for area in ctx.vault.areas()? {
        if area.archived {
            continue;
        }
        let (goals, open) = ctx.vault.count_goals(area.id).unwrap_or((0, 0));
        rows.push(json!({
            "id": area.id.to_string(),
            "name": area.name,
            "goals": goals,
            "open_goals": open,
        }));
    }
    Ok(json!({ "count": rows.len(), "areas": rows }))
}

fn goal_json(
    goal: &Goal,
    area: Option<&str>,
    activity: Option<&GoalActivity>,
    targets: Vec<Value>,
) -> Value {
    let mut out = json!({
        "id": goal.id.to_string(),
        "title": goal.title,
        "status": goal.status.as_str(),
        "area_id": goal.area_id.to_string(),
    });
    let m = out.as_object_mut().expect("just built an object");
    if let Some(area) = area {
        m.insert("area".into(), json!(area));
    }
    if !goal.notes.is_empty() {
        m.insert("notes".into(), json!(goal.notes));
    }
    if let Some(horizon) = goal.horizon {
        m.insert("horizon".into(), json!(horizon.to_string()));
    }
    if let Some(a) = activity {
        // Only what happened. A row of seven zeroes tells a model nothing
        // and costs it the tokens to read them.
        let mut had = serde_json::Map::new();
        if a.actual_minutes > 0 {
            had.insert("minutes".into(), json!(a.actual_minutes));
        }
        if a.open_tasks > 0 {
            had.insert("open_tasks".into(), json!(a.open_tasks));
        }
        if a.done_tasks > 0 {
            had.insert("done_tasks".into(), json!(a.done_tasks));
        }
        if a.entries > 0 {
            had.insert("entries".into(), json!(a.entries));
        }
        if a.readings > 0 {
            had.insert("readings".into(), json!(a.readings));
        }
        if a.items > 0 {
            had.insert("shelf_items".into(), json!(a.items));
        }
        match a.last_touched {
            Some(at) => {
                had.insert("last_touched".into(), json!(at.to_string()));
            }
            // Said rather than omitted: "never touched" is the answer
            // somebody asking about a goal most wants to hear.
            None => {
                had.insert("last_touched".into(), json!("never"));
            }
        }
        m.insert("activity".into(), Value::Object(had));
    }
    if !targets.is_empty() {
        m.insert("targets".into(), Value::Array(targets));
    }
    out
}

fn run_list_goals(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut query = GoalQuery { limit: Some(args.limit()), ..Default::default() };
    query.area_id = args.opt_area()?;
    if let Some(status) = args.opt_enum::<GoalStatus>("status", &GOAL_STATUSES)? {
        query.statuses = vec![status];
    }

    let areas = ctx.vault.areas()?;
    let with_activity = args.bool_or("include_activity", false);
    // Every target of every tracker filed under a goal, measured once for
    // the whole list rather than once per goal. A vault without trackers
    // has goals and no targets, which is not an error.
    let measured = if with_activity && ctx.vault.supports_trackers() {
        let filed: Vec<_> = ctx
            .vault
            .trackers()?
            .into_iter()
            .filter(|t| {
                !t.archived
                    && matches!(t.purpose, Some(Purpose::Goal { .. }))
                    // A goal measured by Health steps or by a site's screen
                    // time says how the person is doing in Health or Screen
                    // time; a caller kept from those is not told.
                    && !super::trackers::is_out_of_reach(ctx, t)
            })
            .collect();
        ctx.vault.target_progress(&filed, ctx.today)?
    } else {
        Vec::new()
    };
    let rows: Vec<Value> = ctx
        .vault
        .goals(&query)?
        .into_iter()
        .map(|goal| {
            let area = areas.iter().find(|r| r.id == goal.area_id).map(|r| r.name.as_str());
            let activity = if with_activity { ctx.vault.goal_activity(goal.id).ok() } else { None };
            let targets = measured
                .iter()
                .filter(|(t, _)| t.purpose == Some(goal.purpose()))
                .flat_map(|(t, each)| {
                    each.iter().map(move |(g, p)| {
                        let mut row = super::trackers::progress_json(t, g, p);
                        let m = row.as_object_mut().expect("an object");
                        m.insert("tracker".into(), json!(t.name));
                        m.insert("tracker_id".into(), json!(t.id.to_string()));
                        row
                    })
                })
                .collect();
            goal_json(&goal, area, activity.as_ref(), targets)
        })
        .collect();
    Ok(json!({ "count": rows.len(), "goals": rows }))
}

fn run_create_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let area_id: AreaId = args.area()?;
    let title = args.str("title")?.trim().to_string();
    if title.is_empty() {
        return Err(args.bad("`title` cannot be empty"));
    }
    let mut goal = Goal::new(area_id, title);
    goal.notes = args.opt_str("notes").unwrap_or_default().to_string();
    goal.horizon = args.opt_date("horizon")?;
    goal.check()?;
    ctx.vault.save_goal(&goal)?;
    done("created", "goal", &goal.title, goal.id.to_string())
}

fn run_update_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut goal: Goal = load_by_id(args, "goal_id", "goal", |id| ctx.vault.goal(id))?;

    if let Some(title) = args.opt_str("title") {
        let title = title.trim();
        if title.is_empty() {
            return Err(args.bad("`title` cannot be emptied"));
        }
        goal.title = title.to_string();
    }
    if let Some(notes) = args.opt_str("notes") {
        goal.notes = notes.to_string();
    }
    if let Some(area_id) = args.opt_area()? {
        goal.area_id = area_id;
    }
    if let Some(horizon) = args.opt_date("horizon")? {
        goal.horizon = Some(horizon);
    }
    // Through `set_status`, not by assignment: it is what keeps the finished
    // stamp honest, and dropping a goal must not leave one behind.
    if let Some(status) = args.opt_enum::<GoalStatus>("status", &GOAL_STATUSES)? {
        goal.set_status(status);
    }
    goal.touch();
    // The title cap is `save_goal`'s, applied only when the title changed.
    ctx.vault.save_goal(&goal)?;
    done("updated", "goal", &goal.title, goal.id.to_string())
}

fn run_delete_goal(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    run_delete::<GoalId, Goal>(
        args,
        "goal_id",
        "goal",
        |id| ctx.vault.goal(id),
        |id| ctx.vault.delete_goal(id),
        |goal| goal.title,
    )
}

fn run_set_purpose(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let kind = args.str("kind")?;
    let id = args.str("id")?;
    let clear = args.bool_or("clear", false);
    let goal_id = args.opt_id::<GoalId>("goal_id", "goal")?;
    let area_id = args.opt_area()?;

    // Exactly one. Two would be a silent choice between them, and none
    // would be a call that looks like it worked and did nothing.
    let given =
        usize::from(clear) + usize::from(goal_id.is_some()) + usize::from(area_id.is_some());
    if given != 1 {
        return Err(args.bad("pass exactly one of `goal_id`, `area_id` or `clear`"));
    }

    let purpose = match (goal_id, area_id) {
        (Some(id), _) => {
            // Checked before anything is written, so a bad id is a refusal
            // rather than a record filed under nothing.
            ctx.vault.goal(id)?;
            Some(Purpose::Goal { id })
        }
        (_, Some(id)) => {
            ctx.vault.area(id)?;
            Some(Purpose::Area { id })
        }
        _ => None,
    };

    let name = match kind {
        "project" => {
            let mut p = ctx.vault.project(parse_id(args, "id", "project", id)?)?;
            p.purpose = purpose;
            let name = p.name.clone();
            ctx.vault.save_project(&p)?;
            name
        }
        "task" => {
            let mut t = ctx.vault.task(parse_id(args, "id", "task", id)?)?;
            t.purpose = purpose;
            let name = t.title.clone();
            ctx.vault.save_task(&t)?;
            name
        }
        "block" => {
            let mut b = ctx.vault.block(parse_id(args, "id", "block", id)?)?;
            b.purpose = purpose;
            let name = if b.title.is_empty() { "that hour".to_string() } else { b.title.clone() };
            ctx.vault.save_block(&b)?;
            name
        }
        "entry" => {
            let mut e = ctx.vault.entry(parse_id(args, "id", "entry", id)?)?;
            e.purpose = purpose;
            let name = e.display_title();
            // The version it was read at, so a filing that raced an edit in
            // the window loses rather than silently overwriting it.
            let expect = Some(e.updated_at);
            ctx.vault.save_entry(&e, expect)?;
            name
        }
        "item" => {
            let mut i = ctx.vault.item(parse_id(args, "id", "item", id)?)?;
            i.purpose = purpose;
            let name = i.title.clone();
            ctx.vault.save_item(&i)?;
            name
        }
        "tracker" => {
            let mut t = ctx.vault.tracker(parse_id(args, "id", "tracker", id)?)?;
            t.purpose = purpose;
            let name = t.name.clone();
            ctx.vault.save_tracker(&t)?;
            name
        }
        other => {
            return Err(args.bad(format!(
                "`kind` must be one of project, task, block, entry, item, tracker \u{2014} not {other:?}"
            )));
        }
    };

    Ok(json!({
        "ok": true,
        "action": if clear { "unfiled" } else { "filed" },
        "kind": kind,
        "name": name,
        "id": id,
    }))
}

/// Parse an id of a named kind, reporting it the way `Args` reports its own.
fn parse_id<T: std::str::FromStr>(
    args: &Args<'_>,
    field: &str,
    kind: &str,
    raw: &str,
) -> Result<T> {
    raw.parse::<T>().map_err(|_| args.bad(format!("`{field}` is not a {kind} id: {raw:?}")))
}

fn run_time_by_area(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let (from, to) = args.window(ctx, Window::Back(7))?;

    let window = PurposeWindow::new(from, to);
    let areas = ctx.vault.areas()?;
    let goals = ctx.vault.goals(&GoalQuery::default())?;

    /// Recorded, planned, blocks, and somebody else's meetings.
    #[derive(Default)]
    struct Row {
        actual: u64,
        planned: u64,
        blocks: u64,
        meetings: u64,
    }

    // Folded to one row per area here rather than in SQL, for the reason the
    // interface folds it too: a goal's area is inside a sealed payload, and
    // asking the database to open every one of them to group a report would
    // undo the whole point of the pointer being a clear column.
    let mut rows: BTreeMap<Option<String>, Row> = BTreeMap::new();
    let name_of = |area: Option<AreaId>| -> Option<String> {
        area.and_then(|id| areas.iter().find(|r| r.id == id)).map(|r| r.name.clone())
    };

    for entry in ctx.vault.time_by_purpose(window)? {
        let area = match entry.purpose {
            Some(Purpose::Area { id }) => Some(id),
            Some(Purpose::Goal { id }) => goals.iter().find(|g| g.id == id).map(|g| g.area_id),
            None => None,
        };
        let slot = rows.entry(name_of(area)).or_default();
        slot.actual += entry.actual_minutes;
        slot.planned += entry.planned_minutes;
        slot.blocks += entry.blocks;
    }

    // Meetings are counted apart from the hours and never summed into them:
    // an event is somebody else's claim on an hour and a block is your own
    // record of one, and adding them double-counts every meeting you logged.
    for entry in ctx.vault.events_by_area(window).unwrap_or_default() {
        rows.entry(name_of(entry.area_id)).or_default().meetings += entry.minutes;
    }

    let out: Vec<Value> = rows
        .into_iter()
        .map(|(name, row)| {
            json!({
                // The unattributed row is named rather than left as null:
                // most of a life is not booked against anything, and a
                // report that dropped that share would be flattering.
                "area": name.unwrap_or_else(|| "not filed".into()),
                "minutes": row.actual,
                "planned_minutes": row.planned,
                "blocks": row.blocks,
                "meeting_minutes": row.meetings,
            })
        })
        .collect();

    Ok(json!({
        "from": from.to_string(),
        "to": to.to_string(),
        "areas": out,
    }))
}
