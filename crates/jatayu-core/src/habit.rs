//! How a habit is going, the way a person reads it: kept on how many of the
//! last fourteen days (or eight weeks), the streak with its shields, the
//! best run, and how many times they came back.
//!
//! The Rust mirror of `ui/src/lib/habits.ts`'s consistency rules, for the
//! assistant's `habit_stats` tool and the assistant -- the two must agree, and
//! `scripts/habits` cases are written against both. The rules:
//!
//! - A period is **kept** when its value keeps the target
//!   ([`Target::kept_by`]: within bounds, or at least the tiny version).
//! - A period inside a pause is **paused**: neither kept nor missed, skipped
//!   by every count, never breaking a streak.
//! - A closed period with nothing recorded is **missed** -- unless the
//!   tracker reads a day only when something happened (a manual tracker
//!   with no min), when it is skipped, as `habits.ts` does.
//! - The open period (today, this week) counts as kept once kept, and is
//!   otherwise left out, never missed.
//! - **Shields**: a counter of kept periods in a row, reset by *any* miss
//!   (even one a shield covered), earns a shield each time it reaches a
//!   multiple of seven (daily) or four (weekly or longer), at most
//!   [`MAX_SHIELDS`] held. A miss with a shield in hand spends it and the
//!   streak run carries on; without one the run is zero. Open (unkept),
//!   unrecorded and paused periods are skipped by all of it.
//! - A **return** is a kept period after at least two missed in a row
//!   ([`RETURN_AFTER_MISSED`]); shield-covered misses still count as
//!   missed, and paused, skipped and open periods neither add to the missed
//!   run nor end it.
//!
//! # Periods
//!
//! Counted by the target's own `per`: days for a daily target, weeks (from
//! Monday, [`Period::start_of`]) for a weekly one, and calendar months,
//! quarters and years beyond that. `unit` is "days" for a daily target and
//! "weeks" for every other. A period is paused only when *every* day of it
//! from its start through today (or its end) is paused. The first period is
//! the one holding the first day anything was recorded: the weeks before
//! somebody began are not weeks they missed. `last_kept` is the last
//! recorded day inside the most recent kept period, or that period's start.
//!
//! # The open period
//!
//! Kept the moment it is, otherwise left out -- never missed -- with one
//! exception: a target with a maximum is never "kept" before its period
//! closes (it can still be gone over), but a period already past its
//! maximum is missed for good, as `habits.ts` reads it.
//!
//! See `docs/plans/behaviour-change.md`.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::health::Stat;
use crate::karma::RETURN_AFTER_MISSED;
use crate::store::trackers::TrackerDay;
use crate::tracker::{Period, Standing, Target, Tracker, TrackerSource};

/// Days the consistency of a daily habit is read over.
pub const CONSISTENCY_DAYS: u32 = 14;
/// Weeks the consistency of a weekly (or longer) habit is read over.
pub const CONSISTENCY_WEEKS: u32 = 8;
/// The most shields held at once.
pub const MAX_SHIELDS: u32 = 2;
/// Kept periods in a row that earn a shield, for a daily habit.
pub const SHIELD_EVERY_DAYS: u32 = 7;
/// Kept periods in a row that earn a shield, for a weekly (or longer) one.
pub const SHIELD_EVERY_WEEKS: u32 = 4;

/// How one habit is going.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HabitStats {
    /// Kept periods in the window.
    pub kept: u32,
    /// Periods in the window that counted (kept or missed; paused and
    /// skipped ones left out, the open one only if kept).
    pub of: u32,
    /// "days" for a daily target, "weeks" for every other period.
    pub unit: String,
    /// The current streak, shields spent included.
    pub streak: u32,
    /// The longest streak ever, over the days given.
    pub best: u32,
    /// Shields held now.
    pub shields: u32,
    /// Returns after a miss, over the days given.
    pub returns: u32,
    /// Kept periods, over the days given.
    pub total: u32,
    /// The last day something kept the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_kept: Option<Date>,
    /// The open period is already kept.
    pub kept_now: bool,
}

