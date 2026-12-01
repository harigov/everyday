//! Delete-then-restore for the tasks, purpose and trackers kinds of Recently
//! deleted, on a real SQLite vault: after a delete and a put back, every
//! record reads as it did before, and the entry is gone from the list.

mod support;
use jatayu_core::Completable;
use jatayu_core::Vault;
use jatayu_core::purpose::{Area, Goal, Purpose};
use jatayu_core::recurrence::{Frequency, Recurrence};
use jatayu_core::store::purpose::PurposeWindow;
use jatayu_core::store::tasks::{BlockQuery, TaskQuery};
use jatayu_core::store::trackers::ReadingQuery;
use jatayu_core::task::{BlockSubject, Project, SeriesScope, Task, TimeBlock};
use jatayu_core::tracker::{Reading, Tracker, TrackerKind};
use jatayu_core::trash::TrashKind;
use jiff::civil::date;
use support::vault;

fn the_only_entry(vault: &Vault, kind: TrashKind) -> jatayu_core::TrashId {
    let list = vault.trashed().unwrap();
    assert_eq!(list.len(), 1, "one thing in Recently deleted: {list:?}");
    assert_eq!(list[0].kind, kind);
    list[0].id
}

fn past_block(subject: BlockSubject, day: &str) -> TimeBlock {
    let start = format!("{day}T09:00:00Z").parse::<jiff::Timestamp>().unwrap();
    TimeBlock::new(subject, start, 60, "UTC")
}

#[test]
fn a_project_comes_back_with_its_tasks_subtasks_blocks_and_purpose_links() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let area = Area::new("Home");
    v.save_area(&area).unwrap();

    let mut project = Project::new("Repaint the hall");
    project.purpose = Some(Purpose::Area { id: area.id });
    v.save_project(&project).unwrap();
    let task = Task::new("Buy paint").in_project(project.id);
    v.save_task(&task).unwrap();
    // A subtask filed outside the project still goes with its parent.
    let sub = Task::new("Match the colour").under(task.id);
    v.save_task(&sub).unwrap();
    v.save_block(&past_block(BlockSubject::Task { id: sub.id }, "2026-04-20")).unwrap();
    v.save_block(&past_block(BlockSubject::Project { id: project.id }, "2026-04-21")).unwrap();
    // Unrelated, so it must stay put throughout.
    let other = Task::new("Unrelated");
    v.save_task(&other).unwrap();

    let window = PurposeWindow::new(date(2026, 4, 1), date(2026, 4, 30));
    let tasks_before = v.tasks(&TaskQuery::default()).unwrap();
    let blocks_before = v.blocks(&BlockQuery::default()).unwrap();
    let projects_before = v.projects().unwrap();
    let minutes_before = format!("{:?}", v.time_by_purpose(window).unwrap());
    assert_eq!(tasks_before.len(), 3);
    assert_eq!(blocks_before.len(), 2);

    v.delete_project(project.id).unwrap();
    assert_eq!(v.tasks(&TaskQuery::default()).unwrap(), vec![other.clone()]);
    assert!(v.blocks(&BlockQuery::default()).unwrap().is_empty());
    let id = the_only_entry(&v, TrashKind::Project);

    v.restore_trashed(id).unwrap();
    assert_eq!(v.projects().unwrap(), projects_before);
    assert_eq!(v.tasks(&TaskQuery::default()).unwrap(), tasks_before);
    assert_eq!(v.blocks(&BlockQuery::default()).unwrap(), blocks_before);
    assert_eq!(format!("{:?}", v.time_by_purpose(window).unwrap()), minutes_before);
    assert!(v.trashed().unwrap().is_empty());
}

#[test]
fn a_task_comes_back_with_its_subtasks_and_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let task = Task::new("Plan the trip");
    v.save_task(&task).unwrap();
    let sub = Task::new("Book flights").under(task.id);
    v.save_task(&sub).unwrap();
    let deep = Task::new("Compare fares").under(sub.id);
    v.save_task(&deep).unwrap();
    v.save_block(&past_block(BlockSubject::Task { id: deep.id }, "2026-04-20")).unwrap();

    let tasks_before = v.tasks(&TaskQuery::default()).unwrap();
    let blocks_before = v.blocks(&BlockQuery::default()).unwrap();

    v.delete_task(task.id).unwrap();
    assert!(v.tasks(&TaskQuery::default()).unwrap().is_empty());
    let id = the_only_entry(&v, TrashKind::Task);
    let entry = v.trash_entry(id).unwrap();
    assert_eq!(entry.summary.title, "Plan the trip");
    assert!(entry.summary.detail.is_some());

    v.restore_trashed(id).unwrap();
    assert_eq!(v.tasks(&TaskQuery::default()).unwrap(), tasks_before);
    assert_eq!(v.blocks(&BlockQuery::default()).unwrap(), blocks_before);
    assert!(v.trashed().unwrap().is_empty());
}

#[test]
fn a_block_and_a_whole_series_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let one = past_block(BlockSubject::Adhoc, "2026-04-20");
    v.save_block(&one).unwrap();
    let before = v.blocks(&BlockQuery::default()).unwrap();

    v.delete_block(one.id).unwrap();
    assert!(v.blocks(&BlockQuery::default()).unwrap().is_empty());
    v.restore_trashed(the_only_entry(&v, TrashKind::Block)).unwrap();
    assert_eq!(v.blocks(&BlockQuery::default()).unwrap(), before);

    // A repeat of its own, deleted whole: one entry, every block back.
    let head = past_block(BlockSubject::Adhoc, "2026-04-22");
    let mut rule = Recurrence::every(Frequency::Daily);
    rule.count = Some(5);
    v.save_block_series(&head, Some(&rule)).unwrap();
    let series_before = v.blocks(&BlockQuery::default()).unwrap();
    assert!(series_before.len() > 2);
    v.delete_block_series(head.id, SeriesScope::All).unwrap();
    assert_eq!(v.blocks(&BlockQuery::default()).unwrap().len(), 1);
    v.restore_trashed(the_only_entry(&v, TrashKind::Block)).unwrap();
    assert_eq!(v.blocks(&BlockQuery::default()).unwrap(), series_before);
}

