//! The coach: the assistant as part of the owner's life.
//!
//! Code gives the assistant a body; the model makes every judgement. See
//! `docs/plans/behaviour-change.md`, whose first section this module follows.
//! What lives here is the body's records and the pure rules over them:
//!
//! - [`CoachSettings`] -- the owner's switches and limits, kept inside
//!   [`crate::agent::AgentSettings`] (and written by their own command, so a
//!   settings pane opened earlier cannot write a stale copy over them).
//! - [`CoachBook`] -- one sealed row the coach keeps: the owner's priorities
//!   for the month, the week and the day; pause periods; the note it keeps
//!   ("the picture"); the day's conversation; when it means to think next;
//!   every contact it made and what came of it; and each day's first and last
//!   sign of the owner.
//! - [`Situation`] -- what the coach can sense right now, built by the service
//!   from the vault and the desktop, and handed to the model as it is.
//! - [`CheckVerdict`] / [`ContactRequest`] -- what a quick look decides.
//!
//! The prompts the model reasons with are in [`prompts`].

pub mod prompts;

use jiff::Timestamp;
use jiff::civil::{Date, Time, Weekday};
use serde::{Deserialize, Serialize};

use crate::agent::QuietHours;
use crate::llm::ReasoningEffort;
use crate::{ConversationId, Error, NoteId, Result};

// ---- limits -----------------------------------------------------------------

/// The longest charter, in bytes. It is read into every prompt while the
/// coach is on.
pub const MAX_CHARTER_BYTES: usize = 4_000;
/// The longest one priority (the month's, the week's or the day's), in
/// characters.
pub const MAX_PRIORITY_CHARS: usize = 600;
/// The longest thing the coach may say in one contact, in characters.
pub const MAX_CONTACT_CHARS: usize = 1_200;
/// The longest "why now", in characters.
pub const MAX_WHY_CHARS: usize = 400;
/// The most answers a contact may offer to pick from.
pub const MAX_CHOICES: usize = 4;
/// The longest answer to pick, in characters.
pub const MAX_CHOICE_CHARS: usize = 60;
/// Contacts kept in the book, newest kept.
pub const MAX_CONTACTS_KEPT: usize = 400;
/// Days of first-and-last activity kept, newest kept.
pub const MAX_DAYS_KEPT: usize = 120;
/// Pause periods kept.
pub const MAX_PAUSES: usize = 50;
/// The longest one pause may run, in days.
pub const MAX_PAUSE_DAYS: i32 = 120;
/// The longest reason for a pause, in characters.
pub const MAX_PAUSE_WHY_CHARS: usize = 200;
/// The tag on the note the coach keeps.
pub const PICTURE_TAG: &str = "picture";
/// The title the picture note is made with.
pub const PICTURE_TITLE: &str = "The picture";
/// The longest picture, in characters. Past it the model is asked to cut.
pub const MAX_PICTURE_CHARS: usize = 8_000;
/// How long a message to the phone waits for a reply before it counts as
/// ignored.
pub const PHONE_REPLY_HOURS: i64 = 6;
/// How long a reason given for the next wake may be, in characters.
pub const MAX_WAKE_REASON_CHARS: usize = 300;

/// The hour the owner's day turns over. What they do before it belongs to
/// the day before: somebody still working at half past midnight is ending
/// Friday, not starting Saturday, and a "first sign of the day" at 00:05 must
/// not start the morning's conversation.
pub const DAY_TURNS_AT_HOUR: i8 = 4;

/// The owner's day `at` falls on: its local date, with the small hours --
/// before [`DAY_TURNS_AT_HOUR`] -- counted as the night before. Every "today"
/// the coach reckons (the day's bounds, its two conversations, its limits)
/// is this one.
pub fn owner_day(at: Timestamp, tz: &jiff::tz::TimeZone) -> Date {
    let local = at.to_zoned(tz.clone());
    if local.hour() < DAY_TURNS_AT_HOUR {
        local.date().yesterday().unwrap_or(local.date())
    } else {
        local.date()
    }
}

/// The moment `time` comes on the owner's day `day`: a time in the small
/// hours is the next calendar date's -- a usual last sign of 00:20 on
/// Friday is Saturday at 00:20.
pub fn on_owner_day(day: Date, time: Time, tz: &jiff::tz::TimeZone) -> Option<Timestamp> {
    let date = if time.hour() < DAY_TURNS_AT_HOUR { day.tomorrow().ok()? } else { day };
    tz.to_timestamp(date.to_datetime(time)).ok()
}

/// The AAD the book is sealed under. Pinned in `tests/pinned_strings.rs`.
pub fn book_aad() -> Vec<u8> {
    b"jatayu.coach-book.v1".to_vec()
}

// ---- settings ---------------------------------------------------------------

/// How hard the coach pushes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Push {
    /// Few contacts, soft wording, never blunt.
    Gentle,
    /// The default: present every day, direct when it matters.
    #[default]
    Steady,
    /// Holds the owner to what they said, says plainly when something is
    /// slipping, and follows up.
    Firm,
}

/// The owner's switches and limits for the coach. Inside
/// [`crate::agent::AgentSettings::coach`]; left out of that record while it is
/// the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CoachSettings {
    /// Whether the coach runs at all.
    pub on: bool,
    /// Whether it may contact the owner. Off, it still thinks, plans and keeps
    /// its record -- every contact it would have made is kept as held -- which
    /// is how somebody reads what it would do before letting it.
    pub reach_out: bool,
    /// Who the coach is to the owner and how it should work, in their words.
    pub charter: String,
    pub push: Push,
    /// Whether it may call the owner's phone.
    pub calls: bool,
    /// The owner's night: hours it may never call in, and in which it sends
    /// nothing unless they have been seen in the last twenty minutes.
    /// Reuses [`QuietHours`]: `enabled` on means the span applies.
    pub no_calls: QuietHours,
    /// The most contacts a day it may start, besides the two daily
    /// conversations.
    pub max_contacts: u32,
    /// The most deep thinking passes a day, the nightly one included.
    pub max_deep: u32,
    /// The most quick looks a day.
    pub max_checks: u32,
    /// How hard the large model thinks in a deep pass.
    pub effort: ReasoningEffort,
}

impl Default for CoachSettings {
    fn default() -> Self {
        Self {
            on: false,
            reach_out: false,
            charter: String::new(),
            push: Push::Steady,
            calls: false,
            no_calls: QuietHours { enabled: true, start: "21:30".into(), end: "08:30".into() },
            max_contacts: 8,
            max_deep: 3,
            max_checks: 48,
            effort: ReasoningEffort::High,
        }
    }
}

impl CoachSettings {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// Whether `now` falls in the hours it may never call.
    pub fn no_calls_now(&self, now: &jiff::Zoned) -> bool {
        self.no_calls.contains(now)
    }

