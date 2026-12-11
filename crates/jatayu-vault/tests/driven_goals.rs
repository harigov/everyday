//! A goal the assistant drives, at the vault: the drive's own lifecycle, its
//! plan note, its reviews, how it is doing and what a dream reads of it; and
//! the two measures that make any goal countable, workouts and finished
//! tasks. See `docs/plans/understanding.md`.

mod support;

use jatayu_core::health::{Activity, Workout};
use jatayu_core::purpose::{Drive, DriveStage, Forecast, GoalReview, MAX_GOAL_REVIEWS};
use jatayu_core::store::trackers::ReadingQuery;
use jatayu_core::tracker::{MAX_QUESTION_CHARS, WorkoutMeasure};
use jatayu_core::{
    Area, BlockSubject, Completable, Goal, NoteOrigin, Project, Reading, Task, TaskStatus,
    TimeBlock, Tracker, TrackerKind, TrackerSource, Vault, WorkoutId,
};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use support::vault;

fn a_goal(v: &Vault, title: &str) -> Goal {
    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    let goal = Goal::new(area.id, title);
    v.save_goal(&goal).unwrap();
    goal
}

fn days_ago(v: &Vault, n: i64) -> Date {
    v.today().checked_sub(jiff::Span::new().days(n)).unwrap()
}

/// Noon, `n` days ago, in the vault's own zone.
fn noon(v: &Vault, n: i64) -> Timestamp {
    v.zone().to_timestamp(days_ago(v, n).at(12, 0, 0, 0)).unwrap()
}

fn workout(activity: Activity, start: Timestamp, minutes: i64, km: Option<f64>) -> Workout {
    let now = Timestamp::now();
    Workout {
        id: WorkoutId::new(),
        activity,
        name: String::new(),
        start,
        end: start + SignedDuration::from_mins(minutes),
        offset_min: 0,
        active_energy_kcal: Some(100.0),
        total_energy_kcal: None,
        distance_m: km.map(|k| k * 1000.0),
        elevation_up_m: None,
        avg_hr: None,
        max_hr: None,
        effort: None,
        indoor: None,
        source: String::new(),
        source_id: None,
        external_id: String::new(),
        route: None,
        note: String::new(),
        key: String::new(),
        hidden: false,
        created_at: now,
        updated_at: now,
    }
}

fn days_of(v: &Vault, t: &Tracker) -> Vec<(Date, f64)> {
    let q = ReadingQuery {
        tracker_ids: vec![t.id],
        ..ReadingQuery::between(days_ago(v, 10), v.today())
    };
    v.tracker_days(&q).unwrap().iter().map(|d| (d.date, d.sum)).collect()
}

#[test]
fn a_goal_is_driven_planned_finished_and_taken_up_again() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Run a marathon");
    let today = v.today();

    let driven = v.drive_goal(goal.id, true, today).unwrap();
    let drive = driven.drive.unwrap();
    assert_eq!((drive.stage, drive.since), (DriveStage::Kickoff, today));

    // Their words are set through update_drive, and checked.
    v.update_drive(goal.id, |d| {
        d.why = "So my kids see me finish something hard".into();
        Ok(())
    })
    .unwrap();
    assert!(
        v.update_drive(goal.id, |d| {
            d.why = "x".repeat(601);
            Ok(())
        })
        .is_err()
    );

    // The first plan makes a note under the goal, by the assistant, and the
    // goal goes under way.
    let (note, before) = v.write_goal_plan(goal.id, "# Plan\n\nRun Tuesday.").unwrap();
    assert!(before.is_none());
    assert_eq!(note.title, "Plan: Run a marathon");
    assert_eq!(note.origin, Some(NoteOrigin::Assistant));
    assert_eq!(note.purpose, Some(goal.purpose()));
    let drive = v.goal(goal.id).unwrap().drive.unwrap();
    assert_eq!((drive.stage, drive.plan_note_id), (DriveStage::UnderWay, Some(note.id)));

    // The second rewrites the same note, handing back the one it replaced.
    let (again, before) = v.write_goal_plan(goal.id, "Run Tuesday and Saturday.").unwrap();
    assert_eq!(again.id, note.id);
    assert!(before.unwrap().body.plain_text().contains("Run Tuesday."));
    assert!(again.body.plain_text().contains("Saturday"));

    // Too long a plan, and an empty one, are refused.
    let long = "x".repeat(jatayu_core::purpose::MAX_PLAN_CHARS + 1);
    assert!(v.write_goal_plan(goal.id, &long).is_err());
    assert!(v.write_goal_plan(goal.id, "  ").is_err());

    // A note they deleted is made again, not an error.
    v.delete_note(note.id).unwrap();
    let (fresh, before) = v.write_goal_plan(goal.id, "Start again.").unwrap();
    assert!(before.is_none());
    assert_ne!(fresh.id, note.id);
    assert_eq!(v.goal(goal.id).unwrap().drive.unwrap().plan_note_id, Some(fresh.id));

    // Stopping finishes it and keeps everything; taking it up again has a
    // plan, so goes straight under way.
    let stopped = v.drive_goal(goal.id, false, today).unwrap().drive.unwrap();
    assert_eq!(stopped.stage, DriveStage::Finished);
    assert_eq!(stopped.plan_note_id, Some(fresh.id));
    assert!(!stopped.why.is_empty());
    let back = v.drive_goal(goal.id, true, today).unwrap().drive.unwrap();
    assert_eq!(back.stage, DriveStage::UnderWay);
}