/// The target a habit is read by, in the order `ui/src/lib/habits.ts`'s
/// `streakTarget` picks: one that counts days, else the first that is not a
/// plain daily amount, else whatever the tracker has -- where the interface
/// would fall back to "any day recorded", this reads the amount asked for.
/// The `habit_stats` tool and the assistant's digest both read by this, so they
/// never report one habit two ways.
pub fn streak_target(tracker: &Tracker) -> Option<&Target> {
    use crate::tracker::{Period, Tally};
    let ring = |t: &&Target| t.per == Period::Day && t.tally == Tally::Value && t.max.is_none();
    tracker
        .targets
        .iter()
        .find(|t| t.tally == Tally::Days)
        .or_else(|| tracker.targets.iter().find(|t| !ring(t)))
        .or_else(|| tracker.targets.first())
}

/// How `tracker` is going against `target` up to `today`, from its days
/// (any order, any span -- the more history, the truer `best`), with
/// `paused` saying which days are in a pause. `None` when the tracker has no
/// target to read it by.
pub fn habit_stats(
    tracker: &Tracker,
    target: &Target,
    days: &[TrackerDay],
    today: Date,
    paused: &dyn Fn(Date) -> bool,
) -> Option<HabitStats> {
    let mut mine: Vec<&TrackerDay> =
        days.iter().filter(|d| d.tracker_id == tracker.id && d.date <= today).collect();
    mine.sort_by_key(|d| d.date);
    let per = target.per;
    let first = mine.first().map_or(today, |d| d.date.min(today));
    let manual = tracker.is_manual();
    let reading = matches!(
        &tracker.source,
        TrackerSource::Health {
            stat: Stat::Mean | Stat::Min | Stat::Max | Stat::Last | Stat::InRange { .. },
            ..
        }
    );

    // Every period from the first to today's, with how it was decided.
    let mut periods: Vec<(Date, State)> = Vec::new();
    let mut start = per.start_of(first);
    let current = per.start_of(today);
    loop {
        let end = per.end_from(start);
        let lo = mine.partition_point(|d| d.date < start);
        let hi = mine.partition_point(|d| d.date <= end);
        let inside = &mine[lo..hi];
        let open = start == current;
        let value = tracker.period_value(inside.iter().copied(), target.tally);
        let anything = inside.iter().any(|d| tracker.recorded(d));
        let state = if period_paused(per, start, end.min(today), paused) {
            State::Paused
        } else if open {
            if target.max.is_some() {
                if target.standing(value) == Standing::Over { State::Missed } else { State::Open }
            } else if target.kept_by(value) {
                State::Kept
            } else {
                State::Open
            }
        } else if !anything && (reading || (manual && target.min.is_none())) {
            State::Skipped
        } else if target.kept_by(value) {
            State::Kept
        } else {
            State::Missed
        };
        periods.push((start, state));
        if open {
            break;
        }
        match end.tomorrow() {
            Ok(next) => start = next,
            Err(_) => break,
        }
    }

    // Walk forward: a run grows on a kept period, a shield is earned at
    // every Nth, and a miss spends one if there is one to spend.
    let every = if per == Period::Day { SHIELD_EVERY_DAYS } else { SHIELD_EVERY_WEEKS };
    let (mut run, mut best, mut shields, mut in_a_row) = (0u32, 0u32, 0u32, 0u32);
    let (mut missed_run, mut returns, mut total) = (0u32, 0u32, 0u32);
    for (_, state) in &periods {
        match state {
            State::Kept => {
                run += 1;
                in_a_row += 1;
                total += 1;
                best = best.max(run);
                if in_a_row % every == 0 {
                    shields = (shields + 1).min(MAX_SHIELDS);
                }
                if missed_run >= RETURN_AFTER_MISSED {
                    returns += 1;
                }
                missed_run = 0;
            }
            State::Missed => {
                missed_run += 1;
                in_a_row = 0;
                if shields > 0 {
                    shields -= 1;
                } else {
                    run = 0;
                }
            }
            State::Paused | State::Skipped | State::Open => {}
        }
    }

    let window = if per == Period::Day { CONSISTENCY_DAYS } else { CONSISTENCY_WEEKS } as usize;
    let recent = &periods[periods.len().saturating_sub(window)..];
    let kept = recent.iter().filter(|(_, s)| *s == State::Kept).count() as u32;
    // Closed misses only: the open period counts once kept, never as a miss
    // while it is still going -- today over its limit is still today. The
    // interface's `consistency` counts the same way, so "9 of the last 13"
    // reads the same in both. (The streak, above, does treat an open period
    // already over its max as broken.)
    let open_at = periods.len().saturating_sub(1);
    let missed = recent
        .iter()
        .enumerate()
        .filter(|(i, (_, s))| *s == State::Missed && periods.len() - recent.len() + i != open_at)
        .count() as u32;

    let last_kept = periods.iter().rev().find(|(_, s)| *s == State::Kept).and_then(|(start, _)| {
        let end = per.end_from(*start).min(today);
        // The latest day in it with something recorded, else its last day.
        mine.iter()
            .rev()
            .find(|d| d.date >= *start && d.date <= end && tracker.recorded(d))
            .map(|d| d.date)
            .or(Some(*start))
    });

    Some(HabitStats {
        kept,
        of: kept + missed,
        unit: if per == Period::Day { "days" } else { "weeks" }.into(),
        streak: run,
        best,
        shields,
        returns,
        total,
        last_kept,
        kept_now: periods.last().is_some_and(|(_, s)| *s == State::Kept),
    })
}

