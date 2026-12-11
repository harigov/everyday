//! What a day produced in numbers rather than in prose: habits, doses,
//! symptoms, counts.

use serde_json::{Value, json};
use std::collections::BTreeMap;

use super::{
    Args, Domain, Hears, Keeps, Recoverable, Tool, ToolContext, Window, day, decimal,
    describe_by_id, empty_schema, flag, limit_arg, one_of, resolve_purpose, run_delete, schema,
    text,
};
use crate::error::{Error, Result};
use crate::health::report::resolve_stat;
use crate::health::{Metric, Stat, units};
use crate::id::{GoalId, KindId, ReadingId, TrackerId};
use crate::purpose::Purpose;
use crate::store::trackers::ReadingQuery;
use crate::tracker::{
    Period, Reading, Standing, Tally, Target, TargetProgress, Tracker, TrackerKind, TrackerSource,
    format_number,
};

const PERIODS: [&str; 5] = ["day", "week", "month", "quarter", "year"];

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_trackers",
            Read,
            Trackers,
            empty_schema(),
            "What this vault records in numbers rather than prose \u{2014} habits, doses, \
             symptoms, counts \u{2014} with what each one's values mean, which goal or area \
             it is filed under, and its targets (e.g. 'at most 60 min a day', 'at least 12 \
             a year'), each measured over its current period: the period's dates, the \
             value so far, whether that is short, within or over, and for a period longer \
             than a day what an even pace would have reached by today. Weeks run Monday \
             to Sunday. A tracker whose source is not 'manual' is worked out from other \
             records \u{2014} 'time' is minutes of logged time filed under its goal or \
             area, 'finished' is library items finished or re-read, 'health' is a day's \
             figure from the Health app and 'measures' says which, 'workouts' counts \
             sessions, minutes or kilometres of workouts and 'tasksDone' counts tasks \
             finished \u{2014} and cannot be logged to. A tracker with a `question` is \
             one you ask by hand to take a reading.",
            run_list_trackers
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "create_tracker",
            Write,
            Trackers,
            schema(
                vec![
                    ("name", text("What is being recorded, e.g. 'Water', 'Creatine', 'Flossed'.")),
                    (
                        "kind",
                        one_of(
                            "'check' for a yes/no habit, 'amount' for a quantity (the \
                             default), 'dose' for medication taken in the unit given, 'scale' \
                             for a rating out of `scale_max`.",
                            &["check", "amount", "dose", "scale"]
                        )
                    ),
                    (
                        "unit",
                        text("The unit, e.g. 'min', 'glasses', 'mg'. Empty for a plain count.")
                    ),
                    ("scale_max", decimal("For 'scale': the top of the rating. Defaults to 10.")),
                    (
                        "question",
                        text(
                            "What to ask to take a reading, in one line, for something nothing \
                             else measures: 'How present were you with the kids this week, 1 \
                             to 5?'. The answer is logged with log_reading."
                        )
                    ),
                    ("goal_id", text("File it under this goal, from list_goals.")),
                    ("area_id", text("Or under this area directly, from list_areas.")),
                ],
                &["name"]
            ),
            "Start tracking something new by hand \u{2014} a habit, a dose, a count \u{2014} \
             so there is a tracker log_reading can record against afterwards. Refuses a \
             second tracker of a name already in use; log_reading against the existing \
             one instead, or tracker_summary to see what it already holds. File it under \
             a goal or area straight away with goal_id or area_id, or leave both out and \
             do it later with set_target. For something already worked out from logged \
             time or the library \u{2014} list_trackers calls these 'time' and 'finished' \
             \u{2014} there is nothing to create here: set_target makes one of those \
             itself.",
            run_create_tracker
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "log_reading",
            Write,
            Trackers,
            schema(
                vec![
                    ("tracker_id", text("From list_trackers.")),
                    ("value", decimal("The number. For a yes/no tracker, 1 or 0.")),
                    ("date", day("The day it belongs to. Defaults to today.")),
                    ("note", text("Anything worth noting alongside it.")),
                ],
                &["tracker_id", "value"]
            ),
            "Record one reading against a tracker. The value is clamped to whatever \
             the tracker's scale allows. Only for trackers whose source is 'manual': \
             the others are worked out from time blocks and the library, and are \
             changed by logging time or finishing something there. Not for a health \
             measurement (log_health_reading), a meal (log_meal), a dose (log_dose) or a \
             line in a library item's history (log_item).",
            run_log_reading
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "update_reading",
            Write,
            Trackers,
            schema(
                vec![
                    ("reading_id", text("From list_readings.")),
                    ("value", decimal("The corrected number. For a yes/no tracker, 1 or 0.")),
                    ("date", day("The corrected day it belongs to.")),
                    ("note", text("Replaces the note entirely.")),
                ],
                &["reading_id"]
            ),
            "Correct a reading that was logged wrong \u{2014} the wrong number, the wrong \
             day, or a note that needs fixing \u{2014} rather than leaving a bad row \
             beside a good one. Give only what changed. The value is clamped to the \
             tracker's scale the same way log_reading already clamps it, and moving a \
             reading to a different day drops whatever time of day it carried. Refused for a \
             reading on a derived tracker ('time', 'finished' in list_trackers): there \
             is no row there to correct, only the time blocks or the library log it was \
             worked out from.",
            run_update_reading
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "delete_reading",
            Destructive,
            Trackers,
            schema(vec![("reading_id", text("From list_readings."))], &["reading_id"]),
            "Delete one reading that should never have been logged \u{2014} not a \
             correction, which is update_reading. Refused for a reading on a derived \
             tracker ('time', 'finished' in list_trackers): there is no row there to \
             delete, only the time blocks or the library log it was worked out from \
             \u{2014} change those instead if they are wrong.",
            run_delete_reading,
            Some(describe_delete_reading)
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "tracker_summary",
            Read,
            Trackers,
            schema(
                vec![
                    ("tracker_id", text("From list_trackers. Omit for every tracker.")),
                    ("from", day("Start of the window, inclusive. Defaults to 30 days back.")),
                    ("to", day("End of the window, inclusive. Defaults to today.")),
                ],
                &[]
            ),
            "One row per tracker per day over a window, already aggregated. Use this \
             rather than reading every reading: it is what answers 'how has my sleep \
             been' without pulling a year of rows through the conversation. Derived \
             trackers ('time', 'finished') are included, one row per day they have \
             anything. For how a target is going this period, list_trackers or \
             list_goals with include_activity already says.",
            run_tracker_summary
        )
    },
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_readings",
            Read,
            Trackers,
            schema(
                vec![
                    ("tracker_id", text("From list_trackers. Omit for every tracker.")),
                    ("from", day("Start of the window, inclusive. Defaults to 30 days back.")),
                    ("to", day("End of the window, inclusive. Defaults to today.")),
                    ("timed_only", flag("Only readings that know their time of day.")),
                    limit_arg(),
                ],
                &[]
            ),
            "Every individual reading over a window, with its id, its day and \u{2014} \
             where it is known \u{2014} its time. Prefer tracker_summary for 'how has my \
             sleep been': this is for questions that need the readings themselves, such \
             as lining up the days one thing happened against what another said the day \
             after, or finding the id of one to fix with update_reading or delete it \
             with delete_reading.",
            run_list_readings
        )
    },
    Tool {
        keeps: Some(Keeps::Always),
        ..tool!(
            "set_target",
            Write,
            Trackers,
            schema(
                vec![
                    (
                        "tracker_id",
                        text(
                            "An existing tracker to set a target on. From list_trackers. \
                             Omit to make a new one with `measure`."
                        )
                    ),
                    (
                        "measure",
                        one_of(
                            "When there is no tracker_id, what to count: 'time' is minutes of \
                             logged time filed under the goal or area; 'finished' is things \
                             finished off a shelf (a re-read counts); 'screen' is minutes of \
                             screen time from the Screen time app, all of it or narrowed by \
                             `screen_category` or `screen_item`; 'health' is a day's figure from \
                             the Health app, named by `health_metric` (or written \
                             'health:<metric>'); 'workouts' counts workouts from the Health app -- \
                             `workout_measure` sessions (the default), minutes or kilometres, of \
                             one `activity` or of all; 'tasks_done' counts tasks finished, those \
                             filed under the goal or area (or all of them with neither); 'new' \
                             makes a tracker recorded by hand, named by `name`.",
                            &[
                                "time",
                                "finished",
                                "screen",
                                "health",
                                "workouts",
                                "tasks_done",
                                "new"
                            ]
                        )
                    ),
                    ("goal_id", text("File the tracker under this goal. From list_goals.")),
                    ("area_id", text("Or under this area directly. From list_areas.")),
                    (
                        "shelf_id",
                        text(
                            "For 'finished': which shelf. From list_shelves. Omit for every shelf."
                        )
                    ),
                    (
                        "screen_category",
                        text(
                            "For 'screen': only this screen time category, by name, e.g. 'Social'."
                        )
                    ),
                    (
                        "screen_item",
                        text(
                            "For 'screen': only this app or site, as screen_time names it \
                             (app:firefox, site:youtube.com) or by its name or web address."
                        )
                    ),
                    (
                        "health_metric",
                        text(
                            "For 'health': which measurement, by its key, e.g. steps, \
                             resting_heart_rate, weight, blood_glucose, active_energy, sleep_stage."
                        )
                    ),
                    (
                        "health_stat",
                        one_of(
                            "For 'health': how a day is worked out. Defaults to the metric's own \
                             (steps add up, heart rate averages, weight takes the last reading). \
                             in_range is the share of the day inside health_low..health_high, as \
                             a percentage.",
                            &["auto", "sum", "mean", "min", "max", "last", "count", "in_range"]
                        )
                    ),
                    (
                        "health_low",
                        decimal(
                            "For health_stat in_range: the bottom of the range, in their unit."
                        )
                    ),
                    (
                        "health_high",
                        decimal("For health_stat in_range: the top of the range, in their unit.")
                    ),
                    (
                        "activity",
                        text(
                            "For 'workouts': only this activity, e.g. running, cycling, \
                             strength_training, yoga. Omit for every workout."
                        )
                    ),
                    (
                        "workout_measure",
                        one_of(
                            "For 'workouts': what to count. Kilometres come from the \
                             workout's recorded distance.",
                            &["sessions", "minutes", "kilometres"]
                        )
                    ),
                    ("name", text("For 'new': what is being recorded, e.g. 'TV'.")),
                    (
                        "question",
                        text(
                            "For 'new': what to ask to take a reading by hand, in one line, e.g. \
                             'How present were you with the kids this week, 1 to 5?'."
                        )
                    ),
                    ("unit", text("For 'new': the unit, e.g. 'min', 'pages'. Empty for a count.")),
                    (
                        "kind",
                        one_of(
                            "For 'new': 'check' for a yes/no habit, 'amount' for a quantity \
                             (the default), 'dose' for medication, 'scale' for a rating \
                             out of 10.",
                            &["check", "amount", "dose", "scale"]
                        )
                    ),
                    ("per", one_of("The calendar period the target is counted over.", &PERIODS)),
                    ("min", decimal("At least this much per period. In the tracker's unit.")),
                    ("max", decimal("At most this much per period. In the tracker's unit.")),
                    (
                        "tiny",
                        decimal(
                            "The tiny version of a target with a `min`: a smaller amount, above \
                             zero and below `min`, that still keeps the habit alive on a hard day \
                             (5 minutes of a 30-minute walk). It counts as kept for streaks, \
                             consistency and Karma. 0 or null clears it; leave it out to keep \
                             what is there."
                        )
                    ),
                    (
                        "count_days",
                        flag(
                            "Count days with something recorded rather than adding values up \
                             \u{2014} 'run 3 times a week' is min 3, per week, count_days."
                        )
                    ),
                    (
                        "remove",
                        flag("Remove the tracker's target for this period instead of setting it.")
                    ),
                ],
                &["per"]
            ),
            "Say how much of something is wanted per day, week, month, quarter or year, \
             and so how a goal is measured: 'between 1 and 2 hours of piano a week' is \
             measure 'time', goal_id of the piano goal, per week, min 60, max 120; \
             'twelve books this year' is measure 'finished' on the books shelf, per year, \
             min 12; 'under an hour of social media a day' is measure 'screen', \
             screen_category 'Social', per day, max 60; 'eight thousand steps a day' is \
             measure 'health', health_metric 'steps', per day, min 8000; 'glucose in range \
             70% of the time' is measure 'health', health_metric 'blood_glucose', health_stat \
             'in_range', health_low 70, health_high 180 in their glucose unit, per day, min \
             70; 'no more than an hour of TV a day' is measure 'new', name 'TV', unit \
             'min', per day, max 60. Time is always in minutes, and a health target's min and \
             max are in the unit list_trackers gives that tracker (kilograms, not pounds), a \
             share in range being a percentage. A tracker holds one target per period and tally, so setting one again \
             replaces it \u{2014} and a measure that already has a tracker (time on the same \
             goal, the same shelf, the same screen time, the same health metric, a tracker \
             of the same name) reuses it rather than making another. Give min, max or both. Passing goal_id or \
             area_id with an existing tracker also files it there.",
            run_set_target
        )
    },
];