    pub fn validate(&self) -> Result<()> {
        if self.charter.len() > MAX_CHARTER_BYTES {
            return Err(Error::Invalid(format!(
                "the charter is {} bytes; the limit is {MAX_CHARTER_BYTES}",
                self.charter.len()
            )));
        }
        if self.max_contacts > 30 {
            return Err(Error::Invalid("at most 30 contacts a day".into()));
        }
        if !(1..=8).contains(&self.max_deep) {
            return Err(Error::Invalid("between 1 and 8 deep passes a day".into()));
        }
        if !(4..=200).contains(&self.max_checks) {
            return Err(Error::Invalid("between 4 and 200 quick looks a day".into()));
        }
        if self.no_calls.enabled {
            self.no_calls.validate()?;
        }
        Ok(())
    }
}

// ---- the book ---------------------------------------------------------------

/// Everything the coach keeps, in one sealed row. Written by the coach's loop
/// and by the owner's own commands (priorities, pauses), always through
/// `Vault::update_coach_book`, so neither writes a stale copy over the other.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CoachBook {
    pub priorities: StatedPriorities,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pauses: Vec<Pause>,
    /// The note the coach keeps -- see [`PICTURE_TAG`]. `None` until it
    /// writes one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<NoteId>,
    /// Today's conversation: where contacts are written and replies land.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<CoachThread>,
    /// When the coach means to look next, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_wake: Option<NextWake>,
    /// Every contact, oldest first, capped at [`MAX_CONTACTS_KEPT`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<Contact>,
    /// Each day's first and last sign of the owner, oldest first, capped at
    /// [`MAX_DAYS_KEPT`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<DayBounds>,
    /// When the owner was last seen in each place.
    pub last_seen: LastSeen,
    /// What today has used of the daily limits.
    pub spent: Spent,
}

/// What the owner said matters, for three horizons.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StatedPriorities {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month: Option<Stated>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<Stated>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day: Option<Stated>,
}

/// One priority as said, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stated {
    pub text: String,
    /// The local day it was said.
    pub set_on: Date,
    pub at: Timestamp,
}

/// Which priority.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Horizon {
    Month,
    Week,
    Day,
}

/// A priority as it reads today: the words, and whether they were said for
/// this month / week / day or are left over from an earlier one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentPriority {
    pub text: String,
    pub set_on: Date,
    /// Said this month (week, day); otherwise left over, and worth asking
    /// about again.
    pub fresh: bool,
}

/// All three, as they read today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CurrentPriorities {
    pub month: Option<CurrentPriority>,
    pub week: Option<CurrentPriority>,
    pub day: Option<CurrentPriority>,
}

/// Days when habits are not expected -- sick, travelling, a holiday. They
/// drop out of streaks and consistency, and the coach leaves the owner be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pause {
    pub from: Date,
    /// Inclusive.
    pub to: Date,
    #[serde(default)]
    pub why: String,
}

/// Today's conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoachThread {
    pub date: Date,
    pub conversation: ConversationId,
}

/// When the coach means to look next, and why, in its own words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextWake {
    pub at: Timestamp,
    pub reason: String,
}

/// Where a contact went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    /// A card on the desktop's panel, with answers to pick and a reply box.
    Desktop,
    /// A message in the owner's chat, on their phone.
    Phone,
    /// Said aloud in a voice session already open.
    Voice,
    /// A call to the owner's phone.
    Call,
    /// Nothing sent: the coach decided to say nothing, and kept why.
    Silent,
}

/// The two conversations the coach has every day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Floor {
    /// Near the start of the owner's day.
    Start,
    /// Near the end of it.
    End,
}

/// What came of a contact.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContactOutcome {
    /// Not sent: the coach may not reach out yet ([`CoachSettings::reach_out`]
    /// is off), so it is kept to be read.
    Held,
    /// Sent; nothing back yet.
    #[default]
    Sent,
    /// The owner answered.
    Answered,
    /// No answer in time.
    Ignored,
    /// It could not be sent.
    Failed,
}

/// One contact the coach made, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    /// Unique; a card's id on the desktop.
    pub id: String,
    pub at: Timestamp,
    pub channel: Channel,
    /// What was said.
    pub text: String,
    /// The words to speak, when they differ from `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    /// Answers offered to pick from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    /// Why now, here, this way -- the coach's own reason.
    pub why_now: String,
    /// What it is about, in a few words: "exercise", "the BDR hire".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    /// One of the two daily conversations.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<Floor>,
    #[serde(default)]
    pub expects_reply: bool,
    #[serde(default)]
    pub outcome: ContactOutcome,
    /// The owner's answer, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    /// When the outcome was settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Timestamp>,
}

/// One day's first and last sign of the owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayBounds {
    pub date: Date,
    pub first: Timestamp,
    pub last: Timestamp,
}

/// Where the owner was last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Place {
    /// Active at the computer (screen time, or the desktop's own sense).
    Desk,
    /// Using this application.
    App,
    /// Writing in the chat.
    Chat,
    /// Using the application from another device -- the phone.
    Remote,
    /// Talking in a voice session or on a call.
    Voice,
}

/// When the owner was last seen in each place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastSeen {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desk: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Option<Timestamp>,
}

/// What a day has used of the daily limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<Date>,
    pub checks: u32,
    pub deep: u32,
    pub contacts: u32,
}

/// Which of the day's two conversations have happened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorStatus {
    pub start: bool,
    pub end: bool,
}

/// The usual first and last activity for a weekday.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usual {
    pub first: Time,
    pub last: Time,
    /// How many days it was worked out from.
    pub days: u32,
}

/// How often contacts on one channel were answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelRate {
    pub channel: Channel,
    pub sent: u32,
    pub answered: u32,
}

impl CoachBook {
    /// Add `contact`, keeping the newest [`MAX_CONTACTS_KEPT`].
    pub fn record_contact(&mut self, contact: Contact) {
        self.contacts.push(contact);
        let over = self.contacts.len().saturating_sub(MAX_CONTACTS_KEPT);
        self.contacts.drain(..over);
    }

    /// Settle the contact `id`: what came of it, and the answer if any.
    /// `false` if there is no such contact or it is already settled as
    /// answered.
    pub fn settle(
        &mut self,
        id: &str,
        outcome: ContactOutcome,
        answer: Option<String>,
        at: Timestamp,
    ) -> bool {
        let Some(contact) = self.contacts.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        // An answer stands; and a held contact was never sent, so nothing
        // can have come of it.
        if contact.outcome == ContactOutcome::Answered || contact.outcome == ContactOutcome::Held {
            return false;
        }
        let changed = contact.outcome != outcome
            || contact.answer != answer
            || contact.settled_at != Some(at);
        contact.outcome = outcome;
        contact.answer = answer;
        contact.settled_at = Some(at);
        changed
    }

