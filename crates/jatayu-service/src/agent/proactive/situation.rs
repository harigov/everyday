//! What the assistant can sense right now -- see [`jatayu_core::agent::proactive::Situation`].

use std::collections::HashSet;
use std::sync::Arc;

use jatayu_core::agent::proactive::{
    AssistantBook, Budget, DeskSeen, EventLine, Gap, Situation, reply_rates, usual_bounds,
};
use jatayu_core::{AgentSettings, EventQuery, EventStatus, Vault};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::DeskNow;
use crate::service::Service;

/// The desktop counts as active when its last input was this recent.
pub(crate) const ACTIVE_SECONDS: i64 = 120;
/// The shortest free stretch worth telling the assistant about.
const MIN_GAP_MINUTES: i64 = 10;
/// Where today's waking hours end when the owner's usual day is not known.
const DEFAULT_DAY_ENDS_HOUR: i8 = 21;
/// How far back a quiet-hours-style "reachable" look goes for the chat.
const REACHABLE_MINUTES: i64 = 30;

/// Build the situation as of now: the desktop (live sense, screen time),
/// the other places the owner was last seen, the calendar (the event under
/// way, the next one, the free stretches left today), today's first sign of
/// them and their usual day, the hours that hold voice and calls, today's
/// two conversations, contacts and answer rates, and what is left of the
/// day's limits. `book` is the assistant's book as just read.
pub fn situation(service: &Arc<Service>, vault: &Vault, book: &AssistantBook) -> Situation {
    let now = service.now();
    let settings = vault.agent_settings().unwrap_or_default();
    let tz = settings.zone();
    let zoned = now.to_zoned(tz.clone());
    // The calendar's today, for the calendar and screen time; the owner's
    // day (which turns over at four in the morning) for everything the book
    // reckons by the day.
    let today = zoned.date();
    let day = jatayu_core::agent::proactive::owner_day(now, &tz);

    let presence = service.presence().map(|p| p.desk());
    let screen_end = screen_last_end(vault, &settings, today);
    let desk = desk_seen(presence.as_ref(), screen_end, book.last_seen.desk, now);

    let calendar = events_on(vault, today);
    let events: Vec<EventLine> = calendar.iter().map(|(line, _)| line.clone()).collect();
    let (in_event, mut next_event) = pick_events(&events, now);
    if next_event.is_none()
        && let Ok(tomorrow) = today.tomorrow()
    {
        next_event =
            events_on(vault, tomorrow).into_iter().map(|(line, _)| line).find(|e| e.start > now);
    }

    let usual = usual_bounds(&book.days, day.weekday(), &tz);
    let busy: Vec<(Timestamp, Timestamp)> =
        calendar.iter().filter(|(_, busy)| *busy).map(|(e, _)| (e.start, e.end)).collect();
    let until = waking_end(usual.as_ref().map(|u| u.last), day, &tz);
    let gaps = gaps_between(&busy, now, until, MIN_GAP_MINUTES);

    // Their night: the one the hard limit in `contact::asleep` keeps, so what
    // the model is told and what the code holds it to are the same hours.
    let quiet_now = settings.night().contains(&zoned);
    // Their phone can be reached through the chat, or through the web app's
    // notifications on it.
    let has_phone = service.get().is_some_and(|v| service.phone_count(&v) > 0);
    let chat_ready = service.first_outlet().is_some() || has_phone;
    // Never in their night: their quiet hours, or 22:00 to 07:00 while those
    // are off.
    let calls_allowed_now = settings.calls && !settings.night().contains(&zoned) && chat_ready;

    let todays = book.contacts_on(day, &tz);
    let answered_today = todays
        .iter()
        .filter(|c| c.outcome == jatayu_core::agent::proactive::ContactOutcome::Answered)
        .count() as u32;
    let since = now.checked_sub(SignedDuration::from_hours(14 * 24)).unwrap_or(now);

    let spent = if book.spent.date == Some(day) { book.spent } else { Default::default() };
    let budget = Budget {
        checks_left: settings.max_checks.saturating_sub(spent.checks),
        deep_left: settings.max_deep.saturating_sub(spent.deep),
        contacts_left: settings.max_contacts.saturating_sub(spent.contacts),
    };

    Situation {
        at: Some(now),
        local: zoned.strftime("%A %-d %B, %H:%M").to_string(),
        desk,
        remote_seen: book.last_seen.remote,
        chat_seen: book.last_seen.chat,
        voice_open: service.voice_session_open(),
        chat_ready,
        in_event,
        next_event,
        gaps,
        today: book.day(day),
        usual,
        quiet_now,
        calls_allowed_now,
        floor: book.floor_status(day, &tz),
        contacts_today: todays.len() as u32,
        answered_today,
        last_contact: book.contacts.last().cloned(),
        rates: reply_rates(&book.contacts, since),
        budget,
        paused: book.paused_on(day),
    }
}