/// Is this tracker one whose values come out of a domain `ctx`'s caller may
/// not see?
///
/// A tracker is a Trackers record, but one sourced from the Health app is a
/// day's heart rate or glucose, and one sourced from Screen time is which
/// sites somebody spent their day on. A caller kept out of Health or Screen
/// time (see [`ToolContext::withheld`]) must not get either by asking
/// Trackers instead: such a tracker is left out of every read here, and
/// cannot be made or changed.
pub(super) fn is_out_of_reach(ctx: &ToolContext<'_>, tracker: &Tracker) -> bool {
    (ctx.withholds(Domain::Health) && tracker.source.reads_health())
        || (ctx.withholds(Domain::ScreenTime) && tracker.source.reads_screen_time())
}

/// The ids of every tracker [`is_out_of_reach`], for filtering days and
/// readings that name a tracker by id and nothing else.
fn ids_out_of_reach(ctx: &ToolContext<'_>) -> Result<std::collections::BTreeSet<TrackerId>> {
    if ctx.withheld.is_empty() {
        return Ok(Default::default());
    }
    Ok(ctx.vault.trackers()?.iter().filter(|t| is_out_of_reach(ctx, t)).map(|t| t.id).collect())
}

/// A tracker the caller named by id, answered as not there when it is one
/// they may not see -- the same answer an id that names nothing gets, so
/// asking tells a caller nothing about what the vault holds.
fn reachable_tracker(ctx: &ToolContext<'_>, id: TrackerId) -> Result<Tracker> {
    let tracker = ctx.vault.tracker(id)?;
    if is_out_of_reach(ctx, &tracker) {
        return Err(Error::NotFound { kind: "tracker", id: id.to_string() });
    }
    Ok(tracker)
}

