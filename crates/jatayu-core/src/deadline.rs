//! Time-sensitive tasks: deadlines the world set, chased as they come closer.
//!
//! A [`Task::time_sensitive`] task has a due date nobody can move -- taxes, a
//! renewal, a payment, a form. Beside any reminder the person set on it
//! ([`Task::remind_at`]), it has reminders of its own, at fixed points before
//! the deadline and every morning after it until it is done:
//!
//! ```text
//!   7 days   3 days   the day before   the morning of   2 hours before   overdue
//!   09:00    09:00    09:00            09:00            (with a time)    09:00 daily
//! ```
//!
//! Each point is a moment in the person's zone. [`due_nudge`] answers which,
//! if any, is due now: the latest point that has come round and is later than
//! both [`Task::nudged_at`] and `created_at` -- so a task made the day before
//! its deadline is not told it has a week left, and several points missed
//! while the app was shut are one reminder, not five.
//!
//! The service's sweep (`jatayu_service::deadlines`) sends it on the
//! scheduler's minute and stamps `nudged_at`.

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp};

use crate::task::Task;

/// The hour of the morning a day's reminder goes out.
pub const NUDGE_HOUR: i8 = 9;

/// How long before a deadline with a time of day the last reminder goes out.
pub const LAST_CALL_HOURS: i64 = 2;

/// How many mornings after its deadline an undone task is still chased.
pub const OVERDUE_DAYS: i64 = 14;

/// The deadline itself: the due date at its time of day, or the end of that
/// day for a deadline with no time. `None` for a task with no due date.
pub fn deadline(task: &Task, zone: &TimeZone) -> Option<Timestamp> {
    let day = task.due_date?;
    let time = task.due_time.unwrap_or_else(|| jiff::civil::time(23, 59, 59, 0));
    at(day, time, zone)
}

/// `day` at `time` in `zone`. A time that falls in a gap -- the hour the
/// clocks skip -- lands just after it, as jiff's default has it, so a
/// morning reminder still goes out on a spring-forward day.
fn at(day: Date, time: Time, zone: &TimeZone) -> Option<Timestamp> {
    day.to_datetime(time).to_zoned(zone.clone()).ok().map(|z| z.timestamp())
}

/// 09:00 on `day`: where the day's reminder goes.
fn morning(day: Date, zone: &TimeZone) -> Option<Timestamp> {
    at(day, jiff::civil::time(NUDGE_HOUR, 0, 0, 0), zone)
}

/// `day` moved by `days`, either way.
fn shifted(day: Date, days: i64) -> Option<Date> {
    day.checked_add(Span::new().days(days)).ok()
}

/// Every point a time-sensitive task is to be reminded at, earliest first --
/// see the module docs. Empty for a task that is not time-sensitive, has no
/// due date, or is closed.
pub fn nudge_points(task: &Task, zone: &TimeZone) -> Vec<Timestamp> {
    let (Some(due), Some(end)) = (task.due_date, deadline(task, zone)) else {
        return Vec::new();
    };
    if !task.time_sensitive || !task.status.is_open() {
        return Vec::new();
    }
    let mut points = Vec::new();
    // The mornings before: a week, three days, the day before, and the day
    // itself -- the last only when the deadline is later than 09:00, or a
    // deadline at 08:00 would be reminded of an hour after it passed.
    let mut mornings: Vec<Timestamp> = [7, 3, 1, 0]
        .into_iter()
        .filter_map(|n| shifted(due, -n))
        .filter_map(|day| morning(day, zone))
        .filter(|p| *p < end)
        .collect();
    let on_the_day = morning(due, zone).filter(|p| *p < end);
    // Two hours before a deadline with a time on it, unless the morning of
    // the day is already as close as that.
    if task.due_time.is_some() {
        let last_call = end - SignedDuration::from_hours(LAST_CALL_HOURS);
        if on_the_day.is_none_or(|p| last_call > p) {
            points.push(last_call);
        }
    }
    points.append(&mut mornings);
    // And every morning after, for a while: it is still owed.
    points.extend(
        (1..=OVERDUE_DAYS).filter_map(|n| shifted(due, n)).filter_map(|d| morning(d, zone)),
    );
    points.sort();
    points.dedup();
    points
}

/// The point due as of `now`, if any -- see the module docs.
pub fn due_nudge(task: &Task, now: Timestamp, zone: &TimeZone) -> Option<Timestamp> {
    let baseline = task.nudged_at.map_or(task.created_at, |n| n.max(task.created_at));
    nudge_points(task, zone).into_iter().rfind(|p| *p > baseline && *p <= now)
}

