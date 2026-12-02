use crate::calendar::{AlarmTrigger, Attendee, Calendar, Event, EventStatus, alarm_minutes};
use crate::id::EventId;
use crate::mail::AttendeeResponse;
use jiff::civil::{Date, DateTime, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::rrule::{occurrences, parse_rrule};
use super::tz::resolve_tzid;
use super::{EXPANSION_CAP, IcsCalendar, IcsEvent, MAX_ATTENDEES, Rrule};

// ── Line parsing ─────────────────────────────────────────────────────────
/// One `NAME;PARAM=VALUE:VALUE` line, unfolded.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Line<'a> {
    pub(super) name: String,
    pub(super) params: Vec<(String, String)>,
    pub(super) value: &'a str,
}

impl Line<'_> {
    fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}
/// Undo RFC 5545 line folding: a CRLF followed by a space or tab is a
/// continuation, not a break. Feeds in the wild fold at exactly 75 octets,
/// which lands mid-word and mid-UTF-8-sequence about as often as you would
/// expect, so this must join before anything else looks at the text.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        match line.strip_prefix([' ', '\t']) {
            Some(rest) if !out.is_empty() => out.last_mut().unwrap().push_str(rest),
            _ => out.push(line.to_string()),
        }
    }
    out
}
/// Split a content line into its name, parameters and value.
///
/// The colon that ends the name-and-parameters section is the first one
/// *outside* double quotes: `ORGANIZER;CN="Smith, J:r":mailto:j@x` is one
/// property with one parameter, and a naive `split(':')` makes three of it.
fn parse_line(line: &str) -> Option<Line<'_>> {
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = line.split_at(colon);
    let value = &value[1..];

    let mut parts = split_unquoted(head, ';');
    let name = parts.next()?.trim().to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let params = parts
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            let v = v.trim().trim_matches('"');
            Some((k.trim().to_ascii_uppercase(), v.to_string()))
        })
        .collect();
    Some(Line { name, params, value })
}
fn split_unquoted(s: &str, sep: char) -> impl Iterator<Item = &str> {
    let mut in_quotes = false;
    let mut start = 0;
    let mut out = Vec::new();
    for (i, c) in s.char_indices() {
        if c == '"' {
            in_quotes = !in_quotes;
        } else if c == sep && !in_quotes {
            out.push(&s[start..i]);
            start = i + c.len_utf8();
        }
    }
    out.push(&s[start..]);
    out.into_iter()
}
/// Undo the escaping RFC 5545 applies to TEXT values.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') | Some('N') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(',') => out.push(','),
            Some(';') => out.push(';'),
            // An escape this reader does not know is more likely a literal
            // backslash in a description than a format the writer invented.
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
/// A `DATE` or `DATE-TIME` value, and the zone it should be read in.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Moment {
    pub(super) at: DateTime,
    /// `None` for a floating time: one with no zone, which means "whatever
    /// the clock on the wall says wherever the reader is".
    tz: Option<String>,
    date_only: bool,
}
/// Parse `20260906`, `20260906T140000` or `20260906T140000Z`.
pub(super) fn parse_moment(line: &Line<'_>, value: &str) -> Option<Moment> {
    let v = value.trim();
    let date_only = line.param("VALUE") == Some("DATE") || (v.len() == 8 && !v.contains('T'));

    let (digits, utc) = match v.strip_suffix(['Z', 'z']) {
        Some(rest) => (rest, true),
        None => (v, false),
    };
    // Every slice below is by byte offset, and a stranger's feed can put a
    // multi-byte character where a digit belongs; `str` slicing panics in
    // the middle of one, which would take the whole refresh down.
    if !digits.is_ascii() {
        return None;
    }
    let bytes = digits.as_bytes();
    if bytes.len() < 8 || !bytes[..8].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let num = |a: usize, b: usize| digits[a..b].parse::<i16>().ok();
    let date = Date::new(num(0, 4)?, num(4, 6)? as i8, num(6, 8)? as i8).ok()?;

    let at = if date_only || bytes.len() < 15 {
        date.to_datetime(Time::midnight())
    } else {
        if bytes[8] != b'T' {
            return None;
        }
        let time = Time::new(num(9, 11)? as i8, num(11, 13)? as i8, num(13, 15)? as i8, 0).ok()?;
        date.to_datetime(time)
    };

    let tz = if utc { Some("UTC".to_string()) } else { line.param("TZID").and_then(resolve_tzid) };
    Some(Moment { at, tz, date_only })
}
// ── The parser ───────────────────────────────────────────────────────────
/// Read a feed. Never fails on one bad event: a calendar with a malformed
/// `VEVENT` in it should show the other three hundred, not nothing.
///
/// A floating time is read in this machine's zone; a caller that knows whose
/// calendar it is reads it with [`parse_in`].
pub fn parse(text: &str) -> IcsCalendar {
    parse_in(text, &TimeZone::system())
}