fn run_list_trackers(ctx: &ToolContext<'_>, _args: &Args<'_>) -> Result<Value> {
    let live: Vec<Tracker> = ctx
        .vault
        .trackers()?
        .into_iter()
        .filter(|t| !t.archived && !is_out_of_reach(ctx, t))
        .collect();
    let measured = ctx.vault.target_progress(&live, ctx.today)?;
    let rows: Vec<Value> = live
        .iter()
        .map(|t| {
            let mut row = json!({
                "id": t.id.to_string(),
                "name": t.name,
                "kind": t.kind.as_str(),
                "unit": t.unit,
                "scale_max": t.scale_max,
                "source": t.source.as_str(),
            });
            let m = row.as_object_mut().expect("just built an object");
            if let Some(label) = filed_under(ctx, t.purpose) {
                m.insert("filed_under".into(), json!(label));
            }
            if let TrackerSource::Health { metric, stat } = &t.source {
                m.insert("measures".into(), json!(health_words(*metric, *stat)));
            }
            if let TrackerSource::Workouts { activity, measure } = &t.source {
                m.insert("measures".into(), json!(workout_words(*activity, *measure)));
            }
            if let Some(question) = &t.question {
                m.insert("question".into(), json!(question));
            }
            if let Some((_, each)) = measured.iter().find(|(m, _)| m.id == t.id) {
                m.insert(
                    "targets".into(),
                    each.iter().map(|(g, p)| progress_json(t, g, p)).collect(),
                );
            }
            row
        })
        .collect();
    Ok(json!({ "count": rows.len(), "trackers": rows }))
}

/// The goal's title or the area's name a tracker is filed under.
fn filed_under(ctx: &ToolContext<'_>, purpose: Option<Purpose>) -> Option<String> {
    match purpose? {
        Purpose::Goal { id } => ctx.vault.goal(id).ok().map(|g| format!("goal: {}", g.title)),
        Purpose::Area { id } => ctx.vault.area(id).ok().map(|r| format!("area: {}", r.name)),
    }
}

/// One target and how its current period stands, the way every tool that
/// reports a target says it: the sentence, the dates counted, the number so
/// far, and -- for a period longer than a day -- what an even pace would
/// have reached. Numbers are rounded so a model does not read 0.1 + 0.2.
pub(super) fn progress_json(tracker: &Tracker, target: &Target, p: &TargetProgress) -> Value {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut out = json!({
        "target": target.describe(&tracker.unit),
        "from": p.from.to_string(),
        "to": p.to.to_string(),
        "so_far": round(p.value),
        "standing": match p.standing {
            Standing::Short => "short",
            Standing::Within => "within",
            Standing::Over => "over",
        },
    });
    let map = out.as_object_mut().expect("just built an object");
    if let Some(tiny) = target.tiny {
        map.insert("tiny".into(), json!(round(tiny)));
    }
    // Whether the period is kept so far: within the bounds, or at least the
    // tiny version. `standing` stays the bounds-only answer.
    map.insert("kept".into(), json!(p.kept));
    if let Some(pace) = p.on_pace {
        out.as_object_mut()
            .expect("just built an object")
            .insert("on_pace".into(), json!(round(pace)));
    }
    out
}

fn run_create_tracker(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let name = args.str("name")?.trim();
    let existing = ctx.vault.trackers()?;
    if let Some(dup) = find_by_name(&existing, name) {
        return Err(args.bad(format!(
            "there is already a tracker called {name:?} (id {}); log_reading against \
             it, or pick a different name",
            dup.id
        )));
    }

    let kind = match args.opt_str("kind").map(|k| k.trim().to_lowercase()).as_deref() {
        Some("check") => TrackerKind::Check,
        Some("dose") => TrackerKind::Dose,
        Some("scale") => TrackerKind::Scale,
        None | Some("amount") => TrackerKind::Amount,
        Some(other) => {
            return Err(
                args.bad(format!("`kind` must be check, amount, dose or scale, not {other:?}"))
            );
        }
    };

    let mut tracker = Tracker::new(name, kind);
    tracker.unit = args.opt_str("unit").unwrap_or_default().trim().to_string();
    if let Some(max) = args.opt_f64("scale_max").filter(|_| kind == TrackerKind::Scale) {
        tracker.scale_max = max;
    }
    tracker.question = args.opt_str("question").map(str::to_string);
    tracker.purpose = resolve_purpose(ctx, args)?;

    tracker.check()?;
    ctx.vault.save_tracker(&tracker)?;
    let saved = ctx.vault.tracker(tracker.id)?;
    Ok(json!({
        "ok": true,
        "action": "created",
        "kind": "tracker",
        "name": saved.name,
        "id": saved.id.to_string(),
        "filed_under": filed_under(ctx, saved.purpose),
    }))
}

/// The live tracker already called `name`, matched the same
/// case-insensitive way [`existing_for`]'s "new" case already treats a
/// manual tracker's name as its identity. Unlike that one, `create_tracker`
/// is "start tracking something new": a match here is refused rather than
/// silently reused, so a second "Water" is never made by mistake. An
/// archived tracker's name is free again -- the point of archiving rather
/// than deleting is that the name can be picked up once more without the
/// old history in the way. Pulled out so the matching can be tested without
/// a vault behind it.
fn find_by_name<'a>(trackers: &'a [Tracker], name: &str) -> Option<&'a Tracker> {
    trackers.iter().find(|t| !t.archived && t.name.eq_ignore_ascii_case(name))
}

fn run_log_reading(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let tracker_id: TrackerId = args.id("tracker_id", "tracker")?;
    let value = args
        .opt_f64("value")
        .ok_or_else(|| args.bad("`value` is required and must be a number"))?;
    let date = args.opt_date("date")?.unwrap_or(ctx.today);
    reachable_tracker(ctx, tracker_id)?;

    let mut reading = Reading::on(tracker_id, date, value);
    reading.note = args.opt_str("note").unwrap_or_default().to_string();
    // The vault clamps to the tracker's scale on the way in, which is why
    // the stored value is read back rather than echoed: a model told it
    // logged 99 when the vault stored 10 would report the wrong thing.
    ctx.vault.save_reading(&reading)?;
    let stored = ctx.vault.reading(reading.id)?;

    let name = ctx.vault.tracker(tracker_id).ok().map(|t| t.name);
    Ok(json!({
        "ok": true,
        "action": "recorded",
        "kind": "reading",
        "name": name.unwrap_or_default(),
        "id": reading.id.to_string(),
        "date": date.to_string(),
        "value": stored.value,
    }))
}

