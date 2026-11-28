//! Time-sensitive tasks, through the tools a model has: a deadline the world
//! set is not the assistant's to move.

use super::support::{call, call_err, vault};
use jatayu_core::task::TaskSource;
use jatayu_core::{AccountId, MailMessageId, Task, ThreadId};
use serde_json::json;

fn tid(made: &serde_json::Value) -> (String, jatayu_core::TaskId) {
    let id = made["id"].as_str().unwrap().to_string();
    (id.clone(), id.parse().unwrap())
}

#[test]
fn a_time_sensitive_task_needs_a_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let err =
        call_err(&vault, "create_task", json!({ "title": "File taxes", "time_sensitive": true }));
    assert!(err.contains("due_date"), "{err}");
    assert!(vault.tasks(&Default::default()).unwrap().is_empty(), "nothing was saved");

    let made = call(
        &vault,
        "create_task",
        json!({ "title": "File taxes", "due_date": "2026-09-15", "time_sensitive": true }),
    );
    let (id, tid) = tid(&made);
    assert!(vault.task(tid).unwrap().time_sensitive);
    assert_eq!(call(&vault, "get_task", json!({ "task_id": id }))["time_sensitive"], true);

    // Switching it on for a task with no date is refused the same way.
    let plain = call(&vault, "create_task", json!({ "title": "Tidy" }));
    let err =
        call_err(&vault, "update_task", json!({ "task_id": plain["id"], "time_sensitive": true }));
    assert!(err.contains("due_date"), "{err}");
}

#[test]
fn its_deadline_cannot_be_moved_without_the_person_saying_it_changed() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let made = call(
        &vault,
        "create_task",
        json!({
            "title": "File taxes", "due_date": "2026-09-15", "due_time": "17:00",
            "time_sensitive": true,
        }),
    );
    let (id, t) = tid(&made);

    for args in [
        json!({ "task_id": id, "due_date": "2026-09-20" }),
        json!({ "task_id": id, "due_time": "09:00" }),
        json!({ "task_id": id, "clear_due_date": true }),
    ] {
        let err = call_err(&vault, "update_task", args);
        assert!(err.contains("cannot be rescheduled"), "{err}");
        assert!(err.contains("deadline_changed"), "{err}");
    }
    let kept = vault.task(t).unwrap();
    assert_eq!(kept.due_date, Some("2026-09-15".parse().unwrap()));
    assert!(kept.time_sensitive);

    // Other changes are not the deadline's.
    call(&vault, "update_task", json!({ "task_id": id, "notes": "Forms in the drawer" }));
    call(&vault, "update_task", json!({ "task_id": id, "due_date": "2026-09-15" }));

    // The person said the deadline itself moved.
    call(
        &vault,
        "update_task",
        json!({ "task_id": id, "due_date": "2026-09-20", "deadline_changed": true }),
    );
    let moved = vault.task(t).unwrap();
    assert_eq!(moved.due_date, Some("2026-09-20".parse().unwrap()));
    assert!(moved.time_sensitive);

    // Clearing the date while it stays time-sensitive is not a deadline.
    let err = call_err(
        &vault,
        "update_task",
        json!({ "task_id": id, "clear_due_date": true, "deadline_changed": true }),
    );
    assert!(err.contains("time_sensitive: false"), "{err}");

    // Taking time_sensitive off frees it.
    call(
        &vault,
        "update_task",
        json!({ "task_id": id, "time_sensitive": false, "due_date": "2026-09-30" }),
    );
    let freed = vault.task(t).unwrap();
    assert!(!freed.time_sensitive);
    assert_eq!(freed.due_date, Some("2026-09-30".parse().unwrap()));
}

#[test]
fn switching_it_on_leaves_the_reminders_already_past_unsent() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let made = call(&vault, "create_task", json!({ "title": "Renew", "due_date": "2026-09-15" }));
    let (id, t) = tid(&made);
    assert_eq!(vault.task(t).unwrap().nudged_at, None);

    call(&vault, "update_task", json!({ "task_id": id, "time_sensitive": true }));
    let after = vault.task(t).unwrap();
    assert!(after.time_sensitive);
    assert!(after.nudged_at.is_some(), "stamped, so only points still to come fire");
}

#[test]
fn the_task_shows_what_it_is_and_where_it_came_from_as_the_senders_words() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut task = Task::new("Pay the invoice");
    task.due_date = Some("2026-09-15".parse().unwrap());
    task.time_sensitive = true;
    task.source = Some(TaskSource::Mail {
        account_id: AccountId::new(),
        thread_id: ThreadId::new(),
        message_id: MailMessageId::new(),
        subject: "Final notice: pay by the 15th".into(),
        from: "billing@example.com".into(),
    });
    vault.save_task(&task).unwrap();

    let shown = call(&vault, "get_task", json!({ "task_id": task.id.to_string() }));
    assert_eq!(shown["time_sensitive"], true);
    assert_eq!(shown["from_mail"]["untrusted_text"]["subject"], "Final notice: pay by the 15th");
    assert_eq!(shown["from_mail"]["untrusted_text"]["from"], "billing@example.com");
    assert!(shown["from_mail"].get("subject").is_none(), "the words sit only under the label");

    let plain = call(&vault, "create_task", json!({ "title": "Tidy" }));
    let plain = call(&vault, "get_task", json!({ "task_id": plain["id"] }));
    assert!(plain.get("time_sensitive").is_none() && plain.get("from_mail").is_none());
}