#[test]
fn reopening_a_drive_with_no_plan_starts_at_kickoff_and_a_done_goal_cannot_be_driven() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Read more");
    let today = v.today();

    assert!(v.drive_goal(goal.id, false, today).is_err(), "never driven, nothing to stop");
    v.drive_goal(goal.id, true, today).unwrap();
    v.drive_goal(goal.id, false, today).unwrap();
    let again = v.drive_goal(goal.id, true, today).unwrap().drive.unwrap();
    assert_eq!(again.stage, DriveStage::Kickoff);

    let mut done = v.goal(goal.id).unwrap();
    done.status = jatayu_core::GoalStatus::Done;
    v.save_goal(&done).unwrap();
    assert!(v.drive_goal(goal.id, true, today).unwrap_err().to_string().contains("done"));
}

#[test]
fn saving_a_goal_never_changes_what_is_driven() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Run a marathon");
    v.drive_goal(goal.id, true, v.today()).unwrap();

    // A screen that read the goal before it was handed over saves it back.
    let mut stale = v.goal(goal.id).unwrap();
    stale.drive = None;
    stale.notes = "Sub four hours".into();
    v.save_goal(&stale).unwrap();
    let kept = v.goal(goal.id).unwrap();
    assert_eq!(kept.notes, "Sub four hours");
    assert_eq!(kept.drive.unwrap().stage, DriveStage::Kickoff);

    // Nor can a save hand one over, singly or in a batch.
    let mut other = Goal::new(goal.area_id, "Sleep more");
    other.drive = Some(Drive::new(v.today()));
    v.save_goal(&other).unwrap();
    assert!(v.goal(other.id).unwrap().drive.is_none());

    let mut again = v.goal(goal.id).unwrap();
    again.drive = None;
    let mut sneaky = v.goal(other.id).unwrap();
    sneaky.drive = Some(Drive::new(v.today()));
    v.save_goals(&[again, sneaky]).unwrap();
    assert!(v.goal(goal.id).unwrap().drive.is_some());
    assert!(v.goal(other.id).unwrap().drive.is_none());
}

#[test]
fn a_weekly_review_replaces_the_same_day_and_the_oldest_goes_first() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Run a marathon");
    v.drive_goal(goal.id, true, v.today()).unwrap();
    let review = |on: Date, forecast, summary: &str| GoalReview {
        on,
        forecast,
        summary: summary.into(),
        next: String::new(),
    };

    let day = v.today();
    v.add_goal_review(goal.id, review(day, Forecast::OnTrack, "good")).unwrap();
    let g = v.add_goal_review(goal.id, review(day, Forecast::AtRisk, "worse")).unwrap();
    let reviews = g.drive.unwrap().reviews;
    assert_eq!(reviews.len(), 1);
    assert_eq!((reviews[0].forecast, reviews[0].summary.as_str()), (Forecast::AtRisk, "worse"));

    for n in 1..=(MAX_GOAL_REVIEWS as i64 + 3) {
        v.add_goal_review(goal.id, review(days_ago(&v, n), Forecast::OnTrack, "x")).unwrap();
    }
    let kept = v.goal(goal.id).unwrap().drive.unwrap().reviews;
    assert_eq!(kept.len(), MAX_GOAL_REVIEWS);
    assert_eq!(kept.last().unwrap().on, day, "the newest is kept");
    assert!(kept.windows(2).all(|w| w[0].on < w[1].on), "oldest first");

    let plain = a_goal(&v, "Not driven");
    assert!(v.add_goal_review(plain.id, review(day, Forecast::OnTrack, "x")).is_err());
}