/// Refuse to edit or delete a reading whose tracker works its numbers out
/// rather than taking them by hand -- see [`TrackerSource`]. In practice
/// this can never actually fire through a `reading_id`: a derived day's
/// reading is synthesised on the spot and never stored (see
/// `Vault::derived_reading`), so looking one up by id already answers "not
/// found" before either `run_update_reading` or `run_delete_reading` gets
/// this far. Kept anyway, the same way `Vault::save_reading` keeps its own
/// `refuse_derived` for a call that reaches it directly: a defence that is
/// currently unreachable through this door is cheaper than explaining later
/// why editing a number the vault computed was ever allowed.
fn refuse_if_derived(tracker: &Tracker) -> Result<()> {
    if tracker.is_manual() {
        return Ok(());
    }
    Err(Error::Invalid(format!(
        "\u{201c}{}\u{201d} is worked out from what the vault already records, and its \
         readings cannot be edited or deleted by hand",
        tracker.name
    )))
}

/// How one reading is named for a person to recognise: the tracker it
/// belongs to, what was recorded, and the day. Shared between
/// `describe_delete_reading`'s confirmation card and the receipt
/// `run_update_reading` and `run_delete_reading` each hand back, so the
/// question and the answer agree on what they were talking about.
fn reading_label(tracker: &Tracker, reading: &Reading) -> String {
    let value = if tracker.kind == TrackerKind::Check {
        if reading.value > 0.0 { "done".to_string() } else { "not done".to_string() }
    } else if tracker.unit.is_empty() {
        format_number(reading.value)
    } else {
        format!("{} {}", format_number(reading.value), tracker.unit)
    };
    format!("{}: {value} on {}", tracker.name, reading.local_date)
}

fn run_update_reading(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let id: ReadingId = args.id("reading_id", "reading")?;
    let mut reading = ctx.vault.reading(id)?;
    let tracker = ctx.vault.tracker(reading.tracker_id)?;
    refuse_if_derived(&tracker)?;

    if let Some(v) = args.opt_f64("value") {
        reading.value = v;
    }
    if let Some(d) = args.opt_date("date")? {
        // A reading's day and its instant have to agree, and `save_reading`
        // derives the day straight back from `at` whenever it is still set
        // -- so correcting the day means the old time no longer belongs to
        // it, the same trade `log_reading` already makes for a day with no
        // known minute.
        reading.local_date = d;
        reading.at = None;
    }
    if let Some(note) = args.opt_str("note") {
        reading.note = note.to_string();
    }

    ctx.vault.save_reading(&reading)?;
    let saved = ctx.vault.reading(id)?;
    Ok(json!({
        "ok": true,
        "action": "updated",
        "kind": "reading",
        "name": reading_label(&tracker, &saved),
        "id": saved.id.to_string(),
        "date": saved.local_date.to_string(),
        "value": saved.value,
    }))
}

fn run_delete_reading(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    run_delete::<ReadingId, (Tracker, Reading)>(
        args,
        "reading_id",
        "reading",
        |id| {
            let reading = ctx.vault.reading(id)?;
            let tracker = ctx.vault.tracker(reading.tracker_id)?;
            refuse_if_derived(&tracker)?;
            Ok((tracker, reading))
        },
        |id| ctx.vault.delete_reading(id),
        |(tracker, reading)| reading_label(&tracker, &reading),
    )
}

fn describe_delete_reading(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    describe_by_id::<ReadingId, (Tracker, Reading)>(
        args,
        "reading_id",
        "reading",
        |id| {
            let reading = ctx.vault.reading(id)?;
            let tracker = ctx.vault.tracker(reading.tracker_id)?;
            Ok((tracker, reading))
        },
        |(tracker, reading)| reading_label(&tracker, &reading),
    )
}

fn run_tracker_summary(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let (from, to) = args.window(ctx, Window::Back(30))?;

    let mut query = ReadingQuery::between(from, to);
    if let Some(id) = args.opt_id::<TrackerId>("tracker_id", "tracker")? {
        reachable_tracker(ctx, id)?;
        query.tracker_ids = vec![id];
    }

    // The days of a tracker counting something this caller may not see are
    // dropped after the fact, not skipped in the query: a day names its
    // tracker by id alone, and a tracker since deleted is still owed its
    // days -- which a query naming only the trackers left would lose.
    let hidden = ids_out_of_reach(ctx)?;
    let mut days = ctx.vault.tracker_days(&query)?;
    days.retain(|d| !hidden.contains(&d.tracker_id));

    // A day's one number depends on what the tracker *is*: doses sum, a
    // severity scale takes the worst of the day, a habit counts. Picking one
    // here would make half the charts wrong, so each day is reduced by its
    // own tracker's aggregate -- and the aggregate is named in the reply, so
    // the model can say "3 doses" rather than "3".
    let aggregates: BTreeMap<TrackerId, crate::tracker::Aggregate> =
        ctx.vault.trackers()?.iter().map(|t| (t.id, t.aggregate())).collect();

    Ok(json!({
        "from": from.to_string(),
        "to": to.to_string(),
        "count": days.len(),
        "days": days
            .iter()
            .map(|d| {
                // A tracker that has been deleted still has readings; sum
                // is the least wrong answer for one whose definition is gone.
                let aggregate = aggregates
                    .get(&d.tracker_id)
                    .copied()
                    .unwrap_or(crate::tracker::Aggregate::Sum);
                json!({
                    "tracker_id": d.tracker_id.to_string(),
                    "date": d.date.to_string(),
                    "value": d.value_for(aggregate),
                    "aggregate": format!("{aggregate:?}").to_lowercase(),
                    "readings": d.count,
                })
            })
            .collect::<Vec<_>>(),
    }))
}

