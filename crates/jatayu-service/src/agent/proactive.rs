//! The assistant's loop: the assistant as part of the owner's life.
//!
//! Code gives the assistant a body; the model makes every judgement. This
//! module is the body's moving parts -- see `docs/plans/behaviour-change.md`
//! and `jatayu_core::agent::proactive` for the records:
//!
//! - [`tick`], called by the scheduler every minute: notices what happened
//!   (a wake the assistant chose came due, a meeting ended, the owner came back,
//!   the first sign of them today, an answer, a daily conversation still
//!   owed, a long silence) and, when something did, takes a quick look on a
//!   small model ([`check`]): nothing, a contact it can send as written, or
//!   a daytime run of the nightly dream on the large model, queued with what
//!   woke it as its subject.
//! - [`situation`] -- what the assistant can sense right now.
//! - [`contact`] -- reaching the owner where the assistant chose, and hearing
//!   what came of it; an answer at the desk runs a turn in the day's thread.
//! - [`digest`] -- what the nightly dream and a daytime run of it read of
//!   the person's life.
//!
//! Presence comes from three places: the vault (screen time, conversations),
//! [`Presence`] -- the desktop's own live sense, handed over by the app --
//! and [`Service::saw_owner`], stamped wherever the owner is seen (the
//! window's activity pings, a turn they start, a chat message, a request
//! from another device).

pub mod check;
pub mod contact;
pub mod digest;
pub mod situation;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};

use jatayu_core::agent::proactive::{
    Act, AssistantBook, Channel, CheckVerdict, ContactOutcome, EventLine, Floor,
    MAX_WAKE_REASON_CHARS, NextWake, Place, Situation, Woke,
};
use jatayu_core::{RoutineRun, RunQuery, Vault};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use crate::events::{Change, Kind, Op};
use crate::service::{Service, blocking};

/// The desktop as it is right now, from the app: what the vault's
/// thirty-second screen-time spans cannot say yet. Serde for the wire: a paired
/// desktop reports it over `/v1/desk`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeskNow {
    /// This application's main window is visible and focused.
    pub window_focused: bool,
    /// Seconds since the last input at this computer, when the desktop can
    /// tell.
    pub idle_seconds: Option<u64>,
    pub locked: bool,
    /// The application in front, when screen time can tell.
    pub app: Option<String>,
    /// Another application holds the microphone (a call, a meeting).
    pub mic_in_use: bool,
    /// The desktop's Do Not Disturb is on.
    pub dnd: bool,
}

/// The desktop's live sense, handed over by the app as it starts. `None` in
/// a server, the command line, or a test that did not set one.
pub trait Presence: Send + Sync {
    /// The desktop now. Quick: called on every tick and every situation.
    fn desk(&self) -> DeskNow;
}

/// What the loop keeps between ticks, in memory.
#[derive(Default)]
pub struct ProactiveRuntime {
    pub(crate) presence: RwLock<Option<Arc<dyn Presence>>>,
    /// Where the owner was last seen, stamped as it happens and folded into
    /// the book on the next tick.
    pub(crate) seen: Mutex<Vec<(Place, Timestamp)>>,
    /// What the last tick saw, to notice changes against.
    pub(crate) last: Mutex<TickMemory>,
    /// A look or a contact turn is under way.
    pub(crate) busy: std::sync::atomic::AtomicBool,
}

/// What the last tick saw.
#[derive(Debug, Clone, Default)]
pub struct TickMemory {
    pub at: Option<Timestamp>,
    /// The last moment the desktop was seen active.
    pub desk_active_at: Option<Timestamp>,
    /// Events already noticed as ended, by their end and title.
    pub ended: Vec<(Timestamp, String)>,
    /// The last quick look, to keep them apart.
    pub last_check: Option<Timestamp>,
    /// Contacts already reported answered.
    pub answered: Vec<String>,
    /// When a conversation still owed last woke the assistant, to leave half an
    /// hour between those.
    pub floor_woke: Option<Timestamp>,
    /// The day the long silence last woke the assistant: once a day.
    pub quiet_woke: Option<jiff::civil::Date>,
}

impl Service {
    /// Hand over the desktop's live sense. The app's, once, as it starts.
    pub fn set_presence(&self, presence: Arc<dyn Presence>) {
        *self.proactive.presence.write().unwrap_or_else(|e| e.into_inner()) = Some(presence);
    }

    /// The desktop's live sense: this computer's when the app handed one
    /// over, else the paired desktop the person used last (a server holds no
    /// desktop of its own, but the person may be sitting at one that lent its
    /// sense over `/v1/desk`). `None` when neither exists.
    pub fn presence(&self) -> Option<Arc<dyn Presence>> {
        self.local_presence().or_else(|| self.desk_hub.presence_any())
    }

