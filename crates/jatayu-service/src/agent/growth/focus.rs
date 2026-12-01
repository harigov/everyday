//! Feedback material on how the person's attention is spent: yesterday and
//! the last week's working days -- hours in meetings, how many free stretches
//! the meetings left and how long the longest was, how often they switched
//! between applications in an active hour, and the longest stretch on one
//! application (screen time). Counts, never a verdict.

use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::screentime::focus::{CalendarFocus, ScreenFocus, calendar_focus, screen_focus};
use jiff::civil::{Date, Weekday};
use jiff::{Timestamp, Zoned};

use super::one_line;

/// Days the week's line looks back over, ending yesterday.
const WEEK_DAYS: i64 = 7;
/// Longest an application's name is shown, in characters.
const NAME_CHARS: usize = 30;

/// One day's counts; either half may be missing.
#[derive(Default, Clone)]
struct Day {
    screen: Option<ScreenFocus>,
    calendar: Option<CalendarFocus>,
}

impl Day {
    /// Whether the person was at work: any screen time, or a meeting.
    fn busy(&self) -> bool {
        self.screen.as_ref().is_some_and(|s| s.active_secs > 0)
            || self.calendar.as_ref().is_some_and(|c| c.meetings > 0)
    }
}

/// The focus block, as Markdown lines; empty when there is nothing to say.
/// Blocking.
///
/// "Yesterday" is the day before the owner's day (see
/// [`jatayu_core::agent::proactive::owner_day`]), the last whole one when the
/// dream runs in the small hours. The week is the seven days ending then,
/// cut to weekdays on which anything happened, so a weekend off does not
/// pull the averages down. Meetings are timed events somebody else is
/// invited to that are neither cancelled nor declined; working hours are
/// nine to six (`screentime::focus`).
pub fn material(vault: &Vault, now: &Zoned) -> String {
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), now.time_zone());
    let Ok(yesterday) = today.yesterday() else { return String::new() };
    let tz_name = vault.person_tz();
    let calendars = vault.supports_calendars();
    let day_of = |date: Date| Day {
        screen: vault
            .screen_timeline(date, &tz_name, &[])
            .ok()
            .map(|t| screen_focus(&t))
            .filter(|s| s.active_secs > 0),
        calendar: calendars.then(|| {
            let meetings: Vec<(Timestamp, Timestamp)> =
                crate::agent::proactive::situation::events_on(vault, date)
                    .into_iter()
                    .filter(|(line, busy)| *busy && line.attendees > 0)
                    .map(|(line, _)| (line.start, line.end))
                    .collect();
            calendar_focus(date, now.time_zone(), &meetings)
        }),
    };

    let last = day_of(yesterday);
    let mut week = Vec::new();
    for back in 0..WEEK_DAYS {
        let Ok(date) = yesterday.checked_sub(jiff::Span::new().days(back)) else { break };
        if matches!(date.weekday(), Weekday::Saturday | Weekday::Sunday) {
            continue;
        }
        let day = if back == 0 { last.clone() } else { day_of(date) };
        if day.busy() {
            week.push(day);
        }
    }
    format(&last, &week)
}