/// [`parse`], reading a floating time -- one with no zone of its own -- in
/// `floating`: the reader's own zone, which a server holding several people's
/// calendars must give for each, never its machine's. It matters to the
/// alerts, which are counted from the event's start as an instant.
pub fn parse_in(text: &str, floating: &TimeZone) -> IcsCalendar {
    let mut out = IcsCalendar::default();
    // A `VEVENT` under construction, and the stack of components around it,
    // so a `DTSTART` inside a `VTIMEZONE` or a `VALARM` is not mistaken for
    // the event's own.
    let mut stack: Vec<String> = Vec::new();
    let mut current: Option<Draft> = None;

    for raw in unfold(text) {
        let Some(line) = parse_line(&raw) else {
            continue;
        };
        match line.name.as_str() {
            "BEGIN" => {
                let component = line.value.trim().to_ascii_uppercase();
                if component == "VEVENT" && stack.iter().all(|c| c == "VCALENDAR") {
                    current = Some(Draft::default());
                }
                // An alarm of the event under construction, and only of it:
                // a VALARM anywhere else (a VTODO's) is somebody else's.
                if component == "VALARM"
                    && stack.last().map(String::as_str) == Some("VEVENT")
                    && let Some(draft) = current.as_mut()
                {
                    draft.alarm = Some(AlarmDraft::default());
                }
                stack.push(component);
                continue;
            }
            "END" => {
                let component = line.value.trim().to_ascii_uppercase();
                if component == "VEVENT"
                    && let Some(draft) = current.take()
                    && let Some(event) = draft.finish(floating)
                {
                    out.events.push(event);
                }
                if component == "VALARM"
                    && let Some(draft) = current.as_mut()
                    && let Some(alarm) = draft.alarm.take()
                {
                    draft.alarms.push(alarm);
                }
                stack.pop();
                continue;
            }
            _ => {}
        }

        // Only ever the outermost VEVENT: a VALARM's TRIGGER and a
        // VTIMEZONE's DTSTART are not the event's.
        let in_event = stack.last().map(String::as_str) == Some("VEVENT");
        if let Some(draft) = current.as_mut()
            && in_event
        {
            draft.apply(&line);
            continue;
        }
        if let Some(alarm) = current.as_mut().and_then(|d| d.alarm.as_mut())
            && stack.last().map(String::as_str) == Some("VALARM")
        {
            alarm.apply(&line);
            continue;
        }
        if stack.last().map(String::as_str) == Some("VCALENDAR") {
            match line.name.as_str() {
                "X-WR-CALNAME" => out.name = Some(unescape(line.value).trim().to_string()),
                "X-WR-TIMEZONE" => out.tz = resolve_tzid(line.value),
                _ => {}
            }
        }
    }
    out
}
/// One `ATTENDEE` line as an [`Event::guests`] entry: the `mailto:` address,
/// `CN` and `PARTSTAT`. `None` for a line with no address; for a room or
/// other resource (`CUTYPE`), which is booked rather than invited; and for a
/// group, which is any number of people rather than one.
fn guest_of(line: &Line) -> Option<Attendee> {
    if line.param("CUTYPE").is_some_and(|t| {
        ["ROOM", "RESOURCE", "GROUP"].iter().any(|kind| t.eq_ignore_ascii_case(kind))
    }) {
        return None;
    }
    let value = line.value.trim();
    let email = value
        .strip_prefix("mailto:")
        .or_else(|| value.strip_prefix("MAILTO:"))
        .unwrap_or(value)
        .trim();
    if !email.contains('@') {
        return None;
    }
    let response = line.param("PARTSTAT").and_then(|p| match p.to_ascii_uppercase().as_str() {
        "ACCEPTED" => Some(AttendeeResponse::Accepted),
        "DECLINED" => Some(AttendeeResponse::Declined),
        "TENTATIVE" => Some(AttendeeResponse::Tentative),
        "NEEDS-ACTION" => Some(AttendeeResponse::NeedsAction),
        _ => None,
    });
    Some(Attendee {
        email: email.to_string(),
        name: line.param("CN").map(|cn| unescape(cn).trim().to_string()).unwrap_or_default(),
        response,
    })
}

/// How old the name `property` is spelled in: `Some(0)` for `current`,
/// `Some(n)` for the `n`th former name, newest first
/// ([`crate::legacy::FORMERS`]), and `None` when it is neither.
///
/// A file exported before a rename carries the application's own
/// properties under the name it had then, and is still read the same.
fn generation(
    property: &str,
    current: &str,
    then: fn(&crate::legacy::Former) -> &'static str,
) -> Option<usize> {
    if property == current {
        return Some(0);
    }
    crate::legacy::FORMERS
        .iter()
        .map(|former| then(former))
        .position(|old| !old.is_empty() && old == property)
        .map(|n| n + 1)
}

/// Keep `value` in `slot` unless what is there was read under a newer name.
/// No exporter wrote two spellings at once, but a file edited by hand
/// could, and the newest is the one that means what this reader means.
fn keep_newest(
    slot: &mut Option<String>,
    from: &mut Option<usize>,
    generation: usize,
    value: &str,
) {
    if from.is_some_and(|had| had < generation) {
        return;
    }
    *slot = Some(unescape(value).trim().to_string()).filter(|v| !v.is_empty());
    *from = Some(generation);
}

/// A `VEVENT` being assembled.
#[derive(Debug, Default)]
struct Draft {
    uid: String,
    summary: String,
    description: String,
    location: String,
    organizer: String,
    attendees: Vec<String>,
    guests: Vec<Attendee>,
    url: String,
    status: Option<EventStatus>,
    transparent: bool,
    start: Option<Moment>,
    end: Option<Moment>,
    duration: Option<SignedDuration>,
    rrule: Option<Rrule>,
    rdates: Vec<Moment>,
    exdates: Vec<Moment>,
    recurrence_id: Option<Moment>,
    sequence: i64,
    /// The publisher's own id and quoted zone, when this feed is one of
    /// ours: see the module docs on `X-JATAYU-UID`/`X-JATAYU-TZ` in
    /// `jatayu-transfer`'s writer. Every other calendar program leaves
    /// these two fields `None`, exactly as the extension mechanism intends.
    app_uid: Option<String>,
    app_tz: Option<String>,
    /// Which generation of the application's name each of those two was
    /// read under ([`generation`]), so that a newer spelling wins over an
    /// older one whichever order a file lists them in.
    app_uid_from: Option<usize>,
    app_tz_from: Option<usize>,
    /// The `VALARM`s read so far, and the one being read.
    alarms: Vec<AlarmDraft>,
    alarm: Option<AlarmDraft>,
}
/// A `VALARM` being assembled: what it does and when.
#[derive(Debug, Default)]
struct AlarmDraft {
    action: String,
    trigger: Option<Trigger>,
}
/// When an alarm goes off, as `TRIGGER` says it, before the event's zone is
/// known to turn a moment into an instant.
#[derive(Debug)]
enum Trigger {
    /// A duration from the start, or from the end with `RELATED=END`.
    /// Negative is before.
    Relative { offset: SignedDuration, from_end: bool },
    /// `TRIGGER;VALUE=DATE-TIME:...`, a moment of its own.
    Absolute(Moment),
}
impl AlarmDraft {
    fn apply(&mut self, line: &Line<'_>) {
        match line.name.as_str() {
            "ACTION" => self.action = line.value.trim().to_ascii_uppercase(),
            "TRIGGER" => {
                let value = line.value.trim();
                self.trigger = if line.param("VALUE") == Some("DATE-TIME")
                    || value.starts_with(|c: char| c.is_ascii_digit())
                {
                    parse_moment(line, value).map(Trigger::Absolute)
                } else {
                    parse_duration(value).map(|offset| Trigger::Relative {
                        offset,
                        from_end: line.param("RELATED") == Some("END"),
                    })
                };
            }
            _ => {}
        }
    }