    /// Whether `date` falls in a pause.
    pub fn paused_on(&self, date: Date) -> bool {
        self.pauses.iter().any(|p| p.from <= date && date <= p.to)
    }

    /// Note the owner seen at `at` in `place`: the place's last-seen moves on,
    /// and `at`'s local day's bounds widen to include it.
    pub fn saw(&mut self, place: Place, at: Timestamp, tz: &jiff::tz::TimeZone) {
        let slot = match place {
            Place::Desk => &mut self.last_seen.desk,
            Place::App => &mut self.last_seen.app,
            Place::Chat => &mut self.last_seen.chat,
            Place::Remote => &mut self.last_seen.remote,
            Place::Voice => &mut self.last_seen.voice,
        };
        *slot = Some(slot.map_or(at, |old| old.max(at)));

        let date = owner_day(at, tz);
        match self.days.iter_mut().find(|d| d.date == date) {
            Some(day) => {
                day.first = day.first.min(at);
                day.last = day.last.max(at);
            }
            None => {
                self.days.push(DayBounds { date, first: at, last: at });
                self.days.sort_by_key(|d| d.date);
                let over = self.days.len().saturating_sub(MAX_DAYS_KEPT);
                self.days.drain(..over);
            }
        }
    }

    /// Which of `date`'s two conversations have happened (a contact with that
    /// floor that was sent, held or answered).
    pub fn floor_status(&self, date: Date, tz: &jiff::tz::TimeZone) -> FloorStatus {
        let mut status = FloorStatus::default();
        for c in self.contacts_on(date, tz) {
            if c.outcome == ContactOutcome::Failed {
                continue;
            }
            match c.floor {
                Some(Floor::Start) => status.start = true,
                Some(Floor::End) => status.end = true,
                None => {}
            }
        }
        status
    }

    /// The contacts made on the owner's day `date` (see [`owner_day`]),
    /// oldest first.
    pub fn contacts_on(&self, date: Date, tz: &jiff::tz::TimeZone) -> Vec<&Contact> {
        let mut on: Vec<&Contact> =
            self.contacts.iter().filter(|c| owner_day(c.at, tz) == date).collect();
        on.sort_by_key(|c| c.at);
        on
    }

    /// The bounds of `date`, if anything was seen that day.
    pub fn day(&self, date: Date) -> Option<DayBounds> {
        self.days.iter().rev().find(|d| d.date == date).copied()
    }

    /// Today's spending, reset when `today` is a new day.
    pub fn spent_today(&mut self, today: Date) -> &mut Spent {
        if self.spent.date != Some(today) {
            self.spent = Spent { date: Some(today), ..Spent::default() };
        }
        &mut self.spent
    }
}

impl StatedPriorities {
    /// Set one priority to `text` as said on `today`; empty text clears it.
    pub fn set(&mut self, horizon: Horizon, text: &str, today: Date, at: Timestamp) -> Result<()> {
        let text = text.trim();
        let chars = text.chars().count();
        if chars > MAX_PRIORITY_CHARS {
            return Err(Error::Invalid(format!(
                "that is {chars} characters; a priority can be at most {MAX_PRIORITY_CHARS}. \
                 Say it shorter."
            )));
        }
        let slot = match horizon {
            Horizon::Month => &mut self.month,
            Horizon::Week => &mut self.week,
            Horizon::Day => &mut self.day,
        };
        *slot = (!text.is_empty()).then(|| Stated { text: text.to_string(), set_on: today, at });
        Ok(())
    }

    /// How the three read on `today`, with weeks starting on `week_start`.
    pub fn current(&self, today: Date, week_start: Weekday) -> CurrentPriorities {
        let view = |stated: &Option<Stated>, same: &dyn Fn(Date) -> bool| {
            stated.as_ref().map(|s| CurrentPriority {
                text: s.text.clone(),
                set_on: s.set_on,
                fresh: same(s.set_on),
            })
        };
        CurrentPriorities {
            month: view(&self.month, &|d| d.year() == today.year() && d.month() == today.month()),
            week: view(&self.week, &|d| {
                week_begins(d, week_start) == week_begins(today, week_start)
            }),
            day: view(&self.day, &|d| d == today),
        }
    }
}

impl Pause {
    /// `from` no later than `to`, no longer than [`MAX_PAUSE_DAYS`] days, and a
    /// reason within [`MAX_PAUSE_WHY_CHARS`].
    pub fn validate(&self) -> Result<()> {
        if self.from > self.to {
            return Err(Error::Invalid("a pause cannot end before it starts".into()));
        }
        let days = i64::from((self.to - self.from).get_days()) + 1;
        if days > i64::from(MAX_PAUSE_DAYS) {
            return Err(Error::Invalid(format!(
                "a pause can be at most {MAX_PAUSE_DAYS} days; this one is {days}"
            )));
        }
        let why = self.why.chars().count();
        if why > MAX_PAUSE_WHY_CHARS {
            return Err(Error::Invalid(format!(
                "the reason for a pause can be at most {MAX_PAUSE_WHY_CHARS} characters; \
                 this one is {why}"
            )));
        }
        Ok(())
    }
}

/// The first day of the week `date` is in, weeks starting on `week_start`.
fn week_begins(date: Date, week_start: Weekday) -> Date {
    let back = i64::from(date.weekday().since(week_start));
    date.checked_sub(jiff::Span::new().days(back)).unwrap_or(date)
}

/// Check a whole list of pauses: each valid, no more than [`MAX_PAUSES`].
pub fn validate_pauses(pauses: &[Pause]) -> Result<()> {
    if pauses.len() > MAX_PAUSES {
        return Err(Error::Invalid(format!("at most {MAX_PAUSES} pauses can be kept")));
    }
    pauses.iter().try_for_each(Pause::validate)
}

/// The usual first and last activity on `weekday`: the median over the last
/// eight such days when there are at least three, else over the last 28 days
/// of any kind when there are at least five, else `None`.
pub fn usual_bounds(
    days: &[DayBounds],
    weekday: Weekday,
    tz: &jiff::tz::TimeZone,
) -> Option<Usual> {
    let newest = days.iter().map(|d| d.date).max()?;
    let mut same: Vec<&DayBounds> = days.iter().filter(|d| d.date.weekday() == weekday).collect();
    same.sort_by_key(|d| std::cmp::Reverse(d.date));
    same.truncate(8);
    let used: Vec<&DayBounds> = if same.len() >= 3 {
        same
    } else {
        let from = newest.checked_sub(jiff::Span::new().days(27)).unwrap_or(newest);
        let recent: Vec<&DayBounds> = days.iter().filter(|d| d.date >= from).collect();
        if recent.len() < 5 {
            return None;
        }
        recent
    };
    let minutes = |ts: Timestamp| {
        let t = ts.to_zoned(tz.clone()).time();
        i32::from(t.hour()) * 60 + i32::from(t.minute())
    };
    let mut firsts: Vec<i32> = used.iter().map(|d| minutes(d.first)).collect();
    // A last sign at 00:40 is the end of the evening before, not the start of
    // a new day: counted as 24:40 so the median does not average midnight
    // with the afternoon.
    let mut lasts: Vec<i32> = used
        .iter()
        .map(|d| {
            let m = minutes(d.last);
            if m < 4 * 60 { m + 24 * 60 } else { m }
        })
        .collect();
    let to_time = |m: i32| {
        let m = m.rem_euclid(24 * 60);
        Time::new((m / 60) as i8, (m % 60) as i8, 0, 0).ok()
    };
    Some(Usual {
        first: to_time(median(&mut firsts))?,
        last: to_time(median(&mut lasts))?,
        days: used.len() as u32,
    })
}