    /// Only this computer's own live sense, as [`Service::set_presence`] set it.
    pub fn local_presence(&self) -> Option<Arc<dyn Presence>> {
        self.proactive.presence.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The owner was seen in `place` just now: the assistant folds it into each
    /// day's first and last sign of them, and into where they were last seen.
    /// Cheap; call it wherever the owner shows themselves.
    pub fn saw_owner(&self, place: Place) {
        let now = self.now();
        let mut seen = self.proactive.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(last) = seen.iter_mut().find(|(p, _)| *p == place) {
            last.1 = now;
        } else {
            seen.push((place, now));
        }
    }
}

/// How soon after the last quick look another may be taken, when what woke
/// the assistant is not a time it chose or an answer.
const LOOKS_APART_MINUTES: i64 = 10;
/// How long a meeting that just ended stays news.
const ENDED_MINUTES: i64 = 3;
/// How long the first sign of the day stays news.
const FIRST_SIGN_MINUTES: i64 = 3;
/// Away from the desk this long, and back, is worth a look.
const BACK_AFTER_MINUTES: i64 = 45;
/// A conversation still owed wakes the assistant at most this often.
const FLOOR_AGAIN_MINUTES: i64 = 30;
/// An answer this recent is news.
const ANSWER_NEWS_MINUTES: i64 = 30;
/// Nothing seen of the owner anywhere for this long wakes the assistant, once a
/// day.
const QUIET_AFTER_HOURS: i64 = 24;
/// When a look that failed tries again, in minutes.
const RETRY_MINUTES: i64 = 15;
/// Answers remembered as reported.
const ANSWERS_REMEMBERED: usize = 100;
/// Events remembered as ended.
const ENDED_REMEMBERED: usize = 50;

/// One minute's look at whether anything happened that the assistant should
/// think about. Called by the scheduler after its routines; returns at once
/// when the assistant is off, the vault is closed, or a look is already under
/// way. A look itself runs beside the tick.
pub async fn tick(service: &Arc<Service>) {
    let Some(vault) = service.get() else { return };
    if !vault.is_unlocked() || !vault.is_writable() {
        return;
    }
    let settings = {
        let vault = vault.clone();
        match blocking(move || Ok(vault.agent_settings().ok())).await {
            Ok(Some(settings)) => settings,
            _ => return,
        }
    };
    // Proactive while the assistant is on and dreams: the nightly dream is
    // what plans the day this loop keeps to.
    if !settings.enabled || !settings.dreaming {
        return;
    }
    let tz = settings.zone();
    let now = service.now();

    // What the owner did since the last minute, into the book; then what
    // came of the contacts waiting on an answer; then the picture as it is.
    let seen: Vec<(Place, Timestamp)> =
        std::mem::take(&mut *service.proactive.seen.lock().unwrap_or_else(|e| e.into_inner()));
    let looked = {
        let (service, vault, settings, tz) =
            (service.clone(), vault.clone(), settings.clone(), tz.clone());
        let seen = seen.clone();
        blocking(move || Ok(observe(&service, &vault, &settings, &tz, now, seen))).await
    };
    let Ok(Some(observed)) = looked else {
        // Not written: put it back for the next minute.
        let mut again = service.proactive.seen.lock().unwrap_or_else(|e| e.into_inner());
        for (place, at) in seen {
            if !again.iter().any(|(p, _)| *p == place) {
                again.push((place, at));
            }
        }
        return;
    };
    // Where the owner was seen is not announced: nothing a window draws
    // changes by the minute with it, and a change event would have every
    // window drawing the assistant's day read it again every minute.
    let Observed { book, situation, events } = observed;

    // What to do about it: nothing, mostly.
    let woke = {
        let mut memory = service.proactive.last.lock().unwrap_or_else(|e| e.into_inner());
        let woke = if service.proactive.busy.load(Ordering::SeqCst) {
            None
        } else {
            detect(&book, &situation, &events, &memory, now, &tz)
        };
        remember(&mut memory, &woke, &book, &situation, &events, now, &tz);
        woke
    };
    let Some(woke) = woke else { return };
    tracing::info!(woke = %woke.describe(), "the assistant was woken");
    start_look(service, &vault, woke);
}

/// How far a place's last-seen must move before the book is written again.
/// The owner is seen every few seconds while they work; the assistant reasons in
/// minutes, and a sealed write of the whole book every minute would be
/// writing for its own sake.
const SEEN_GRAIN_MINUTES: i64 = 5;

/// The sightings worth writing: a place seen for the first time, seen
/// [`SEEN_GRAIN_MINUTES`] or more after the book last has it, or seen on a
/// day the book has no bounds for yet.
fn worth_writing(
    book: &AssistantBook,
    seen: &[(Place, Timestamp)],
    tz: &TimeZone,
) -> Vec<(Place, Timestamp)> {
    let grain = jiff::SignedDuration::from_mins(SEEN_GRAIN_MINUTES);
    seen.iter()
        .copied()
        .filter(|(place, at)| {
            let last = match place {
                Place::Desk => book.last_seen.desk,
                Place::App => book.last_seen.app,
                Place::Chat => book.last_seen.chat,
                Place::Remote => book.last_seen.remote,
                Place::Voice => book.last_seen.voice,
            };
            let new_day = book.day(jatayu_core::agent::proactive::owner_day(*at, tz)).is_none();
            new_day || last.is_none_or(|last| *at >= last + grain)
        })
        .collect()
}

/// What the tick read.
struct Observed {
    book: AssistantBook,
    situation: Situation,
    events: Vec<EventLine>,
}

/// The vault half of a tick: write what was seen (one write, only when there
/// is something), settle replies, read the book and the situation. `None`
/// when the book could not be read or written.
fn observe(
    service: &Arc<Service>,
    vault: &Vault,
    settings: &jatayu_core::AgentSettings,
    tz: &TimeZone,
    now: Timestamp,
    mut seen: Vec<(Place, Timestamp)>,
) -> Option<Observed> {
    let today = now.to_zoned(tz.clone()).date();
    // The desk: the live sense when there is one, else the last screen-time
    // run -- but only what is newer than the book already holds.
    let stored = vault.assistant_book().ok()?;
    let kept = stored.last_seen.desk;
    let live = service
        .presence()
        .map(|p| p.desk())
        .and_then(|d| d.idle_seconds.filter(|_| !d.locked))
        .filter(|idle| (*idle as i64) < situation::ACTIVE_SECONDS)
        .map(|_| now);
    let desk_at = live.or_else(|| {
        situation::screen_last_end(vault, settings, today).filter(|t| kept.is_none_or(|k| *t > k))
    });
    if let Some(at) = desk_at
        && !seen.iter().any(|(p, _)| *p == Place::Desk)
    {
        seen.push((Place::Desk, at));
    }
    let seen = worth_writing(&stored, &seen, tz);
    if !seen.is_empty() {
        vault
            .update_assistant_book(|book| {
                for (place, at) in &seen {
                    book.saw(*place, *at, tz);
                }
                Ok(())
            })
            .map_err(|e| tracing::warn!(error = %e, "could not note where the owner was seen"))
            .ok()?;
    }
    contact::settle_replies(service, vault);
    let book = vault.assistant_book().ok()?;
    let situation = situation::situation(service, vault, &book);
    let events = situation::events_on(vault, today).into_iter().map(|(line, _)| line).collect();
    Some(Observed { book, situation, events })
}

/// What the tick leaves in memory for the next one.
fn remember(
    memory: &mut TickMemory,
    woke: &Option<Woke>,
    book: &AssistantBook,
    situation: &Situation,
    events: &[EventLine],
    now: Timestamp,
    tz: &TimeZone,
) {
    memory.at = Some(now);
    if situation.desk.active_now {
        memory.desk_active_at = Some(now);
    }
    // Only the answer this tick actually woke for counts as heard: one that
    // came while a look was running, or in a minute something else woke the
    // assistant, is still news on the next tick (within ANSWER_NEWS_MINUTES).
    // The desk flow marks its own answers as it hears them.
    if let Some(Woke::Answered { contact, .. }) = woke
        && !memory.answered.contains(contact)
    {
        memory.answered.push(contact.clone());
    }
    let _ = book;
    let over = memory.answered.len().saturating_sub(ANSWERS_REMEMBERED);
    memory.answered.drain(..over);
    match woke {
        Some(Woke::MeetingEnded { .. }) => {
            for e in just_ended(events, now, &memory.ended) {
                memory.ended.push((e.end, e.title.clone()));
            }
            let over = memory.ended.len().saturating_sub(ENDED_REMEMBERED);
            memory.ended.drain(..over);
        }
        Some(Woke::FloorDue { .. }) => memory.floor_woke = Some(now),
        Some(Woke::Quiet { .. }) => {
            memory.quiet_woke = Some(jatayu_core::agent::proactive::owner_day(now, tz));
        }
        _ => {}
    }
    if woke.is_some() {
        memory.last_check = Some(now);
    }
}

/// The meetings with other people on them that ended in the last few minutes
/// and have not been noticed.
fn just_ended<'a>(
    events: &'a [EventLine],
    now: Timestamp,
    noticed: &[(Timestamp, String)],
) -> Vec<&'a EventLine> {
    events
        .iter()
        .filter(|e| e.attendees >= 1)
        .filter(|e| e.end <= now && now.as_second() - e.end.as_second() <= ENDED_MINUTES * 60)
        .filter(|e| !noticed.iter().any(|(end, title)| *end == e.end && *title == e.title))
        .collect()
}