    /// [`crate::calendar::alarm_minutes`] for this alarm, on an event running
    /// `start..end` (instants).
    fn minutes_before(
        &self,
        start: Timestamp,
        end: Timestamp,
        all_day: bool,
        recurring: bool,
        floating: &TimeZone,
    ) -> Option<i32> {
        // No ACTION is a malformed alarm, and the likeliest thing it meant
        // is to show something.
        let shows = matches!(self.action.as_str(), "" | "DISPLAY" | "AUDIO");
        let trigger = match self.trigger.as_ref()? {
            Trigger::Relative { offset, from_end } => {
                AlarmTrigger::Relative { seconds: offset.as_secs(), from_end: *from_end }
            }
            Trigger::Absolute(at) => AlarmTrigger::Absolute(instant_in(at, floating)?),
        };
        alarm_minutes(shows, trigger, start, end, all_day, recurring)
    }
}
/// The instant a moment names: in its own zone, or in `floating`, the
/// reader's, for a floating time.
fn instant_in(m: &Moment, floating: &TimeZone) -> Option<Timestamp> {
    let zone = match m.tz.as_deref() {
        Some(name) => TimeZone::get(name).ok()?,
        None => floating.clone(),
    };
    m.at.to_zoned(zone).ok().map(|z| z.timestamp())
}
impl Draft {
    fn apply(&mut self, line: &Line<'_>) {
        match line.name.as_str() {
            "UID" => self.uid = line.value.trim().to_string(),
            "SUMMARY" => self.summary = unescape(line.value).trim().to_string(),
            "DESCRIPTION" => self.description = unescape(line.value).trim().to_string(),
            "LOCATION" => self.location = unescape(line.value).trim().to_string(),
            "URL" => self.url = line.value.trim().to_string(),
            "SEQUENCE" => self.sequence = line.value.trim().parse().unwrap_or(0),
            "ORGANIZER" => {
                // `CN` is the human name; the value is a mailto: URI. Prefer
                // the name, because "Priya Raman" is what you want on a card
                // and "mailto:praman@example.com" is not.
                self.organizer = line
                    .param("CN")
                    .map(|cn| unescape(cn).trim().to_string())
                    .filter(|cn| !cn.is_empty())
                    .unwrap_or_else(|| line.value.trim().trim_start_matches("mailto:").to_string());
            }
            // One line per person, so this appends rather than assigns. The
            // same `CN`-then-address rule `ORGANIZER` follows, for the same
            // reason: "Priya Raman" is what belongs on a card.
            //
            // Duplicates are dropped, because a feed that lists somebody as
            // both an attendee and a delegate is not saying they are two
            // people. The cap is there because an all-hands with four hundred
            // invitees is a payload nobody's brief needs -- and this is text
            // that goes into a prompt.
            "ATTENDEE" => {
                if self.attendees.len() >= MAX_ATTENDEES {
                    return;
                }
                let who = line
                    .param("CN")
                    .map(|cn| unescape(cn).trim().to_string())
                    .filter(|cn| !cn.is_empty())
                    .unwrap_or_else(|| line.value.trim().trim_start_matches("mailto:").to_string());
                if !who.is_empty() && !self.attendees.iter().any(|a| a.eq_ignore_ascii_case(&who)) {
                    self.attendees.push(who);
                }
                if let Some(guest) = guest_of(line)
                    && !self.guests.iter().any(|g| g.key() == guest.key())
                {
                    self.guests.push(guest);
                }
            }
            "STATUS" => {
                self.status = match line.value.trim().to_ascii_uppercase().as_str() {
                    "TENTATIVE" => Some(EventStatus::Tentative),
                    "CANCELLED" => Some(EventStatus::Cancelled),
                    _ => Some(EventStatus::Confirmed),
                }
            }
            "TRANSP" => self.transparent = line.value.trim().eq_ignore_ascii_case("TRANSPARENT"),
            "DTSTART" => self.start = parse_moment(line, line.value),
            "DTEND" => self.end = parse_moment(line, line.value),
            "DURATION" => self.duration = parse_duration(line.value),
            "RRULE" => self.rrule = Some(parse_rrule(line.value)),
            "RECURRENCE-ID" => self.recurrence_id = parse_moment(line, line.value),
            // Both are comma-separated lists, and both can appear more than
            // once on the same event.
            "RDATE" => extend_capped(&mut self.rdates, split_moments(line)),
            "EXDATE" => extend_capped(&mut self.exdates, split_moments(line)),
            // `X-JATAYU-*`, or the same two properties as a file exported
            // under one of the application's former names spelled them.
            name => {
                if let Some(from) = generation(name, "X-JATAYU-UID", |f| f.ics_uid) {
                    keep_newest(&mut self.app_uid, &mut self.app_uid_from, from, line.value);
                } else if let Some(from) = generation(name, "X-JATAYU-TZ", |f| f.ics_tz) {
                    keep_newest(&mut self.app_tz, &mut self.app_tz_from, from, line.value);
                }
            }
        }
    }