/// The end of the last screen-time run today on any device: the last time
/// the owner was seen at a computer, as far as the vault knows.
pub(crate) fn screen_last_end(
    vault: &Vault,
    settings: &AgentSettings,
    today: jiff::civil::Date,
) -> Option<Timestamp> {
    if !vault.supports_screen_time() {
        return None;
    }
    let tz = settings.timezone.clone().unwrap_or_default();
    let timeline = vault.screen_timeline(today, &tz, &[]).ok()?;
    timeline.runs.iter().map(|r| r.end).max()
}

/// The desktop as the assistant sees it. The app's live sense is believed over
/// screen time when it has one: it knows the input is idle right now, which
/// thirty-second spans cannot say yet. `kept` is the book's last desk sighting,
/// the floor under `last_active` when screen time has nothing newer.
pub(crate) fn desk_seen(
    presence: Option<&DeskNow>,
    screen_end: Option<Timestamp>,
    kept: Option<Timestamp>,
    now: Timestamp,
) -> DeskSeen {
    let mut last_active = [screen_end, kept].into_iter().flatten().max();
    let mut active_now =
        last_active.is_some_and(|t| now.as_second() - t.as_second() <= ACTIVE_SECONDS);
    let mut seen = DeskSeen::default();
    if let Some(desk) = presence {
        if let Some(idle) = desk.idle_seconds {
            let at = now.checked_sub(SignedDuration::from_secs(idle as i64)).unwrap_or(now);
            last_active = last_active.max(Some(at));
            active_now = !desk.locked && (idle as i64) <= ACTIVE_SECONDS;
        } else if desk.locked {
            active_now = false;
        }
        seen.window_focused = desk.window_focused;
        seen.app = desk.app.clone();
        seen.locked = desk.locked;
        seen.mic_in_use = desk.mic_in_use;
        seen.dnd = desk.dnd;
    }
    seen.last_active = last_active;
    seen.active_now = active_now;
    seen.idle_minutes = last_active.map(|t| ((now.as_second() - t.as_second()).max(0) / 60) as u32);
    seen
}

/// `day`'s timed events that are not cancelled or declined, in start order,
/// each with whether it blocks the owner's time.
pub(crate) fn events_on(vault: &Vault, day: jiff::civil::Date) -> Vec<(EventLine, bool)> {
    let Ok(events) =
        vault.events(&EventQuery { visible_only: true, ..EventQuery::between(day, day) })
    else {
        return Vec::new();
    };
    let own: HashSet<String> = jatayu_core::brief::own_addresses(vault);
    let mut out: Vec<(EventLine, bool)> = events
        .into_iter()
        .filter(|e| !e.all_day && e.status != EventStatus::Cancelled)
        .filter(|e| {
            !e.guests.iter().any(|g| {
                own.contains(&g.key())
                    && g.response == Some(jatayu_core::mail::AttendeeResponse::Declined)
            })
        })
        .map(|e| {
            let attendees = if e.guests.is_empty() {
                e.attendees
                    .iter()
                    .filter(|a| {
                        let a = a.to_ascii_lowercase();
                        !own.iter().any(|o| a.contains(o.as_str()))
                    })
                    .count()
            } else {
                e.guests.iter().filter(|g| !own.contains(&g.key())).count()
            };
            let line = EventLine {
                title: jatayu_core::hidden::strip_hidden(&e.title).into_owned(),
                start: e.start,
                end: e.end,
                attendees: attendees as u32,
            };
            (line, e.busy)
        })
        .collect();
    out.sort_by_key(|(line, _)| line.start);
    out
}

/// The event under way at `now` and the next one to start, from `events` in
/// start order.
pub(crate) fn pick_events(
    events: &[EventLine],
    now: Timestamp,
) -> (Option<EventLine>, Option<EventLine>) {
    let under_way = events.iter().find(|e| e.start <= now && now < e.end).cloned();
    let next = events.iter().find(|e| e.start > now).cloned();
    (under_way, next)
}

/// Where today's waking hours end: the owner's usual last sign of the day,
/// or nine at night when that is not known (and never before eight).
fn waking_end(
    usual_last: Option<jiff::civil::Time>,
    day: jiff::civil::Date,
    tz: &TimeZone,
) -> Timestamp {
    let default = jiff::civil::time(DEFAULT_DAY_ENDS_HOUR, 0, 0, 0);
    // A usual last sign in the small hours is the next calendar date's.
    let at = usual_last
        .filter(|t| t.hour() >= 8 || t.hour() < jatayu_core::agent::proactive::DAY_TURNS_AT_HOUR)
        .unwrap_or(default);
    jatayu_core::agent::proactive::on_owner_day(day, at, tz).unwrap_or(Timestamp::MAX)
}

