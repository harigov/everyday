//! How attention was spent, counted from screen time and the calendar: what
//! feedback on focus rests on. Pure functions over a day's timeline and
//! events somebody else has read, so the rules are tested without a store.
//!
//! Two views of a day:
//!
//! - [`screen_focus`]: from the screen timeline, how much was active, how
//!   often attention moved between applications, and the longest unbroken
//!   stretch on one.
//! - [`calendar_focus`]: from the day's meetings within working hours, how
//!   much they took and what room they left between them.
//!
//! Both are counts. Whether a number is good or bad is for the person and
//! the assistant to say.

use jiff::{Timestamp, tz::TimeZone};

use super::ScreenTimeline;

/// Two runs of screen time closer than this are one continuous spell of
/// work: a glance away to think is not a break, a coffee is.
pub const JOIN_GAP_SECS: i64 = 120;

/// A free stretch shorter than this is a gap between meetings, not time to
/// work in.
pub const MIN_FREE_SECS: i64 = 15 * 60;

/// A free stretch this long is enough for deep work.
pub const DEEP_SECS: i64 = 90 * 60;

/// Working hours, as hours of the day, when nothing better is known: the
/// calendar's free time is counted only inside them, so an evening event
/// does not make the morning look empty. Deliberately simple.
pub const WORK_START_HOUR: i8 = 9;
pub const WORK_END_HOUR: i8 = 18;

/// What a day's screen time says about focus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScreenFocus {
    /// Seconds of active use, overlapping devices counted once.
    pub active_secs: i64,
    /// Times attention moved from one application to another with less
    /// than [`JOIN_GAP_SECS`] between.
    pub switches: u32,
    /// The longest stretch on one application, in seconds, with its name.
    pub longest_secs: i64,
    pub longest_app: Option<String>,
}

impl ScreenFocus {
    /// Switches per active hour; `None` when there is under a quarter of an
    /// hour of activity to divide by, which would only be noise.
    pub fn switches_per_hour(&self) -> Option<f64> {
        (self.active_secs >= 15 * 60)
            .then(|| f64::from(self.switches) * 3600.0 / self.active_secs as f64)
    }
}

/// One run of the timeline, flattened: when, and which application.
struct Run<'a> {
    start: i64,
    end: i64,
    key: &'a str,
    name: &'a str,
}

/// Count `timeline`'s focus, on one device: the one with the most active
/// time that day (the first by name on a tie). Attention is on one screen at
/// a time, and a phone glanced at beside a laptop would otherwise cut the
/// laptop's stretches in two and invent switches where the person never left
/// their work. Runs on one device never overlap, so nothing is counted
/// twice, and the other devices' time is left out of every figure here.
/// Idle time is simply absent from the timeline, so it is never counted as
/// use, and a gap of [`JOIN_GAP_SECS`] or more ends a spell: a switch is
/// only counted inside one.
pub fn screen_focus(timeline: &ScreenTimeline) -> ScreenFocus {
    let mut by_device: std::collections::BTreeMap<&str, i64> = std::collections::BTreeMap::new();
    for r in timeline.runs.iter().filter(|r| r.end > r.start) {
        *by_device.entry(&r.device).or_default() += r.end.as_second() - r.start.as_second();
    }
    // BTreeMap order makes the first maximum the first by name.
    let primary = by_device.iter().fold(None, |best: Option<(&str, i64)>, (d, secs)| match best {
        Some((_, most)) if most >= *secs => best,
        _ => Some((d, *secs)),
    });
    let Some((primary, _)) = primary else { return ScreenFocus::default() };
    let mut runs: Vec<Run> = timeline
        .runs
        .iter()
        .filter(|r| r.end > r.start && r.device == primary)
        .map(|r| Run {
            start: r.start.as_second(),
            end: r.end.as_second(),
            key: &r.key,
            name: &r.name,
        })
        .collect();
    runs.sort_by_key(|r| (r.start, r.end));

    let mut out = ScreenFocus::default();
    // The stretch on one application being built, and the run before.
    let mut stretch: Option<(&str, &str, i64, i64)> = None; // key, name, start, end
    let mut covered = i64::MIN;
    let mut last_key: Option<&str> = None;
    let finish = |s: Option<(&str, &str, i64, i64)>, out: &mut ScreenFocus| {
        if let Some((_, name, start, end)) = s
            && end - start > out.longest_secs
        {
            out.longest_secs = end - start;
            out.longest_app = Some(name.to_string());
        }
    };
    for run in runs {
        let start = run.start.max(covered);
        if run.end <= start {
            continue; // wholly inside what another device already showed
        }
        out.active_secs += run.end - start;
        let joined = covered != i64::MIN && start - covered < JOIN_GAP_SECS;
        if joined && last_key.is_some_and(|k| k != run.key) {
            out.switches += 1;
        }
        match stretch {
            Some((key, name, s, _)) if joined && key == run.key => {
                stretch = Some((key, name, s, run.end));
            }
            _ => {
                finish(stretch, &mut out);
                stretch = Some((run.key, run.name, start, run.end));
            }
        }
        covered = run.end;
        last_key = Some(run.key);
    }
    finish(stretch, &mut out);
    out
}