fn run_set_target(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let per: Period = args
        .opt_enum("per", &PERIODS)?
        .ok_or_else(|| args.bad("`per` is required: day, week, month, quarter or year"))?;
    let remove = args.bool_or("remove", false);
    let count_days = args.bool_or("count_days", false);
    let (min, max) = (args.opt_f64("min"), args.opt_f64("max"));
    if !remove && min.is_none() && max.is_none() {
        return Err(args.bad("give `min`, `max` or both, or `remove`"));
    }

    let goal_id = args.opt_id::<GoalId>("goal_id", "goal")?;
    let area_id = args.opt_area()?;
    if goal_id.is_some() && area_id.is_some() {
        return Err(args.bad("pass at most one of `goal_id` and `area_id`"));
    }
    // Checked before anything is written, so a bad id is a refusal rather
    // than a tracker filed under nothing.
    let purpose = match (goal_id, area_id) {
        (Some(id), _) => Some(ctx.vault.goal(id).map(|_| Purpose::Goal { id })?),
        (_, Some(id)) => Some(ctx.vault.area(id).map(|_| Purpose::Area { id })?),
        _ => None,
    };

    // Before anything is looked up or made: a target on the Health app's
    // steps or on a site's screen time is a tracker that reads them back,
    // and a caller kept out of those is kept out of this too.
    if let Some(measure) = args.opt_str("measure").map(|m| m.trim().to_lowercase()) {
        if (is_health(&measure) || measure == "workouts") && ctx.withholds(Domain::Health) {
            return Err(args
                .bad("this connection may not see Health, so it cannot measure anything from it"));
        }
        if measure == "screen" && ctx.withholds(Domain::ScreenTime) {
            return Err(args.bad(
                "this connection may not see Screen time, so it cannot measure anything from it",
            ));
        }
    }

    let mut tracker = match args.opt_id::<TrackerId>("tracker_id", "tracker")? {
        Some(id) => {
            if args.opt_str("measure").is_some() {
                return Err(args.bad("pass `tracker_id` or `measure`, not both"));
            }
            let mut t = reachable_tracker(ctx, id)?;
            if purpose.is_some() {
                t.purpose = purpose;
            }
            t
        }
        // The tracker this measure would make, if it has been made already:
        // saying "an hour of piano a week" twice is changing one target,
        // not starting a second tracker counting the same hours.
        None => match existing_for(ctx, args, purpose)? {
            Some(mut t) => {
                if purpose.is_some() {
                    t.purpose = purpose;
                }
                t
            }
            None if remove => {
                return Err(
                    args.bad("there is no tracker for that measure to remove a target from")
                );
            }
            None => new_tracker(ctx, args, purpose)?,
        },
    };

    let tally =
        if count_days || tracker.kind == TrackerKind::Check { Tally::Days } else { Tally::Value };
    // One target per period and tally: saying it again is changing it.
    let previous_tiny =
        tracker.targets.iter().find(|g| g.per == per && g.tally == tally).and_then(|g| g.tiny);
    tracker.targets.retain(|g| !(g.per == per && g.tally == tally));
    if !remove {
        // Left out keeps the tiny version there; 0 or null clears it.
        let tiny =
            if args.value.get("tiny").is_some() { args.opt_f64("tiny") } else { previous_tiny };
        let mut target = Target { min, max, per, tally, tiny };
        if !target.normalize() {
            return Err(args.bad("`min` and `max` must be numbers, and not both zero or empty"));
        }
        tracker.targets.push(target);
    }
    ctx.vault.save_tracker(&tracker)?;
    let saved = ctx.vault.tracker(tracker.id)?;

    Ok(json!({
        "ok": true,
        "action": if remove { "removed target" } else { "set target" },
        "kind": "tracker",
        "name": saved.name,
        "id": saved.id.to_string(),
        "source": saved.source.as_str(),
        "filed_under": filed_under(ctx, saved.purpose),
        "targets": saved.targets.iter().map(|g| g.describe(&saved.unit)).collect::<Vec<_>>(),
    }))
}

/// The live tracker a `measure` names, if there already is one.
///
/// Time is one per goal or area; finished is one per shelf and filing; a new
/// tracker is one per name, among the ones recorded by hand. Anything else
/// -- a measure with nothing to match on -- answers `None`, and
/// [`new_tracker`] is where it is refused.
fn existing_for(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    purpose: Option<Purpose>,
) -> Result<Option<Tracker>> {
    let Some(measure) = args.opt_str("measure").map(|m| m.trim().to_lowercase()) else {
        return Ok(None);
    };
    let live = ctx.vault.trackers()?.into_iter().filter(|t| !t.archived);
    let found = match measure.as_str() {
        "time" if purpose.is_some() => {
            live.into_iter().find(|t| t.source == TrackerSource::Time && t.purpose == purpose)
        }
        "finished" => {
            let wanted = TrackerSource::Finished { kind_id: args.opt_id("shelf_id", "shelf")? };
            live.into_iter().find(|t| t.source == wanted && t.purpose == purpose)
        }
        // Without a label for its app, no tracker can be counting it yet.
        "screen" => match screen_source(ctx, args, false)? {
            Some((wanted, _)) => live.into_iter().find(|t| t.source == wanted),
            None => None,
        },
        // A metric under the same stat is the same measure, whether the stat
        // was named or left to the metric's own.
        m if is_health(m) => {
            let (wanted, _) = health_source(ctx, args)?;
            live.into_iter().find(|t| same_health(&t.source, &wanted))
        }
        "workouts" => {
            let wanted = workouts_source(args)?;
            live.into_iter().find(|t| t.source == wanted && t.purpose == purpose)
        }
        "tasks_done" => {
            live.into_iter().find(|t| t.source == TrackerSource::TasksDone && t.purpose == purpose)
        }
        "new" => {
            let name = args.opt_str("name").map(str::trim).unwrap_or_default();
            live.into_iter()
                .find(|t| t.is_manual() && !name.is_empty() && t.name.eq_ignore_ascii_case(name))
        }
        _ => None,
    };
    Ok(found)
}

/// The tracker `set_target` makes when it is not given one.
fn new_tracker(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    purpose: Option<Purpose>,
) -> Result<Tracker> {
    let measure = args
        .opt_str("measure")
        .ok_or_else(|| args.bad("pass `tracker_id`, or `measure` to make a new one"))?;
    let named = |p: Option<Purpose>| -> Option<String> {
        match p? {
            Purpose::Goal { id } => ctx.vault.goal(id).ok().map(|g| g.title),
            Purpose::Area { id } => ctx.vault.area(id).ok().map(|r| r.name),
        }
    };
    let mut tracker = match measure.trim().to_lowercase().as_str() {
        "time" => {
            // Time on nothing is not a measure of anything.
            let Some(on) = named(purpose) else {
                return Err(args.bad(
                    "'time' counts what is filed under a goal or area: pass `goal_id` or `area_id`",
                ));
            };
            let mut t = Tracker::new(format!("Time on {on}"), TrackerKind::Amount);
            t.source = TrackerSource::Time;
            t.icon = "clock".into();
            t
        }
        "finished" => {
            let kind_id = args.opt_id::<KindId>("shelf_id", "shelf")?;
            let name = match kind_id {
                Some(id) => {
                    let shelf = ctx.vault.kind(id)?;
                    format!("{}: {}", shelf.name, shelf.verbs.done.to_lowercase())
                }
                None => "Things finished".to_string(),
            };
            let mut t = Tracker::new(name, TrackerKind::Amount);
            t.source = TrackerSource::Finished { kind_id };
            t.icon = "trophy".into();
            t
        }
        "screen" => {
            let (source, name) = screen_source(ctx, args, true)?
                .ok_or_else(|| args.bad("could not label that app or site to measure it"))?;
            let mut t = Tracker::new(name, TrackerKind::Amount);
            t.source = source;
            t.icon = "eye".into();
            t
        }
        m if is_health(m) => {
            let (source, name) = health_source(ctx, args)?;
            let mut t = Tracker::new(name, TrackerKind::Amount);
            t.source = source;
            t.icon = "heart".into();
            t
        }
        "workouts" => {
            let source = workouts_source(args)?;
            let TrackerSource::Workouts { activity, measure } = &source else {
                unreachable!("workouts_source makes a workouts source")
            };
            let mut t = Tracker::new(workout_name(*activity, *measure), TrackerKind::Amount);
            t.source = source;
            t.icon = "heart".into();
            t
        }
        "tasks_done" => {
            let name = match named(purpose) {
                Some(on) => format!("Tasks done: {on}"),
                None => "Tasks done".to_string(),
            };
            let mut t = Tracker::new(name, TrackerKind::Amount);
            t.source = TrackerSource::TasksDone;
            t.icon = "check".into();
            t
        }
        "new" => {
            let name = args.opt_str("name").map(str::trim).unwrap_or_default();
            if name.is_empty() {
                return Err(args.bad("'new' needs a `name`"));
            }
            let kind = match args.opt_str("kind").map(|k| k.trim().to_lowercase()).as_deref() {
                Some("check") => TrackerKind::Check,
                Some("dose") => TrackerKind::Dose,
                Some("scale") => TrackerKind::Scale,
                _ => TrackerKind::Amount,
            };
            let mut t = Tracker::new(name, kind);
            t.unit = args.opt_str("unit").unwrap_or_default().trim().to_string();
            t.question = args.opt_str("question").map(str::to_string);
            t.icon = "target".into();
            t
        }
        other => {
            return Err(args.bad(format!(
                "`measure` must be time, finished, screen, health, workouts, tasks_done or \
                 new, not {other:?}"
            )));
        }
    };
    tracker.purpose = purpose;
    Ok(tracker)
}