/// Whether anything happened that the assistant should look at, and what. Pure:
/// the book, the situation, today's events, what the last tick saw, the
/// time and the owner's settings are all it reads.
///
/// In order: a time the assistant chose that has come (always -- quiet hours and
/// all); then, outside quiet hours and pauses, an answer, a meeting that
/// ended, the first sign of the day, the owner back at the desk, a daily
/// conversation owed, a long silence. On a day they are away, or in their
/// night while they are not plainly up, only a chosen time or an answer wakes
/// it. Everything but a chosen
/// time or an answer keeps the quick looks ten minutes apart and within the
/// day's limit.
pub(crate) fn detect(
    book: &AssistantBook,
    situation: &Situation,
    events: &[EventLine],
    memory: &TickMemory,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<Woke> {
    // The day's quick looks are a limit the person set, and a wake the assistant
    // chose itself is a look like any other: once they are spent, it waits
    // for tomorrow's.
    if situation.budget.checks_left == 0 {
        return None;
    }
    if let Some(wake) = &book.next_wake
        && wake.at <= now
    {
        return Some(Woke::Asked { reason: wake.reason.clone() });
    }
    let minutes_since = |t: Timestamp| (now.as_second() - t.as_second()) / 60;

    // An answer on the phone, new -- in their night too: somebody who has
    // just replied is awake, and an answer left until the morning would have
    // gone stale by then.
    if let Some(c) = book.contacts.iter().find(|c| {
        c.outcome == ContactOutcome::Answered
            && c.channel != Channel::Desktop
            && c.settled_at.is_some_and(|t| minutes_since(t) <= ANSWER_NEWS_MINUTES)
            && !memory.answered.contains(&c.id)
    }) {
        return Some(Woke::Answered {
            contact: c.id.clone(),
            answer: c.answer.clone().unwrap_or_default(),
        });
    }
    // Their night stops the rest -- unless they are plainly up, in which
    // case a night owl's evening goes on like anybody's: the same rule
    // `contact::asleep` holds a contact to.
    if situation.paused || (situation.quiet_now && !contact::awake(book, situation, now)) {
        return None;
    }

    if memory.last_check.is_some_and(|t| minutes_since(t) < LOOKS_APART_MINUTES) {
        return None;
    }

    if let Some(e) = just_ended(events, now, &memory.ended).first() {
        return Some(Woke::MeetingEnded { title: e.title.clone() });
    }
    if !situation.floor.start
        && situation.today.is_some_and(|d| {
            now.as_second() - d.first.as_second() <= FIRST_SIGN_MINUTES * 60 && d.first <= now
        })
    {
        return Some(Woke::FirstActivity);
    }
    if situation.desk.active_now
        && let Some(was) = memory.desk_active_at
        && minutes_since(was) >= BACK_AFTER_MINUTES
    {
        return Some(Woke::Back { idle_minutes: minutes_since(was) as u32 });
    }

    // The two conversations, at most every half hour.
    let floor_rested = memory.floor_woke.is_none_or(|t| minutes_since(t) >= FLOOR_AGAIN_MINUTES);
    if floor_rested {
        // On the owner's day, which turns over at four: a usual last sign of
        // 00:20 is tonight's, not this morning's.
        let date = jatayu_core::agent::proactive::owner_day(now, tz);
        let at = |t: jiff::civil::Time| {
            jatayu_core::agent::proactive::on_owner_day(date, t, tz).map(|z| z.as_second())
        };
        if !situation.floor.end {
            let due = match situation.usual.filter(|u| {
                u.last.hour() >= 12
                    || u.last.hour() < jatayu_core::agent::proactive::DAY_TURNS_AT_HOUR
            }) {
                Some(u) => at(u.last).map(|t| t - 75 * 60),
                None => at(jiff::civil::time(21, 0, 0, 0)),
            };
            if due.is_some_and(|t| now.as_second() >= t) {
                return Some(Woke::FloorDue { floor: Floor::End });
            }
        }
        if !situation.floor.start {
            let due = match situation.usual {
                Some(u) => at(u.first).map(|t| t + 30 * 60),
                None => situation.today.map(|d| d.first.as_second() + 20 * 60),
            };
            let reachable =
                situation.desk.active_now || situation::reachable_on_phone(situation, now);
            if reachable && due.is_some_and(|t| now.as_second() >= t) {
                return Some(Woke::FloorDue { floor: Floor::Start });
            }
        }
    }

    // A long silence, once a day.
    let last = [
        book.last_seen.desk,
        book.last_seen.app,
        book.last_seen.chat,
        book.last_seen.remote,
        book.last_seen.voice,
        book.days.last().map(|d| d.last),
    ]
    .into_iter()
    .flatten()
    .max();
    if let Some(last) = last {
        let hours = minutes_since(last) / 60;
        let today = jatayu_core::agent::proactive::owner_day(now, tz);
        if hours >= QUIET_AFTER_HOURS && memory.quiet_woke != Some(today) {
            return Some(Woke::Quiet { hours: hours as u32 });
        }
    }
    None
}

/// Ends the look when dropped, however it ended.
struct Busy(Arc<Service>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.proactive.busy.store(false, Ordering::SeqCst);
    }
}

