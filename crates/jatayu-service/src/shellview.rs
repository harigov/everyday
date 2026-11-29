//! What a desktop's furniture shows -- the app-icon badge and the tray's
//! lines -- worked out where the vault is.
//!
//! The desktop app used to read these straight out of the vault in its own
//! process, which meant a window looking at a vault on another computer
//! showed an empty tray and no badge. Here they are the service's, reached
//! through the `badge_count` and `tray_summary` commands, so the desktop asks
//! wherever the vault is (`jatayu-app`'s `Session::call`) and draws the same
//! thing either way.

use crate::service::Service;
use jatayu_core::calendar::{Calendar, Event, EventStatus};
use jatayu_core::meeting::detect;
use jatayu_core::store::calendars::EventQuery;
use jiff::{Span, Timestamp, tz::TimeZone};
use serde::{Deserialize, Serialize};

/// Which tasks the badge counts. Never both: a task due today is also open,
/// so it would be counted twice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskCount {
    #[default]
    Off,
    /// Open tasks due today or already overdue.
    Due,
    /// Every open task.
    Open,
}

/// What the badge adds up, as Settings sends it. Everything off -- the
/// default -- means no badge at all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BadgeSources {
    pub tasks: TaskCount,
    pub mail: bool,
    pub assistant: bool,
}

impl BadgeSources {
    /// Whether anything is counted at all.
    pub fn any(&self) -> bool {
        self.tasks != TaskCount::Off || self.mail || self.assistant
    }
}

/// The current or next meeting worth naming in the tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingLine {
    /// "Standup · in 12 min": the title (truncated by the tray), the tooltip
    /// and the first menu entry.
    pub text: String,
    /// The event's own title, for the "Join" item's label.
    pub title: String,
    /// A meeting-host link found on the event: what adds the "Join" item.
    pub join_url: Option<String>,
}

/// The tray's lines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraySummary {
    /// "Assistant: idle, 3 routines", "Assistant: waiting for the password".
    pub assistant: Option<String>,
    /// The meeting line, when asked for and there is one.
    pub meeting: Option<MeetingLine>,
}

impl Service {
    /// What the badge should say: `sources` added up, or 0 -- no badge -- with
    /// nothing chosen, no vault open, or the vault locked.
    pub fn badge_count(&self, sources: BadgeSources) -> u64 {
        if !sources.any() {
            return 0;
        }
        let Some(vault) = self.get() else {
            return 0;
        };
        if !vault.is_unlocked() {
            return 0;
        }

        let today = self.today();
        let mut total = 0;
        if vault.supports_tasks() {
            total += match sources.tasks {
                TaskCount::Off => 0,
                TaskCount::Due => read("tasks", vault.task_stats(today).map(|s| s.due_today)),
                TaskCount::Open => read("tasks", vault.task_stats(today).map(|s| s.open_tasks)),
            };
        }
        if sources.mail && vault.supports_mail() && vault.supports_accounts() {
            total += self.unread_inbox_count(&vault);
        }
        if sources.assistant {
            if vault.supports_routines() {
                total += read("runs", vault.unseen_runs());
            }
            if vault.supports_jobs() {
                total += read("jobs", vault.unseen_jobs());
            }
            if vault.supports_proposals() {
                total += read("proposals", vault.unseen_proposals());
            }
        }
        total
    }

    /// The tray's lines; the meeting line only when `meeting` is asked for.
    pub fn tray_summary(&self, meeting: bool) -> TraySummary {
        TraySummary {
            assistant: self.assistant_line(),
            meeting: if meeting { self.meeting_line() } else { None },
        }
    }

    /// What the assistant is up to, in a line, or nothing to say.
    ///
    /// Nothing to say is the ordinary case: a vault with no routines on it has
    /// no assistant to report on, and a menu that said "Assistant: off" to
    /// everybody would be an advertisement rather than a status.
    fn assistant_line(&self) -> Option<String> {
        if let Some(name) = self.running_routine() {
            return Some(format!("Assistant: running \u{201c}{name}\u{201d}"));
        }
        let vault = self.get()?;
        if !vault.is_unlocked() {
            // Worth saying, because it is the answer to "why did nothing
            // happen this morning".
            return Some("Assistant: waiting for the password".into());
        }
        if !vault.supports_routines() {
            return None;
        }
        let routines = vault.routines().ok()?;
        let live = routines.iter().filter(|r| r.enabled).count();
        match (routines.len(), live) {
            (0, _) => None,
            (_, 0) => Some("Assistant: every routine is switched off".into()),
            (_, 1) => Some("Assistant: idle, 1 routine".into()),
            (_, n) => Some(format!("Assistant: idle, {n} routines")),
        }
    }

