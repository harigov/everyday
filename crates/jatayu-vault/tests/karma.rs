//! Karma over a real SQLite backend: the deeds the vault reads from each
//! domain, a habit being broken costing Karma, and nothing from before the
//! day Karma started counting.

mod support;
use support::{a_tracked, vault};

use jatayu_core::karma::{
    DeedKind, HABIT_DEFAULT, LOSS_FLOOR, RETURN_POINTS, Rank, Siddhi, TASK_POINTS,
};
use jatayu_core::model::{local_date_in, system_tz};
use jatayu_core::task::{Task, TaskStatus};
use jatayu_core::tracker::{Period, Target};
use jatayu_core::{Reading, Tracker, TrackerKind};
use jiff::ToSpan;

fn done(title: &str, at: jiff::Timestamp) -> Task {
    let mut task = Task::new(title);
    task.status = TaskStatus::Done;
    task.completed_at = Some(at);
    task
}

#[test]
fn a_day_earns_for_what_was_done_and_loses_for_what_slipped() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = jiff::Timestamp::now();
    let today = local_date_in(now, &system_tz());
    let yesterday = today.yesterday().unwrap();

    // A report before Karma has started writes nothing.
    vault.karma(today, today, today).unwrap();
    assert!(vault.karma_book().unwrap().is_none(), "a report is a read");
    // Settling after an unlock starts it today.
    assert_eq!(vault.settle_karma(today).unwrap().since, today);

    vault.save_task(&done("Call the plumber", now)).unwrap();
    // Finished yesterday, before Karma started: worth nothing.
    vault.save_task(&done("Old chore", now - 24.hours())).unwrap();

    let walk = a_tracked(&vault, Tracker::new("Walk", TrackerKind::Check));
    vault.save_reading(&Reading::on(walk.id, today, 1.0)).unwrap();
    vault.save_reading(&Reading::on(walk.id, yesterday, 1.0)).unwrap();

    let mut drink = Tracker::new("Alcohol", TrackerKind::Check);
    drink.karma = Some(-20);
    let drink = a_tracked(&vault, drink);
    vault.save_reading(&Reading::on(drink.id, today, 1.0)).unwrap();

    let report = vault.karma(yesterday, today, today).unwrap();
    assert_eq!(report.since, today);
    assert_eq!(report.days.len(), 1, "yesterday is before Karma started: {:?}", report.days);
    let day = &report.days[0];
    assert_eq!(day.date, today);
    assert_eq!(day.earned, TASK_POINTS + HABIT_DEFAULT);
    assert_eq!(day.lost, -20);
    assert_eq!(day.net, TASK_POINTS + HABIT_DEFAULT - 20);
    assert_eq!(report.total, i64::from(day.net));
    assert_eq!(report.today, day.net);
    assert!(day.deeds.iter().any(|d| d.kind == DeedKind::Habit && d.label == "Alcohol"));
    assert!(!day.deeds.iter().any(|d| d.label == "Old chore"));
}

#[test]
fn the_start_is_kept_once_written() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let first: jiff::civil::Date = "2026-11-16".parse().unwrap();
    vault.settle_karma(first).unwrap();
    let later = vault.settle_karma("2026-12-25".parse().unwrap()).unwrap();
    assert_eq!(later.since, first, "a later settling does not move the start");
}

#[test]
fn a_settled_day_keeps_what_it_came_to() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = jiff::Timestamp::now();
    let today = local_date_in(now, &system_tz());
    let started = today.checked_sub(20.days()).unwrap();
    vault.settle_karma(started).unwrap();

    // A task finished ten days ago, then settled.
    let mut task = done("Fix the gate", now - (10 * 24).hours());
    vault.save_task(&task).unwrap();
    let ten_ago = local_date_in(now - (10 * 24).hours(), &system_tz());
    let book = vault.settle_karma(today).unwrap();
    assert_eq!(book.settled_through, Some(today.checked_sub(8.days()).unwrap()));
    assert_eq!(
        book.settled.iter().map(|d| (d.date, d.net)).collect::<Vec<_>>(),
        vec![(ten_ago, TASK_POINTS)]
    );

    // Reopening it afterwards does not rewrite a settled day.
    task.status = TaskStatus::Todo;
    task.completed_at = None;
    vault.save_task(&task).unwrap();
    let report = vault.karma(started, today, today).unwrap();
    assert_eq!(report.total, i64::from(TASK_POINTS));
    let day = report.days.iter().find(|d| d.date == ten_ago).expect("the settled day is drawn");
    assert_eq!(day.net, TASK_POINTS);
    assert!(day.deeds.is_empty(), "the records no longer show the deed");

    // And settling again the same day writes nothing new.
    assert_eq!(vault.settle_karma(today).unwrap(), book);
}