/// The workouts source `activity` and `workout_measure` describe.
fn workouts_source(args: &Args<'_>) -> Result<TrackerSource> {
    use crate::health::Activity;
    use crate::tracker::WorkoutMeasure;
    let activity =
        match args.opt_str("activity").map(|a| a.trim().to_lowercase().replace([' ', '-'], "_")) {
            None => None,
            Some(a) if a.is_empty() || a == "any" || a == "all" => None,
            Some(a) => Some(serde_json::from_value::<Activity>(json!(a)).map_err(|_| {
                args.bad(format!(
                    "no activity called {a:?}; try running, walking, cycling, swimming, hiking, \
                 rowing, strength_training, yoga, pilates, hiit, dance, tennis or other"
                ))
            })?),
        };
    let measure = match args.opt_str("workout_measure").map(|m| m.trim().to_lowercase()).as_deref()
    {
        None | Some("sessions") => WorkoutMeasure::Sessions,
        Some("minutes") => WorkoutMeasure::Minutes,
        Some("kilometres" | "kilometers" | "km") => WorkoutMeasure::Kilometres,
        Some(other) => {
            return Err(args.bad(format!(
                "`workout_measure` must be sessions, minutes or kilometres, not {other:?}"
            )));
        }
    };
    Ok(TrackerSource::Workouts { activity, measure })
}

/// What a workouts tracker is called when `set_target` makes it.
fn workout_name(
    activity: Option<crate::health::Activity>,
    measure: crate::tracker::WorkoutMeasure,
) -> String {
    use crate::tracker::WorkoutMeasure;
    let what = activity.map_or("workouts".to_string(), activity_word);
    match measure {
        WorkoutMeasure::Sessions => format!("Sessions of {what}"),
        WorkoutMeasure::Minutes => format!("Minutes of {what}"),
        WorkoutMeasure::Kilometres => format!("Kilometres of {what}"),
    }
}

fn activity_word(activity: crate::health::Activity) -> String {
    serde_json::to_value(activity)
        .ok()
        .and_then(|v| v.as_str().map(|s| s.replace('_', " ")))
        .unwrap_or_else(|| "workouts".into())
}

/// What a workouts tracker measures, in a sentence.
fn workout_words(
    activity: Option<crate::health::Activity>,
    measure: crate::tracker::WorkoutMeasure,
) -> String {
    use crate::tracker::WorkoutMeasure;
    let what =
        activity.map_or("every workout".to_string(), |a| format!("{} workouts", activity_word(a)));
    match measure {
        WorkoutMeasure::Sessions => format!("how many of {what} a day, from the Health app"),
        WorkoutMeasure::Minutes => format!("minutes of {what} a day, from the Health app"),
        WorkoutMeasure::Kilometres => {
            format!("kilometres of {what} a day, from their recorded distance")
        }
    }
}

/// Is this `measure` the Health app's: "health", or "health:<metric>"?
fn is_health(measure: &str) -> bool {
    measure == "health" || measure.starts_with("health:")
}

/// Two health sources count the same thing: one metric, under one stat once
/// each has been resolved to the metric's own default if it left it unsaid.
fn same_health(a: &TrackerSource, b: &TrackerSource) -> bool {
    match (a, b) {
        (
            TrackerSource::Health { metric: m1, stat: s1 },
            TrackerSource::Health { metric: m2, stat: s2 },
        ) => m1 == m2 && resolve_stat(*m1, *s1) == resolve_stat(*m2, *s2),
        _ => false,
    }
}

/// The Health source `health_metric`, `health_stat` and its bounds describe --
/// or `measure` written `health:<metric>` -- and the name a new tracker for it
/// gets.
///
/// The stat is stored resolved, so "steps" and "steps, summed" are one
/// tracker. An in-range bound is taken in the person's own glucose or blood
/// pressure unit and filed in the canonical whole number a stat holds.
fn health_source(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<(TrackerSource, String)> {
    let spelled = args
        .opt_str("measure")
        .and_then(|m| m.trim().split_once(':'))
        .map(|(_, key)| key.to_string());
    let key = args.opt_str("health_metric").map(str::to_string).or(spelled).ok_or_else(|| {
        args.bad(
            "'health' needs `health_metric`: a key such as steps, resting_heart_rate, weight \
             or blood_glucose",
        )
    })?;
    let wanted = key.trim().to_lowercase().replace([' ', '-'], "_");
    let metric = Metric::from_key(&wanted).ok_or_else(|| {
        let keys: Vec<&str> = Metric::ALL.iter().map(|m| m.key()).collect();
        args.bad(format!("no health metric called {key:?}; they are: {}", keys.join(", ")))
    })?;

    let stat = match args.opt_str("health_stat").map(|s| s.trim().to_lowercase()).as_deref() {
        None | Some("auto") => Stat::Auto,
        Some("sum") => Stat::Sum,
        Some("mean") => Stat::Mean,
        Some("min") => Stat::Min,
        Some("max") => Stat::Max,
        Some("last") => Stat::Last,
        Some("count") => Stat::Count,
        Some("in_range") => {
            let (Some(low), Some(high)) = (args.opt_f64("health_low"), args.opt_f64("health_high"))
            else {
                return Err(args.bad("'in_range' needs `health_low` and `health_high`"));
            };
            let unit = units::display_unit(metric, &ctx.vault.health_settings()?.units);
            let canonical = |v: f64| {
                units::to_canonical(metric, v, &unit).map(f64::round).ok_or_else(|| {
                    args.bad(format!("{} cannot be given in {unit:?}", metric.info().name))
                })
            };
            let (low, high) = (canonical(low)?, canonical(high)?);
            if low.partial_cmp(&high) != Some(std::cmp::Ordering::Less)
                || low.abs() > 1e9
                || high.abs() > 1e9
            {
                return Err(args.bad("`health_low` must be below `health_high`"));
            }
            Stat::InRange { low: low as i32, high: high as i32 }
        }
        Some(other) => {
            return Err(args.bad(format!(
                "`health_stat` must be auto, sum, mean, min, max, last, count or in_range, not \
                 {other:?}"
            )));
        }
    };

    let resolved = resolve_stat(metric, stat);
    let info = metric.info();
    let name = match resolved {
        Stat::InRange { low, high } => format!("{} in range {low}-{high}", info.name),
        other if other == resolve_stat(metric, Stat::Auto) => info.name.to_string(),
        other => format!("{} ({})", info.name, stat_word(other)),
    };
    Ok((TrackerSource::Health { metric, stat: resolved }, name))
}

/// A stat other than an in-range share, in a word.
fn stat_word(stat: Stat) -> &'static str {
    match stat {
        Stat::Auto => "auto",
        Stat::Sum => "sum",
        Stat::Mean => "mean",
        Stat::Min => "min",
        Stat::Max => "max",
        Stat::Last => "last",
        Stat::Count => "count",
        Stat::InRange { .. } => "in range",
    }
}

