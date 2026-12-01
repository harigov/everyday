//! What the assistant keeps, over a real SQLite backend: the book, the picture
//! note, the assistant's journal, and tasks being put off.

mod support;
use support::{call, vault};

use jatayu_core::agent::proactive::{
    Channel, Contact, ContactOutcome, MAX_PICTURE_CHARS, PICTURE_TAG, PICTURE_TITLE, Place,
};
use jatayu_core::note::NoteOrigin;
use jatayu_core::store::EntryQuery;
use jatayu_core::task::{Task, TaskStatus};
use jiff::civil::date;

#[test]
fn the_book_round_trips_through_update() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    assert_eq!(vault.assistant_book().unwrap(), Default::default());

    let now = jiff::Timestamp::now();
    let tz = jiff::tz::TimeZone::UTC;
    let (book, id) = vault
        .update_assistant_book(|b| {
            b.saw(Place::Desk, now, &tz);
            b.record_contact(Contact {
                id: "c1".into(),
                at: now,
                channel: Channel::Phone,
                text: "Morning".into(),
                spoken: None,
                choices: vec![],
                why_now: "first sign".into(),
                about: None,
                floor: None,
                expects_reply: true,
                outcome: ContactOutcome::Sent,
                answer: None,
                settled_at: None,
            });
            Ok("c1".to_string())
        })
        .unwrap();
    assert_eq!(id, "c1");
    assert_eq!(vault.assistant_book().unwrap(), book);
    vault
        .update_assistant_book(|b| {
            Ok(b.settle("c1", ContactOutcome::Answered, Some("hi".into()), now))
        })
        .unwrap();
    let stored = vault.assistant_book().unwrap();
    assert_eq!(stored.contacts[0].outcome, ContactOutcome::Answered);
    assert_eq!(stored.days.len(), 1);
}

#[test]
fn the_picture_is_made_rewritten_and_made_again_after_it_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    assert!(vault.picture_note().unwrap().is_none());

    let first = vault.write_picture("# Them\n\n- likes mornings").unwrap();
    assert_eq!(first.title, PICTURE_TITLE);
    assert_eq!(first.tags, [PICTURE_TAG]);
    assert_eq!(first.origin, Some(NoteOrigin::Assistant));
    assert_eq!(vault.assistant_book().unwrap().picture, Some(first.id));
    assert_eq!(vault.picture_note().unwrap().unwrap().id, first.id);

    let second = vault.write_picture("# Them\n\n- likes evenings").unwrap();
    assert_eq!(second.id, first.id, "rewritten in place");
    let stored = vault.note(first.id).unwrap();
    assert!(stored.body.to_markdown().contains("likes evenings"));
    assert!(!stored.body.to_markdown().contains("mornings"));
    assert_eq!(stored.tags, [PICTURE_TAG]);
    assert_eq!(stored.origin, Some(NoteOrigin::Assistant));

    vault.delete_note(first.id).unwrap();
    assert!(vault.picture_note().unwrap().is_none(), "gone is not an error");
    let third = vault.write_picture("# Them\n\n- again").unwrap();
    assert_ne!(third.id, first.id);
    assert_eq!(vault.assistant_book().unwrap().picture, Some(third.id));
}

#[test]
fn a_picture_over_the_limit_is_refused_with_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let err = vault.write_picture(&"x".repeat(MAX_PICTURE_CHARS + 1)).unwrap_err().to_string();
    assert!(err.contains("Cut it"), "{err}");
    assert!(vault.picture_note().unwrap().is_none());
    vault.write_picture(&"x".repeat(MAX_PICTURE_CHARS)).unwrap();
}

#[test]
fn the_assistants_journal_gets_one_page_a_day_appended_to() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let day = date(2026, 11, 27);
    vault.append_assistant_journal("The assistant's journal", day, "## 09:00\n\nWoke up.").unwrap();
    vault.append_assistant_journal("Other name", day, "## 10:00\n\nLet them be.").unwrap();

    let journal = vault.assistant_journal().unwrap().unwrap();
    assert_eq!(journal.name, "The assistant's journal", "made once, the first time");
    let pages = vault
        .entries(&EntryQuery {
            from: Some(day),
            to: Some(day),
            ..EntryQuery::in_journal(journal.id)
        })
        .unwrap();
    assert_eq!(pages.len(), 1);
    let md = vault.entry(pages[0].id).unwrap().body.to_markdown();
    assert!(md.contains("Woke up.") && md.contains("Let them be."), "{md}");
    assert!(md.find("Woke up.").unwrap() < md.find("Let them be.").unwrap());

    // The tool is the same code: it adds to the same page.
    let out = call(
        &vault,
        "write_own_journal",
        serde_json::json!({
            "text": "By the tool", "date": "2026-11-27"
        }),
    );
    assert_eq!(out["action"], "added to");
    let md = vault.entry(pages[0].id).unwrap().body.to_markdown();
    assert!(md.contains("By the tool"), "{md}");
}

#[test]
fn a_deadline_pushed_later_counts_as_a_deferral() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut task = Task::new("File taxes");
    task.due_date = Some(date(2026, 12, 1));
    vault.save_task(&task).unwrap();
    assert_eq!(vault.task(task.id).unwrap().deferrals, 0);

    // Later: counted. The copy saved carries no count of its own.
    task.due_date = Some(date(2026, 12, 8));
    vault.save_task(&task).unwrap();
    assert_eq!(vault.task(task.id).unwrap().deferrals, 1);

    // The same date, or an earlier one: not counted, and not forgotten.
    vault.save_task(&task).unwrap();
    task.due_date = Some(date(2026, 12, 2));
    vault.save_task(&task).unwrap();
    assert_eq!(vault.task(task.id).unwrap().deferrals, 1);

    // Again later, through the batch path.
    task.due_date = Some(date(2026, 12, 20));
    vault.save_tasks(std::slice::from_ref(&task)).unwrap();
    assert_eq!(vault.task(task.id).unwrap().deferrals, 2);
    // The days it was put off from are kept, though the copy saved never
    // carried them.
    assert_eq!(
        vault.task(task.id).unwrap().deferred_from,
        vec![date(2026, 12, 1), date(2026, 12, 2)]
    );

    // Being finished with a later date is not putting it off.
    task.due_date = Some(date(2027, 1, 1));
    task.status = TaskStatus::Done;
    vault.save_task(&task).unwrap();
    assert_eq!(vault.task(task.id).unwrap().deferrals, 2);

    // A task that had no date and gets one is not deferred either.
    let mut fresh = Task::new("Call");
    vault.save_task(&fresh).unwrap();
    fresh.due_date = Some(date(2026, 12, 1));
    vault.save_task(&fresh).unwrap();
    assert_eq!(vault.task(fresh.id).unwrap().deferrals, 0);
}