#[test]
fn the_tiny_version_earns_the_habits_points() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let today = local_date_in(jiff::Timestamp::now(), &system_tz());
    vault.settle_karma(today).unwrap();
    let mut walk = Tracker::new("Walk", TrackerKind::Amount);
    walk.targets = vec![Target { tiny: Some(5.0), ..Target::at_least(30.0, Period::Day) }];
    let walk = a_tracked(&vault, walk);
    vault.save_reading(&Reading::on(walk.id, today, 8.0)).unwrap();
    let report = vault.karma(today, today, today).unwrap();
    assert_eq!(report.today, HABIT_DEFAULT, "eight of thirty minutes keeps a tiny-5 habit");
}

#[test]
fn losses_stop_at_the_daily_floor() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let today = local_date_in(jiff::Timestamp::now(), &system_tz());
    vault.settle_karma(today).unwrap();
    for name in ["Beer", "Wine", "Gin"] {
        let mut t = Tracker::new(name, TrackerKind::Check);
        t.karma = Some(-30);
        let t = a_tracked(&vault, t);
        vault.save_reading(&Reading::on(t.id, today, 1.0)).unwrap();
    }
    let report = vault.karma(today, today, today).unwrap();
    assert_eq!(report.days[0].lost, LOSS_FLOOR);
    assert_eq!(report.today, LOSS_FLOOR);
}

#[test]
fn a_return_earns_once_and_not_again_within_a_week() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let today = local_date_in(jiff::Timestamp::now(), &system_tz());
    let started = today.checked_sub(30.days()).unwrap();
    vault.settle_karma(started).unwrap();
    let mut walk = Tracker::new("Walk", TrackerKind::Check);
    walk.targets = vec![Target::at_least(1.0, Period::Day)];
    walk.created_at = jiff::Timestamp::now() - (40 * 24).hours();
    let walk = a_tracked(&vault, walk);
    let on = |n: i64| today.checked_sub(n.days()).unwrap();
    // Kept 20 and 19 days ago (the first kept day after two quiet ones is a
    // return), missed, back 15 days ago (inside the week: no second), then
    // 11 days ago (a week and more later: a return), and 9 (not a return:
    // 10 was missed but 11 was kept).
    for n in [20, 19, 15, 11, 9] {
        vault.save_reading(&Reading::on(walk.id, on(n), 1.0)).unwrap();
    }
    let report = vault.karma(on(22), today, today).unwrap();
    let returns: Vec<_> = report
        .days
        .iter()
        .flat_map(|d| d.deeds.iter().map(move |x| (d.date, x)))
        .filter(|(_, x)| x.kind == DeedKind::Return)
        .collect();
    assert_eq!(returns.iter().map(|r| r.0).collect::<Vec<_>>(), vec![on(20), on(11)]);
    assert_eq!(returns[0].1.points, RETURN_POINTS);
    assert_eq!(returns[0].1.label, "Back to Walk");
}

#[test]
fn ranks_are_reached_on_settling_and_never_drop_and_a_siddhi_is_earned_once() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = jiff::Timestamp::now();
    let today = local_date_in(now, &system_tz());
    let started = today.checked_sub(60.days()).unwrap();
    vault.settle_karma(started).unwrap();
    // A 100-point day for four days settles to 400 -- past Abhyasi -- via
    // tasks (40 cap), a journal-less day still: habits and tasks together.
    let mut big = Tracker::new("Big", TrackerKind::Check);
    big.karma = Some(40);
    let big = a_tracked(&vault, big);
    for n in 20..40 {
        let at = now - (n * 24).hours();
        let date = local_date_in(at, &system_tz());
        vault.save_reading(&Reading::on(big.id, date, 1.0)).unwrap();
        for i in 0..4 {
            vault.save_task(&done(&format!("t{n}-{i}"), at)).unwrap();
        }
    }
    let book = vault.settle_karma(today).unwrap();
    assert!(book.settled_total() >= 300, "{}", book.settled_total());
    assert!(book.ranks.iter().any(|r| r.rank == Rank::Abhyasi));
    let good = book.siddhis.iter().filter(|s| s.siddhi == Siddhi::FirstGoodDay).count();
    assert_eq!(good, 1, "a day of 60 is a good day, once");
    assert!(book.siddhis.iter().any(|s| s.siddhi == Siddhi::FullWeek));
    // Settling again changes nothing.
    assert_eq!(vault.settle_karma(today).unwrap(), book);

    // A rotten day today does not lower the rank.
    for name in ["A", "B", "C"] {
        let mut t = Tracker::new(name, TrackerKind::Check);
        t.karma = Some(-50);
        let t = a_tracked(&vault, t);
        vault.save_reading(&Reading::on(t.id, today, 1.0)).unwrap();
    }
    let report = vault.karma(today, today, today).unwrap();
    assert!(report.standing.unwrap().rank >= Rank::Abhyasi);
    assert_eq!(report.siddhis.len(), book.siddhis.len());
}