/// What a Health tracker measures, in a sentence: the metric, how each day is
/// worked out, and the canonical unit its targets are set in.
fn health_words(metric: Metric, stat: Stat) -> String {
    let info = metric.info();
    match resolve_stat(metric, stat) {
        Stat::InRange { low, high } => format!(
            "{}: the share of each day between {low} and {high} {}, as a percentage",
            info.name, info.unit
        ),
        other => format!("{}: the {} of each day, in {}", info.name, stat_word(other), info.unit),
    }
}

/// The screen-time source `screen_category` and `screen_item` describe, and
/// the name a new tracker for it gets.
///
/// A source names an app or a site by its item key. Without `make`, an item
/// never seen and never labelled answers `None`: there is no tracker for
/// something that was never there to count.
fn screen_source(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    make: bool,
) -> Result<Option<(TrackerSource, String)>> {
    let category = match args.opt_str("screen_category").map(str::trim) {
        None => None,
        Some(wanted) => {
            let found = ctx
                .vault
                .screen_categories()?
                .into_iter()
                .find(|c| c.name.trim().eq_ignore_ascii_case(wanted));
            match found {
                Some(c) => Some((c.id, c.name)),
                None => {
                    return Err(args.bad(format!(
                        "there is no screen time category called {wanted:?}; screen_time \
                         lists them under categories"
                    )));
                }
            }
        }
    };
    let item = match args.opt_str("screen_item").map(str::trim) {
        None => None,
        Some(wanted) => {
            // One read of the list labels are edited in: every app and site
            // used lately, and every labelled one, used or not.
            let rows = ctx.vault.screen_apps()?;
            let key = screen_item_key(args, &rows, wanted)?;
            // The source holds the key, not a label: a label can be reset
            // or deleted, and the goal must go on counting the same thing.
            let row = rows.iter().find(|r| r.key == key);
            if row.is_none() && !make {
                return Ok(None);
            }
            let name = row
                .map(|r| match &r.label {
                    Some(label) if !label.name.trim().is_empty() => label.name.clone(),
                    _ => r.default_name.clone(),
                })
                .unwrap_or_else(|| crate::screentime::key_text(&key).to_string());
            Some((key, name))
        }
    };
    let name = match (&category, &item) {
        (_, Some((_, item))) => format!("Screen time: {item}"),
        (Some((_, category)), None) => format!("Screen time: {category}"),
        (None, None) => "Screen time".to_string(),
    };
    let source = TrackerSource::ScreenTime {
        category: category.map(|(id, _)| id),
        item: item.map(|(key, _)| key),
    };
    Ok(Some((source, name)))
}

/// The item key `screen_item` names: a key as given, the name or key text
/// of an app or site used lately or labelled, or a web address.
fn screen_item_key(
    args: &Args<'_>,
    rows: &[crate::screentime::ScreenAppRow],
    wanted: &str,
) -> Result<String> {
    let lowered = wanted.to_lowercase();
    if lowered.starts_with("app:") {
        return Ok(lowered);
    }
    if let Some(rest) = lowered.strip_prefix("site:") {
        // A host is its own item only when its domain is split -- which is
        // when the list has a row for it. Otherwise it is its domain.
        let host = crate::screentime::domain::normalize_host(rest);
        let own = format!("site:{host}");
        if rows.iter().any(|r| r.key == own) {
            return Ok(own);
        }
        return Ok(format!("site:{}", crate::screentime::domain::registrable(&host)));
    }
    let found = rows.iter().find(|r| {
        r.label.as_ref().is_some_and(|l| l.name.trim().to_lowercase() == lowered)
            || r.default_name.trim().to_lowercase() == lowered
            || crate::screentime::key_text(&r.key) == lowered
    });
    if let Some(row) = found {
        return Ok(row.key.clone());
    }
    if wanted.contains('.') && !wanted.contains(char::is_whitespace) {
        return Ok(format!("site:{}", crate::screentime::domain::registrable(wanted)));
    }
    Err(args.bad(format!(
        "no app or site called {wanted:?} has screen time lately; give its key, like \
         app:firefox or site:youtube.com"
    )))
}