    /// The current or next meeting worth naming in the tray, or nothing to
    /// say.
    ///
    /// `None` while the vault is locked (checked before anything else is
    /// read, so a locked vault never gets as far as a title), while its
    /// backend has no calendar domain, or while there is nothing to report.
    fn meeting_line(&self) -> Option<MeetingLine> {
        let vault = self.get()?;
        if !vault.is_unlocked() || !vault.supports_calendars() {
            return None;
        }

        let now = self.now();
        let zone = self.zone();
        let today = now.to_zoned(zone.clone()).date();
        let end_of_day = end_of_local_day(today, &zone).unwrap_or_else(|| {
            Timestamp::from_second(now.as_second() + MEETING_HORIZON_SECS).unwrap_or(now)
        });

        let calendars = vault.calendars().ok()?;
        // A day either side of today, the same margin `meeting::watch::tick_inner`
        // gives its own query: an event starting just after midnight, looked at
        // just before it, must not fall outside the window.
        let events = vault
            .events(&EventQuery {
                from: today.checked_sub(Span::new().days(1)).ok(),
                to: today.checked_add(Span::new().days(1)).ok(),
                ..Default::default()
            })
            .ok()?;

        let candidates: Vec<Event> = events
            .into_iter()
            .filter(|e| {
                calendars
                    .iter()
                    .find(|c| c.id == e.calendar_id)
                    .is_some_and(|c| event_is_showable(e, c))
            })
            .collect();
        let chosen = pick_meeting(&candidates, now, end_of_day)?;

        Some(MeetingLine {
            text: format_meeting_text(chosen, now, &zone),
            title: chosen.title.clone(),
            join_url: detect::join_link(chosen),
        })
    }
}

/// A count, or nothing for a source that could not be read. One domain
/// failing to answer must not take the rest of the number with it, and must
/// not put an error anywhere a person would see it.
fn read(what: &str, n: jatayu_core::Result<u64>) -> u64 {
    n.unwrap_or_else(|e| {
        tracing::debug!(error = %e, what, "the badge could not count this");
        0
    })
}

/// How far ahead an upcoming meeting is still worth naming in the tray.
///
/// Three hours: long enough that a glance at the tray mid-morning still
/// shows something useful about the day, short enough that what it names is
/// never so far off that "next meeting" reads as stale noise for most of
/// the afternoon. `pick_meeting` caps this further at the end of the local
/// day, so a meeting after midnight does not show up as "next" at eleven
/// at night.
const MEETING_HORIZON_SECS: i64 = 3 * 60 * 60;

/// Below this many minutes away, the line counts down ("in 12 min") rather
/// than naming a clock time -- the point past which "soon" stops being more
/// useful than "at".
const SOON_MINUTES: i64 = 60;

/// Does `event`, on `calendar`, belong in the tray's reckoning at all?
///
/// All-day: carries no "now" to be in progress or imminent about. Cancelled:
/// "the meeting was cancelled" is drawn struck through on the grid, not
/// announced in the menu bar. Free (`!busy` -- the feed's own "transparent"
/// flag): marked as not a clash by whoever made it, so it is not treated as
/// one here either. A calendar unticked from the grid (`Calendar::visible`):
/// hidden there for a reason, and the tray keeps it hidden rather than being
/// the one place it still shows through.
///
/// What this does *not* check, because nothing synced from a calendar feed
/// carries it: whether the vault's own owner declined the invitation.
/// [`Event::attendees`] is free text copied from the feed, with no
/// per-attendee RSVP captured -- see
/// `jatayu_core::mail::records::AttendeeResponse` for the one place this
/// vault *does* track a decline, which is an invite read over mail, not a
/// synced calendar event.
fn event_is_showable(event: &Event, calendar: &Calendar) -> bool {
    !event.all_day && event.status != EventStatus::Cancelled && event.busy && calendar.visible
}

/// Choose which of `events` -- already filtered to [`event_is_showable`] --
/// belongs in the tray: the one in progress, or else the one starting
/// soonest within [`MEETING_HORIZON_SECS`] of `now`, capped at
/// `end_of_day`.
///
/// Not assumed sorted: this finds the earliest start among whichever
/// candidates qualify, which is what matters when two meetings overlap --
/// back-to-back calls, a double-booking -- so the one that started first,
/// and so has been running longer, is the one named.
fn pick_meeting(events: &[Event], now: Timestamp, end_of_day: Timestamp) -> Option<&Event> {
    let now_s = now.as_second();
    let horizon_s = (now_s + MEETING_HORIZON_SECS).min(end_of_day.as_second());

    let in_progress = events
        .iter()
        .filter(|e| e.start.as_second() <= now_s && now_s < e.end.as_second())
        .min_by_key(|e| e.start.as_second());
    if in_progress.is_some() {
        return in_progress;
    }

    events
        .iter()
        .filter(|e| e.start.as_second() > now_s && e.start.as_second() <= horizon_s)
        .min_by_key(|e| e.start.as_second())
}