/// What a day's meetings left of the working hours.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CalendarFocus {
    /// Number of meetings that fell (even partly) inside working hours.
    pub meetings: u32,
    /// Seconds inside working hours covered by meetings, overlaps once.
    pub meeting_secs: i64,
    /// Free stretches of [`MIN_FREE_SECS`] or more between and around the
    /// meetings, in seconds, in order.
    pub free_stretches: Vec<i64>,
}

impl CalendarFocus {
    pub fn longest_free_secs(&self) -> i64 {
        self.free_stretches.iter().copied().max().unwrap_or(0)
    }

    /// How many free stretches were [`DEEP_SECS`] or longer.
    pub fn deep_stretches(&self) -> usize {
        self.free_stretches.iter().filter(|s| **s >= DEEP_SECS).count()
    }
}

/// Count a day's meetings (`start`, `end`) against working hours on `day` in
/// `tz`, [`WORK_START_HOUR`] to [`WORK_END_HOUR`]. The caller passes only
/// the events that count as meetings: timed, not cancelled or declined,
/// with somebody else at them. Time outside working hours is ignored; a
/// meeting straddling the edge counts for the part inside.
pub fn calendar_focus(
    day: jiff::civil::Date,
    tz: &TimeZone,
    meetings: &[(Timestamp, Timestamp)],
) -> CalendarFocus {
    let at = |hour: i8| {
        day.at(hour, 0, 0, 0)
            .to_zoned(tz.clone())
            .map(|z| z.timestamp().as_second())
            .unwrap_or_default()
    };
    let (from, to) = (at(WORK_START_HOUR), at(WORK_END_HOUR));
    let mut spans: Vec<(i64, i64)> = meetings
        .iter()
        .map(|(s, e)| (s.as_second().max(from), e.as_second().min(to)))
        .filter(|(s, e)| e > s)
        .collect();
    spans.sort_unstable();

    let mut out = CalendarFocus { meetings: spans.len() as u32, ..Default::default() };
    let mut free_from = from;
    for (start, end) in spans {
        if start > free_from {
            out.push_free(start - free_from);
        }
        if end > free_from {
            out.meeting_secs += end - start.max(free_from);
            free_from = end;
        }
    }
    if to > free_from {
        out.push_free(to - free_from);
    }
    out
}