    fn finish(self, floating: &TimeZone) -> Option<IcsEvent> {
        let start = self.start?;
        let all_day = start.date_only;

        // DTEND, or DTSTART + DURATION, or a default: RFC 5545 says an
        // all-day event with neither lasts one day and a timed one is
        // instantaneous. A zero-length event cannot be drawn, so it is given
        // a nominal half hour rather than a hairline.
        let end = match (&self.end, self.duration) {
            (Some(e), _) => e.at,
            (None, Some(d)) => start.at.checked_add(d).unwrap_or(start.at),
            (None, None) if all_day => start.at.checked_add(SignedDuration::from_hours(24)).ok()?,
            (None, None) => start.at.checked_add(SignedDuration::from_mins(30)).ok()?,
        };
        // An end before its start is corrupt; treat it as unset rather than
        // letting it underflow every total downstream.
        let end = if end < start.at { start.at } else { end };

        let tz = start.tz.clone();
        // `None` when there was no VALARM at all: the feed said nothing.
        let alerts = (!self.alarms.is_empty()).then(|| {
            let from = instant_in(&start, floating);
            let to = instant_in(&Moment { at: end, ..start.clone() }, floating);
            let recurring = self.rrule.is_some() || !self.rdates.is_empty();
            let minutes = self.alarms.iter().filter_map(|a| {
                a.minutes_before(from?, to.or(from)?, all_day, recurring, floating)
            });
            crate::calendar::tidy_alerts(minutes.collect::<Vec<_>>())
        });
        Some(IcsEvent {
            // `X-JATAYU-UID` wins when it is there: it is the id the
            // publisher actually used, and `UID` on one of our own exports is
            // a wrapper around our own record id rather than theirs (see
            // `Ics::begin` in `jatayu-transfer`).
            uid: match self.app_uid {
                Some(uid) => uid,
                None if self.uid.is_empty() => {
                    // A feed with no UID cannot be reconciled across syncs,
                    // but it can still be drawn. Key it on when it happens.
                    format!("no-uid-{}-{}", start.at, self.summary)
                }
                None => self.uid,
            },
            summary: self.summary,
            description: self.description,
            location: self.location,
            organizer: self.organizer,
            attendees: self.attendees,
            guests: self.guests,
            url: self.url,
            status: self.status.unwrap_or_default(),
            all_day,
            start: start.at,
            end,
            tz: tz.unwrap_or_default(),
            display_tz: self.app_tz,
            busy: !self.transparent,
            rrule: self.rrule,
            rdates: self.rdates.into_iter().map(|m| m.at).collect(),
            exdates: self.exdates.into_iter().map(|m| m.at).collect(),
            recurrence_id: self.recurrence_id.map(|m| m.at),
            sequence: self.sequence,
            alerts,
        })
    }
}
/// Append `more` to `list` without letting it grow past [`MAX_DATE_LIST`].
fn extend_capped(list: &mut Vec<Moment>, more: Vec<Moment>) {
    let room = MAX_DATE_LIST.saturating_sub(list.len());
    list.extend(more.into_iter().take(room));
}
fn split_moments(line: &Line<'_>) -> Vec<Moment> {
    line.value.split(',').filter_map(|v| parse_moment(line, v)).collect()
}
/// The longest duration this reader accepts: a hundred years, in seconds.
const MAX_DURATION_SECS: i64 = 100 * 366 * 86_400;

/// The most RDATE or EXDATE values read per event. A real calendar has a
/// handful; a feed with a million is trying something, and every one is
/// compared against every start.
const MAX_DATE_LIST: usize = 10_000;

