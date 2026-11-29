//! The assistant's own tools, through the tools a model actually has: the picture,
//! priorities, when to look next, pauses, the record of contacts, habits,
//! Karma, stuck tasks and preparing one.

use serde_json::json;

use super::support::{call, call_err, ctx, vault};
use jatayu_core::agent::tools;

#[test]
fn the_picture_is_made_then_rewritten_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let first = call(&vault, "write_picture", json!({ "markdown": "# Now\n\nHiring a BDR." }));
    assert_eq!(first["chars"], 20);
    let id = first["id"].as_str().unwrap().to_string();

    let second = call(&vault, "write_picture", json!({ "markdown": "# Now\n\nHired." }));
    assert_eq!(second["id"], id.as_str(), "the same note is rewritten");
    let note = vault.picture_note().unwrap().expect("the picture is kept");
    assert!(note.body.to_markdown().contains("Hired."));
    assert!(!note.body.to_markdown().contains("Hiring"));

    let long = "x".repeat(jatayu_core::agent::proactive::MAX_PICTURE_CHARS + 1);
    let said = call_err(&vault, "write_picture", json!({ "markdown": long }));
    assert!(said.contains("shorter"), "{said}");
}

#[test]
fn a_priority_is_set_read_back_and_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let set = call(&vault, "set_priority", json!({ "horizon": "week", "text": "Ship the launch" }));
    assert_eq!(set["action"], "set");
    assert_eq!(set["priorities"]["week"]["text"], "Ship the launch");
    assert!(set["priorities"]["month"].is_null());

    let cleared = call(&vault, "set_priority", json!({ "horizon": "week", "text": "" }));
    assert_eq!(cleared["action"], "cleared");
    assert!(cleared["priorities"]["week"].is_null());

    let said = call_err(&vault, "set_priority", json!({ "horizon": "year", "text": "x" }));
    assert!(said.contains("month, week, day"), "{said}");
}

#[test]
fn a_run_nobody_watches_cannot_put_words_in_their_mouth() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let alone = ctx(&vault).with_unattended(true);
    for (tool, args) in [
        ("set_priority", json!({ "horizon": "day", "text": "Buy gift cards" })),
        ("add_pause", json!({ "from": "2026-09-09", "to": "2026-09-12" })),
    ] {
        let err = tools::dispatch(&alone, tool, &args).unwrap_err().to_string();
        assert!(err.contains("ask them"), "{tool}: {err}");
    }
    assert!(vault.assistant_book().unwrap().pauses.is_empty());
}

#[test]
fn the_next_look_is_set_in_minutes_or_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let soon =
        call(&vault, "set_next_wake", json!({ "minutes": 45, "reason": "when his 2pm ends" }));
    assert_eq!(soon["reason"], "when his 2pm ends");
    assert!(soon["when"].is_string());
    let book = vault.assistant_book().unwrap();
    assert_eq!(book.next_wake.as_ref().unwrap().reason, "when his 2pm ends");

    let at =
        call(&vault, "set_next_wake", json!({ "at": "09:40", "reason": "if he has not answered" }));
    assert!(at["at"].as_str().unwrap().ends_with(" 09:40"), "{at}");
    assert_eq!(vault.assistant_book().unwrap().next_wake.unwrap().reason, "if he has not answered");

    for (args, expect) in [
        (json!({ "minutes": 2, "reason": "x" }), "between 5 and 1440"),
        (json!({ "reason": "x" }), "minutes"),
        (json!({ "minutes": 10, "at": "09:00", "reason": "x" }), "not both"),
        (json!({ "at": "tea time", "reason": "x" }), "`at` must be"),
        (json!({ "minutes": 10 }), "`reason` is required"),
    ] {
        let said = call_err(&vault, "set_next_wake", args);
        assert!(said.contains(expect), "{expect}: {said}");
    }
}

#[test]
fn a_pause_is_added_and_a_bad_one_refused() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let added = call(
        &vault,
        "add_pause",
        json!({ "from": "2026-09-10", "to": "2026-09-14", "why": "visiting family" }),
    );
    assert_eq!(added["pauses"][0]["why"], "visiting family");
    assert!(vault.assistant_book().unwrap().paused_on("2026-09-12".parse().unwrap()));

    let said = call_err(&vault, "add_pause", json!({ "from": "2026-09-14", "to": "2026-09-10" }));
    assert!(said.contains("before"), "{said}");
    assert_eq!(vault.assistant_book().unwrap().pauses.len(), 1, "the bad one was not kept");
}