impl CalendarFocus {
    fn push_free(&mut self, secs: i64) {
        if secs >= MIN_FREE_SECS {
            self.free_stretches.push(secs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screentime::{SpanKind, TimelineRun};
    use jiff::civil::date;

    fn run(start: i64, end: i64, key: &str, device: &str) -> TimelineRun {
        TimelineRun {
            start: Timestamp::from_second(start).unwrap(),
            end: Timestamp::from_second(end).unwrap(),
            key: format!("app:{key}"),
            kind: SpanKind::App,
            name: key.to_string(),
            category: None,
            device: device.into(),
            title: String::new(),
        }
    }

    fn timeline(runs: Vec<TimelineRun>) -> ScreenTimeline {
        ScreenTimeline { date: date(2026, 11, 30), runs }
    }

    const MIN: i64 = 60;

    #[test]
    fn switches_count_only_between_close_runs() {
        // code 0-10m, mail 10m-12m (a switch), code again 12m-20m (a switch),
        // then a five minute break and chat (no switch: the break ended it).
        let t = timeline(vec![
            run(0, 10 * MIN, "code", "a"),
            run(10 * MIN, 12 * MIN, "mail", "a"),
            run(12 * MIN, 20 * MIN, "code", "a"),
            run(25 * MIN, 30 * MIN, "chat", "a"),
        ]);
        let f = screen_focus(&t);
        assert_eq!(f.switches, 2);
        assert_eq!(f.active_secs, 25 * MIN);
        // Longest on one app is the first code run: the second is separate
        // because mail came between.
        assert_eq!(f.longest_secs, 10 * MIN);
        assert_eq!(f.longest_app.as_deref(), Some("code"));
    }

    #[test]
    fn a_short_gap_on_one_app_joins_the_stretch() {
        let t = timeline(vec![run(0, 20 * MIN, "code", "a"), run(21 * MIN, 50 * MIN, "code", "a")]);
        let f = screen_focus(&t);
        assert_eq!(f.switches, 0);
        assert_eq!(f.longest_secs, 50 * MIN);
        // A gap of two minutes or more breaks it.
        let t = timeline(vec![run(0, 20 * MIN, "code", "a"), run(22 * MIN, 50 * MIN, "code", "a")]);
        assert_eq!(screen_focus(&t).longest_secs, 28 * MIN);
    }

    #[test]
    fn a_second_device_is_not_counted_twice() {
        let t = timeline(vec![run(0, 30 * MIN, "code", "a"), run(10 * MIN, 20 * MIN, "chat", "b")]);
        let f = screen_focus(&t);
        assert_eq!(f.active_secs, 30 * MIN);
        assert_eq!(f.switches, 0);
    }

    #[test]
    fn a_phone_run_across_a_laptop_switch_changes_nothing() {
        // The laptop switches once, at 30 minutes; the phone's chat spans
        // that moment and ends after it.
        let t = timeline(vec![
            run(0, 30 * MIN, "code", "laptop"),
            run(30 * MIN, 60 * MIN, "mail", "laptop"),
            run(20 * MIN, 45 * MIN, "chat", "phone"),
        ]);
        let f = screen_focus(&t);
        assert_eq!(f.switches, 1);
        assert_eq!(f.active_secs, 60 * MIN);
        assert_eq!(f.longest_secs, 30 * MIN);
    }

    #[test]
    fn little_activity_has_no_rate() {
        let t = timeline(vec![run(0, 5 * MIN, "code", "a"), run(5 * MIN, 6 * MIN, "mail", "a")]);
        let f = screen_focus(&t);
        assert_eq!(f.switches, 1);
        assert_eq!(f.switches_per_hour(), None);
        let t = timeline(vec![run(0, 30 * MIN, "code", "a"), run(30 * MIN, 60 * MIN, "mail", "a")]);
        assert_eq!(screen_focus(&t).switches_per_hour(), Some(1.0));
        assert_eq!(screen_focus(&timeline(Vec::new())), ScreenFocus::default());
    }

    fn ts(tz: &TimeZone, h: i8, m: i8) -> Timestamp {
        date(2026, 11, 30).at(h, m, 0, 0).to_zoned(tz.clone()).unwrap().timestamp()
    }

    #[test]
    fn meetings_leave_free_stretches_inside_working_hours() {
        let tz = TimeZone::get("America/Los_Angeles").unwrap();
        let day = date(2026, 11, 30);
        let meetings = [
            (ts(&tz, 10, 0), ts(&tz, 11, 0)),
            // Overlaps the first: counted once.
            (ts(&tz, 10, 30), ts(&tz, 11, 30)),
            // Leaves 10 minutes before it: not a stretch.
            (ts(&tz, 11, 40), ts(&tz, 13, 0)),
            // Straddles the end of the day: counts to 18:00 only.
            (ts(&tz, 17, 30), ts(&tz, 19, 0)),
        ];
        let f = calendar_focus(day, &tz, &meetings);
        assert_eq!(f.meetings, 4);
        assert_eq!(f.meeting_secs, (90 + 80 + 30) * MIN);
        // 9-10 (60), 13-17:30 (270); 11:30-11:40 is too short.
        assert_eq!(f.free_stretches, vec![60 * MIN, 270 * MIN]);
        assert_eq!(f.longest_free_secs(), 270 * MIN);
        assert_eq!(f.deep_stretches(), 1);
    }

    #[test]
    fn a_day_with_no_meetings_is_one_long_stretch() {
        let tz = TimeZone::get("America/Los_Angeles").unwrap();
        let f = calendar_focus(date(2026, 11, 30), &tz, &[]);
        assert_eq!(f.meeting_secs, 0);
        assert_eq!(f.free_stretches, vec![9 * 3600]);
    }

    #[test]
    fn meetings_outside_working_hours_are_ignored() {
        let tz = TimeZone::get("America/Los_Angeles").unwrap();
        let f = calendar_focus(date(2026, 11, 30), &tz, &[(ts(&tz, 19, 0), ts(&tz, 20, 0))]);
        assert_eq!(f.meetings, 0);
        assert_eq!(f.meeting_secs, 0);
    }
}
