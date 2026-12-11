//! Memory topics, filing, the caps a prompt needs, and the change log with
//! undo -- over a real vault, below the tool catalogue. See
//! `docs/plans/understanding.md`.

mod support;

use jatayu_core::agent::changes::{Before, ChangeArea, ChangeDraft, ChangeQuery, RecordRef};
use jatayu_core::agent::topics::{MAX_TOPICS, MemoryTopic};
use jatayu_core::agent::{
    MAX_ALL_MEMORIES, MAX_MEMORIES, MAX_TESTS, Memory, MemoryKind, MemoryOrigin, PredictionTest,
};
use jatayu_core::task::{BlockSubject, TimeBlock};
use jatayu_core::{Area, Goal, Task, Vault};
use jiff::civil::date;
use support::vault;

fn topic(v: &Vault, name: &str, parent: Option<&MemoryTopic>) -> MemoryTopic {
    let t = MemoryTopic::new(name, parent.map(|p| p.id));
    v.save_memory_topic(&t).unwrap();
    t
}

fn inferred(v: &Vault, text: &str) -> Memory {
    let m = Memory::inferred(text, date(2026, 12, 1));
    v.save_memory(&m).unwrap();
    m
}

fn told(v: &Vault, text: &str) -> Memory {
    let m = Memory::new(text);
    v.save_memory(&m).unwrap();
    m
}

fn err(r: jatayu_core::Result<impl std::fmt::Debug>) -> String {
    r.expect_err("expected a refusal").to_string()
}

#[test]
fn the_tree_keeps_its_rules() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let tastes = topic(&v, "Tastes", None);
    let films = topic(&v, "Films", Some(&tastes));
    let scifi = topic(&v, "Science fiction", Some(&films));

    // Names are unique among siblings, whatever the case, but may repeat elsewhere.
    assert!(err(v.save_memory_topic(&MemoryTopic::new("tastes ", None))).contains("already"));
    topic(&v, "Films", None);

    // Three deep, no further.
    assert!(
        err(v.save_memory_topic(&MemoryTopic::new("Space opera", Some(scifi.id)))).contains("deep")
    );
    // A topic with a subtree cannot be moved where the subtree would not fit.
    let mut tastes_moved = tastes.clone();
    tastes_moved.parent_id = Some(films.id);
    assert!(v.save_memory_topic(&tastes_moved).is_err());

    // No cycles, no missing parent.
    let mut cyc = tastes.clone();
    cyc.parent_id = Some(scifi.id);
    assert!(v.save_memory_topic(&cyc).is_err());
    assert!(
        v.save_memory_topic(&MemoryTopic::new("Orphan", Some(MemoryTopic::new("x", None).id)))
            .is_err()
    );

    // Renaming is an ordinary save.
    let mut renamed = films.clone();
    renamed.name = "Cinema".into();
    v.save_memory_topic(&renamed).unwrap();
    assert!(v.memory_topics().unwrap().iter().any(|t| t.name == "Cinema"));
}

#[test]
fn there_are_at_most_so_many_topics() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    for i in 0..MAX_TOPICS {
        topic(&v, &format!("Topic {i}"), None);
    }
    assert!(v.save_memory_topic(&MemoryTopic::new("One more", None)).is_err());
    // Changing one that exists is still fine.
    let mut first = v.memory_topics().unwrap().remove(0);
    first.summary = "Gist".into();
    v.save_memory_topic(&first).unwrap();
}

