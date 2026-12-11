//! The tools for a goal the assistant drives, through `dispatch`.

use super::support::{call, call_err, ctx, vault};
use jatayu_core::agent::tools::{self, Drafting};
use jatayu_core::{Area, Goal, Tracker, TrackerKind};
use serde_json::json;

fn a_goal(v: &jatayu_core::Vault, title: &str) -> Goal {
    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    let g = Goal::new(area.id, title);
    v.save_goal(&g).unwrap();
    g
}

#[test]
fn a_goal_is_named_by_id_or_title_and_an_ambiguous_title_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let g = a_goal(&v, "Run a marathon");
    let started = call(&v, "drive_goal", json!({ "goal": "run A MARATHON", "why": "My kids" }));
    assert_eq!(started["stage"], "kickoff");
    let progress = call(&v, "goal_progress", json!({ "goal": g.id.to_string() }));
    assert_eq!(progress["driven"], true);
    assert_eq!(progress["why"], "My kids");
    assert_eq!(progress["plan"], "no plan yet");

    v.save_goal(&Goal::new(g.area_id, "Twin")).unwrap();
    v.save_goal(&Goal::new(g.area_id, "twin")).unwrap();
    let said = call_err(&v, "drive_goal", json!({ "goal": "Twin" }));
    assert!(said.contains("2 goals") && said.contains("Pass the id"), "{said}");
    assert!(call_err(&v, "drive_goal", json!({ "goal": "Nothing" })).contains("no goal"));
}

#[test]
fn the_plan_and_the_review_are_written_and_the_forecast_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    a_goal(&v, "Read more");
    call(&v, "drive_goal", json!({ "goal": "Read more" }));

    let made = call(
        &v,
        "write_goal_plan",
        json!({ "goal": "Read more", "markdown": "Ten pages a night." }),
    );
    assert_eq!(made["action"], "wrote the plan");
    assert_eq!(made["goal_stage"], "under way");
    let again =
        call(&v, "write_goal_plan", json!({ "goal": "Read more", "markdown": "Twenty pages." }));
    assert_eq!(again["id"], made["id"]);
    assert_eq!(again["action"], "rewrote the plan");

    let said = call_err(
        &v,
        "review_goal",
        json!({ "goal": "Read more", "forecast": "fine", "summary": "x" }),
    );
    assert!(said.contains("on track"), "{said}");
    let r = call(
        &v,
        "review_goal",
        json!({ "goal": "Read more", "forecast": "at risk", "summary": "2 of 5 nights" }),
    );
    assert_eq!(r["forecast"], "at risk");
    call(
        &v,
        "review_goal",
        json!({ "goal": "Read more", "forecast": "off_track", "summary": "again" }),
    );
    let p = call(&v, "goal_progress", json!({ "goal": "Read more" }));
    assert_eq!(p["reviews"].as_array().unwrap().len(), 1, "same day replaces");
    assert_eq!(p["plan"], "Twenty pages.");

    // Not a goal being driven: refused with what to do.
    a_goal(&v, "Idle");
    assert!(
        call_err(&v, "write_goal_plan", json!({ "goal": "Idle", "markdown": "x" }))
            .contains("drive_goal")
    );
}

#[test]
fn starting_a_drive_is_theirs_and_a_dream_writes_the_plan_with_a_logged_change() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    a_goal(&v, "Read more");
    call(&v, "drive_goal", json!({ "goal": "Read more" }));

    let drafting = Drafting {
        source: None,
        direct: vec!["write_goal_plan"],
        max_proposals: None,
        pass: None,
        moves_directly: true,
    };
    let dream = ctx_with(&v, drafting);
    let err = tools::dispatch(&dream, "drive_goal", &json!({ "goal": "Read more", "on": false }))
        .unwrap_err()
        .to_string();
    assert!(err.contains("proposal") || err.contains("dream") || err.contains("theirs"), "{err}");
    tools::dispatch(
        &dream,
        "write_goal_plan",
        &json!({ "goal": "Read more", "markdown": "Plan.", "why": "first plan" }),
    )
    .unwrap();
    let changes = v.changes(&Default::default()).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].why, "first plan");
    assert_eq!(changes[0].created.len(), 1);
}

fn ctx_with(v: &jatayu_core::Vault, d: Drafting) -> tools::ToolContext<'_> {
    tools::ToolContext { drafting: Some(d), ..ctx(v) }
}

#[test]
fn a_check_in_question_goes_on_a_hand_kept_tracker_only() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mine = Tracker::new("Presence", TrackerKind::Scale);
    v.save_tracker(&mine).unwrap();
    let set = call(
        &v,
        "set_check_in",
        json!({ "tracker": "presence", "question": "How present were you?" }),
    );
    assert_eq!(set["question"], "How present were you?");
    let cleared =
        call(&v, "set_check_in", json!({ "tracker": mine.id.to_string(), "clear": true }));
    assert!(cleared["question"].is_null());

    let made = call(&v, "set_target", json!({ "measure": "tasks_done", "per": "week", "min": 5 }));
    assert_eq!(made["source"], "tasksDone");
    let said = call_err(&v, "set_check_in", json!({ "tracker": "Tasks done", "question": "x?" }));
    assert!(said.contains("already counts tasks finished"), "{said}");

    let runs = call(
        &v,
        "set_target",
        json!({ "measure": "workouts", "activity": "running", "workout_measure": "kilometres", "per": "week", "min": 20 }),
    );
    assert_eq!(runs["source"], "workouts");
    let again = call(
        &v,
        "set_target",
        json!({ "measure": "workouts", "activity": "running", "workout_measure": "kilometres", "per": "week", "min": 25 }),
    );
    assert_eq!(again["id"], runs["id"], "the same measure is reused");
    let listed = call(&v, "list_trackers", json!({}));
    assert!(
        listed["trackers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["measures"].as_str().is_some_and(|m| m.contains("running")))
    );
}