/// "Standup · in 12 min", "Design review · now, until 11:30", "1:1 with
/// Sam · 14:00" -- the tray's own vocabulary for when a meeting is.
///
/// Always 24-hour. There is no crate in this build that reads the desktop's
/// locale or its 12/24-hour preference -- `ui/src/lib/format.ts`'s
/// `Intl.DateTimeFormat` is a browser API the shell has no equivalent of --
/// and a clock written one way on every machine is simpler to get right
/// than one that would otherwise have to guess. `tz` is the system zone,
/// passed in rather than read here so this stays pure and testable; see
/// `Service::meeting_line`, its one caller.
fn format_meeting_text(event: &Event, now: Timestamp, tz: &TimeZone) -> String {
    if event.start.as_second() <= now.as_second() {
        let until = event.end.to_zoned(tz.clone()).strftime("%H:%M");
        return format!("{} \u{b7} now, until {until}", event.title);
    }
    // Rounded up, so a meeting 30 seconds away reads "in 1 min" rather than
    // "in 0 min". By hand: `div_ceil` on a signed integer is not stable.
    let minutes = ((event.start.as_second() - now.as_second() + 59) / 60).max(1);
    if minutes < SOON_MINUTES {
        format!("{} \u{b7} in {minutes} min", event.title)
    } else {
        let at = event.start.to_zoned(tz.clone()).strftime("%H:%M");
        format!("{} \u{b7} {at}", event.title)
    }
}

/// Midnight at the start of the day after `day`, in `zone` -- the cap
/// `pick_meeting` applies to [`MEETING_HORIZON_SECS`] so a meeting after
/// midnight is never named as "next" late in the evening before it. `None`
/// only if `zone` cannot place a date at all, which does not happen for
/// [`TimeZone::system`].
fn end_of_local_day(day: jiff::civil::Date, zone: &TimeZone) -> Option<Timestamp> {
    Some(day.tomorrow().ok()?.to_zoned(zone.clone()).ok()?.timestamp())
}