/// The middle of `values` (the mean of the two middle ones when even).
fn median(values: &mut [i32]) -> i32 {
    values.sort_unstable();
    let n = values.len();
    if n == 0 {
        0
    } else if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2
    }
}

/// How often contacts since `since` were answered, per channel that was used
/// (held and silent ones left out).
pub fn reply_rates(contacts: &[Contact], since: Timestamp) -> Vec<ChannelRate> {
    [Channel::Desktop, Channel::Phone, Channel::Voice, Channel::Call]
        .into_iter()
        .filter_map(|channel| {
            let (mut sent, mut answered) = (0, 0);
            for c in contacts.iter().filter(|c| c.channel == channel && c.at >= since) {
                match c.outcome {
                    ContactOutcome::Answered => {
                        sent += 1;
                        answered += 1;
                    }
                    ContactOutcome::Sent | ContactOutcome::Ignored => sent += 1,
                    ContactOutcome::Held | ContactOutcome::Failed => {}
                }
            }
            (sent > 0).then_some(ChannelRate { channel, sent, answered })
        })
        .collect()
}

// ---- what the coach senses --------------------------------------------------

/// The desktop as it is now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeskSeen {
    /// The last moment the owner was active at the computer.
    pub last_active: Option<Timestamp>,
    /// Active in the last two minutes.
    pub active_now: bool,
    pub idle_minutes: Option<u32>,
    /// This application's window is in front and being used.
    pub window_focused: bool,
    /// The application in front, when screen time can tell.
    pub app: Option<String>,
    pub locked: bool,
    /// Another application has the microphone: likely a call or a meeting.
    pub mic_in_use: bool,
    /// The desktop's Do Not Disturb is on.
    pub dnd: bool,
}

/// One calendar event, as the coach needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventLine {
    pub title: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// Other people invited.
    pub attendees: u32,
}

/// A free stretch in the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Gap {
    pub start: Timestamp,
    pub end: Timestamp,
    pub minutes: u32,
}

/// What is left of today's limits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub checks_left: u32,
    pub deep_left: u32,
    pub contacts_left: u32,
}

/// Everything the coach can sense right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Situation {
    pub at: Option<Timestamp>,
    /// "Friday 28 November, 11:32", in the owner's zone.
    pub local: String,
    pub desk: DeskSeen,
    /// The last time the owner used the application from another device.
    pub remote_seen: Option<Timestamp>,
    /// The last time the owner wrote in the chat.
    pub chat_seen: Option<Timestamp>,
    /// A voice session is open (at the computer or on a call).
    pub voice_open: bool,
    /// Whether a chat link is running: the phone and calls can be reached.
    pub chat_ready: bool,
    pub in_event: Option<EventLine>,
    pub next_event: Option<EventLine>,
    /// Free stretches for the rest of today, ten minutes or more.
    pub gaps: Vec<Gap>,
    pub today: Option<DayBounds>,
    pub usual: Option<Usual>,
    /// Inside the assistant's quiet hours.
    pub quiet_now: bool,
    /// A call is allowed now: calls on, outside the no-call hours and quiet
    /// hours, and a chat link running.
    pub calls_allowed_now: bool,
    pub floor: FloorStatus,
    pub contacts_today: u32,
    pub answered_today: u32,
    pub last_contact: Option<Contact>,
    /// Answer rates over the last fourteen days.
    pub rates: Vec<ChannelRate>,
    pub budget: Budget,
    /// Today is in a pause period.
    pub paused: bool,
}

impl Situation {
    /// The situation as a few short Markdown lines for a prompt, in the
    /// owner's zone.
    pub fn to_markdown(&self, tz: &jiff::tz::TimeZone) -> String {
        let hm = |ts: Timestamp| ts.to_zoned(tz.clone()).strftime("%H:%M").to_string();
        let span = |a: Timestamp, b: Timestamp| format!("{}\u{2013}{}", hm(a), hm(b));
        let ago = |ts: Timestamp| match self.at {
            Some(now) => {
                let m = (now.as_second() - ts.as_second()).div_euclid(60);
                match m {
                    ..=0 => "just now".to_string(),
                    1..=59 => format!("{m} min ago"),
                    60..=2879 => format!("{} h ago", m / 60),
                    _ => format!("{} days ago", m / 1440),
                }
            }
            None => format!("at {}", hm(ts)),
        };
        let event = |e: &EventLine| {
            let mut line = format!("{}, {}", e.title.trim(), span(e.start, e.end));
            if e.attendees > 0 {
                line.push_str(&format!(
                    ", with {} other {}",
                    e.attendees,
                    if e.attendees == 1 { "person" } else { "people" }
                ));
            }
            line
        };
        let mut out: Vec<String> = Vec::new();
        if !self.local.is_empty() {
            out.push(format!("- now: {}", self.local));
        }

        // The desk.
        let mut desk: Vec<String> = Vec::new();
        if self.desk.locked {
            desk.push("screen locked".into());
        } else if self.desk.active_now {
            desk.push("active now".into());
        } else if let Some(m) = self.desk.idle_minutes {
            desk.push(format!("idle {m} min"));
        } else if let Some(t) = self.desk.last_active {
            desk.push(format!("last active {}", ago(t)));
        }
        if let Some(app) = self.desk.app.as_deref().filter(|a| !a.trim().is_empty()) {
            desk.push(format!("{} in front", app.trim()));
        }
        if self.desk.window_focused {
            desk.push("Jatayu's window is focused".into());
        }
        if self.desk.mic_in_use {
            desk.push("microphone in use, likely in a call".into());
        }
        if self.desk.dnd {
            desk.push("Do Not Disturb on".into());
        }
        if !desk.is_empty() {
            out.push(format!("- desk: {}", desk.join("; ")));
        }
        if let Some(t) = self.remote_seen {
            out.push(format!("- phone: used Jatayu {}", ago(t)));
        }
        if let Some(t) = self.chat_seen {
            out.push(format!("- chat: wrote {}", ago(t)));
        }
        if self.voice_open {
            out.push("- voice: a session is open".into());
        }

        // The calendar.
        if let Some(e) = &self.in_event {
            out.push(format!("- in an event: {}", event(e)));
        }
        if let Some(e) = &self.next_event {
            out.push(format!("- next event: {}", event(e)));
        }
        if !self.gaps.is_empty() {
            let gaps: Vec<String> = self
                .gaps
                .iter()
                .map(|g| format!("{}, {} min", span(g.start, g.end), g.minutes))
                .collect();
            out.push(format!("- free today: {}", gaps.join("; ")));
        }

        // Their day.
        if let Some(day) = &self.today {
            out.push(format!("- first sign today: {}", hm(day.first)));
        }
        if let Some(u) = &self.usual {
            out.push(format!(
                "- usually first seen {} and last {} on this weekday (from {} days)",
                u.first.strftime("%H:%M"),
                u.last.strftime("%H:%M"),
                u.days
            ));
        }
        if self.quiet_now {
            out.push("- quiet hours: yes, now".into());
        }
        out.push(format!(
            "- calls allowed now: {}",
            if self.calls_allowed_now { "yes" } else { "no" }
        ));
        if self.paused {
            out.push("- paused: today is in a pause; leave them be".into());
        }

        // What the coach has done today.
        let done = |b: bool| if b { "done" } else { "not yet" };
        out.push(format!(
            "- today's conversations: first {}, closing {}",
            done(self.floor.start),
            done(self.floor.end)
        ));
        out.push(format!(
            "- contacts today: {}, answered {}",
            self.contacts_today, self.answered_today
        ));
        if let Some(c) = &self.last_contact {
            let text: String = c.text.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = if text.chars().count() > 80 {
                format!("{}\u{2026}", text.chars().take(80).collect::<String>().trim_end())
            } else {
                text
            };
            out.push(format!(
                "- last contact: {}, {}, {}: {text}",
                hm(c.at),
                channel_word(c.channel),
                outcome_word(c.outcome)
            ));
        }
        if !self.rates.is_empty() {
            let rates: Vec<String> = self
                .rates
                .iter()
                .map(|r| format!("{} {} of {}", channel_word(r.channel), r.answered, r.sent))
                .collect();
            out.push(format!("- answered lately: {}", rates.join(", ")));
        }
        out.push(format!(
            "- budget left today: {} contacts, {} quick looks, {} deep passes",
            self.budget.contacts_left, self.budget.checks_left, self.budget.deep_left
        ));
        out.join("\n")
    }
}