#[test]
fn deleting_a_topic_moves_what_is_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let tastes = topic(&v, "Tastes", None);
    let films = topic(&v, "Films", Some(&tastes));
    let scifi = topic(&v, "Science fiction", Some(&films));
    let work = topic(&v, "Work", None);
    let m = inferred(&v, "Likes Arrival");
    v.file_memories(&[m.id], Some(films.id), None).unwrap();

    // Into its parent by default; its child topic goes up with it.
    let moved = v.delete_memory_topic(films.id, None).unwrap();
    assert_eq!(moved.len(), 1);
    let kept = v.memories().unwrap().into_iter().find(|x| x.id == m.id).unwrap();
    assert_eq!(kept.topic_id, Some(tastes.id));
    let topics = v.memory_topics().unwrap();
    assert!(!topics.iter().any(|t| t.id == films.id));
    assert_eq!(topics.iter().find(|t| t.id == scifi.id).unwrap().parent_id, Some(tastes.id));

    // Into another topic, never into itself or under itself.
    assert!(v.delete_memory_topic(tastes.id, Some(scifi.id)).is_err());
    assert!(v.delete_memory_topic(tastes.id, Some(tastes.id)).is_err());
    v.delete_memory_topic(tastes.id, Some(work.id)).unwrap();
    let kept = v.memories().unwrap().into_iter().find(|x| x.id == m.id).unwrap();
    assert_eq!(kept.topic_id, Some(work.id));
    assert_eq!(
        v.memory_topics().unwrap().iter().find(|t| t.id == scifi.id).unwrap().parent_id,
        Some(work.id)
    );

    // A top topic's memories go to the inbox.
    v.delete_memory_topic(work.id, None).unwrap();
    let kept = v.memories().unwrap().into_iter().find(|x| x.id == m.id).unwrap();
    assert_eq!(kept.topic_id, None);
}

#[test]
fn deleting_a_topic_refuses_a_move_that_would_clash() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let a = topic(&v, "A", None);
    let mid = topic(&v, "Mid", Some(&a));
    topic(&v, "Films", Some(&mid));
    topic(&v, "Films", Some(&a));
    assert!(err(v.delete_memory_topic(mid.id, None)).contains("Films"));
    assert!(v.memory_topics().unwrap().iter().any(|t| t.id == mid.id), "nothing was written");
}

#[test]
fn filing_keeps_protected_memories_as_they_are_said() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    let said = told(&v, "Hates horror");
    let noticed = inferred(&v, "Likes Arrival");

    // A protected memory can be filed, but not made a worked-out kind.
    let filed = v.file_memories(&[said.id, noticed.id], Some(films.id), None).unwrap();
    assert!(filed.iter().all(|m| m.topic_id == Some(films.id)));
    assert!(
        err(v.file_memories(&[said.id], Some(films.id), Some(MemoryKind::Judgment)))
            .contains("Hates horror")
    );
    let v2 = v.file_memories(&[noticed.id], None, Some(MemoryKind::Taste)).unwrap();
    assert_eq!((v2[0].kind, v2[0].topic_id), (MemoryKind::Taste, None));
    assert!(v.file_memories(&[said.id], Some(MemoryTopic::new("x", None).id), None).is_err());
}

#[test]
fn a_filed_memory_is_not_evicted_by_the_prompt_cap() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    for i in 0..MAX_MEMORIES {
        let m = Memory::new(format!("told {i}"));
        v.save_memory(&m).unwrap();
        v.file_memories(&[m.id], Some(films.id), None).unwrap();
    }
    // Sixty-four filed ones do not count against the sixty-four in the prompt.
    for i in 0..MAX_MEMORIES {
        assert!(v.save_memory(&Memory::new(format!("inbox {i}"))).unwrap().is_empty());
    }
    assert_eq!(v.memories().unwrap().len(), MAX_MEMORIES * 2);
    // The inbox is still capped.
    let evicted = v.save_memory(&Memory::new("one too many")).unwrap();
    assert_eq!(evicted.len(), 1);
    assert_eq!(evicted[0].text, "inbox 0");
    // An instruction counts toward the prompt wherever it is filed.
    let rule = Memory {
        kind: MemoryKind::Instruction,
        topic_id: Some(films.id),
        ..Memory::new("Never call before nine")
    };
    let evicted = v.save_memory(&rule).unwrap();
    assert_eq!(evicted.len(), 1);
    assert_eq!(evicted[0].text, "inbox 1");
}