/// Take a look beside the tick, unless one is under way.
fn start_look(service: &Arc<Service>, vault: &Arc<Vault>, woke: Woke) {
    if service.proactive.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    let busy = Busy(service.clone());
    let (service, vault) = (service.clone(), vault.clone());
    tokio::spawn(async move {
        let _busy = busy;
        look(&service, &vault, woke).await;
    });
}

/// One quick look and what it decides, written down.
async fn look(service: &Arc<Service>, vault: &Arc<Vault>, woke: Woke) {
    let now = service.now();
    let prepared = {
        let (service, vault) = (service.clone(), vault.clone());
        blocking(move || {
            let tz = vault.agent_settings().map(|s| s.zone()).unwrap_or(TimeZone::UTC);
            let today = jatayu_core::agent::proactive::owner_day(now, &tz);
            let (book, _) = vault.update_assistant_book(|book| {
                book.spent_today(today).checks += 1;
                Ok(())
            })?;
            Ok(situation::situation(&service, &vault, &book))
        })
        .await
    };
    let situation = match prepared {
        Ok(situation) => situation,
        Err(e) => {
            tracing::warn!(error = %e.message, "the assistant could not prepare a look");
            return;
        }
    };
    let verdict = check::check(service, vault, &woke, &situation).await;
    let verdict = match verdict {
        Ok(verdict) => verdict,
        Err(why) => {
            tracing::warn!(%why, "the assistant's quick look failed");
            // A time it chose must not come due again every minute.
            if matches!(woke, Woke::Asked { .. }) {
                let retry = CheckVerdict {
                    act: Act::Nothing,
                    contact: None,
                    next_wake_minutes: Some(RETRY_MINUTES as u32),
                    reason: "the look could not be taken; trying again".into(),
                };
                write_wake(service, vault, &woke, &retry, now).await;
            }
            return;
        }
    };
    tracing::info!(act = ?verdict.act, reason = %verdict.reason, "the assistant decided");
    let mut verdict = verdict;
    match verdict.act {
        Act::Nothing => {}
        Act::Contact => {
            if let Some(request) = verdict.contact.clone()
                && let Err(why) = contact::reach(service, vault, request).await
            {
                tracing::warn!(%why, "the assistant's contact was not made");
            }
        }
        Act::Think => {
            if situation.budget.deep_left == 0 {
                tracing::info!("no time to think it through is left today; nothing done");
                verdict.act = Act::Nothing;
            } else if !queue_deep_pass(service, vault, &woke).await {
                verdict.act = Act::Nothing;
            }
        }
    }
    write_wake(service, vault, &woke, &verdict, now).await;
}