/// A length of time in words: "40 min", "1 h 10 min", "2 h".
fn duration(secs: i64) -> String {
    let minutes = (secs + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// Hours to one decimal, "4.5 h", with a whole number left whole.
fn hours(secs: i64) -> String {
    let tenths = (secs as f64 / 360.0).round() as i64;
    if tenths % 10 == 0 {
        format!("{} h", tenths / 10)
    } else {
        format!("{}.{} h", tenths / 10, tenths % 10)
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The screen half of a line: switches and the longest stretch.
fn screen_words(screen: &ScreenFocus) -> String {
    let mut parts = Vec::new();
    if let Some(rate) = screen.switches_per_hour() {
        parts.push(format!("{} switches an active hour", rate.round() as i64));
    }
    if screen.longest_secs >= 60 {
        let app = screen.longest_app.as_deref().map(|a| one_line(a, NAME_CHARS));
        parts.push(match app {
            Some(app) => format!("longest on one app {} ({app})", duration(screen.longest_secs)),
            None => format!("longest on one app {}", duration(screen.longest_secs)),
        });
    }
    parts.join("; ")
}

fn format(last: &Day, week: &[Day]) -> String {
    let mut out = String::new();
    if last.busy() {
        let mut line = String::from("Yesterday: ");
        let mut parts = Vec::new();
        if let Some(c) = &last.calendar {
            if c.meetings == 0 {
                parts.push("no meetings".to_string());
            } else {
                parts.push(format!(
                    "{} in {}; longest free stretch {}; {}",
                    hours(c.meeting_secs),
                    plural(c.meetings as usize, "meeting", "meetings"),
                    duration(c.longest_free_secs()),
                    match c.deep_stretches() {
                        0 => "no stretch of 90 min or more".to_string(),
                        1 => "one stretch of 90 min or more".to_string(),
                        n => format!("{n} stretches of 90 min or more"),
                    }
                ));
            }
        }
        let calendar = parts.join("");
        let screen = last.screen.as_ref().map(screen_words).unwrap_or_default();
        line.push_str(&calendar);
        if !screen.is_empty() {
            line.push_str(if calendar.is_empty() { "" } else { ". " });
            let mut chars = screen.chars();
            // A sentence of its own starts with a capital only after a stop.
            let first = chars.next().map(|c| c.to_string()).unwrap_or_default();
            line.push_str(&if calendar.is_empty() { first } else { first.to_uppercase() });
            line.push_str(chars.as_str());
        }
        if line.len() > "Yesterday: ".len() {
            line.push('.');
            out.push_str(&line);
        }
    }
    // A week of one day says nothing yesterday's line has not.
    if week.len() >= 2 {
        let n = week.len();
        let mut parts = Vec::new();
        let with_calendar: Vec<&CalendarFocus> =
            week.iter().filter_map(|d| d.calendar.as_ref()).collect();
        if !with_calendar.is_empty() {
            let total: i64 = with_calendar.iter().map(|c| c.meeting_secs).sum();
            parts.push(format!("{} of meetings a day", hours(total / with_calendar.len() as i64)));
            let deep = with_calendar.iter().filter(|c| c.deep_stretches() > 0).count();
            parts.push(format!(
                "a 90-minute free stretch on {deep} of {}",
                plural(with_calendar.len(), "day", "days")
            ));
        }
        let screens: Vec<&ScreenFocus> = week.iter().filter_map(|d| d.screen.as_ref()).collect();
        let active: i64 = screens.iter().map(|s| s.active_secs).sum();
        if active >= 3600 {
            let switches: u32 = screens.iter().map(|s| s.switches).sum();
            parts.push(format!(
                "~{} switches an active hour",
                (f64::from(switches) * 3600.0 / active as f64).round() as i64
            ));
        }
        if let Some(best) = screens.iter().max_by_key(|s| s.longest_secs)
            && best.longest_secs >= 60
        {
            parts.push(format!("longest stretch on one app {}", duration(best.longest_secs)));
        }
        if !parts.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            let _ = write!(out, "Last {n} working days: {}.", parts.join("; "));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cal(meetings: u32, hours: i64, free: &[i64]) -> CalendarFocus {
        CalendarFocus {
            meetings,
            meeting_secs: hours * 3600 / 2,
            free_stretches: free.iter().map(|m| m * 60).collect(),
        }
    }

    fn screen(active_h: i64, switches: u32, longest_min: i64, app: &str) -> ScreenFocus {
        ScreenFocus {
            active_secs: active_h * 3600,
            switches,
            longest_secs: longest_min * 60,
            longest_app: Some(app.into()),
        }
    }

    #[test]
    fn nothing_is_nothing() {
        assert_eq!(format(&Day::default(), &[]), "");
    }

    #[test]
    fn yesterday_reads_as_one_line() {
        let day =
            Day { calendar: Some(cal(6, 9, &[40, 20])), screen: Some(screen(4, 152, 52, "Code")) };
        assert_eq!(
            format(&day, &[]),
            "Yesterday: 4.5 h in 6 meetings; longest free stretch 40 min; no stretch of 90 min \
             or more. 38 switches an active hour; longest on one app 52 min (Code)."
        );
    }

    #[test]
    fn a_day_without_meetings_says_so() {
        let day =
            Day { calendar: Some(cal(0, 0, &[540])), screen: Some(screen(4, 40, 70, "Code")) };
        let text = format(&day, &[]);
        assert!(text.starts_with("Yesterday: no meetings. 10 switches"), "{text}");
        assert!(text.contains("longest on one app 1 h 10 min (Code)"), "{text}");
    }

    #[test]
    fn screen_alone_still_reads() {
        let day = Day { calendar: None, screen: Some(screen(2, 60, 30, "Code")) };
        assert_eq!(
            format(&day, &[]),
            "Yesterday: 30 switches an active hour; longest on one app 30 min (Code)."
        );
    }

    #[test]
    fn the_week_averages_working_days() {
        let a = Day { calendar: Some(cal(3, 6, &[100])), screen: Some(screen(4, 120, 60, "Code")) };
        let b = Day { calendar: Some(cal(4, 8, &[30])), screen: Some(screen(4, 120, 70, "Code")) };
        let text = format(&Day::default(), &[a.clone(), b.clone(), a.clone(), b.clone(), a]);
        assert_eq!(
            text,
            "Last 5 working days: 3.4 h of meetings a day; a 90-minute free stretch on 3 of 5 \
             days; ~30 switches an active hour; longest stretch on one app 1 h 10 min."
        );
        assert!(text.chars().count() < 450);
    }

    #[test]
    fn both_lines_fit_the_cap() {
        let day = Day {
            calendar: Some(cal(12, 20, &[15, 15])),
            screen: Some(screen(9, 700, 125, "Some long editor name")),
        };
        let text = format(&day, &[day.clone(), day.clone()]);
        assert!(text.chars().count() < 450, "{text}");
        assert_eq!(text.lines().count(), 2);
    }
}