#[test]
fn a_topics_worth_of_memories_back_in_the_inbox_is_not_deleted_by_the_next_write() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    let full = MAX_MEMORIES + 40;
    for i in 0..full {
        let m = Memory::new(format!("told {i}"));
        v.save_memory(&m).unwrap();
        v.file_memories(&[m.id], Some(films.id), None).unwrap();
    }
    v.delete_memory_topic(films.id, None).unwrap();

    // One more makes room for itself, and an edit asks for none.
    let mut one_more = Memory::new("one more");
    let evicted = v.save_memory(&one_more).unwrap();
    assert_eq!(evicted.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), ["told 0"]);
    one_more.text = "one more, said better".into();
    assert!(v.save_memory(&one_more).unwrap().is_empty());
    assert_eq!(v.memories().unwrap().len(), full);
}

#[test]
fn the_overall_cap_lets_go_of_the_oldest_supported_filed_inferred_ones() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    let keep = Memory {
        pinned: true,
        topic_id: Some(films.id),
        ..Memory::inferred("Pinned", date(2020, 1, 1))
    };
    v.save_memory(&keep).unwrap();
    // Straight into the store: through `save_memory` each one reads all the
    // ones before it, which is a minute's work.
    v.with_store_writing(|s| {
        for i in 0..MAX_ALL_MEMORIES - 1 {
            let mut m = Memory::inferred(
                format!("filed {i}"),
                date(2026, 1, 1) + jiff::Span::new().days(i as i64 % 300),
            );
            m.topic_id = Some(films.id);
            s.agent().expect("the assistant's tables").put_memory(&m)?;
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(v.memories().unwrap().len(), MAX_ALL_MEMORIES);
    let mut newest = Memory::inferred("newest", date(2026, 12, 1));
    newest.topic_id = Some(films.id);
    let evicted = v.save_memory(&newest).unwrap();
    assert_eq!(evicted.len(), 1);
    assert_eq!(evicted[0].last_supported, Some(date(2026, 1, 1)));
    assert!(!evicted[0].pinned);
    assert_eq!(v.memories().unwrap().len(), MAX_ALL_MEMORIES);
}

#[test]
fn merging_and_retiring_refuse_the_persons_own_words() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let a = inferred(&v, "Likes Arrival");
    let b = inferred(&v, "Likes Devs");
    let said = told(&v, "Never mention my brother");
    let pinned = Memory { pinned: true, ..Memory::inferred("Typed by hand", date(2026, 1, 1)) };
    v.save_memory(&pinned).unwrap();

    assert!(
        err(v.merge_memories(&[a.id, said.id], Memory::inferred("x", date(2026, 12, 1))))
            .contains("Never mention my brother")
    );
    assert!(
        err(v.merge_memories(&[a.id, pinned.id], Memory::inferred("x", date(2026, 12, 1))))
            .contains("Typed by hand")
    );
    assert!(err(v.retire_memory(said.id)).contains("Never mention my brother"));
    assert!(v.retire_memory(pinned.id).is_err());
    assert_eq!(v.memories().unwrap().len(), 4, "nothing was written");

    let merged =
        Memory { kind: MemoryKind::Taste, ..Memory::new("Likes cerebral science fiction") };
    let (saved, removed) = v.merge_memories(&[a.id, b.id], merged).unwrap();
    assert_eq!(saved.origin, MemoryOrigin::Inferred);
    assert_eq!(removed.len(), 2);
    let ids: Vec<_> = v.memories().unwrap().iter().map(|m| m.id).collect();
    assert!(ids.contains(&saved.id) && !ids.contains(&a.id) && !ids.contains(&b.id));

    // What they struck out stays struck out.
    let wrong = inferred(&v, "Hates mornings");
    v.set_memory_origin(wrong.id, MemoryOrigin::Rejected).unwrap();
    assert!(err(v.retire_memory(wrong.id)).contains("struck out"));
    assert!(
        err(v.merge_memories(&[saved.id, wrong.id], Memory::inferred("x", date(2026, 12, 1))))
            .contains("struck out")
    );

    let gone = v.retire_memory(saved.id).unwrap();
    assert_eq!(gone.id, saved.id);
    assert!(!v.memories().unwrap().iter().any(|m| m.id == saved.id));
}

#[test]
fn testing_a_prediction_keeps_the_newest_and_moves_last_supported() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let m = inferred(&v, "Likes Arrival");
    for i in 0..MAX_TESTS + 3 {
        let test = PredictionTest {
            on: date(2026, 12, 1) + jiff::Span::new().days(i as i64),
            held: true,
            note: format!("test {i}"),
        };
        v.test_memory(m.id, test).unwrap();
    }
    let got = v.memories().unwrap().into_iter().find(|x| x.id == m.id).unwrap();
    assert_eq!(got.tests.len(), MAX_TESTS);
    assert_eq!(got.tests[0].note, "test 3");
    assert_eq!(got.tests.last().unwrap().note, format!("test {}", MAX_TESTS + 2));
    assert_eq!(
        got.last_supported,
        Some(date(2026, 12, 1) + jiff::Span::new().days(MAX_TESTS as i64 + 2))
    );

    // A failed test leaves the day where it was.
    let before = got.last_supported;
    let failed = PredictionTest { on: date(2027, 6, 1), held: false, note: "no".into() };
    assert_eq!(v.test_memory(m.id, failed).unwrap().last_supported, before);

    assert_eq!(
        v.mark_raised(m.id, date(2026, 12, 20)).unwrap().raised_on,
        Some(date(2026, 12, 20))
    );
}