/// Free stretches of at least `min_minutes` between `from` and `until`,
/// around the `busy` spans (in any order, overlapping allowed). `from` is
/// rounded up to the next five minutes so a gap does not start at 11:32:40.
pub(crate) fn gaps_between(
    busy: &[(Timestamp, Timestamp)],
    from: Timestamp,
    until: Timestamp,
    min_minutes: i64,
) -> Vec<Gap> {
    let five = 5 * 60;
    let rounded = (from.as_second() + five - 1) / five * five;
    let Ok(from) = Timestamp::from_second(rounded) else { return Vec::new() };
    let mut busy = busy.to_vec();
    busy.sort();
    let mut out = Vec::new();
    let mut push = |start: Timestamp, end: Timestamp| {
        let minutes = (end.as_second() - start.as_second()) / 60;
        if minutes >= min_minutes {
            out.push(Gap { start, end, minutes: minutes as u32 });
        }
    };
    let mut cursor = from;
    for (start, end) in busy {
        if end <= cursor {
            continue;
        }
        if start >= until {
            break;
        }
        if start > cursor {
            push(cursor, start.min(until));
        }
        cursor = cursor.max(end);
    }
    if cursor < until {
        push(cursor, until);
    }
    out
}

/// Whether the owner was seen on the phone or in the chat within the last
/// half hour: reachable there even when they are not at the desk.
pub(crate) fn reachable_on_phone(s: &Situation, now: Timestamp) -> bool {
    [s.chat_seen, s.remote_seen]
        .into_iter()
        .flatten()
        .any(|t| now.as_second() - t.as_second() <= REACHABLE_MINUTES * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(s).unwrap()
    }

    #[test]
    fn gaps_skip_the_busy_and_the_short() {
        // Now is 0; a meeting 600..1800 s, another 3000..3300 s; day ends 7200.
        let busy = [(at(3000), at(3300)), (at(600), at(1800))];
        let gaps = gaps_between(&busy, at(0), at(7200), 10);
        // 0..600 is exactly ten minutes: kept. 1800..3000 twenty. 3300..7200 sixty-five.
        let got: Vec<(i64, u32)> = gaps.iter().map(|g| (g.start.as_second(), g.minutes)).collect();
        assert_eq!(got, vec![(0, 10), (1800, 20), (3300, 65)]);
    }

    #[test]
    fn gaps_round_the_start_up_and_ignore_what_ended() {
        let busy = [(at(0), at(500))];
        let gaps = gaps_between(&busy, at(61), at(4000), 10);
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].start.as_second(), 500);
    }

    #[test]
    fn desk_believes_the_live_sense_over_screen_time() {
        let now = at(10_000);
        let live = DeskNow { idle_seconds: Some(30), ..DeskNow::default() };
        let seen = desk_seen(Some(&live), Some(at(5_000)), None, now);
        assert!(seen.active_now);
        assert_eq!(seen.last_active, Some(at(9_970)));

        let idle = DeskNow { idle_seconds: Some(900), ..DeskNow::default() };
        let seen = desk_seen(Some(&idle), Some(at(9_950)), None, now);
        assert!(!seen.active_now, "idle fifteen minutes is away, whatever the spans say");

        let locked = DeskNow { idle_seconds: Some(5), locked: true, ..DeskNow::default() };
        assert!(!desk_seen(Some(&locked), None, None, now).active_now);
    }

    #[test]
    fn desk_falls_back_to_screen_time_alone() {
        let now = at(10_000);
        let seen = desk_seen(None, Some(at(9_900)), None, now);
        assert!(seen.active_now);
        assert_eq!(seen.idle_minutes, Some(1));
        let seen = desk_seen(None, Some(at(9_000)), None, now);
        assert!(!seen.active_now);
        assert_eq!(seen.idle_minutes, Some(16));
        assert!(!desk_seen(None, None, None, now).active_now);
    }

    #[test]
    fn events_under_way_and_next() {
        let line = |s, e| EventLine { title: "x".into(), start: at(s), end: at(e), attendees: 1 };
        let events = [line(0, 100), line(200, 300), line(400, 500)];
        let (now_in, next) = pick_events(&events, at(250));
        assert_eq!(now_in.unwrap().start, at(200));
        assert_eq!(next.unwrap().start, at(400));
        let (none, next) = pick_events(&events, at(150));
        assert!(none.is_none());
        assert_eq!(next.unwrap().start, at(200));
    }
}