/// How the deadline reads in a reminder, relative to `now`: "Due in 7 days",
/// "Due tomorrow", "Due today at 5:00 pm", "Due in 2 hours", "Overdue by 3
/// days".
pub fn describe(task: &Task, now: Timestamp, zone: &TimeZone) -> String {
    let (Some(due), Some(end)) = (task.due_date, deadline(task, zone)) else {
        return String::new();
    };
    let today = now.to_zoned(zone.clone()).date();
    let days = i64::from((due - today).get_days());
    let clock = task.due_time.map(|t| t.strftime("%-I:%M %P").to_string());
    if end <= now {
        return match (days, clock) {
            (0, Some(c)) => format!("Overdue since {c}"),
            (0, None) => "Overdue".to_string(),
            (d, _) => format!("Overdue by {}", plural(-d, "day")),
        };
    }
    let at = |when: &str| match &clock {
        Some(c) => format!("{when} at {c}"),
        None => when.to_string(),
    };
    if clock.is_some() && end.duration_since(now) < SignedDuration::from_hours(3) {
        let minutes = end.duration_since(now).as_mins();
        return if minutes < 60 {
            format!("Due in {}", plural(minutes.max(1), "minute"))
        } else {
            format!("Due in {}", plural((minutes + 30) / 60, "hour"))
        };
    }
    match days {
        0 => at("Due today"),
        1 => at("Due tomorrow"),
        d => format!("Due in {}", plural(d, "day")),
    }
}