fn draft(area: ChangeArea, before: Vec<Before>, created: Vec<RecordRef>) -> ChangeDraft {
    ChangeDraft {
        tool: "merge_memories".into(),
        area,
        summary: "Did a thing".into(),
        why: "Because".into(),
        before,
        created,
    }
}

#[test]
fn undoing_a_memory_merge_puts_both_back_and_removes_the_merged_one() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    let a = inferred(&v, "Likes Arrival");
    let b = inferred(&v, "Likes Devs");
    v.file_memories(&[a.id, b.id], Some(films.id), None).unwrap();
    let a = v.memories().unwrap().into_iter().find(|m| m.id == a.id).unwrap();
    let b = v.memories().unwrap().into_iter().find(|m| m.id == b.id).unwrap();

    let (merged, _) = v
        .merge_memories(
            &[a.id, b.id],
            Memory { topic_id: Some(films.id), ..Memory::new("Likes cerebral science fiction") },
        )
        .unwrap();
    let change = v
        .record_change(
            None,
            draft(
                ChangeArea::Memory,
                vec![Before::Memory(Box::new(a.clone())), Before::Memory(Box::new(b.clone()))],
                vec![RecordRef::Memory(merged.id)],
            ),
        )
        .unwrap();
    assert_eq!(change.after.len(), 3);
    assert!(
        change.after.iter().any(|s| s.record == RecordRef::Memory(a.id) && s.updated_at.is_none())
    );
    assert!(
        change
            .after
            .iter()
            .any(|s| s.record == RecordRef::Memory(merged.id) && s.updated_at.is_some())
    );

    let undone = v.undo_change(change.id).unwrap();
    assert!(undone.undone_at.is_some());
    let all = v.memories().unwrap();
    assert!(all.contains(&a) && all.contains(&b));
    assert!(!all.iter().any(|m| m.id == merged.id));

    // Once only.
    assert!(err(v.undo_change(change.id)).contains("already"));
    assert!(v.changes(&ChangeQuery::default()).unwrap().is_empty());
    assert_eq!(
        v.changes(&ChangeQuery { include_undone: true, ..Default::default() }).unwrap().len(),
        1
    );
}