fn run_list_readings(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let (from, to) = args.window(ctx, Window::Back(30))?;

    let mut query = ReadingQuery::between(from, to);
    query.limit = Some(args.limit());
    query.timed_only = args.bool_or("timed_only", false);
    if let Some(id) = args.opt_id::<TrackerId>("tracker_id", "tracker")? {
        reachable_tracker(ctx, id)?;
        query.tracker_ids = vec![id];
    }

    // Names, once, so a hundred rows do not each carry one -- and so the
    // model can say "swimming" rather than a uuid.
    let names: BTreeMap<TrackerId, String> =
        ctx.vault.trackers()?.into_iter().map(|t| (t.id, t.name)).collect();
    // Readings of a tracker this caller may not see: see `run_tracker_summary`
    // for why they are dropped here and not asked for by id.
    let hidden = ids_out_of_reach(ctx)?;

    let rows: Vec<Value> = ctx
        .vault
        .readings(&query)?
        .into_iter()
        .filter(|r| !hidden.contains(&r.tracker_id))
        .map(|r| {
            let mut row = json!({
                "id": r.id.to_string(),
                "date": r.local_date.to_string(),
                "value": r.value,
                "tracker": names.get(&r.tracker_id).cloned().unwrap_or_default(),
                "tracker_id": r.tracker_id.to_string(),
            });
            let m = row.as_object_mut().expect("just built an object");
            // The time only when there is one. A reading ticked while
            // writing up yesterday knows its day and nothing about 23:04,
            // and a defaulted instant is the answer that poisons every
            // hour-of-day question anybody asks of this data.
            if let Some(at) = r.at {
                m.insert("at".into(), json!(at.to_string()));
            }
            if !r.note.is_empty() {
                m.insert("note".into(), json!(r.note));
            }
            row
        })
        .collect();

    Ok(json!({
        "from": from.to_string(),
        "to": to.to_string(),
        "count": rows.len(),
        "readings": rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    // ---- create_tracker ----------------------------------------------------

    #[test]
    fn a_tracker_with_the_same_name_is_found_case_insensitively() {
        let trackers = vec![Tracker::new("Water", TrackerKind::Amount)];
        assert!(find_by_name(&trackers, "water").is_some());
        assert!(find_by_name(&trackers, "WATER").is_some());
        assert!(find_by_name(&trackers, "Juice").is_none());
    }

    #[test]
    fn an_archived_trackers_name_is_free_again() {
        let mut t = Tracker::new("Water", TrackerKind::Amount);
        t.archived = true;
        assert!(
            find_by_name(&[t], "Water").is_none(),
            "archiving rather than deleting frees the name up"
        );
    }

    // ---- what a caller kept out of a domain may not see -----------------------

    fn health_tracker() -> Tracker {
        let mut t = Tracker::new("Steps", TrackerKind::Amount);
        t.source = TrackerSource::Health { metric: Metric::Steps, stat: Stat::Auto };
        t
    }

    fn screen_tracker() -> Tracker {
        let mut t = Tracker::new("Screen time: Social", TrackerKind::Amount);
        t.source = TrackerSource::ScreenTime { category: None, item: None };
        t
    }

    fn test_vault() -> (crate::vault::Vault, tempfile::TempDir) {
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
        (v, dir)
    }

    #[test]
    fn a_tracker_is_out_of_reach_only_of_a_caller_kept_from_the_domain_it_reads() {
        let (v, _dir) = test_vault();
        let today = date(2026, 9, 16);
        let nothing = ToolContext::new(&v, today, "UTC");
        let no_health = [Domain::Health];
        let no_screen = [Domain::ScreenTime];
        let without_health = ToolContext::new(&v, today, "UTC").with_withheld(&no_health);
        let without_screen = ToolContext::new(&v, today, "UTC").with_withheld(&no_screen);
        let manual = Tracker::new("Water", TrackerKind::Amount);
        let mut time = Tracker::new("Time on Piano", TrackerKind::Amount);
        time.source = TrackerSource::Time;

        for t in [&manual, &time, &health_tracker(), &screen_tracker()] {
            assert!(!is_out_of_reach(&nothing, t), "{}: the owner sees everything", t.name);
        }
        assert!(is_out_of_reach(&without_health, &health_tracker()));
        assert!(!is_out_of_reach(&without_health, &screen_tracker()));
        assert!(is_out_of_reach(&without_screen, &screen_tracker()));
        assert!(!is_out_of_reach(&without_screen, &health_tracker()));
        for t in [&manual, &time] {
            let said = format!("{}: not read from a private domain", t.name);
            assert!(!is_out_of_reach(&without_health, t), "{said}");
            assert!(!is_out_of_reach(&without_screen, t), "{said}");
        }
    }

    #[test]
    fn a_caller_kept_from_health_or_screen_time_cannot_ask_for_a_tracker_that_reads_them() {
        let (v, _dir) = test_vault();
        let today = date(2026, 9, 16);
        let withheld = [Domain::Health, Domain::ScreenTime];
        let ctx = ToolContext::new(&v, today, "UTC").with_withheld(&withheld);
        for measure in ["health", "health:steps", " Health:Weight "] {
            let value = json!({ "measure": measure, "per": "day", "min": 1 });
            let err = run_set_target(&ctx, &Args::new("set_target", &value)).unwrap_err();
            assert!(err.to_string().contains("Health"), "{measure}: {err}");
        }
        let value = json!({ "measure": "screen", "per": "day", "max": 60 });
        let err = run_set_target(&ctx, &Args::new("set_target", &value)).unwrap_err();
        assert!(err.to_string().contains("Screen time"), "{err}");
    }

    // ---- health measures ----------------------------------------------------

    #[test]
    fn a_health_measure_is_the_word_or_the_word_and_a_metric() {
        assert!(is_health("health"));
        assert!(is_health("health:steps"));
        assert!(!is_health("screen"));
        assert!(!is_health("healthy"));
    }

    #[test]
    fn the_same_metric_under_the_same_stat_is_one_tracker_whether_or_not_it_was_named() {
        let auto = TrackerSource::Health { metric: Metric::Steps, stat: Stat::Auto };
        let named = TrackerSource::Health {
            metric: Metric::Steps,
            stat: resolve_stat(Metric::Steps, Stat::Auto),
        };
        assert!(same_health(&auto, &named));
        let weight = TrackerSource::Health { metric: Metric::Weight, stat: Stat::Auto };
        assert!(!same_health(&auto, &weight), "another metric");
        let range = TrackerSource::Health {
            metric: Metric::BloodGlucose,
            stat: Stat::InRange { low: 70, high: 180 },
        };
        let narrower = TrackerSource::Health {
            metric: Metric::BloodGlucose,
            stat: Stat::InRange { low: 70, high: 140 },
        };
        assert!(!same_health(&range, &narrower), "another range");
        assert!(!same_health(&auto, &TrackerSource::Time), "not a health source at all");
    }

    #[test]
    fn a_health_tracker_says_what_it_measures_and_in_what_unit() {
        let said = health_words(Metric::BloodGlucose, Stat::InRange { low: 70, high: 180 });
        assert!(said.contains("between 70 and 180") && said.contains("percentage"), "{said}");
        let said = health_words(Metric::Steps, Stat::Sum);
        assert!(said.contains("sum of each day"), "{said}");
    }

    // ---- editing and deleting readings --------------------------------------

    #[test]
    fn only_a_manual_trackers_readings_can_be_touched_by_hand() {
        let manual = Tracker::new("Water", TrackerKind::Amount);
        assert!(refuse_if_derived(&manual).is_ok());

        let mut piano = Tracker::new("Time on Piano", TrackerKind::Amount);
        piano.source = TrackerSource::Time;
        let err = refuse_if_derived(&piano).unwrap_err().to_string();
        assert!(err.contains("Time on Piano"), "got {err}");
    }

    #[test]
    fn a_readings_label_names_the_tracker_the_value_and_the_day() {
        let mut water = Tracker::new("Water", TrackerKind::Amount);
        water.unit = "glasses".into();
        let r = Reading::on(water.id, date(2026, 9, 10), 2.0);
        assert_eq!(reading_label(&water, &r), "Water: 2 glasses on 2026-09-10");

        let floss = Tracker::new("Flossed", TrackerKind::Check);
        let done = Reading::on(floss.id, date(2026, 9, 10), 1.0);
        assert_eq!(reading_label(&floss, &done), "Flossed: done on 2026-09-10");
        let not_done = Reading::on(floss.id, date(2026, 9, 10), 0.0);
        assert_eq!(reading_label(&floss, &not_done), "Flossed: not done on 2026-09-10");

        let count = Tracker::new("Push-ups", TrackerKind::Amount);
        let r = Reading::on(count.id, date(2026, 9, 10), 20.0);
        assert_eq!(
            reading_label(&count, &r),
            "Push-ups: 20 on 2026-09-10",
            "no unit is still named"
        );
    }
}