#[cfg(test)]
mod tests {
    //! The pure half of the "current/next meeting" line: picking which event
    //! qualifies, and turning the chosen one into words.
    use super::*;
    use jatayu_core::id::{CalendarId, EventId};
    use jiff::civil::date;

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_second(secs).unwrap()
    }

    fn calendar() -> Calendar {
        Calendar::subscribed("Work", "https://example.com/work.ics")
    }

    fn event(calendar_id: CalendarId, start: Timestamp, end: Timestamp) -> Event {
        Event {
            id: EventId::new(),
            calendar_id,
            uid: format!("evt-{}", EventId::new()),
            title: "Standup".into(),
            description: String::new(),
            location: String::new(),
            start,
            end,
            local_date: date(2026, 9, 16),
            end_date: date(2026, 9, 16),
            tz: "UTC".into(),
            all_day: false,
            status: EventStatus::Confirmed,
            organizer: String::new(),
            attendees: Vec::new(),
            guests: Vec::new(),
            url: String::new(),
            busy: true,
            series: None,
            own: None,
            alerts: None,
            updated_at: start,
        }
    }

    // ---- event_is_showable -------------------------------------------------

    #[test]
    fn an_ordinary_busy_event_on_a_visible_calendar_is_showable() {
        let cal = calendar();
        let e = event(cal.id, at(0), at(1_800));
        assert!(event_is_showable(&e, &cal));
    }

    #[test]
    fn an_all_day_event_is_not_showable() {
        let cal = calendar();
        let mut e = event(cal.id, at(0), at(1_800));
        e.all_day = true;
        assert!(!event_is_showable(&e, &cal));
    }

    #[test]
    fn a_cancelled_event_is_not_showable() {
        let cal = calendar();
        let mut e = event(cal.id, at(0), at(1_800));
        e.status = EventStatus::Cancelled;
        assert!(!event_is_showable(&e, &cal));
    }

    #[test]
    fn a_free_event_is_not_showable() {
        let cal = calendar();
        let mut e = event(cal.id, at(0), at(1_800));
        e.busy = false;
        assert!(!event_is_showable(&e, &cal));
    }

    #[test]
    fn an_event_on_a_calendar_hidden_from_the_grid_is_not_showable() {
        let mut cal = calendar();
        cal.visible = false;
        let e = event(cal.id, at(0), at(1_800));
        assert!(!event_is_showable(&e, &cal));
    }

    // ---- pick_meeting -------------------------------------------------------

    #[test]
    fn a_meeting_in_progress_is_preferred_over_an_upcoming_one() {
        let cal_id = CalendarId::new();
        let now = at(10_000);
        let in_progress = event(cal_id, at(9_000), at(11_000));
        let upcoming = event(cal_id, at(10_500), at(12_000));
        let events = [upcoming, in_progress.clone()];
        let chosen = pick_meeting(&events, now, at(100_000));
        assert_eq!(chosen.unwrap().id, in_progress.id);
    }

    #[test]
    fn two_overlapping_meetings_pick_the_one_that_started_first() {
        let cal_id = CalendarId::new();
        let now = at(10_000);
        let earlier = event(cal_id, at(9_000), at(11_000));
        let later = event(cal_id, at(9_500), at(11_500));
        let events = [later, earlier.clone()];
        let chosen = pick_meeting(&events, now, at(100_000));
        assert_eq!(chosen.unwrap().id, earlier.id);
    }

    #[test]
    fn an_upcoming_meeting_within_the_horizon_is_picked() {
        let cal_id = CalendarId::new();
        let now = at(0);
        let soon = event(cal_id, at(600), at(1_800)); // ten minutes away
        let events = [soon.clone()];
        let chosen = pick_meeting(&events, now, at(100_000));
        assert_eq!(chosen.unwrap().id, soon.id);
    }

    #[test]
    fn an_upcoming_meeting_past_the_horizon_is_not_picked() {
        let cal_id = CalendarId::new();
        let now = at(0);
        let far = event(cal_id, at(MEETING_HORIZON_SECS + 60), at(MEETING_HORIZON_SECS + 1_800));
        assert!(pick_meeting(&[far], now, at(1_000_000)).is_none());
    }

    #[test]
    fn an_upcoming_meeting_is_capped_at_the_end_of_the_day_even_within_the_horizon() {
        let cal_id = CalendarId::new();
        let now = at(0);
        // Well within the three-hour horizon, but past the artificially
        // early "end of day" this test hands `pick_meeting` -- standing in
        // for a meeting after midnight that must not read as "next" late
        // the evening before.
        let after_midnight = event(cal_id, at(1_800), at(3_600));
        assert!(pick_meeting(&[after_midnight], now, at(1_000)).is_none());
    }

    #[test]
    fn nothing_qualifying_picks_nothing() {
        assert!(pick_meeting(&[], at(0), at(100_000)).is_none());
    }

    // ---- format_meeting_text -------------------------------------------------

    #[test]
    fn an_in_progress_meeting_reads_now_until() {
        let cal_id = CalendarId::new();
        let now = at(10_000);
        let mut e = event(cal_id, at(9_000), at(11_400));
        e.title = "Design review".into();
        let text = format_meeting_text(&e, now, &TimeZone::UTC);
        assert!(text.starts_with("Design review \u{b7} now, until "), "got {text:?}");
    }

    #[test]
    fn a_meeting_starting_soon_counts_down_in_minutes() {
        let cal_id = CalendarId::new();
        let now = at(0);
        let mut e = event(cal_id, at(12 * 60), at(30 * 60)); // twelve minutes away
        e.title = "Standup".into();
        assert_eq!(format_meeting_text(&e, now, &TimeZone::UTC), "Standup \u{b7} in 12 min");
    }

    #[test]
    fn a_meeting_further_out_shows_a_clock_time_instead() {
        let cal_id = CalendarId::new();
        let now = at(0);
        let mut e = event(cal_id, at(14 * 3_600), at(15 * 3_600)); // 14:00 UTC
        e.title = "1:1 with Sam".into();
        assert_eq!(format_meeting_text(&e, now, &TimeZone::UTC), "1:1 with Sam \u{b7} 14:00");
    }

    #[test]
    fn a_meeting_starting_within_the_next_minute_still_counts_up_from_one() {
        let cal_id = CalendarId::new();
        let now = at(0);
        let mut e = event(cal_id, at(10), at(1_800)); // ten seconds away
        e.title = "Standup".into();
        assert_eq!(format_meeting_text(&e, now, &TimeZone::UTC), "Standup \u{b7} in 1 min");
    }
}