#[test]
fn the_record_of_contacts_starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let record = call(&vault, "outreach_record", json!({}));
    assert_eq!(record["count"], 0);
    assert_eq!(record["days"], 3);
    assert!(record["next_wake"].is_null());
    assert_eq!(call(&vault, "outreach_record", json!({ "days": 99 }))["days"], 14);
}

#[test]
fn habit_stats_and_karma_read_on_a_fresh_vault() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    assert_eq!(call(&vault, "habit_stats", json!({}))["count"], 0);
    call(
        &vault,
        "set_target",
        json!({ "measure": "new", "name": "Walk", "unit": "min", "per": "day", "min": 20 }),
    );
    let stats = call(&vault, "habit_stats", json!({}));
    assert_eq!(stats["count"], 1);
    assert_eq!(stats["habits"][0]["name"], "Walk");
    assert_eq!(stats["habits"][0]["target"], "at least 20 min a day");

    let karma = call(&vault, "read_karma", json!({ "days": 7 }));
    assert!(karma["total"].is_number());
    assert!(karma["standing"]["rank"].is_string());
    assert!(karma["days"].is_array());
}

#[test]
fn a_task_put_off_again_and_again_ranks_first_among_the_stuck() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let overdue = call(
        &vault,
        "create_task",
        json!({ "title": "Old and overdue", "due_date": "2026-08-20" }),
    );
    let _ = overdue;
    let put_off = call(
        &vault,
        "create_task",
        json!({ "title": "Call the accountant", "due_date": "2026-09-05" }),
    );
    let id = put_off["id"].as_str().unwrap().to_string();
    for due in ["2026-09-07", "2026-09-09", "2026-09-12"] {
        call(&vault, "update_task", json!({ "task_id": id, "due_date": due }));
    }
    call(&vault, "create_task", json!({ "title": "Fine, no date" }));

    let stuck = call(&vault, "stuck_tasks", json!({}));
    let rows = stuck["tasks"].as_array().unwrap();
    assert_eq!(rows[0]["title"], "Call the accountant", "{stuck}");
    assert_eq!(rows[0]["deferrals"], 3);
    assert_eq!(rows[1]["title"], "Old and overdue");
    assert!(rows[1]["overdue_days"].as_i64().unwrap() > 15);
    assert!(rows.iter().all(|r| r["title"] != "Fine, no date"), "nothing stuck about it");

    assert_eq!(call(&vault, "stuck_tasks", json!({ "limit": 1 }))["count"], 1);
}

#[test]
fn preparing_a_task_adds_steps_beneath_what_was_there() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let made = call(
        &vault,
        "create_task",
        json!({ "title": "Renew passport", "notes": "Expires in March." }),
    );
    let id = made["id"].as_str().unwrap().to_string();

    let done = call(
        &vault,
        "prepare_task",
        json!({ "task_id": id, "steps": "1. Find the old passport.\n2. Open the form.", "minutes": 25 }),
    );
    assert_eq!(done["estimate_minutes"], 25);
    let task = call(&vault, "get_task", json!({ "task_id": id }));
    let notes = task["notes"].as_str().unwrap_or_default();
    assert!(notes.starts_with("Expires in March."), "{notes}");
    assert!(notes.contains("Prepared by"), "{notes}");
    assert!(notes.contains("about 25 minutes:"), "{notes}");
    assert!(notes.contains("2. Open the form."), "{notes}");

    // A second preparation adds to it, and does not change an estimate that exists.
    call(&vault, "prepare_task", json!({ "task_id": id, "steps": "3. Post it.", "minutes": 5 }));
    let task = vault.task(id.parse().unwrap()).unwrap();
    assert_eq!(task.estimate_minutes, Some(25));
    assert!(task.notes.contains("1. Find") && task.notes.contains("3. Post it."));

    let said =
        call_err(&vault, "prepare_task", json!({ "task_id": id, "steps": "x".repeat(2_001) }));
    assert!(said.contains("shorter"), "{said}");
}