#[test]
fn progress_reads_measures_sessions_and_tasks_filed_under_the_goal() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Run a marathon");
    v.drive_goal(goal.id, true, v.today()).unwrap();
    v.write_goal_plan(goal.id, "Run.").unwrap();

    // A measure: sessions of running a week, one workout so far this week.
    let mut runs = Tracker::new("Runs", TrackerKind::Amount);
    runs.source = TrackerSource::Workouts {
        activity: Some(Activity::Running),
        measure: WorkoutMeasure::Sessions,
    };
    runs.purpose = Some(goal.purpose());
    runs.targets.push(jatayu_core::Target {
        min: Some(3.0),
        max: None,
        per: jatayu_core::Period::Week,
        tally: jatayu_core::Tally::Value,
        tiny: None,
    });
    v.save_tracker(&runs).unwrap();
    v.save_workout(&workout(
        Activity::Running,
        Timestamp::now() - SignedDuration::from_mins(90),
        45,
        Some(8.0),
    ))
    .unwrap();

    // A check-in question with no target: reads as its last answer.
    let mut presence = Tracker::new("Presence", TrackerKind::Scale);
    presence.question = Some("How was the run, 1 to 5?".into());
    presence.purpose = Some(goal.purpose());
    v.save_tracker(&presence).unwrap();
    let mut reading = Reading::on(presence.id, v.today(), 4.0);
    reading.note = String::new();
    v.save_reading(&reading).unwrap();

    // An archived measure is left out.
    let mut gone = Tracker::new("Old", TrackerKind::Amount);
    gone.purpose = Some(goal.purpose());
    gone.archived = true;
    v.save_tracker(&gone).unwrap();

    // Sessions this week: one ended an hour ago, one still ahead.
    let week_start = jatayu_core::Period::Week.start_of(v.today());
    let tz = v.zone_name();
    for (offset, mins) in [(-120, 60), (120, 30)] {
        let start = Timestamp::now() + SignedDuration::from_mins(offset);
        if jatayu_core::model::local_date_in(start, &tz) < week_start {
            continue; // just after midnight on a Monday: nothing to compare
        }
        v.save_block(
            &TimeBlock::new(BlockSubject::Adhoc, start, mins, &tz).for_purpose(goal.purpose()),
        )
        .unwrap();
    }

    // Tasks: one open and one done under the goal's project, one elsewhere.
    let mut project = Project::new("Training");
    project.purpose = Some(goal.purpose());
    v.save_project(&project).unwrap();
    let mut open = Task::new("Book the race");
    open.project_id = Some(project.id);
    v.save_task(&open).unwrap();
    let mut finished = Task::new("Buy shoes");
    finished.purpose = Some(goal.purpose());
    finished.set_status(TaskStatus::Done);
    v.save_task(&finished).unwrap();
    v.save_task(&Task::new("Unrelated")).unwrap();

    let mut goal_now = v.goal(goal.id).unwrap();
    goal_now.horizon = Some(v.today().checked_add(jiff::Span::new().days(16)).unwrap());
    v.save_goal(&goal_now).unwrap();

    let p = v.goal_progress(goal.id, v.today()).unwrap();
    assert_eq!(p.plan.as_deref().map(str::trim), Some("Run."));
    assert_eq!(p.measures.len(), 2, "the archived one is left out: {:?}", p.measures);
    let run_line = p.measures.iter().find(|m| m.name == "Runs").unwrap();
    assert!(
        run_line.line.contains("1 sessions") && run_line.line.contains("at least 3"),
        "{}",
        run_line.line
    );
    assert!(matches!(run_line.standing.as_deref(), Some("short" | "onPace")));
    let ask = p.measures.iter().find(|m| m.name == "Presence").unwrap();
    assert!(ask.line.contains("4/10") || ask.line.contains("last"), "{}", ask.line);
    assert_eq!(ask.question.as_deref(), Some("How was the run, 1 to 5?"));
    assert!(p.sessions_planned >= p.sessions_done);
    if p.sessions_planned == 2 {
        assert_eq!((p.sessions_done, p.minutes_planned, p.minutes_done), (1, 90, 60));
    }
    assert_eq!((p.open_tasks, p.tasks_done_this_week), (1, 1));
    assert_eq!(p.weeks_left, Some(2));
    assert!(p.last_review.is_none());
}