/// How a period was decided.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Kept,
    Missed,
    Paused,
    /// A closed period nobody could have recorded in, left out.
    Skipped,
    /// Still running and not kept yet.
    Open,
}

/// A period is paused only when every one of its days up to `last` is.
fn period_paused(per: Period, start: Date, last: Date, paused: &dyn Fn(Date) -> bool) -> bool {
    if per == Period::Day {
        return paused(start);
    }
    let mut day = start;
    while day <= last {
        if !paused(day) {
            return false;
        }
        match day.tomorrow() {
            Ok(next) => day = next,
            Err(_) => break,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::{Tally, TrackerKind};

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn day(t: &Tracker, date: &str, sum: f64) -> TrackerDay {
        TrackerDay {
            tracker_id: t.id,
            date: d(date),
            count: 1,
            sum,
            max: sum,
            first_at: None,
            last_at: None,
        }
    }

    /// Daily days from `from` (inclusive) for `n` days, each with `sum`.
    fn run(t: &Tracker, from: &str, n: i64, sum: f64) -> Vec<TrackerDay> {
        (0..n)
            .map(|i| {
                let date = d(from).checked_add(jiff::Span::new().days(i)).unwrap();
                day(t, &date.to_string(), sum)
            })
            .collect()
    }

    fn never(_: Date) -> bool {
        false
    }

    fn walk() -> (Tracker, Target) {
        (Tracker::new("Walk", TrackerKind::Amount), Target::at_least(30.0, Period::Day))
    }

    #[test]
    fn a_tracker_with_nothing_recorded_reads_as_nothing_kept() {
        let (t, target) = walk();
        let s = habit_stats(&t, &target, &[], d("2026-11-10"), &never).unwrap();
        assert_eq!((s.streak, s.best, s.total, s.of), (0, 0, 0, 0));
        assert!(!s.kept_now);
        assert_eq!(s.last_kept, None);
    }

    #[test]
    fn a_streak_counts_kept_days_and_today_only_once_kept() {
        let (t, target) = walk();
        let days = run(&t, "2026-11-04", 6, 30.0); // 4th..9th
        let s = habit_stats(&t, &target, &days, d("2026-11-10"), &never).unwrap();
        assert_eq!((s.streak, s.best, s.total), (6, 6, 6));
        assert!(!s.kept_now, "today is open until it is kept");
        assert_eq!(s.of, 6, "the open day is left out of the denominator");
        assert_eq!(s.last_kept, Some(d("2026-11-09")));
        let mut more = days.clone();
        more.push(day(&t, "2026-11-10", 31.0));
        let s = habit_stats(&t, &target, &more, d("2026-11-10"), &never).unwrap();
        assert_eq!((s.streak, s.total, s.of, s.kept), (7, 7, 7, 7));
        assert!(s.kept_now);
        assert_eq!(s.shields, 1, "seven in a row earns a shield");
    }

    #[test]
    fn the_tiny_version_keeps_the_streak() {
        let (t, mut target) = walk();
        target.tiny = Some(5.0);
        let mut days = run(&t, "2026-11-04", 3, 30.0);
        days.push(day(&t, "2026-11-07", 6.0)); // a hard day
        days.push(day(&t, "2026-11-08", 4.0)); // too small: a miss
        let s = habit_stats(&t, &target, &days, d("2026-11-10"), &never).unwrap();
        // 4,5,6 kept; 7 tiny-kept; 8 missed; 9 missed.
        assert_eq!(s.best, 4);
        assert_eq!(s.streak, 0);
        assert_eq!(s.total, 4);
    }

    #[test]
    fn a_pause_inside_a_streak_neither_breaks_nor_adds_to_it() {
        let (t, target) = walk();
        let mut days = run(&t, "2026-11-01", 3, 30.0); // 1..3
        days.extend(run(&t, "2026-11-07", 2, 30.0)); // 7,8
        let pause = |x: Date| x >= d("2026-11-04") && x <= d("2026-11-06");
        let s = habit_stats(&t, &target, &days, d("2026-11-09"), &pause).unwrap();
        assert_eq!((s.streak, s.best, s.total), (5, 5, 5));
        // The same gap unpaused is three misses.
        let s = habit_stats(&t, &target, &days, d("2026-11-09"), &never).unwrap();
        assert_eq!((s.streak, s.best), (2, 3));
    }

    #[test]
    fn a_shield_covers_one_miss_and_two_in_a_row_break_the_streak() {
        let (t, target) = walk();
        // Seven kept earns a shield; one miss spends it; the run goes on.
        let mut days = run(&t, "2026-11-01", 7, 30.0); // 1..7
        days.extend(run(&t, "2026-11-09", 2, 30.0)); // 9,10 (8th missed)
        let s = habit_stats(&t, &target, &days, d("2026-11-11"), &never).unwrap();
        assert_eq!(s.streak, 9);
        assert_eq!(s.shields, 0);
        assert_eq!(s.returns, 0, "one miss is not a return");
        // Two misses in a row: the shield covers one, the next breaks it.
        let mut days = run(&t, "2026-11-01", 7, 30.0);
        days.extend(run(&t, "2026-11-10", 1, 30.0)); // 8th, 9th missed
        let s = habit_stats(&t, &target, &days, d("2026-11-11"), &never).unwrap();
        assert_eq!(s.streak, 1);
        assert_eq!(s.best, 7);
        assert_eq!(s.returns, 1, "kept after two missed in a row");
    }

    #[test]
    fn a_shield_only_covers_a_miss_after_it_was_earned() {
        let (t, target) = walk();
        // Miss on the 3rd with no shield yet: the run breaks.
        let mut days = run(&t, "2026-11-01", 2, 30.0);
        days.extend(run(&t, "2026-11-04", 3, 30.0));
        let s = habit_stats(&t, &target, &days, d("2026-11-07"), &never).unwrap();
        assert_eq!((s.streak, s.best), (3, 3));
        assert_eq!(s.shields, 0);
    }

    #[test]
    fn a_covered_miss_restarts_the_count_towards_the_next_shield() {
        let (t, target) = walk();
        // 7 kept (shield), a covered miss, then 6 kept: no second shield,
        // since the count restarted at the miss.
        let mut days = run(&t, "2026-11-01", 7, 30.0);
        days.extend(run(&t, "2026-11-09", 6, 30.0));
        let s = habit_stats(&t, &target, &days, d("2026-11-15"), &never).unwrap();
        assert_eq!((s.streak, s.shields), (13, 0));
        days.push(day(&t, "2026-11-15", 30.0));
        let s = habit_stats(&t, &target, &days, d("2026-11-15"), &never).unwrap();
        assert_eq!((s.streak, s.shields), (14, 1));
    }

    #[test]
    fn shields_are_capped() {
        let (t, target) = walk();
        let days = run(&t, "2026-10-01", 30, 30.0);
        let s = habit_stats(&t, &target, &days, d("2026-10-31"), &never).unwrap();
        assert_eq!(s.streak, 30);
        assert_eq!(s.shields, MAX_SHIELDS);
    }

    #[test]
    fn a_return_is_a_kept_day_after_two_missed_and_pauses_do_not_count() {
        let (t, target) = walk();
        let mut days = run(&t, "2026-11-01", 2, 30.0);
        days.extend(run(&t, "2026-11-06", 1, 30.0)); // 3,4,5 missed
        let s = habit_stats(&t, &target, &days, d("2026-11-07"), &never).unwrap();
        assert_eq!(s.returns, 1);
        // Paused 3rd and 4th: one real miss, so not a return.
        let pause = |x: Date| x >= d("2026-11-03") && x <= d("2026-11-04");
        let s = habit_stats(&t, &target, &days, d("2026-11-07"), &pause).unwrap();
        assert_eq!(s.returns, 0);
    }

    #[test]
    fn a_manual_limit_with_nothing_recorded_is_skipped_not_kept_or_missed() {
        let tv = Tracker::new("TV", TrackerKind::Amount);
        let target = Target::at_most(60.0, Period::Day);
        let days = vec![day(&tv, "2026-11-01", 30.0), day(&tv, "2026-11-04", 90.0)];
        let s = habit_stats(&tv, &target, &days, d("2026-11-06"), &never).unwrap();
        // 1st kept, 2nd/3rd skipped, 4th over (missed), 5th skipped, 6th open.
        assert_eq!((s.total, s.of, s.streak), (1, 2, 0));
    }

    #[test]
    fn weekly_targets_count_weeks_from_monday() {
        let run_t = Tracker::new("Run", TrackerKind::Check);
        let target = Target::days(3, Period::Week);
        // Weeks of 2 Nov, 9 Nov, 16 Nov; today is Wednesday 18 Nov.
        let mut days = Vec::new();
        for date in ["2026-11-02", "2026-11-04", "2026-11-06"] {
            days.push(day(&run_t, date, 1.0)); // week 1 kept
        }
        days.push(day(&run_t, "2026-11-10", 1.0)); // week 2: one day only
        for date in ["2026-11-16", "2026-11-17", "2026-11-18"] {
            days.push(day(&run_t, date, 1.0)); // this week, kept already
        }
        let s = habit_stats(&run_t, &target, &days, d("2026-11-18"), &never).unwrap();
        assert_eq!(s.unit, "weeks");
        assert_eq!((s.total, s.of, s.kept), (2, 3, 2));
        assert!(s.kept_now);
        assert_eq!(s.streak, 1);
        assert_eq!(s.best, 1);
        assert_eq!(target.tally, Tally::Days);
    }

    #[test]
    fn a_week_is_paused_only_when_all_of_it_is() {
        let run_t = Tracker::new("Run", TrackerKind::Check);
        let target = Target::days(3, Period::Week);
        let days = vec![
            day(&run_t, "2026-11-02", 1.0),
            day(&run_t, "2026-11-03", 1.0),
            day(&run_t, "2026-11-04", 1.0),
        ];
        // Week of 9 Nov is away all week; week of 16 Nov is current.
        let pause = |x: Date| x >= d("2026-11-09") && x <= d("2026-11-15");
        let s = habit_stats(&run_t, &target, &days, d("2026-11-18"), &pause).unwrap();
        assert_eq!(s.streak, 1);
        assert_eq!(s.of, 1);
        // Away for most of it is not enough: the week is missed.
        let most = |x: Date| x >= d("2026-11-09") && x <= d("2026-11-14");
        let s = habit_stats(&run_t, &target, &days, d("2026-11-18"), &most).unwrap();
        assert_eq!((s.streak, s.of), (0, 2));
    }

    #[test]
    fn the_window_is_fourteen_days_and_returns_the_last_kept_day() {
        let (t, target) = walk();
        let days = run(&t, "2026-10-01", 30, 30.0);
        let s = habit_stats(&t, &target, &days, d("2026-11-15"), &never).unwrap();
        // The window is 2 Nov..15 Nov; the open 15th is left out and
        // nothing in it was kept.
        assert_eq!((s.kept, s.of), (0, 13));
        // Ending on the 30th instead, the window is 17 Oct..30 Oct.
        let s = habit_stats(&t, &target, &days, d("2026-10-30"), &never).unwrap();
        assert_eq!((s.kept, s.of), (14, 14));
        assert_eq!(s.last_kept, Some(d("2026-10-30")));
    }
}