/// Queue a daytime run of the nightly dream about what woke the assistant --
/// its subject is what woke it, which is how the scheduler tells it from the
/// night's -- and have the scheduler take it up now. Nothing is made if
/// dreaming has never made the routine, and a run already waiting is enough.
async fn queue_deep_pass(service: &Arc<Service>, vault: &Arc<Vault>, woke: &Woke) -> bool {
    let (vault, subject) = (vault.clone(), woke.describe());
    let queued = blocking(move || {
        let Some(routine) = vault.nightly_dream()? else {
            tracing::warn!("the assistant wanted to think, and has no nightly dream to do it with");
            return Ok(false);
        };
        let waiting = vault.runs(&RunQuery::for_routine(routine.id))?;
        if waiting.iter().any(|r| !r.outcome.is_finished()) {
            return Ok(true);
        }
        let mut run = RoutineRun::new(&routine, None);
        run.subject = Some(subject);
        run.routine_name = jatayu_core::agent::proactive::DAYTIME_RUN_NAME.into();
        vault.save_run(&run)?;
        Ok(true)
    })
    .await;
    match queued {
        Ok(true) => {
            service.wake_scheduler();
            true
        }
        Ok(false) => false,
        Err(e) => {
            tracing::warn!(error = %e.message, "could not queue a daytime run of the nightly dream");
            false
        }
    }
}

/// Set (or clear) the next wake from a verdict, and write it.
async fn write_wake(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    woke: &Woke,
    verdict: &CheckVerdict,
    now: Timestamp,
) {
    let (vault, woke, verdict) = (vault.clone(), woke.clone(), verdict.clone());
    let written = blocking(move || {
        vault.update_assistant_book(|book| {
            apply_wake(book, &woke, &verdict, now);
            Ok(())
        })?;
        Ok(())
    })
    .await;
    if let Err(e) = written {
        tracing::warn!(error = %e.message, "could not write the assistant's next wake");
    }
    service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
}