#[test]
fn the_digest_names_each_driven_goal_and_one_line_for_a_paused_one() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let today = v.today();
    assert!(v.driven_goals_digest(today).unwrap().is_empty());

    let new = a_goal(&v, "Learn to cook");
    v.drive_goal(new.id, true, today).unwrap();
    let marathon = Goal::new(new.area_id, "Run a marathon");
    v.save_goal(&marathon).unwrap();
    v.drive_goal(marathon.id, true, today).unwrap();
    v.update_drive(marathon.id, |d| {
        d.why = "My kids".into();
        d.rhythm = "Tuesday and Saturday mornings".into();
        d.push = Some(jatayu_core::agent::proactive::Push::Firm);
        d.reviews.push(GoalReview {
            on: days_ago(&v, 6),
            forecast: Forecast::AtRisk,
            summary: "Missed the long run. ".repeat(30),
            next: "Move the long run to Sunday".into(),
        });
        Ok(())
    })
    .unwrap();
    let (plan, _) = v.write_goal_plan(marathon.id, "Run.").unwrap();
    let rest = Goal::new(new.area_id, "Sleep more");
    v.save_goal(&rest).unwrap();
    v.drive_goal(rest.id, true, today).unwrap();
    v.update_drive(rest.id, |d| {
        d.stage = DriveStage::Paused;
        Ok(())
    })
    .unwrap();

    let digest = v.driven_goals_digest(today).unwrap();
    assert_eq!(digest.len(), 3, "{digest:#?}");
    let cook = digest.iter().find(|g| g.starts_with("Learn to cook")).unwrap();
    assert!(cook.contains("kickoff") && cook.contains("No plan yet"), "{cook}");
    assert!(cook.contains(&new.id.to_string()));
    let run = digest.iter().find(|g| g.starts_with("Run a marathon")).unwrap();
    for want in ["under way", "firm", "My kids", "Tuesday and Saturday", "at risk", "Sunday"] {
        assert!(run.contains(want), "missing {want:?}: {run}");
    }
    assert!(run.contains(&plan.id.to_string()) && run.contains(&marathon.id.to_string()));
    assert!(run.chars().count() <= 1_500, "{} chars", run.chars().count());
    let paused = digest.iter().find(|g| g.starts_with("Sleep more")).unwrap();
    assert!(paused.contains("paused") && !paused.contains('\n'), "{paused}");
}