#[test]
fn undoing_a_task_reschedule_and_refusing_after_a_later_edit() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mut task = Task::new("Draft the Q1 plan");
    task.due_date = Some(date(2030, 6, 4));
    v.save_task(&task).unwrap();
    let was = v.task(task.id).unwrap();

    let mut moved = was.clone();
    moved.due_date = Some(date(2030, 6, 6));
    moved.updated_at = was.updated_at + jiff::SignedDuration::from_secs(60);
    v.save_task(&moved).unwrap();
    let change = v
        .record_change(
            None,
            draft(ChangeArea::Schedule, vec![Before::Task(Box::new(was.clone()))], vec![]),
        )
        .unwrap();
    v.undo_change(change.id).unwrap();
    assert_eq!(v.task(task.id).unwrap().due_date, Some(date(2030, 6, 4)));

    // The same again, but the person edits it afterwards.
    let mut moved = v.task(task.id).unwrap();
    moved.due_date = Some(date(2030, 6, 5));
    moved.updated_at += jiff::SignedDuration::from_secs(60);
    let was = v.task(task.id).unwrap();
    v.save_task(&moved).unwrap();
    let change = v
        .record_change(None, draft(ChangeArea::Schedule, vec![Before::Task(Box::new(was))], vec![]))
        .unwrap();
    let mut edited = v.task(task.id).unwrap();
    edited.title = "Draft the Q2 plan".into();
    edited.updated_at += jiff::SignedDuration::from_secs(60);
    v.save_task(&edited).unwrap();

    let said = err(v.undo_change(change.id));
    assert!(said.contains("“Draft the Q2 plan” has changed since"), "{said}");
    assert_eq!(v.task(task.id).unwrap().due_date, Some(date(2030, 6, 5)), "nothing was put back");
    assert!(v.changes(&ChangeQuery::default()).unwrap()[0].undone_at.is_none());
}

#[test]
fn undoing_a_task_moved_earlier_does_not_count_as_putting_it_off() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mut task = Task::new("Draft the Q1 plan");
    task.due_date = Some(date(2030, 6, 4));
    v.save_task(&task).unwrap();
    let was = v.task(task.id).unwrap();

    let mut moved = was.clone();
    moved.due_date = Some(date(2030, 6, 2));
    moved.updated_at += jiff::SignedDuration::from_secs(60);
    v.save_task(&moved).unwrap();
    let change = v
        .record_change(
            None,
            draft(ChangeArea::Schedule, vec![Before::Task(Box::new(was.clone()))], vec![]),
        )
        .unwrap();
    v.undo_change(change.id).unwrap();
    assert_eq!(v.task(task.id).unwrap(), was);
}

#[test]
fn undoing_a_change_to_a_goal_puts_its_drive_back() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    let goal = Goal::new(area.id, "Run a marathon");
    v.save_goal(&goal).unwrap();
    v.drive_goal(goal.id, true, date(2026, 12, 1)).unwrap();
    let was = v.goal(goal.id).unwrap();
    v.update_drive(goal.id, |d| {
        d.why = "My kids".into();
        Ok(())
    })
    .unwrap();

    let change = v
        .record_change(
            None,
            draft(ChangeArea::Goal, vec![Before::Goal(Box::new(was.clone()))], vec![]),
        )
        .unwrap();
    v.undo_change(change.id).unwrap();
    assert_eq!(v.goal(goal.id).unwrap(), was);
}

#[test]
fn undoing_a_created_block_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let block =
        TimeBlock::new(BlockSubject::Adhoc, "2030-06-03T09:00:00Z".parse().unwrap(), 60, "UTC");
    v.save_block(&block).unwrap();
    let change = v
        .record_change(None, draft(ChangeArea::Schedule, vec![], vec![RecordRef::Block(block.id)]))
        .unwrap();
    v.undo_change(change.id).unwrap();
    assert!(v.block(block.id).is_err());
}

#[test]
fn undoing_a_created_topic_with_its_memories_and_a_removed_topic() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let parent = topic(&v, "Tastes", None);
    let child = topic(&v, "Films", Some(&parent));
    let m = inferred(&v, "Likes Arrival");
    v.file_memories(&[m.id], Some(child.id), None).unwrap();
    let parent = v.memory_topics().unwrap().into_iter().find(|t| t.id == parent.id).unwrap();
    let child = v.memory_topics().unwrap().into_iter().find(|t| t.id == child.id).unwrap();
    let m = v.memories().unwrap().into_iter().find(|x| x.id == m.id).unwrap();

    // The assistant removes both topics (the memory goes to the inbox).
    v.delete_memory_topic(child.id, None).unwrap();
    v.delete_memory_topic(parent.id, None).unwrap();
    let change = v
        .record_change(
            None,
            draft(
                ChangeArea::Memory,
                vec![
                    Before::MemoryTopic(Box::new(child.clone())),
                    Before::MemoryTopic(Box::new(parent.clone())),
                    Before::Memory(Box::new(m.clone())),
                ],
                vec![],
            ),
        )
        .unwrap();
    v.undo_change(change.id).unwrap();
    let topics = v.memory_topics().unwrap();
    assert_eq!(topics.len(), 2);
    assert_eq!(topics.iter().find(|t| t.id == child.id).unwrap().parent_id, Some(parent.id));
    assert_eq!(
        v.memories().unwrap().iter().find(|x| x.id == m.id).unwrap().topic_id,
        Some(child.id)
    );

    // Undoing the making of them takes both away again.
    let change = v
        .record_change(
            None,
            draft(
                ChangeArea::Memory,
                vec![],
                vec![RecordRef::MemoryTopic(parent.id), RecordRef::MemoryTopic(child.id)],
            ),
        )
        .unwrap();
    v.undo_change(change.id).unwrap();
    assert!(v.memory_topics().unwrap().is_empty());
    assert_eq!(v.memories().unwrap()[0].topic_id, None);
}