/// What a verdict does to the next wake: it sets one when it names a time;
/// when it names none and what woke the assistant was the time it had chosen,
/// that time is spent and cleared; otherwise a later wake already chosen
/// stays.
pub(crate) fn apply_wake(
    book: &mut AssistantBook,
    woke: &Woke,
    verdict: &CheckVerdict,
    now: Timestamp,
) {
    if let Some(minutes) = verdict.next_wake_minutes {
        let reason: String = verdict.reason.trim().chars().take(MAX_WAKE_REASON_CHARS).collect();
        book.next_wake = Some(NextWake {
            at: now + SignedDuration::from_mins(i64::from(minutes)),
            reason: if reason.is_empty() { "looking again".into() } else { reason },
        });
    } else if matches!(woke, Woke::Asked { .. }) {
        book.next_wake = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::proactive::{Budget, Contact, DayBounds, DeskSeen, FloorStatus, Usual};

    const TZ: TimeZone = TimeZone::UTC;

    fn at(h: i8, m: i8) -> Timestamp {
        TZ.to_timestamp(jiff::civil::date(2026, 11, 28).at(h, m, 0, 0)).unwrap()
    }

    fn minutes_ago(now: Timestamp, m: i64) -> Timestamp {
        now - SignedDuration::from_mins(m)
    }

    fn situation() -> Situation {
        Situation {
            budget: Budget { checks_left: 10, deep_left: 2, contacts_left: 5 },
            ..Situation::default()
        }
    }

    fn run(
        book: &AssistantBook,
        s: &Situation,
        events: &[EventLine],
        memory: &TickMemory,
        now: Timestamp,
    ) -> Option<Woke> {
        detect(book, s, events, memory, now, &TZ)
    }

    fn meeting(end: Timestamp, attendees: u32) -> EventLine {
        EventLine { title: "Design sync".into(), start: minutes_ago(end, 30), end, attendees }
    }

    #[test]
    fn a_time_it_chose_wakes_it_even_in_quiet_hours() {
        let now = at(3, 0);
        let mut book = AssistantBook {
            next_wake: Some(NextWake { at: minutes_ago(now, 1), reason: "if no answer".into() }),
            ..AssistantBook::default()
        };
        let mut s = situation();
        s.quiet_now = true;
        assert_eq!(
            run(&book, &s, &[], &TickMemory::default(), now),
            Some(Woke::Asked { reason: "if no answer".into() })
        );
        // ...but not past the day's quick looks: it waits for tomorrow's.
        s.budget.checks_left = 0;
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), None);
        s.budget.checks_left = 10;
        // Not yet due: nothing.
        book.next_wake.as_mut().unwrap().at = now + SignedDuration::from_mins(5);
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), None);
    }

    #[test]
    fn nothing_wakes_it_in_quiet_hours_or_a_pause_or_with_no_looks_left() {
        let now = at(10, 0);
        let book = AssistantBook::default();
        let events = [meeting(minutes_ago(now, 1), 2)];
        let mut s = situation();
        assert!(matches!(
            run(&book, &s, &events, &TickMemory::default(), now),
            Some(Woke::MeetingEnded { .. })
        ));
        s.quiet_now = true;
        assert_eq!(run(&book, &s, &events, &TickMemory::default(), now), None);
        s.quiet_now = false;
        s.paused = true;
        assert_eq!(run(&book, &s, &events, &TickMemory::default(), now), None);
        s.paused = false;
        s.budget.checks_left = 0;
        assert_eq!(run(&book, &s, &events, &TickMemory::default(), now), None);
    }

    #[test]
    fn a_meeting_with_people_that_just_ended_wakes_it_once() {
        let now = at(10, 0);
        let book = AssistantBook::default();
        let s = situation();
        let mut mem = TickMemory::default();
        let solo = [meeting(minutes_ago(now, 1), 0)];
        assert_eq!(run(&book, &s, &solo, &mem, now), None, "a block alone is not a meeting");
        let old = [meeting(minutes_ago(now, 10), 3)];
        assert_eq!(run(&book, &s, &old, &mem, now), None);
        let events = [meeting(minutes_ago(now, 2), 1)];
        assert_eq!(
            run(&book, &s, &events, &mem, now),
            Some(Woke::MeetingEnded { title: "Design sync".into() })
        );
        mem.ended.push((events[0].end, "Design sync".into()));
        assert_eq!(run(&book, &s, &events, &mem, now), None);
    }

    #[test]
    fn the_first_sign_of_the_day_wakes_it_unless_the_start_is_done() {
        let now = at(8, 30);
        let book = AssistantBook::default();
        let mut s = situation();
        s.today = Some(DayBounds {
            date: jiff::civil::date(2026, 11, 28),
            first: minutes_ago(now, 2),
            last: now,
        });
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), Some(Woke::FirstActivity));
        s.floor = FloorStatus { start: true, end: false };
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), None);
        s.floor = FloorStatus::default();
        s.today.as_mut().unwrap().first = minutes_ago(now, 20);
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), None);
    }

    #[test]
    fn back_at_the_desk_after_three_quarters_of_an_hour() {
        let now = at(14, 0);
        let book = AssistantBook::default();
        let mut s = situation();
        s.desk = DeskSeen { active_now: true, last_active: Some(now), ..DeskSeen::default() };
        let mut mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, now), None, "no memory of being away");
        mem.desk_active_at = Some(minutes_ago(now, 44));
        assert_eq!(run(&book, &s, &[], &mem, now), None);
        mem.desk_active_at = Some(minutes_ago(now, 50));
        assert_eq!(run(&book, &s, &[], &mem, now), Some(Woke::Back { idle_minutes: 50 }));
        s.desk.active_now = false;
        assert_eq!(run(&book, &s, &[], &mem, now), None);
    }

    #[test]
    fn the_start_conversation_is_owed_half_an_hour_into_the_usual_day() {
        let book = AssistantBook::default();
        let mut s = situation();
        s.usual = Some(Usual {
            first: jiff::civil::time(9, 0, 0, 0),
            last: jiff::civil::time(22, 0, 0, 0),
            days: 6,
        });
        s.desk = DeskSeen { active_now: true, ..DeskSeen::default() };
        let mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, at(9, 20)), None);
        assert_eq!(
            run(&book, &s, &[], &mem, at(9, 31)),
            Some(Woke::FloorDue { floor: Floor::Start })
        );
        // Out of reach: not at the desk, nothing seen on the phone.
        s.desk.active_now = false;
        assert_eq!(run(&book, &s, &[], &mem, at(9, 31)), None);
        // ...until the phone saw them.
        s.chat_seen = Some(minutes_ago(at(9, 31), 10));
        assert!(run(&book, &s, &[], &mem, at(9, 31)).is_some());
        // Done: no longer owed.
        s.floor.start = true;
        assert_eq!(run(&book, &s, &[], &mem, at(9, 31)), None);
    }

    #[test]
    fn with_no_usual_day_the_start_follows_the_first_sign_by_twenty_minutes() {
        let book = AssistantBook::default();
        let mut s = situation();
        s.desk = DeskSeen { active_now: true, ..DeskSeen::default() };
        s.today = Some(DayBounds {
            date: jiff::civil::date(2026, 11, 28),
            first: at(10, 0),
            last: at(10, 40),
        });
        let mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, at(10, 15)), None);
        assert_eq!(
            run(&book, &s, &[], &mem, at(10, 21)),
            Some(Woke::FloorDue { floor: Floor::Start })
        );
    }

    #[test]
    fn the_closing_conversation_is_due_seventy_five_minutes_before_the_usual_end() {
        let book = AssistantBook::default();
        let mut s = situation();
        s.floor.start = true;
        s.usual = Some(Usual {
            first: jiff::civil::time(8, 0, 0, 0),
            last: jiff::civil::time(22, 0, 0, 0),
            days: 6,
        });
        let mut mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, at(20, 40)), None);
        assert_eq!(
            run(&book, &s, &[], &mem, at(20, 46)),
            Some(Woke::FloorDue { floor: Floor::End })
        );
        // Woken a moment ago: rests half an hour.
        mem.floor_woke = Some(minutes_ago(at(21, 0), 10));
        assert_eq!(run(&book, &s, &[], &mem, at(21, 0)), None);
        assert!(run(&book, &s, &[], &mem, at(21, 20)).is_some());
        // No usual day: nine at night.
        s.usual = None;
        let mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, at(20, 59)), None);
        assert_eq!(
            run(&book, &s, &[], &mem, at(21, 1)),
            Some(Woke::FloorDue { floor: Floor::End })
        );
    }

    #[test]
    fn looks_are_kept_ten_minutes_apart_but_an_answer_goes_through() {
        let now = at(10, 0);
        let book = AssistantBook::default();
        let s = situation();
        let events = [meeting(minutes_ago(now, 1), 2)];
        let mut mem = TickMemory { last_check: Some(minutes_ago(now, 5)), ..TickMemory::default() };
        assert_eq!(run(&book, &s, &events, &mem, now), None);
        mem.last_check = Some(minutes_ago(now, 11));
        assert!(run(&book, &s, &events, &mem, now).is_some());

        let mut answered = AssistantBook::default();
        answered.contacts.push(Contact {
            id: "c1".into(),
            at: minutes_ago(now, 20),
            channel: Channel::Phone,
            text: "t".into(),
            spoken: None,
            choices: vec![],
            why_now: "w".into(),
            about: None,
            floor: None,
            expects_reply: true,
            outcome: ContactOutcome::Answered,
            answer: Some("yes".into()),
            settled_at: Some(minutes_ago(now, 1)),
        });
        mem.last_check = Some(minutes_ago(now, 2));
        assert_eq!(
            run(&answered, &s, &[], &mem, now),
            Some(Woke::Answered { contact: "c1".into(), answer: "yes".into() })
        );
        mem.answered.push("c1".into());
        assert_eq!(run(&answered, &s, &[], &mem, now), None);
    }

    #[test]
    fn an_answer_on_the_phone_wakes_it_in_their_night_and_on_a_paused_day() {
        let now = at(2, 0);
        let mut book = AssistantBook::default();
        book.contacts.push(Contact {
            id: "c1".into(),
            at: minutes_ago(now, 20),
            channel: Channel::Phone,
            text: "t".into(),
            spoken: None,
            choices: vec![],
            why_now: "w".into(),
            about: None,
            floor: None,
            expects_reply: true,
            outcome: ContactOutcome::Answered,
            answer: Some("yes".into()),
            settled_at: Some(minutes_ago(now, 1)),
        });
        let mut s = situation();
        s.quiet_now = true;
        let woke = Some(Woke::Answered { contact: "c1".into(), answer: "yes".into() });
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), woke);
        s.quiet_now = false;
        s.paused = true;
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), woke);
        // Anything else stays quiet in the night.
        s.quiet_now = true;
        book.contacts.clear();
        assert_eq!(run(&book, &s, &[], &TickMemory::default(), now), None);
    }

    #[test]
    fn a_day_of_silence_wakes_it_once() {
        let now = at(12, 0);
        let mut book = AssistantBook::default();
        book.last_seen.desk = Some(minutes_ago(now, 25 * 60));
        let s = situation();
        let mut mem = TickMemory::default();
        assert_eq!(run(&book, &s, &[], &mem, now), Some(Woke::Quiet { hours: 25 }));
        mem.quiet_woke = Some(jiff::civil::date(2026, 11, 28));
        assert_eq!(run(&book, &s, &[], &mem, now), None);
        // Never seen at all: nothing to be quiet about.
        assert_eq!(run(&AssistantBook::default(), &s, &[], &TickMemory::default(), now), None);
    }

    fn verdict(minutes: Option<u32>, reason: &str) -> CheckVerdict {
        CheckVerdict {
            act: Act::Nothing,
            contact: None,
            next_wake_minutes: minutes,
            reason: reason.into(),
        }
    }

    #[test]
    fn a_verdict_sets_the_next_wake_and_a_spent_one_is_cleared() {
        let now = at(10, 0);
        let mut book = AssistantBook::default();
        apply_wake(&mut book, &Woke::FirstActivity, &verdict(Some(30), "see if he starts"), now);
        let wake = book.next_wake.clone().unwrap();
        assert_eq!(wake.at, now + SignedDuration::from_mins(30));
        assert_eq!(wake.reason, "see if he starts");
        // Woken by something else, naming no time: the chosen one stays.
        apply_wake(&mut book, &Woke::Back { idle_minutes: 60 }, &verdict(None, "x"), now);
        assert!(book.next_wake.is_some());
        // Woken by it, naming none: spent.
        apply_wake(&mut book, &Woke::Asked { reason: "r".into() }, &verdict(None, "x"), now);
        assert!(book.next_wake.is_none());
    }

    #[test]
    fn a_sighting_is_written_only_when_it_moves_far_enough() {
        let now = at(10, 0);
        let mut book = AssistantBook::default();
        // Never seen there: written.
        assert_eq!(worth_writing(&book, &[(Place::Desk, now)], &TZ).len(), 1);
        book.saw(Place::Desk, now, &TZ);
        // A minute later: not worth a write.
        let soon = now + jiff::SignedDuration::from_mins(1);
        assert!(worth_writing(&book, &[(Place::Desk, soon)], &TZ).is_empty());
        // Five minutes later: written.
        let later = now + jiff::SignedDuration::from_mins(5);
        assert_eq!(worth_writing(&book, &[(Place::Desk, later)], &TZ).len(), 1);
        // Another place, first time: written.
        assert_eq!(worth_writing(&book, &[(Place::Chat, soon)], &TZ).len(), 1);
        // Midnight is still the same day for the owner (it turns over at
        // four): two minutes on is not worth a write...
        let late = at(23, 58);
        book.saw(Place::Desk, late, &TZ);
        let midnight = late + jiff::SignedDuration::from_mins(2);
        assert!(worth_writing(&book, &[(Place::Desk, midnight)], &TZ).is_empty());
        // ...but two minutes past four is a new day, which gets its first
        // sign however recent the last one was.
        let small_hours = midnight + jiff::SignedDuration::from_mins(238);
        book.saw(Place::Desk, small_hours, &TZ);
        let four = small_hours + jiff::SignedDuration::from_mins(2);
        assert_eq!(worth_writing(&book, &[(Place::Desk, four)], &TZ).len(), 1);
    }
}