/// Parse an RFC 5545 duration: `P1DT2H30M`, `-PT15M`, `P2W`.
fn parse_duration(value: &str) -> Option<SignedDuration> {
    let v = value.trim();
    let (sign, v) = match v.strip_prefix(['-', '+']) {
        Some(rest) if v.starts_with('-') => (-1i64, rest),
        Some(rest) => (1, rest),
        None => (1, v),
    };
    let v = v.strip_prefix(['P', 'p'])?;
    let mut secs: i64 = 0;
    let mut digits = String::new();
    let mut in_time = false;
    for c in v.chars() {
        match c {
            'T' | 't' => in_time = true,
            '0'..='9' => digits.push(c),
            _ => {
                let n: i64 = digits.parse().ok()?;
                digits.clear();
                // Checked all the way: the number is a stranger's, and
                // `P9999999999999999W` overflowed an i64 in a plain
                // multiply. Anything that does not fit is no duration.
                let unit: i64 = match c.to_ascii_uppercase() {
                    'W' => 7 * 86_400,
                    'D' => 86_400,
                    'H' if in_time => 3_600,
                    'M' if in_time => 60,
                    'S' if in_time => 1,
                    _ => return None,
                };
                secs = secs.checked_add(n.checked_mul(unit)?)?;
                // A century is longer than any event or alarm lead a
                // calendar holds, and keeps what is later added to a
                // length or negated far from the edge of an i64.
                if secs > MAX_DURATION_SECS {
                    return None;
                }
            }
        }
    }
    Some(SignedDuration::from_secs(sign * secs))
}
/// Turn a parsed feed into storable [`Event`]s for one calendar.
///
/// `window` bounds the expansion — a feed's recurring events are only
/// materialised for the days that could be drawn — and `default_tz` is what
/// a floating time is read in, which is the reader's own zone.
///
/// Returns the events and how many occurrences fell outside the window, so
/// the interface can say "3,412 events, and this calendar goes further back
/// than we fetched" rather than implying the feed was empty before 2025.
pub fn events_for(
    calendar: &Calendar,
    feed: &IcsCalendar,
    window: (Date, Date),
    default_tz: &str,
) -> (Vec<Event>, u64) {
    let feed_tz = feed.tz.as_deref().unwrap_or(default_tz);
    let from = window.0.to_datetime(Time::midnight());
    let to = window.1.to_datetime(Time::MAX);

    // Overrides first: a VEVENT carrying RECURRENCE-ID replaces exactly one
    // occurrence of the series with the same UID, and it must win over the
    // rule that would otherwise have produced that slot.
    let mut overrides: std::collections::HashMap<(&str, DateTime), &IcsEvent> = Default::default();
    for e in &feed.events {
        if let Some(rid) = e.recurrence_id {
            overrides
                .entry((e.uid.as_str(), rid))
                // A feed may carry two revisions of the same override; the
                // higher SEQUENCE is the current one.
                .and_modify(|held| {
                    if e.sequence >= held.sequence {
                        *held = e;
                    }
                })
                .or_insert(e);
        }
    }

    let mut out = Vec::new();
    let mut skipped = 0u64;

    'feed: for e in &feed.events {
        if e.recurrence_id.is_some() {
            continue; // emitted below, in its series' place
        }
        // The cap is on the feed, not on one event: five thousand events
        // that each repeat a thousand times are as much of a vault as one
        // that repeats five million. Counted across them, and the whole
        // walk stops, the rest reported as skipped.
        if out.len() >= EXPANSION_CAP * 4 {
            skipped += 1;
            break 'feed;
        }
        let zone = zone_for(&e.tz, feed_tz, default_tz);
        let span = e.span();

        let mut starts = match &e.rrule {
            Some(rule) => occurrences(e.start, rule, (from, to)),
            None => {
                if e.start > to || e.start.checked_add(span).unwrap_or(e.start) < from {
                    skipped += 1;
                    Vec::new()
                } else {
                    vec![e.start]
                }
            }
        };
        starts.extend(e.rdates.iter().copied().filter(|d| *d >= from && *d <= to));
        // A set, not a list scan: with the lists capped at ten thousand
        // each, a nested `contains` is still a hundred million comparisons.
        if !e.exdates.is_empty() {
            let skip: std::collections::HashSet<DateTime> = e.exdates.iter().copied().collect();
            starts.retain(|d| !skip.contains(d));
        }
        starts.sort();
        starts.dedup();

        for start in starts {
            let source = overrides.get(&(e.uid.as_str(), start)).copied().unwrap_or(e);
            // An override carries its own start and end; the rule only said
            // which occurrence it replaces.
            let (local_start, local_end) = if std::ptr::eq(source, e) {
                (start, start.checked_add(span).unwrap_or(start))
            } else {
                (source.start, source.end)
            };
            if local_start > to || local_end < from {
                skipped += 1;
                continue;
            }
            let zone = if std::ptr::eq(source, e) {
                zone.clone()
            } else {
                zone_for(&source.tz, feed_tz, default_tz)
            };
            let Some(event) = materialise(calendar, source, local_start, local_end, &zone) else {
                continue;
            };
            out.push(event);
            if out.len() >= EXPANSION_CAP * 4 {
                // A single feed is not allowed to become the whole vault.
                skipped += 1;
                break 'feed;
            }
        }
    }

    out.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.uid.cmp(&b.uid)));
    (out, skipped)
}
/// Which zone a time should be read in: its own, then the feed's, then the
/// reader's. A floating time genuinely means "9am wherever you are", so
/// falling back to the local zone is correct rather than a guess.
fn zone_for(event_tz: &str, feed_tz: &str, default_tz: &str) -> String {
    for candidate in [event_tz, feed_tz, default_tz] {
        if !candidate.is_empty() && TimeZone::get(candidate).is_ok() {
            return candidate.to_string();
        }
    }
    "UTC".to_string()
}
fn materialise(
    calendar: &Calendar,
    source: &IcsEvent,
    local_start: DateTime,
    local_end: DateTime,
    tz: &str,
) -> Option<Event> {
    let zone = TimeZone::get(tz).unwrap_or(TimeZone::UTC);
    // `.first()` rather than an unwrap: on the morning the clocks go
    // forward, 02:30 does not exist, and a meeting nominally at that time
    // should land at the first instant that does rather than vanish.
    let start = local_start
        .to_zoned(zone.clone())
        .ok()
        .map(|z| z.timestamp())
        .or_else(|| zone.to_ambiguous_timestamp(local_start).compatible().ok())?;
    let end = local_end
        .to_zoned(zone.clone())
        .ok()
        .map(|z| z.timestamp())
        .or_else(|| zone.to_ambiguous_timestamp(local_end).compatible().ok())
        .unwrap_or(start);

    // An all-day event's DTEND is *exclusive* — a one-day holiday is
    // `DTSTART;VALUE=DATE:20260710` / `DTEND;VALUE=DATE:20260711` — so the
    // last day it covers is the day before the end.
    let end_date = if source.all_day && local_end.time() == Time::midnight() {
        local_end.date().yesterday().ok().unwrap_or(local_start.date()).max(local_start.date())
    } else {
        local_end.date()
    };

    // The zone to *show* this in, which is not always the one it was read
    // in: our own archives quote every `DTSTART` as a UTC stamp and carry
    // the record's real zone in `X-JATAYU-TZ`, so that a day written in
    // Lisbon still reads as a Lisbon day after leaving and coming back. The
    // instant above is already settled and does not move; only the wall
    // clock this is filed under does. An all-day event is a date rather than
    // a time and has no zone to disagree about, so it keeps the dates it
    // arrived with.
    let (tz, local_date, end_date) = match source.display_tz.as_deref() {
        Some(shown) if !source.all_day => match TimeZone::get(shown) {
            Ok(zone) => (
                shown.to_string(),
                start.to_zoned(zone.clone()).date(),
                end.max(start).to_zoned(zone).date(),
            ),
            Err(_) => (tz.to_string(), local_start.date(), end_date),
        },
        _ => (tz.to_string(), local_start.date(), end_date),
    };

    Some(Event {
        id: EventId::new(),
        calendar_id: calendar.id,
        // The occurrence's own start makes the key: two rows of a weekly
        // stand-up share a UID and must not share an identity.
        uid: format!("{}@{}", source.uid, local_start),
        title: if source.summary.is_empty() { "(no title)".into() } else { source.summary.clone() },
        description: source.description.clone(),
        location: source.location.clone(),
        start,
        end: end.max(start),
        local_date,
        end_date,
        tz,
        all_day: source.all_day,
        status: source.status,
        organizer: source.organizer.clone(),
        attendees: source.attendees.clone(),
        guests: source.guests.clone(),
        url: source.url.clone(),
        busy: source.busy && source.status != EventStatus::Cancelled,
        // Not set: this `uid` already carries the series' own base (see the
        // comment above) and `detect::series_key`'s suffix-stripping
        // fallback already recovers it, the same way it does for CalDAV.
        series: None,
        own: None,
        alerts: source.alerts.clone(),
        updated_at: Timestamp::now(),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use jiff::civil::{date, datetime};

    pub(super) fn feed(body: &str) -> IcsCalendar {
        parse(&format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n{body}\r\nEND:VCALENDAR\r\n"))
    }

    pub(super) fn one(body: &str) -> IcsEvent {
        let f = feed(body);
        assert_eq!(f.events.len(), 1, "expected exactly one event in {body:?}");
        f.events.into_iter().next().unwrap()
    }

    #[test]
    fn a_non_ascii_moment_is_refused_not_sliced() {
        let line = Line { name: "DTSTART".into(), params: Vec::new(), value: "" };
        // Eight digits, then a character whose bytes straddle the slices.
        assert!(parse_moment(&line, "20260906T1\u{e9}0000").is_none());
        assert!(parse_moment(&line, "2026090\u{e9}T100000").is_none());
        assert!(parse_moment(&line, "20260906T100000").is_some());
    }

    #[test]
    fn the_expansion_cap_stops_the_whole_feed_not_one_event() {
        let mut body = String::new();
        for i in 0..20 {
            body.push_str(&format!(
                "BEGIN:VEVENT\r\nUID:e{i}\r\nSUMMARY:Daily\r\n\
                 DTSTART:20200101T090000Z\r\nDTEND:20200101T093000Z\r\n\
                 RRULE:FREQ=DAILY\r\nEND:VEVENT\r\n"
            ));
        }
        let f = feed(&body);
        let (events, skipped) =
            events_for(&calendar(), &f, (date(2020, 1, 1), date(2040, 1, 1)), "UTC");
        assert!(events.len() <= EXPANSION_CAP * 4, "{} events", events.len());
        assert!(skipped > 0);
    }

    #[test]
    fn folded_lines_are_rejoined_before_anything_reads_them() {
        // Every real feed folds at 75 octets, which lands mid-word.
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             SUMMARY:A meeting with a very long tit\r\n le that had to be folded\r\n\
             END:VEVENT");
        assert_eq!(e.summary, "A meeting with a very long title that had to be folded");
    }

    #[test]
    fn a_colon_inside_a_quoted_parameter_does_not_end_the_name() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             ORGANIZER;CN=\"Smith, J:r\":mailto:j@example.com\r\nEND:VEVENT");
        assert_eq!(e.organizer, "Smith, J:r");
    }

    #[test]
    fn text_escapes_are_undone() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             DESCRIPTION:Bring\\, if you can\\, the notes\\nand a pen\\; thanks\r\nEND:VEVENT");
        assert_eq!(e.description, "Bring, if you can, the notes\nand a pen; thanks");
    }

    #[test]
    fn the_three_shapes_of_a_start_are_all_understood() {
        let utc = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T143000Z\r\nEND:VEVENT");
        assert_eq!(utc.start, datetime(2026, 9, 6, 14, 30, 0, 0));
        assert_eq!(utc.tz, "UTC");
        assert!(!utc.all_day);

        let zoned = one(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART;TZID=Europe/Berlin:20260906T143000\r\nEND:VEVENT",
        );
        assert_eq!(zoned.tz, "Europe/Berlin");

        let all_day = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20260906\r\nEND:VEVENT");
        assert!(all_day.all_day);
        assert_eq!(all_day.start, datetime(2026, 9, 6, 0, 0, 0, 0));

        let floating = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T143000\r\nEND:VEVENT");
        assert_eq!(floating.tz, "", "a floating time names no zone");
    }

    #[test]
    fn duration_stands_in_for_a_missing_end() {
        let e = one(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\nDURATION:PT1H30M\r\nEND:VEVENT",
        );
        assert_eq!(e.end, datetime(2026, 9, 6, 10, 30, 0, 0));
        assert_eq!(parse_duration("P1DT2H"), Some(SignedDuration::from_hours(26)));
        assert_eq!(parse_duration("P2W"), Some(SignedDuration::from_hours(24 * 14)));
    }

    #[test]
    fn a_duration_too_big_for_arithmetic_is_no_duration() {
        // Each of these overflowed an i64 in a plain multiply.
        assert_eq!(parse_duration("P9999999999999999W"), None);
        assert_eq!(parse_duration("P99999999999999999999D"), None);
        assert_eq!(parse_duration("-PT9223372036854775807H"), None);
        assert_eq!(parse_duration("P1W9999999999999D"), None);
        // And an event carrying one still has a length.
        let e = one(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\nDURATION:P9999999999999999W\r\nEND:VEVENT",
        );
        assert_eq!(e.end, datetime(2026, 9, 6, 9, 30, 0, 0));
    }

    #[test]
    fn rdate_and_exdate_lists_are_capped_and_exdates_still_remove() {
        let many: Vec<String> = (0..MAX_DATE_LIST + 500)
            .map(|i| {
                format!("{:04}{:02}{:02}T090000Z", 2100 + i / 360, (i % 360) / 30 + 1, i % 28 + 1)
            })
            .collect();
        let text = format!(
            "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\nEXDATE:{}\r\nRDATE:{}\r\nEND:VEVENT",
            many.join(","),
            many.join(","),
        );
        let e = one(&text);
        assert!(e.exdates.len() <= MAX_DATE_LIST);
        assert!(e.rdates.len() <= MAX_DATE_LIST);
    }

    #[test]
    fn an_event_with_neither_end_nor_duration_still_has_a_length() {
        // Legal, and drawn as a hairline if taken at face value.
        let timed = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\nEND:VEVENT");
        assert_eq!(timed.end, datetime(2026, 9, 6, 9, 30, 0, 0));

        let all_day = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20260906\r\nEND:VEVENT");
        assert_eq!(all_day.end, datetime(2026, 9, 7, 0, 0, 0, 0));
    }

    #[test]
    fn a_dtstart_inside_a_valarm_is_not_the_events_own() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             BEGIN:VALARM\r\nTRIGGER:-PT15M\r\nDTSTART:19700101T000000Z\r\nEND:VALARM\r\n\
             END:VEVENT");
        assert_eq!(e.start, datetime(2026, 9, 6, 9, 0, 0, 0));
        assert_eq!(e.alerts, Some(vec![15]), "and its TRIGGER is the event's alert");
    }

    #[test]
    fn alarms_that_show_or_sound_become_alerts_and_emails_do_not() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             DTEND:20260906T100000Z\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:AUDIO\r\nTRIGGER;RELATED=START:-P1D\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT2H\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\n\
             END:VEVENT");
        assert_eq!(
            e.alerts,
            Some(vec![24 * 60, 10]),
            "largest first, the email left out, once each"
        );
    }

    #[test]
    fn an_alarm_from_the_end_or_at_a_moment_is_counted_from_the_start() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             DTEND:20260906T100000Z\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER;RELATED=END:-PT90M\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\n\
             TRIGGER;VALUE=DATE-TIME:20260906T084500Z\r\nEND:VALARM\r\n\
             END:VEVENT");
        assert_eq!(e.alerts, Some(vec![30, 15]));
    }

    #[test]
    fn an_alarm_after_the_start_is_no_reminder_and_none_is_none() {
        let late = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:PT5M\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:PT0S\r\nEND:VALARM\r\n\
             END:VEVENT");
        assert_eq!(late.alerts, Some(vec![0]), "five minutes in is dropped; at the start is kept");
        let none = one("BEGIN:VEVENT\r\nUID:b\r\nDTSTART:20260906T090000Z\r\nEND:VEVENT");
        assert_eq!(none.alerts, None, "no VALARM is the feed saying nothing");
    }

    /// An email-only alarm is the calendar saying how to be told, and it is
    /// not by this computer: "no alert", not "nothing said".
    #[test]
    fn an_event_whose_only_alarm_is_an_email_has_no_alert_rather_than_none_said() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\n\
             BEGIN:VALARM\r\nACTION:EMAIL\r\nTRIGGER:-PT2H\r\nEND:VALARM\r\nEND:VEVENT");
        assert_eq!(e.alerts, Some(vec![]));
    }

    /// Apple's default for an all-day event: "on the day, at 9 AM", nine
    /// hours after its midnight start.
    #[test]
    fn an_all_day_events_alarm_during_its_day_is_kept() {
        let e = one("BEGIN:VEVENT\r\nUID:a\r\nDTSTART;VALUE=DATE:20260906\r\n\
             DTEND;VALUE=DATE:20260907\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:PT9H\r\nEND:VALARM\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:PT30H\r\nEND:VALARM\r\nEND:VEVENT");
        assert_eq!(e.alerts, Some(vec![-9 * 60]), "the day's 9 AM kept; the next day's dropped");
    }

    /// An absolute moment names one occurrence; on a series it would ring at
    /// that offset every week.
    #[test]
    fn an_absolute_alarm_on_a_series_is_dropped_and_on_a_single_event_kept() {
        let body = |rule: &str| {
            format!(
                "BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260907T090000Z\r\n{rule}\
                 BEGIN:VALARM\r\nACTION:DISPLAY\r\n\
                 TRIGGER;VALUE=DATE-TIME:20260907T084500Z\r\nEND:VALARM\r\nEND:VEVENT"
            )
        };
        assert_eq!(one(&body("")).alerts, Some(vec![15]));
        assert_eq!(one(&body("RRULE:FREQ=WEEKLY;COUNT=3\r\n")).alerts, Some(vec![]));
    }

    #[test]
    fn every_occurrence_of_a_series_carries_its_alerts() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20260907T090000Z\r\n\
             RRULE:FREQ=WEEKLY;COUNT=3\r\n\
             BEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT5M\r\nEND:VALARM\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.alerts == Some(vec![5])), "{events:?}");
    }

    #[test]
    fn a_vtimezone_block_does_not_become_an_event() {
        let f = feed(
            "BEGIN:VTIMEZONE\r\nTZID:Europe/Berlin\r\n\
             BEGIN:DAYLIGHT\r\nDTSTART:19700329T020000\r\nTZOFFSETFROM:+0100\r\n\
             TZOFFSETTO:+0200\r\nEND:DAYLIGHT\r\nEND:VTIMEZONE\r\n\
             BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T090000Z\r\nEND:VEVENT",
        );
        assert_eq!(f.events.len(), 1);
    }

    #[test]
    fn the_publishers_own_name_for_the_calendar_is_read() {
        let f = feed("X-WR-CALNAME:Priya — Work\r\nX-WR-TIMEZONE:Europe/Berlin");
        assert_eq!(f.name.as_deref(), Some("Priya — Work"));
        assert_eq!(f.tz.as_deref(), Some("Europe/Berlin"));
    }

    #[test]
    fn one_broken_event_does_not_lose_the_rest() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:broken\r\nDTSTART:not-a-date\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:fine\r\nDTSTART:20260906T090000Z\r\nEND:VEVENT",
        );
        assert_eq!(f.events.len(), 1);
        assert_eq!(f.events[0].uid, "fine");
    }
    // ── materialising ────────────────────────────────────────────────────

    fn calendar() -> Calendar {
        Calendar::subscribed("Work", "https://example.com/w.ics")
    }

    #[test]
    fn exdate_removes_the_occurrence_it_names() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Stand-up\r\n\
             DTSTART:20260907T090000Z\r\nDTEND:20260907T091500Z\r\n\
             RRULE:FREQ=DAILY;COUNT=5\r\nEXDATE:20260909T090000Z\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        let dates: Vec<Date> = events.iter().map(|e| e.local_date).collect();
        assert_eq!(
            dates,
            [date(2026, 9, 7), date(2026, 9, 8), date(2026, 9, 10), date(2026, 9, 11)],
        );
    }

    #[test]
    fn a_recurrence_id_override_replaces_exactly_one_occurrence() {
        // The week the Tuesday stand-up moved to Wednesday afternoon.
        let f = feed(
            "BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Stand-up\r\n\
             DTSTART:20260907T090000Z\r\nDTEND:20260907T091500Z\r\n\
             RRULE:FREQ=WEEKLY;BYDAY=MO;COUNT=3\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Stand-up (moved)\r\n\
             RECURRENCE-ID:20260914T090000Z\r\n\
             DTSTART:20260916T150000Z\r\nDTEND:20260916T153000Z\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        assert_eq!(events.len(), 3);
        let moved = events.iter().find(|e| e.title.contains("moved")).expect("the override");
        assert_eq!(moved.local_date, date(2026, 9, 16));
        assert_eq!(moved.minutes(), 30);
        assert!(
            !events.iter().any(|e| e.local_date == date(2026, 9, 14)),
            "the occurrence it replaced must not also be drawn",
        );
    }

    #[test]
    fn an_all_day_events_exclusive_end_is_the_day_before() {
        // A one-day holiday, as every feed writes one.
        let f = feed(
            "BEGIN:VEVENT\r\nUID:h\r\nSUMMARY:Public holiday\r\n\
             DTSTART;VALUE=DATE:20260710\r\nDTEND;VALUE=DATE:20260711\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 7, 1), date(2026, 7, 31)), "UTC");
        assert_eq!(events[0].local_date, date(2026, 7, 10));
        assert_eq!(events[0].end_date, date(2026, 7, 10), "one day, not two");
        assert!(events[0].all_day);
    }

    #[test]
    fn a_multi_day_event_records_every_day_it_covers() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:t\r\nSUMMARY:Lisbon\r\n\
             DTSTART;VALUE=DATE:20260710\r\nDTEND;VALUE=DATE:20260721\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 7, 1), date(2026, 7, 31)), "UTC");
        assert_eq!(events[0].local_date, date(2026, 7, 10));
        assert_eq!(events[0].end_date, date(2026, 7, 20));
        assert!(events[0].covers(Some(date(2026, 7, 15)), Some(date(2026, 7, 15))));
    }

    #[test]
    fn a_floating_time_is_read_in_the_readers_own_zone() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Lunch\r\nDTSTART:20260906T120000\r\n\
             DTEND:20260906T130000\r\nEND:VEVENT",
        );
        let (events, _) =
            events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "Asia/Kolkata");
        assert_eq!(events[0].tz, "Asia/Kolkata");
        // Noon in Kolkata is 06:30 UTC.
        assert_eq!(events[0].start.to_string(), "2026-09-06T06:30:00Z");
    }

    #[test]
    fn the_feeds_own_zone_wins_over_the_readers() {
        let f = feed(
            "X-WR-TIMEZONE:Europe/Berlin\r\n\
             BEGIN:VEVENT\r\nUID:a\r\nDTSTART:20260906T120000\r\nDTEND:20260906T130000\r\nEND:VEVENT",
        );
        let (events, _) =
            events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "Asia/Kolkata");
        assert_eq!(events[0].tz, "Europe/Berlin");
    }

    #[test]
    fn occurrences_of_one_series_get_distinct_identities() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:standup\r\nSUMMARY:Stand-up\r\n\
             DTSTART:20260907T090000Z\r\nDTEND:20260907T091500Z\r\n\
             RRULE:FREQ=DAILY;COUNT=4\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        let uids: std::collections::BTreeSet<&str> =
            events.iter().map(|e| e.uid.as_str()).collect();
        assert_eq!(uids.len(), 4, "a shared UID must not mean a shared identity");
    }

    #[test]
    fn a_cancelled_event_is_kept_and_marked_free() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Off\r\nSTATUS:CANCELLED\r\n\
             DTSTART:20260906T090000Z\r\nDTEND:20260906T100000Z\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        assert_eq!(events[0].status, EventStatus::Cancelled);
        assert!(!events[0].busy, "a cancelled meeting does not occupy the slot");
    }

    #[test]
    fn a_transparent_event_does_not_read_as_busy() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Birthday\r\nTRANSP:TRANSPARENT\r\n\
             DTSTART;VALUE=DATE:20260906\r\nEND:VEVENT",
        );
        let (events, _) = events_for(&calendar(), &f, (date(2026, 9, 1), date(2026, 9, 30)), "UTC");
        assert!(!events[0].busy);
    }

    #[test]
    fn events_outside_the_window_are_counted_rather_than_silently_lost() {
        let f = feed(
            "BEGIN:VEVENT\r\nUID:old\r\nDTSTART:20200906T090000Z\r\nEND:VEVENT\r\n\
             BEGIN:VEVENT\r\nUID:now\r\nDTSTART:20260906T090000Z\r\nEND:VEVENT",
        );
        let (events, skipped) =
            events_for(&calendar(), &f, (date(2026, 1, 1), date(2026, 12, 31)), "UTC");
        assert_eq!(events.len(), 1);
        assert_eq!(skipped, 1);
    }

    #[test]
    fn an_empty_or_junk_feed_is_an_empty_calendar_not_an_error() {
        assert!(parse("").events.is_empty());
        assert!(parse("this is not a calendar at all").events.is_empty());
        // A truncated download: BEGIN with no END.
        assert!(parse("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\n").events.is_empty());
    }
    #[test]
    fn attendees_are_read_by_name_where_the_feed_gives_one() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m1\r\n\
             DTSTART:20260914T140000Z\r\nDTEND:20260914T150000Z\r\nSUMMARY:Review\r\n\
             ORGANIZER;CN=Priya Raman:mailto:priya@example.com\r\n\
             ATTENDEE;CN=Sam Weatherby;PARTSTAT=ACCEPTED:mailto:sam@example.com\r\n\
             ATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:noname@example.com\r\n\
             ATTENDEE;CN=Sam Weatherby:mailto:sam.weatherby@example.com\r\n\
             END:VEVENT\r\nEND:VCALENDAR";
        let parsed = parse(ics);
        let event = &parsed.events[0];
        assert_eq!(event.organizer, "Priya Raman");
        assert_eq!(
            event.attendees,
            vec!["Sam Weatherby".to_string(), "noname@example.com".to_string()],
            "a name where there is one, an address where there is not, and each person once"
        );
    }

    #[test]
    fn guests_keep_their_address_and_answer_and_rooms_are_left_out() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m1\r\n\
             DTSTART:20260914T140000Z\r\nDTEND:20260914T150000Z\r\nSUMMARY:Review\r\n\
             ATTENDEE;CN=Sam Weatherby;PARTSTAT=ACCEPTED:mailto:sam@example.com\r\n\
             ATTENDEE;PARTSTAT=DECLINED:mailto:noname@example.com\r\n\
             ATTENDEE;CUTYPE=ROOM;CN=Room 4;PARTSTAT=ACCEPTED:mailto:room4@example.com\r\n\
             ATTENDEE;CUTYPE=GROUP;CN=Eng;PARTSTAT=ACCEPTED:mailto:eng@example.com\r\n\
             ATTENDEE;CN=Sam again;PARTSTAT=ACCEPTED:mailto:SAM@example.com\r\n\
             END:VEVENT\r\nEND:VCALENDAR";
        let parsed = parse(ics);
        let guests: Vec<(&str, &str, Option<AttendeeResponse>)> = parsed.events[0]
            .guests
            .iter()
            .map(|g| (g.email.as_str(), g.name.as_str(), g.response))
            .collect();
        assert_eq!(
            guests,
            vec![
                ("sam@example.com", "Sam Weatherby", Some(AttendeeResponse::Accepted)),
                ("noname@example.com", "", Some(AttendeeResponse::Declined)),
            ]
        );
    }

    #[test]
    fn an_event_with_nobody_on_it_has_no_attendees_rather_than_an_empty_name() {
        let ics = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m2\r\n\
             DTSTART:20260914T140000Z\r\nDTEND:20260914T150000Z\r\nSUMMARY:Dentist\r\n\
             END:VEVENT\r\nEND:VCALENDAR";
        let parsed = parse(ics);
        assert!(parsed.events[0].attendees.is_empty());
    }

    #[test]
    fn an_all_hands_is_capped_rather_than_carried_into_a_prompt() {
        let mut ics = String::from(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:m3\r\n\
             DTSTART:20260914T140000Z\r\nDTEND:20260914T150000Z\r\nSUMMARY:All hands\r\n",
        );
        for i in 0..(MAX_ATTENDEES + 20) {
            ics.push_str(&format!("ATTENDEE;CN=Person {i}:mailto:p{i}@example.com\r\n"));
        }
        ics.push_str("END:VEVENT\r\nEND:VCALENDAR");
        let parsed = parse(&ics);
        assert_eq!(parsed.events[0].attendees.len(), MAX_ATTENDEES);
    }
}