fn channel_word(channel: Channel) -> &'static str {
    match channel {
        Channel::Desktop => "desktop",
        Channel::Phone => "phone",
        Channel::Voice => "voice",
        Channel::Call => "call",
        Channel::Silent => "silent",
    }
}

fn outcome_word(outcome: ContactOutcome) -> &'static str {
    match outcome {
        ContactOutcome::Held => "held",
        ContactOutcome::Sent => "no answer yet",
        ContactOutcome::Answered => "answered",
        ContactOutcome::Ignored => "ignored",
        ContactOutcome::Failed => "failed to send",
    }
}

/// What woke the coach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Woke {
    /// The time it chose came.
    Asked { reason: String },
    /// A meeting with other people just ended.
    MeetingEnded { title: String },
    /// The owner is back at the computer after a while away.
    Back { idle_minutes: u32 },
    /// The first sign of the owner today.
    FirstActivity,
    /// The owner answered a contact.
    Answered { contact: String, answer: String },
    /// One of the day's two conversations is still owed.
    FloorDue { floor: Floor },
    /// The owner has been quiet a long while.
    Quiet { hours: u32 },
}

impl Woke {
    /// One sentence for a prompt.
    pub fn describe(&self) -> String {
        match self {
            Woke::Asked { reason } => format!("The time you chose came: {reason}"),
            Woke::MeetingEnded { title } => format!("A meeting just ended: {title}"),
            Woke::Back { idle_minutes } => {
                format!("They are back at the computer after {idle_minutes} minutes away")
            }
            Woke::FirstActivity => "The first sign of them today".into(),
            Woke::Answered { answer, .. } => format!("They answered you: {answer}"),
            Woke::FloorDue { floor: Floor::Start } => {
                "Today's first conversation has not happened yet".into()
            }
            Woke::FloorDue { floor: Floor::End } => {
                "Today's closing conversation has not happened yet".into()
            }
            Woke::Quiet { hours } => format!("Nothing from them for {hours} hours"),
        }
    }
}

// ---- what a quick look decides ----------------------------------------------

/// What to do about this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    /// Nothing now.
    Nothing,
    /// Send the contact the look wrote.
    Contact,
    /// Wake the large model to think it through.
    Think,
}

/// A contact the coach wants to make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactRequest {
    /// Where; `None` lets the situation decide.
    #[serde(default)]
    pub channel: Option<Channel>,
    pub text: String,
    #[serde(default)]
    pub spoken: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    pub why_now: String,
    #[serde(default)]
    pub expects_reply: bool,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub floor: Option<Floor>,
}

impl ContactRequest {
    /// Text present and within [`MAX_CONTACT_CHARS`], a why within
    /// [`MAX_WHY_CHARS`], at most [`MAX_CHOICES`] short choices.
    pub fn validate(&self) -> Result<()> {
        let text = self.text.trim().chars().count();
        if text == 0 {
            return Err(Error::Invalid("a contact needs something to say".into()));
        }
        if text > MAX_CONTACT_CHARS {
            return Err(Error::Invalid(format!(
                "a contact can be at most {MAX_CONTACT_CHARS} characters; this one is {text}"
            )));
        }
        let why = self.why_now.trim().chars().count();
        if why == 0 {
            return Err(Error::Invalid("a contact needs a reason for now".into()));
        }
        if why > MAX_WHY_CHARS {
            return Err(Error::Invalid(format!(
                "the reason for now can be at most {MAX_WHY_CHARS} characters; this one is {why}"
            )));
        }
        if self.choices.len() > MAX_CHOICES {
            return Err(Error::Invalid(format!("at most {MAX_CHOICES} answers to pick from")));
        }
        for choice in &self.choices {
            let n = choice.trim().chars().count();
            if n == 0 || n > MAX_CHOICE_CHARS {
                return Err(Error::Invalid(format!(
                    "each answer to pick must be 1 to {MAX_CHOICE_CHARS} characters"
                )));
            }
        }
        Ok(())
    }
}

/// A quick look's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckVerdict {
    pub act: Act,
    #[serde(default)]
    pub contact: Option<ContactRequest>,
    /// When to look again, in minutes from now.
    #[serde(default)]
    pub next_wake_minutes: Option<u32>,
    /// Why, in a sentence: kept with the next wake.
    #[serde(default)]
    pub reason: String,
}