#[test]
fn undoing_a_removed_topic_is_refused_when_its_place_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let films = topic(&v, "Films", None);
    let m = inferred(&v, "Likes Arrival");
    v.file_memories(&[m.id], Some(films.id), None).unwrap();
    let m = v.memories().unwrap().remove(0);
    v.delete_memory_topic(films.id, None).unwrap();
    let before =
        vec![Before::MemoryTopic(Box::new(films.clone())), Before::Memory(Box::new(m.clone()))];
    let change = v.record_change(None, draft(ChangeArea::Memory, before, vec![])).unwrap();

    let again = topic(&v, "films", None);
    let said = err(v.undo_change(change.id));
    assert!(said.contains("another topic called"), "{said}");
    assert_eq!(v.memory_topics().unwrap().len(), 1, "nothing was put back");
    assert_eq!(v.memories().unwrap()[0].topic_id, None);

    // Out of the way, it goes back.
    v.delete_memory_topic(again.id, None).unwrap();
    v.undo_change(change.id).unwrap();
    assert_eq!(v.memories().unwrap()[0].topic_id, Some(films.id));
}

#[test]
fn undoing_a_made_topic_moves_what_was_put_in_it_since_up_out_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let tastes = topic(&v, "Tastes", None);
    let films = topic(&v, "Films", Some(&tastes));
    let change = v
        .record_change(
            None,
            draft(ChangeArea::Memory, vec![], vec![RecordRef::MemoryTopic(films.id)]),
        )
        .unwrap();
    let scifi = topic(&v, "Science fiction", Some(&films));
    let m = inferred(&v, "Likes Arrival");
    v.file_memories(&[m.id], Some(films.id), None).unwrap();

    v.undo_change(change.id).unwrap();
    let topics = v.memory_topics().unwrap();
    assert_eq!(topics.len(), 2);
    assert_eq!(topics.iter().find(|t| t.id == scifi.id).unwrap().parent_id, Some(tastes.id));
    assert_eq!(v.memories().unwrap()[0].topic_id, Some(tastes.id));
}

#[test]
fn recording_a_change_trims_what_is_long_and_purging_forgets_old_ones() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let long = ChangeDraft {
        summary: "s".repeat(5_000),
        why: "w".repeat(5_000),
        ..draft(ChangeArea::Goal, vec![], vec![])
    };
    let c = v.record_change(None, long).unwrap();
    assert!(c.summary.chars().count() <= jatayu_core::agent::changes::MAX_CHANGE_SUMMARY_CHARS);
    assert!(c.why.chars().count() < 5_000);
    assert!(
        v.record_change(
            None,
            ChangeDraft { summary: " ".into(), ..draft(ChangeArea::Goal, vec![], vec![]) }
        )
        .is_err()
    );

    let now = jiff::Timestamp::now();
    assert_eq!(v.purge_changes(now).unwrap(), 0);
    let later =
        now + jiff::SignedDuration::from_hours((jatayu_core::agent::changes::CHANGE_DAYS + 1) * 24);
    assert_eq!(v.purge_changes(later).unwrap(), 1);
    assert!(v.changes(&ChangeQuery::default()).unwrap().is_empty());
}