fn plural(n: i64, unit: &str) -> String {
    if n == 1 { format!("1 {unit}") } else { format!("{n} {unit}s") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn la() -> TimeZone {
        TimeZone::get("America/Los_Angeles").unwrap()
    }

    fn local(zone: &TimeZone, y: i16, m: i8, d: i8, h: i8, min: i8) -> Timestamp {
        date(y, m, d).to_datetime(time(h, min, 0, 0)).to_zoned(zone.clone()).unwrap().timestamp()
    }

    /// A time-sensitive task due `on` (at `at`), made long ago.
    fn task(on: Date, at: Option<Time>) -> Task {
        let mut t = Task::new("File taxes");
        t.time_sensitive = true;
        t.due_date = Some(on);
        t.due_time = at;
        t.created_at = Timestamp::from_second(0).unwrap();
        t
    }

    fn hm(zone: &TimeZone, p: Timestamp) -> String {
        p.to_zoned(zone.clone()).strftime("%m-%d %H:%M").to_string()
    }

    #[test]
    fn the_deadline_is_the_due_time_or_the_end_of_the_day() {
        let z = TimeZone::UTC;
        let mut t = task(date(2026, 4, 15), None);
        assert_eq!(
            deadline(&t, &z),
            Some(local(&z, 2026, 4, 15, 23, 59) + SignedDuration::from_secs(59))
        );
        t.due_time = Some(time(17, 0, 0, 0));
        assert_eq!(deadline(&t, &z), Some(local(&z, 2026, 4, 15, 17, 0)));
        t.due_date = None;
        assert_eq!(deadline(&t, &z), None);
    }

    #[test]
    fn an_all_day_deadline_has_every_point() {
        let z = TimeZone::UTC;
        let t = task(date(2026, 4, 15), None);
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert_eq!(got[..4], ["04-08 09:00", "04-12 09:00", "04-14 09:00", "04-15 09:00"]);
        assert_eq!(got[4], "04-16 09:00");
        assert_eq!(got.len(), 4 + 14);
    }

    #[test]
    fn a_timed_deadline_gets_a_last_call_after_the_morning() {
        let z = TimeZone::UTC;
        let t = task(date(2026, 4, 15), Some(time(17, 0, 0, 0)));
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert_eq!(got[3], "04-15 09:00");
        assert_eq!(got[4], "04-15 15:00");
    }

    #[test]
    fn a_deadline_before_the_morning_has_no_morning_of() {
        let z = TimeZone::UTC;
        let t = task(date(2026, 4, 15), Some(time(8, 0, 0, 0)));
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert_eq!(got[..4], ["04-08 09:00", "04-12 09:00", "04-14 09:00", "04-15 06:00"]);
        assert_eq!(got[4], "04-16 09:00", "nothing at 09:00 on the day, an hour after it passed");
    }

    #[test]
    fn a_deadline_soon_after_the_morning_has_only_the_morning() {
        // 10:30: two hours before is 08:30, earlier than the morning's 09:00.
        let z = TimeZone::UTC;
        let t = task(date(2026, 4, 15), Some(time(10, 30, 0, 0)));
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert!(got.contains(&"04-15 09:00".to_string()));
        assert!(!got.contains(&"04-15 08:30".to_string()));
    }

    #[test]
    fn closed_and_ordinary_tasks_get_nothing() {
        let z = TimeZone::UTC;
        let mut t = task(date(2026, 4, 15), None);
        t.time_sensitive = false;
        assert!(nudge_points(&t, &z).is_empty());
        let mut t = task(date(2026, 4, 15), None);
        t.status = crate::task::TaskStatus::Done;
        assert!(nudge_points(&t, &z).is_empty());
        let mut t = task(date(2026, 4, 15), None);
        t.due_date = None;
        assert!(nudge_points(&t, &z).is_empty());
        assert_eq!(due_nudge(&t, Timestamp::now(), &z), None);
    }

    #[test]
    fn missed_points_collapse_to_the_latest() {
        let z = TimeZone::UTC;
        let t = task(date(2026, 4, 15), None);
        // The app was shut from the week before to the evening before.
        let now = local(&z, 2026, 4, 14, 20, 0);
        assert_eq!(due_nudge(&t, now, &z), Some(local(&z, 2026, 4, 14, 9, 0)));
        // Nothing before the first point.
        assert_eq!(due_nudge(&t, local(&z, 2026, 4, 8, 8, 59), &z), None);
    }

    #[test]
    fn a_task_made_the_day_before_has_no_week_or_three_day_reminder() {
        let z = TimeZone::UTC;
        let mut t = task(date(2026, 4, 15), None);
        t.created_at = local(&z, 2026, 4, 14, 12, 0);
        assert_eq!(due_nudge(&t, local(&z, 2026, 4, 14, 13, 0), &z), None);
        assert_eq!(
            due_nudge(&t, local(&z, 2026, 4, 15, 9, 0), &z),
            Some(local(&z, 2026, 4, 15, 9, 0))
        );
    }

    #[test]
    fn a_reminder_sent_is_not_sent_again() {
        let z = TimeZone::UTC;
        let mut t = task(date(2026, 4, 15), None);
        let now = local(&z, 2026, 4, 12, 9, 5);
        assert_eq!(due_nudge(&t, now, &z), Some(local(&z, 2026, 4, 12, 9, 0)));
        t.nudged_at = Some(now);
        assert_eq!(due_nudge(&t, now + SignedDuration::from_hours(5), &z), None);
        assert_eq!(
            due_nudge(&t, local(&z, 2026, 4, 14, 9, 0), &z),
            Some(local(&z, 2026, 4, 14, 9, 0))
        );
    }

    #[test]
    fn chasing_stops_after_two_weeks() {
        let z = TimeZone::UTC;
        let mut t = task(date(2026, 4, 15), None);
        t.nudged_at = Some(local(&z, 2026, 4, 29, 9, 0));
        // 29 April is the fourteenth morning after; nothing follows it.
        assert_eq!(due_nudge(&t, local(&z, 2026, 5, 20, 9, 0), &z), None);
        t.nudged_at = Some(local(&z, 2026, 4, 28, 9, 0));
        assert_eq!(
            due_nudge(&t, local(&z, 2026, 5, 20, 9, 0), &z),
            Some(local(&z, 2026, 4, 29, 9, 0))
        );
    }

    #[test]
    fn mornings_stay_at_nine_across_a_clock_change() {
        // The clocks go back on 1 November 2026 in Los Angeles.
        let z = la();
        let t = task(date(2026, 11, 3), None);
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert_eq!(got[..4], ["10-27 09:00", "10-31 09:00", "11-02 09:00", "11-03 09:00"]);
        // And spring forward, 8 March 2026.
        let t = task(date(2026, 3, 10), None);
        let got: Vec<String> = nudge_points(&t, &z).iter().map(|p| hm(&z, *p)).collect();
        assert_eq!(got[..4], ["03-03 09:00", "03-07 09:00", "03-09 09:00", "03-10 09:00"]);
    }

    #[test]
    fn a_morning_in_a_skipped_hour_still_lands() {
        // 02:30 does not exist on 8 March 2026 in Los Angeles; the deadline
        // there is just after the gap.
        let z = la();
        let t = task(date(2026, 3, 8), Some(time(2, 30, 0, 0)));
        assert!(deadline(&t, &z).is_some());
    }

    #[test]
    fn it_reads_the_way_a_person_would_say_it() {
        let z = TimeZone::UTC;
        let say = |on: Date, at: Option<Time>, now: Timestamp| describe(&task(on, at), now, &z);
        let d = date(2026, 4, 15);
        assert_eq!(say(d, None, local(&z, 2026, 4, 8, 9, 0)), "Due in 7 days");
        assert_eq!(say(d, None, local(&z, 2026, 4, 12, 9, 0)), "Due in 3 days");
        assert_eq!(say(d, None, local(&z, 2026, 4, 14, 9, 0)), "Due tomorrow");
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 14, 9, 0)),
            "Due tomorrow at 5:00 pm"
        );
        assert_eq!(say(d, None, local(&z, 2026, 4, 15, 9, 0)), "Due today");
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 15, 9, 0)),
            "Due today at 5:00 pm"
        );
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 15, 15, 0)),
            "Due in 2 hours"
        );
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 15, 16, 30)),
            "Due in 30 minutes"
        );
        assert_eq!(say(d, None, local(&z, 2026, 4, 16, 9, 0)), "Overdue by 1 day");
        assert_eq!(say(d, None, local(&z, 2026, 4, 18, 9, 0)), "Overdue by 3 days");
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 15, 18, 0)),
            "Overdue since 5:00 pm"
        );
        assert_eq!(
            say(d, Some(time(17, 0, 0, 0)), local(&z, 2026, 4, 17, 9, 0)),
            "Overdue by 2 days"
        );
    }
}