/// The JSON schema a quick look answers in -- the `submit` tool's parameters.
pub fn check_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "act": { "type": "string", "enum": ["nothing", "contact", "think"] },
            "contact": {
                "type": "object",
                "properties": {
                    "channel": {
                        "type": "string",
                        "enum": ["desktop", "phone", "voice", "call", "silent"]
                    },
                    "text": { "type": "string" },
                    "spoken": { "type": "string" },
                    "choices": { "type": "array", "items": { "type": "string" } },
                    "whyNow": { "type": "string" },
                    "expectsReply": { "type": "boolean" },
                    "about": { "type": "string" },
                    "floor": { "type": "string", "enum": ["start", "end"] }
                },
                "required": ["text", "whyNow"]
            },
            "nextWakeMinutes": { "type": "integer", "minimum": 5, "maximum": 1440 },
            "reason": { "type": "string" }
        },
        "required": ["act", "reason"]
    })
}

// ---- what the interface draws -----------------------------------------------

/// The picture note, as the interface shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PictureView {
    pub note_id: NoteId,
    pub title: String,
    /// The note's body as Markdown.
    pub markdown: String,
    pub updated_at: Timestamp,
}

/// Everything Settings → Coach draws, in one read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoachView {
    pub settings: CoachSettings,
    /// The three priorities as said.
    pub stated: StatedPriorities,
    /// The three as they read today.
    pub priorities: CurrentPriorities,
    pub pauses: Vec<Pause>,
    pub picture: Option<PictureView>,
    /// Today's and yesterday's contacts, newest first.
    pub contacts: Vec<Contact>,
    pub next_wake: Option<NextWake>,
    /// The last fourteen days' first and last sign of the person, newest
    /// first.
    pub days: Vec<DayBounds>,
    /// Their usual day, for today's weekday.
    pub usual: Option<Usual>,
    pub situation: Situation,
    /// The coach's routine, once it has been switched on.
    pub routine_id: Option<crate::RoutineId>,
    /// Today's conversation, when there is one.
    pub thread: Option<ConversationId>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::TimeZone;

    fn la() -> TimeZone {
        TimeZone::get("America/Los_Angeles").unwrap()
    }

    /// A local LA time on `d` as an instant.
    fn at(d: Date, h: i8, m: i8) -> Timestamp {
        d.at(h, m, 0, 0).to_zoned(la()).unwrap().timestamp()
    }

    fn contact(id: &str, ts: Timestamp, channel: Channel, outcome: ContactOutcome) -> Contact {
        Contact {
            id: id.into(),
            at: ts,
            channel,
            text: "hello".into(),
            spoken: None,
            choices: vec![],
            why_now: "because".into(),
            about: None,
            floor: None,
            expects_reply: true,
            outcome,
            answer: None,
            settled_at: None,
        }
    }

    #[test]
    fn settle_sets_the_outcome_once_and_never_over_an_answer_or_a_held_one() {
        let d = date(2026, 11, 27);
        let mut book = CoachBook::default();
        book.record_contact(contact("a", at(d, 9, 0), Channel::Phone, ContactOutcome::Sent));
        book.record_contact(contact("h", at(d, 9, 5), Channel::Desktop, ContactOutcome::Held));
        let now = at(d, 10, 0);
        assert!(!book.settle("nope", ContactOutcome::Ignored, None, now));
        assert!(!book.settle("h", ContactOutcome::Answered, None, now));
        assert!(book.settle("a", ContactOutcome::Answered, Some("yes".into()), now));
        assert_eq!(book.contacts[0].answer.as_deref(), Some("yes"));
        assert_eq!(book.contacts[0].settled_at, Some(now));
        assert!(!book.settle("a", ContactOutcome::Ignored, None, now), "an answer stands");
        assert_eq!(book.contacts[0].outcome, ContactOutcome::Answered);
    }

    #[test]
    fn saw_moves_forward_only_and_widens_the_local_day() {
        let d = date(2026, 11, 27);
        let mut book = CoachBook::default();
        book.saw(Place::Desk, at(d, 10, 0), &la());
        book.saw(Place::Desk, at(d, 8, 30), &la());
        book.saw(Place::Chat, at(d, 21, 0), &la());
        assert_eq!(book.last_seen.desk, Some(at(d, 10, 0)));
        assert_eq!(book.last_seen.chat, Some(at(d, 21, 0)));
        let day = book.day(d).unwrap();
        assert_eq!((day.first, day.last), (at(d, 8, 30), at(d, 21, 0)));
        assert_eq!(book.days.len(), 1);
        // 23:30 Pacific on the 27th is already the 28th in UTC: still the 27th.
        book.saw(Place::App, at(d, 23, 30), &la());
        assert_eq!(book.days.len(), 1);
    }

    #[test]
    fn days_stay_sorted_and_capped_dropping_the_oldest() {
        let mut book = CoachBook::default();
        let start = date(2026, 1, 1);
        for i in (0..(MAX_DAYS_KEPT as i64 + 10)).rev() {
            let d = start.checked_add(jiff::Span::new().days(i)).unwrap();
            book.saw(Place::Desk, at(d, 9, 0), &la());
        }
        assert_eq!(book.days.len(), MAX_DAYS_KEPT);
        assert!(book.days.windows(2).all(|w| w[0].date < w[1].date));
        assert_eq!(book.days[0].date, start.checked_add(jiff::Span::new().days(10)).unwrap());
    }

    #[test]
    fn floors_count_unless_failed_and_contacts_are_by_local_day() {
        let d = date(2026, 11, 27);
        let mut book = CoachBook::default();
        let mut start = contact("s", at(d, 8, 0), Channel::Desktop, ContactOutcome::Failed);
        start.floor = Some(Floor::Start);
        let mut end = contact("e", at(d, 22, 0), Channel::Phone, ContactOutcome::Held);
        end.floor = Some(Floor::End);
        let other =
            contact("o", at(date(2026, 11, 28), 8, 0), Channel::Phone, ContactOutcome::Sent);
        book.record_contact(end);
        book.record_contact(start);
        book.record_contact(other);
        assert_eq!(book.floor_status(d, &la()), FloorStatus { start: false, end: true });
        let ids: Vec<&str> = book.contacts_on(d, &la()).iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["s", "e"], "oldest first");
        book.contacts[1].outcome = ContactOutcome::Sent;
        assert!(book.floor_status(d, &la()).start);
    }

    #[test]
    fn priorities_set_trims_clears_and_refuses_long() {
        let today = date(2026, 11, 28);
        let ts = at(today, 9, 0);
        let mut p = StatedPriorities::default();
        p.set(Horizon::Week, "  Ship it  ", today, ts).unwrap();
        assert_eq!(p.week.as_ref().unwrap().text, "Ship it");
        assert_eq!(p.week.as_ref().unwrap().set_on, today);
        p.set(Horizon::Week, "   ", today, ts).unwrap();
        assert!(p.week.is_none());
        let long = "x".repeat(MAX_PRIORITY_CHARS + 1);
        assert!(matches!(p.set(Horizon::Day, &long, today, ts), Err(Error::Invalid(_))));
        p.set(Horizon::Day, &"é".repeat(MAX_PRIORITY_CHARS), today, ts).unwrap();
    }

    #[test]
    fn priorities_are_fresh_for_the_same_month_week_or_day() {
        // 2026-11-28 is a Saturday.
        let today = date(2026, 11, 28);
        let ts = at(today, 9, 0);
        let mut p = StatedPriorities::default();
        p.set(Horizon::Month, "m", date(2026, 11, 2), ts).unwrap();
        p.set(Horizon::Week, "w", date(2026, 11, 22), ts).unwrap(); // Sunday
        p.set(Horizon::Day, "d", date(2026, 11, 27), ts).unwrap();
        let sun = p.current(today, Weekday::Sunday);
        assert!(sun.month.as_ref().unwrap().fresh);
        assert!(sun.week.as_ref().unwrap().fresh, "Sunday 22nd starts that week");
        assert!(!sun.day.as_ref().unwrap().fresh);
        let mon = p.current(today, Weekday::Monday);
        assert!(!mon.week.as_ref().unwrap().fresh, "Sunday 22nd is the week before");
        let next_month = p.current(date(2026, 12, 1), Weekday::Monday);
        assert!(!next_month.month.as_ref().unwrap().fresh);
        let year_on = p.current(date(2027, 11, 5), Weekday::Monday);
        assert!(!year_on.month.as_ref().unwrap().fresh, "same month, another year");
        assert_eq!(StatedPriorities::default().current(today, Weekday::Monday), Default::default());
    }

    #[test]
    fn pauses_validate() {
        let ok = Pause { from: date(2026, 12, 1), to: date(2026, 12, 1), why: "sick".into() };
        assert!(ok.validate().is_ok());
        let backwards =
            Pause { from: date(2026, 12, 2), to: date(2026, 12, 1), why: String::new() };
        assert!(backwards.validate().is_err());
        let to = date(2026, 12, 1)
            .checked_add(jiff::Span::new().days(i64::from(MAX_PAUSE_DAYS)))
            .unwrap();
        let long = Pause { from: date(2026, 12, 1), to, why: String::new() };
        assert!(long.validate().is_err(), "121 days");
        let to = date(2026, 12, 1)
            .checked_add(jiff::Span::new().days(i64::from(MAX_PAUSE_DAYS) - 1))
            .unwrap();
        assert!(Pause { to, ..long.clone() }.validate().is_ok(), "exactly 120 days");
        let wordy = Pause { why: "x".repeat(MAX_PAUSE_WHY_CHARS + 1), ..ok.clone() };
        assert!(wordy.validate().is_err());
        assert!(validate_pauses(&vec![ok.clone(); MAX_PAUSES]).is_ok());
        assert!(validate_pauses(&vec![ok.clone(); MAX_PAUSES + 1]).is_err());
        assert!(validate_pauses(&[ok, backwards]).is_err());
    }

    fn day(d: Date, first: (i8, i8), last: (i8, i8)) -> DayBounds {
        // A last sign before 04:00 belongs to the evening before.
        let last_date =
            if last.0 < 4 { d.checked_add(jiff::Span::new().days(1)).unwrap() } else { d };
        DayBounds { date: d, first: at(d, first.0, first.1), last: at(last_date, last.0, last.1) }
    }

    #[test]
    fn usual_is_the_median_of_the_same_weekday() {
        // Fridays in November 2026: 6, 13, 20, 27.
        let days = vec![
            day(date(2026, 11, 6), (8, 0), (22, 0)),
            day(date(2026, 11, 13), (9, 0), (23, 0)),
            day(date(2026, 11, 20), (10, 0), (21, 0)),
            day(date(2026, 11, 21), (13, 0), (14, 0)), // a Saturday: not counted
        ];
        let u = usual_bounds(&days, Weekday::Friday, &la()).unwrap();
        assert_eq!(u.first, Time::new(9, 0, 0, 0).unwrap());
        assert_eq!(u.last, Time::new(22, 0, 0, 0).unwrap());
        assert_eq!(u.days, 3);
    }

    #[test]
    fn usual_treats_a_night_owls_last_as_the_evening() {
        let days = vec![
            day(date(2026, 11, 6), (9, 0), (23, 30)),
            day(date(2026, 11, 13), (9, 0), (0, 40)),
            day(date(2026, 11, 20), (9, 0), (23, 50)),
        ];
        assert_eq!(days[1].last.to_zoned(la()).date(), date(2026, 11, 14));
        let u = usual_bounds(&days, Weekday::Friday, &la()).unwrap();
        assert_eq!(u.last, Time::new(23, 50, 0, 0).unwrap());
        let late = vec![
            day(date(2026, 11, 6), (9, 0), (0, 40)),
            day(date(2026, 11, 13), (9, 0), (0, 20)),
            day(date(2026, 11, 20), (9, 0), (23, 50)),
        ];
        let u = usual_bounds(&late, Weekday::Friday, &la()).unwrap();
        assert_eq!(u.last, Time::new(0, 20, 0, 0).unwrap());
    }

    #[test]
    fn usual_falls_back_to_recent_days_or_nothing() {
        let mut days: Vec<DayBounds> =
            (1..=5).map(|i| day(date(2026, 11, 20 + i), (8 + i, 0), (20, 0))).collect();
        // Five days, no weekday with three: the 28-day fallback.
        let u = usual_bounds(&days, Weekday::Monday, &la()).unwrap();
        assert_eq!(u.days, 5);
        assert_eq!(u.first, Time::new(11, 0, 0, 0).unwrap());
        days.pop();
        assert_eq!(usual_bounds(&days, Weekday::Monday, &la()), None, "only four days");
        assert_eq!(usual_bounds(&[], Weekday::Monday, &la()), None);
        // Old days outside 28 days of the newest do not count.
        let mut old = vec![day(date(2026, 8, 3), (9, 0), (20, 0)); 3];
        old.push(day(date(2026, 11, 27), (9, 0), (20, 0)));
        assert_eq!(usual_bounds(&old, Weekday::Tuesday, &la()), None);
    }

    #[test]
    fn reply_rates_count_per_channel_since_the_cutoff() {
        let d = date(2026, 11, 27);
        let since = at(d, 0, 0);
        let c = |id: &str, h: i8, ch: Channel, o: ContactOutcome| contact(id, at(d, h, 0), ch, o);
        let contacts = vec![
            contact("old", at(date(2026, 11, 1), 9, 0), Channel::Phone, ContactOutcome::Answered),
            c("1", 9, Channel::Phone, ContactOutcome::Answered),
            c("2", 10, Channel::Phone, ContactOutcome::Ignored),
            c("3", 11, Channel::Desktop, ContactOutcome::Sent),
            c("4", 12, Channel::Desktop, ContactOutcome::Held),
            c("5", 13, Channel::Silent, ContactOutcome::Sent),
            c("6", 14, Channel::Call, ContactOutcome::Failed),
        ];
        assert_eq!(
            reply_rates(&contacts, since),
            vec![
                ChannelRate { channel: Channel::Desktop, sent: 1, answered: 0 },
                ChannelRate { channel: Channel::Phone, sent: 2, answered: 1 },
            ]
        );
        assert!(reply_rates(&[], since).is_empty());
    }

    fn request() -> ContactRequest {
        ContactRequest {
            channel: None,
            text: "Ready to plan the day?".into(),
            spoken: None,
            choices: vec!["Yes".into(), "Later".into()],
            why_now: "first sign today".into(),
            expects_reply: true,
            about: None,
            floor: Some(Floor::Start),
        }
    }

    #[test]
    fn contact_requests_are_checked() {
        assert!(request().validate().is_ok());
        assert!(ContactRequest { text: "  ".into(), ..request() }.validate().is_err());
        assert!(
            ContactRequest { text: "x".repeat(MAX_CONTACT_CHARS + 1), ..request() }
                .validate()
                .is_err()
        );
        assert!(ContactRequest { why_now: " ".into(), ..request() }.validate().is_err());
        assert!(
            ContactRequest { why_now: "x".repeat(MAX_WHY_CHARS + 1), ..request() }
                .validate()
                .is_err()
        );
        let many = vec!["a".to_string(); MAX_CHOICES + 1];
        assert!(ContactRequest { choices: many, ..request() }.validate().is_err());
        assert!(ContactRequest { choices: vec!["".into()], ..request() }.validate().is_err());
        let wide = vec!["x".repeat(MAX_CHOICE_CHARS + 1)];
        assert!(ContactRequest { choices: wide, ..request() }.validate().is_err());
    }

    #[test]
    fn the_situation_reads_as_short_lines_in_the_owners_zone() {
        let d = date(2026, 11, 28);
        let now = at(d, 11, 32);
        let mut last = contact("l", at(d, 9, 5), Channel::Phone, ContactOutcome::Answered);
        last.text = "x".repeat(200);
        let s = Situation {
            at: Some(now),
            local: "Saturday 28 November, 11:32".into(),
            desk: DeskSeen {
                idle_minutes: Some(7),
                app: Some("Firefox".into()),
                dnd: true,
                ..Default::default()
            },
            remote_seen: Some(at(d, 11, 20)),
            voice_open: true,
            in_event: Some(EventLine {
                title: "Standup".into(),
                start: at(d, 11, 15),
                end: at(d, 11, 45),
                attendees: 3,
            }),
            next_event: Some(EventLine {
                title: "Lunch".into(),
                start: at(d, 12, 30),
                end: at(d, 13, 15),
                attendees: 0,
            }),
            gaps: vec![Gap { start: at(d, 11, 45), end: at(d, 12, 30), minutes: 45 }],
            today: Some(DayBounds { date: d, first: at(d, 7, 55), last: now }),
            usual: Some(Usual {
                first: Time::new(8, 0, 0, 0).unwrap(),
                last: Time::new(22, 30, 0, 0).unwrap(),
                days: 6,
            }),
            floor: FloorStatus { start: true, end: false },
            contacts_today: 2,
            answered_today: 1,
            last_contact: Some(last),
            rates: vec![ChannelRate { channel: Channel::Desktop, sent: 9, answered: 7 }],
            budget: Budget { checks_left: 40, deep_left: 2, contacts_left: 5 },
            ..Default::default()
        };
        let md = s.to_markdown(&la());
        assert!(md.lines().all(|l| l.starts_with("- ")), "{md}");
        for want in [
            "- now: Saturday 28 November, 11:32",
            "idle 7 min",
            "Firefox in front",
            "Do Not Disturb on",
            "- phone: used Jatayu 12 min ago",
            "- voice: a session is open",
            "Standup, 11:15\u{2013}11:45, with 3 other people",
            "- next event: Lunch, 12:30\u{2013}13:15\n",
            "- free today: 11:45\u{2013}12:30, 45 min",
            "- first sign today: 07:55",
            "usually first seen 08:00 and last 22:30",
            "- calls allowed now: no",
            "first done, closing not yet",
            "- contacts today: 2, answered 1",
            "- last contact: 09:05, phone, answered: xxxx",
            "desktop 7 of 9",
            "5 contacts, 40 quick looks, 2 deep passes",
        ] {
            assert!(md.contains(want), "missing {want:?} in\n{md}");
        }
        let contact_line = md.lines().find(|l| l.starts_with("- last contact")).unwrap();
        assert!(contact_line.ends_with('\u{2026}'));
        assert!(!md.contains("chat:") && !md.contains("paused") && !md.contains("quiet hours"));
    }

    #[test]
    fn a_blank_situation_omits_what_it_has_nothing_to_say_about() {
        let md = Situation::default().to_markdown(&la());
        assert!(!md.contains("desk:") && !md.contains("event") && !md.contains("last contact"));
        assert!(md.contains("calls allowed now: no"));
        let paused = Situation { paused: true, quiet_now: true, ..Default::default() };
        let md = paused.to_markdown(&la());
        assert!(md.contains("paused") && md.contains("quiet hours: yes"));
    }

    #[test]
    fn the_owners_day_turns_over_at_four() {
        let tz = la();
        let ts = |d: Date, h: i8, m: i8| tz.to_timestamp(d.at(h, m, 0, 0)).unwrap();
        let fri = date(2026, 11, 27);
        let sat = date(2026, 11, 28);
        // Half past midnight is still Friday's; ten past four is Saturday's.
        assert_eq!(owner_day(ts(sat, 0, 30), &tz), fri);
        assert_eq!(owner_day(ts(sat, 3, 59), &tz), fri);
        assert_eq!(owner_day(ts(sat, 4, 10), &tz), sat);
        // A usual last sign of 00:20 on Friday comes on Saturday's date.
        assert_eq!(on_owner_day(fri, Time::new(0, 20, 0, 0).unwrap(), &tz), Some(ts(sat, 0, 20)));
        assert_eq!(on_owner_day(fri, Time::new(22, 0, 0, 0).unwrap(), &tz), Some(ts(fri, 22, 0)));
        // A sighting at 00:30 widens Friday's bounds, not Saturday's.
        let mut book = CoachBook::default();
        book.saw(Place::Desk, ts(fri, 9, 0), &tz);
        book.saw(Place::Desk, ts(sat, 0, 30), &tz);
        assert_eq!(book.days.len(), 1);
        assert_eq!(book.day(fri).unwrap().last, ts(sat, 0, 30));
    }
}