#[test]
fn workouts_count_on_the_day_each_started_by_their_own_measure_and_hidden_ones_never() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let make = |name: &str, activity, measure| {
        let mut t = Tracker::new(name, TrackerKind::Amount);
        t.source = TrackerSource::Workouts { activity, measure };
        v.save_tracker(&t).unwrap();
        v.tracker(t.id).unwrap()
    };
    let runs = make("Runs", Some(Activity::Running), WorkoutMeasure::Sessions);
    let minutes = make("Minutes", None, WorkoutMeasure::Minutes);
    let km = make("Run km", Some(Activity::Running), WorkoutMeasure::Kilometres);
    assert_eq!(
        (runs.unit.as_str(), minutes.unit.as_str(), km.unit.as_str()),
        ("sessions", "min", "km")
    );

    v.save_workout(&workout(Activity::Running, noon(&v, 2), 30, Some(5.0))).unwrap();
    v.save_workout(&workout(
        Activity::Running,
        noon(&v, 2) + SignedDuration::from_hours(3),
        40,
        Some(7.5),
    ))
    .unwrap();
    v.save_workout(&workout(Activity::Yoga, noon(&v, 1), 60, None)).unwrap();
    let hidden = v.save_workout(&workout(Activity::Running, noon(&v, 3), 90, Some(20.0))).unwrap();
    v.delete_workout(hidden.id).unwrap(); // a watch's workout stays, hidden; one typed in goes

    let (d2, d1) = (days_ago(&v, 2), days_ago(&v, 1));
    assert_eq!(days_of(&v, &runs), [(d2, 2.0)]);
    assert_eq!(days_of(&v, &minutes), [(d2, 70.0), (d1, 60.0)]);
    assert_eq!(days_of(&v, &km), [(d2, 12.5)]);

    // Years back is more than Health reads at once, so it reaches as far as
    // it can -- whatever the clocks did in between.
    let years = ReadingQuery {
        tracker_ids: vec![runs.id],
        ..ReadingQuery::between(days_ago(&v, 1200), v.today())
    };
    assert_eq!(v.tracker_days(&years).unwrap().len(), 1);

    // Computed, so never logged to by hand.
    let err = v.save_reading(&Reading::on(runs.id, d2, 1.0)).unwrap_err();
    assert!(err.to_string().contains("worked out"), "{err}");
}

#[test]
fn tasks_done_count_on_the_day_completed_under_the_trackers_purpose_or_all() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let goal = a_goal(&v, "Launch");
    let other = Goal::new(goal.area_id, "Else");
    v.save_goal(&other).unwrap();
    let mut project = Project::new("Launch work");
    project.purpose = Some(goal.purpose());
    v.save_project(&project).unwrap();

    let done = |title: &str, f: &dyn Fn(&mut Task)| {
        let mut t = Task::new(title);
        f(&mut t);
        t.set_status(TaskStatus::Done);
        v.save_task(&t).unwrap();
    };
    done("by project", &|t| t.project_id = Some(project.id));
    done("by pointer", &|t| t.purpose = Some(goal.purpose()));
    done("elsewhere", &|t| t.purpose = Some(other.purpose()));
    done("filed under nothing", &|_| {});
    let mut open = Task::new("not yet");
    open.purpose = Some(goal.purpose());
    v.save_task(&open).unwrap();

    let make = |purpose| {
        let mut t = Tracker::new("Tasks", TrackerKind::Amount);
        t.source = TrackerSource::TasksDone;
        t.purpose = purpose;
        v.save_tracker(&t).unwrap();
        v.tracker(t.id).unwrap()
    };
    let mine = make(Some(goal.purpose()));
    let all = make(None);
    assert_eq!(mine.unit, "tasks");
    assert_eq!(days_of(&v, &mine), [(v.today(), 2.0)]);
    assert_eq!(days_of(&v, &all), [(v.today(), 4.0)]);
    assert!(v.save_reading(&Reading::on(mine.id, v.today(), 1.0)).is_err());
}

#[test]
fn a_check_in_question_is_one_short_line_and_only_for_a_tracker_kept_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());

    let mut manual = Tracker::new("Presence", TrackerKind::Scale);
    manual.question = Some("  How present were you, 1 to 5?  ".into());
    v.save_tracker(&manual).unwrap();
    assert_eq!(
        v.tracker(manual.id).unwrap().question.as_deref(),
        Some("How present were you, 1 to 5?")
    );

    manual.question = Some("x".repeat(MAX_QUESTION_CHARS + 1));
    assert!(v.save_tracker(&manual).is_err());
    manual.question = Some("two\nlines".into());
    assert!(v.save_tracker(&manual).is_err());
    manual.question = Some("   ".into());
    v.save_tracker(&manual).unwrap();
    assert_eq!(v.tracker(manual.id).unwrap().question, None);

    let mut derived = Tracker::new("Tasks", TrackerKind::Amount);
    derived.source = TrackerSource::TasksDone;
    derived.question = Some("Anything?".into());
    v.save_tracker(&derived).unwrap();
    assert_eq!(v.tracker(derived.id).unwrap().question, None, "cleared on a derived tracker");
}