#[test]
fn a_goal_and_an_area_come_back_and_a_goal_wants_its_area_first() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    let goal = Goal::new(area.id, "Run a 10k");
    v.save_goal(&goal).unwrap();
    let mut task = Task::new("Long run");
    task.purpose = Some(Purpose::Goal { id: goal.id });
    v.save_task(&task).unwrap();

    let goals_before = v.goals(&Default::default()).unwrap();
    v.delete_goal(goal.id).unwrap();
    assert!(v.goals(&Default::default()).unwrap().is_empty());
    let goal_entry = the_only_entry(&v, TrashKind::Goal);
    v.restore_trashed(goal_entry).unwrap();
    assert_eq!(v.goals(&Default::default()).unwrap(), goals_before);
    assert_eq!(v.task(task.id).unwrap().purpose, Some(Purpose::Goal { id: goal.id }));

    // An area with goals is refused and keeps nothing; once empty it is kept.
    assert!(v.delete_area(area.id).is_err());
    assert!(v.trashed().unwrap().is_empty());
    v.delete_goal(goal.id).unwrap();
    let goal_entry = the_only_entry(&v, TrashKind::Goal);
    v.delete_area(area.id).unwrap();
    // The goal cannot come back under an area that is gone.
    assert!(v.restore_trashed(goal_entry).is_err());
    let area_entry =
        v.trashed().unwrap().into_iter().find(|s| s.kind == TrashKind::Area).unwrap().id;
    v.restore_trashed(area_entry).unwrap();
    v.restore_trashed(goal_entry).unwrap();
    assert_eq!(v.areas().unwrap(), vec![v.area(area.id).unwrap()]);
    assert_eq!(v.goals(&Default::default()).unwrap(), goals_before);
}

#[test]
fn a_tracker_comes_back_with_its_readings_and_a_reading_on_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let tracker = Tracker::new("Water", TrackerKind::Amount);
    v.save_tracker(&tracker).unwrap();
    for d in 1..=3 {
        v.save_reading(&Reading::on(tracker.id, date(2026, 4, d), 2.0)).unwrap();
    }
    let tracker_before = v.tracker(tracker.id).unwrap();
    let query = ReadingQuery { tracker_ids: vec![tracker.id], ..Default::default() };
    let readings_before = v.readings(&query).unwrap();
    assert_eq!(readings_before.len(), 3);

    // One reading, deleted and put back.
    v.delete_reading(readings_before[0].id).unwrap();
    assert_eq!(v.readings(&query).unwrap().len(), 2);
    v.restore_trashed(the_only_entry(&v, TrashKind::Reading)).unwrap();
    assert_eq!(v.readings(&query).unwrap(), readings_before);

    // The tracker with all of them.
    assert_eq!(v.delete_tracker(tracker.id).unwrap(), 3);
    assert!(v.tracker(tracker.id).is_err());
    let id = the_only_entry(&v, TrashKind::Tracker);
    assert_eq!(v.trash_entry(id).unwrap().summary.detail.as_deref(), Some("with 3 readings"));
    v.restore_trashed(id).unwrap();
    assert_eq!(v.tracker(tracker.id).unwrap(), tracker_before);
    assert_eq!(v.readings(&query).unwrap(), readings_before);
    assert!(v.trashed().unwrap().is_empty());
}

#[test]
fn a_subtask_is_not_put_back_under_a_parent_that_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let parent = Task::new("Plan the trip");
    v.save_task(&parent).unwrap();
    let sub = Task::new("Book flights").under(parent.id);
    v.save_task(&sub).unwrap();

    v.delete_task(sub.id).unwrap();
    let sub_entry = the_only_entry(&v, TrashKind::Task);
    v.delete_task(parent.id).unwrap();
    // The parent's entry holds only the subtasks that still existed.
    assert!(v.restore_trashed(sub_entry).is_err(), "no orphan under a missing parent");
    assert!(v.tasks(&TaskQuery::default()).unwrap().is_empty());

    let parent_entry =
        v.trashed().unwrap().into_iter().find(|s| s.record_id == parent.id.to_string()).unwrap().id;
    v.restore_trashed(parent_entry).unwrap();
    v.restore_trashed(sub_entry).unwrap();
    assert_eq!(v.task(sub.id).unwrap().parent_id, Some(parent.id));
}

#[test]
fn a_long_title_already_stored_can_still_be_saved_and_put_back() {
    use jatayu_core::trash::{Trashed, tasks::TrashedGoal};
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    // A title written before the cap, which `save_goal` would now refuse as new.
    let mut goal = Goal::new(area.id, "x".repeat(150));
    assert!(v.save_goal(&goal).is_err());
    v.keep_deleted(
        goal.id.to_string(),
        "long".into(),
        None,
        Trashed::Goal(TrashedGoal { goal: goal.clone() }),
    )
    .unwrap();
    v.restore_trashed(the_only_entry(&v, TrashKind::Goal)).unwrap();
    assert_eq!(v.goal(goal.id).unwrap().title.len(), 150, "put back as it was");

    // Changing something else about it is not held to the cap...
    goal.set_status(jatayu_core::purpose::GoalStatus::Done);
    v.save_goal(&goal).unwrap();
    // ...but changing the title is.
    goal.title = "y".repeat(151);
    assert!(v.save_goal(&goal).is_err());
}
