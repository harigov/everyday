//! The notices router: everything the assistant tells the person goes
//! through here.
//!
//! See `docs/plans/notices.md` and `jatayu_core::notice`. A source hands
//! over a [`Notice`]; the router records it, decides with
//! [`jatayu_core::notice::plan`] when and where it reaches the person, and
//! delivers it through the existing ways (the channels in [`channels`]).
//!
//! # Two ways in
//!
//! - [`Service::notice`]: a notice from a source the router delivers
//!   itself -- the helpers a connection runs, a standing request's
//!   "voice mode ended" note, "while you were out".
//! - [`Service::notice_delivered`]: a notice today's own path already
//!   delivered -- a job's update through `deliver_update`, a routine's
//!   result, the assistant's own contact, a question a turn waits on. Only
//!   recorded, with where it went, and given what the person asked for
//!   besides (a standing request, being away). Desktop notifications come in
//!   this way by themselves: [`sink::NoticeSink`] wraps the service's event
//!   sink and sees every one.
//!
//! # One delivery, one notice
//!
//! Some of today's paths are seen twice: a job's update that nobody heard
//! raises a desktop notification (which the sink records) and then records
//! itself with where it went, under the same key. The second of the two to
//! arrive within [`MERGE_WITHIN`] of the first is merged into it rather than
//! kept beside it: the update's own record has the words, the job and the
//! conversation; the notification only its title. See [`Shared::record`].
//!
//! # One question, one notice
//!
//! A source the router delivers itself may raise the same question twice: a
//! follow job whose last look was not saved compares the next look with the
//! one before it, and sees a request it already raised as new. A notice that
//! asks, under the key of an open one the router delivered that asks the
//! same (the same reply), is that notice: its words are brought up to date
//! and it is not told again. News under a key is different -- a helper that
//! finished again is newer news, which replaces the older and is told.
//!
//! # The promise
//!
//! With no standing request, nobody away and no new source on, nothing
//! reaches the person differently: today's paths deliver exactly as they
//! did, inline, and the router only writes its log -- in memory at once, to
//! the vault from [`run`]'s loop, raising no change event.

pub mod channels;
pub mod relay;
pub mod run;
pub mod sink;
pub mod situation;
pub mod tools;

#[cfg(test)]
mod tests;

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use jatayu_core::notice::{Channel, Notice, NoticeLog, NoticeState, PersonNow, Reply, Urgency};
use jatayu_core::{NoticeId, Vault};
use jiff::{SignedDuration, Timestamp};

use crate::clock::Clock;
use crate::service::Service;

pub use run::run;

/// How close together the two records of one delivery arrive: the desktop
/// notification a path raised and the path's own record of it. Both are
/// made inline by the same call, a moment apart; five seconds is room for a
/// slow vault write in between and too short to swallow a second, real
/// notice under the same key.
pub(crate) const MERGE_WITHIN: Duration = Duration::from_secs(5);

/// The word a notice held for a batch always has in its log line: how the
/// batch is found again after a restart, when what is in memory is gone.
pub(crate) const BATCHED: &str = "batched";

/// Why a question found open in the saved log is withdrawn when the log is
/// read: the turn that waited on it is gone -- the process stopped, or the
/// vault locked and the cards went with it -- and nothing else will ever
/// settle it.
pub(crate) const QUESTION_ENDED: &str = "the turn that asked has ended";

/// What the router keeps for one person (one [`Service`]): the log of the
/// open vault, the work [`run`] has still to do, and how often it has
/// interrupted lately.
#[derive(Default)]
pub struct NoticeRouter {
    pub(crate) shared: Arc<Shared>,
}

/// The router's state, shared with the event sink that feeds it.
///
/// Every lock here is a std mutex held only for a few lines and never
/// across an `.await`: the loop runs inside the jobs worker's task, whose
/// future must stay `Send`.
#[derive(Default)]
pub(crate) struct Shared {
    /// The log, as the router holds it. Loaded from the vault the first time
    /// it is needed after an unlock; written back by [`run`] when `dirty`.
    pub(crate) log: Mutex<Loaded>,
    /// Work for [`run`]'s loop: notices to route beyond what their own path
    /// did. Unbounded and cheap: each item is an id and a few channels.
    pub(crate) queue: Mutex<VecDeque<Work>>,
    /// Rung when `queue` gains an item.
    pub(crate) wake: tokio::sync::Notify,
    /// When the router interrupted the person on its own account -- a
    /// channel [`jatayu_core::notice::plan`] chose for a notice nobody asked
    /// about (its rule 5) -- newest last, for the hourly limit. What a
    /// standing request, being away, an escalation or a batch sent is not
    /// here: the person asked for those.
    pub(crate) interruptions: Mutex<VecDeque<Timestamp>>,
    /// What the run loop remembers about the person between passes: whether
    /// they were away from the desk, which standing requests were made with
    /// a voice session open.
    pub(crate) presence: Mutex<Presence>,
    /// The service's clock, as last seen: the sink stamps a notification
    /// with it, and has no service of its own to ask. Refreshed on every
    /// pass and every notice handed over; the system clock until then.
    pub(crate) clock: RwLock<Option<Arc<dyn Clock>>>,
    /// When the log was last written to the vault, to write it at most
    /// every [`run::SAVE_EVERY`] however busy the notifications are.
    pub(crate) last_saved: Mutex<Option<Instant>>,
    /// The deliveries on their way now, one entry each (see
    /// [`Shared::sending`]): a call still ringing or a chat post still
    /// going. Kept outside [`Loaded`], so a lock does not lose count of
    /// what is still out there.
    pub(crate) sending: Mutex<Vec<Going>>,
    /// The apps the person switched off, as last read from the vault: at the
    /// unlock, when its log is read, and whenever the setup record is saved
    /// ([`NoticeRouter::apps_changed`]); emptied when it locks. A desktop notification about
    /// one of them is not shown -- see [`sink::NoticeSink`].
    pub(crate) apps_off: Mutex<Vec<String>>,
}

/// One delivery on its way: see [`Shared::sending`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Going {
    pub(crate) id: NoticeId,
    pub(crate) channel: Channel,
    /// The router chose it on its own account, so it counts against the
    /// hourly limit while it goes (see [`Shared::interruptions`]).
    pub(crate) counts: bool,
}

/// The log for the vault that is open, and the router's working state about
/// the notices in it -- all of it forgotten together when the vault locks.
#[derive(Default)]
pub(crate) struct Loaded {
    /// The vault whose saved log has been read into `log` since it was last
    /// unlocked; `None` until then. Only then may `log` be written back.
    pub(crate) vault: Option<VaultMark>,
    /// Whose notices `log` holds, by the vault's folder: kept when the vault
    /// locks and unlocks, so what was recorded meanwhile joins the saved log
    /// when it is read again, and dropped when another vault is read, which
    /// must never be given the first one's.
    pub(crate) owner: Option<PathBuf>,
    pub(crate) log: NoticeLog,
    /// Changed since it was last saved.
    pub(crate) dirty: bool,
    /// The notices recorded in the last [`MERGE_WITHIN`], newest last: what
    /// a second record of the same delivery is merged into.
    pub(crate) recent: VecDeque<Recent>,
    /// The notices whose reply action is running now: the first answer
    /// wins, and a second, from another channel, is refused meanwhile.
    pub(crate) answering: HashSet<NoticeId>,
    /// What the router is holding back, and why.
    pub(crate) held: HeldNotices,
}

/// Which vault a log in memory was read from.
///
/// The folder says which vault it is across every `Arc` this process makes
/// for it -- two vaults opened one after the other may be given the same
/// address, never the same folder -- and the address says it is the one
/// open now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VaultMark {
    address: usize,
    path: PathBuf,
}

impl VaultMark {
    pub(crate) fn of(vault: &Vault) -> Self {
        Self { address: vault as *const Vault as usize, path: vault.path().to_path_buf() }
    }
}

/// One notice recorded a moment ago.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Recent {
    pub(crate) id: NoticeId,
    pub(crate) at: Instant,
    /// It came through the event sink -- a desktop notification -- rather
    /// than from the path's own record of what it delivered.
    pub(crate) via_sink: bool,
}

/// Notices the router holds for a later moment.
#[derive(Debug, Default)]
pub(crate) struct HeldNotices {
    /// Waiting for the next batch, oldest first.
    pub(crate) batch: Vec<NoticeId>,
    /// When the first of the waiting batch was held.
    pub(crate) batch_since: Option<Timestamp>,
    /// Waiting for quiet hours to end, with the channels their own path
    /// already used, to route again then.
    pub(crate) quiet: Vec<(NoticeId, Vec<Channel>)>,
    /// Must reach the person: [`jatayu_core::notice::plan`] said to
    /// escalate them until answered or seen.
    pub(crate) escalating: HashSet<NoticeId>,
}

/// What the run loop remembers between passes.
#[derive(Default)]
pub(crate) struct Presence {
    /// The person was away from the desk at some point since a request was
    /// made: the ids of the requests that have seen them away.
    pub(crate) seen_away: Vec<String>,
    /// Requests made while a voice session was open, by id.
    pub(crate) made_with_voice: Vec<String>,
    /// When "while you were out" was last told, by the `since` of the away
    /// it was for, so it is told once.
    pub(crate) away_told_at: Option<Timestamp>,
    /// The person was at the desk at the last pass.
    pub(crate) was_at_desk: bool,
    /// Every active request the loop has seen at least once, by id: the
    /// first pass to see one decides whether it was made with voice open.
    pub(crate) known: Vec<String>,
    /// The `since` of the away the loop saw last, so an away the person
    /// ended themselves still gets its "while you were out".
    pub(crate) away_seen: Option<Timestamp>,
    /// The `since` of an away during which the person was seen away from
    /// the desk: an away with no time to end ends when they come back.
    pub(crate) away_left: Option<Timestamp>,
}

/// One piece of work for [`run`]'s loop.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Work {
    /// Route the notice: decide with `plan` and deliver beyond `legacy`,
    /// the channels its own path already used.
    Route { id: NoticeId, legacy: Vec<Channel> },
}

impl NoticeRouter {
    /// The person saved which apps are switched off: notifications about the
    /// ones now off stop, and those back on start again, from now.
    pub(crate) fn apps_changed(&self, apps_off: Vec<String>) {
        *lock(&self.shared.apps_off) = apps_off;
    }

    /// `inner`, wrapped so the router sees every desktop notification on its
    /// way through. See [`sink::NoticeSink`].
    ///
    /// A sink this router wrapped already comes back as it is: `jatayu
    /// serve` sets the sink, then hands [`Service::events`] back to
    /// `set_events`, and a second wrapper would record every notification
    /// twice.
    pub(crate) fn wrap(
        &self,
        inner: Arc<dyn crate::events::EventSink>,
    ) -> Arc<dyn crate::events::EventSink> {
        if inner.notice_router() == Some(self.shared.address()) {
            return inner;
        }
        Arc::new(sink::NoticeSink::new(inner, self.shared.clone()))
    }
}

/// Lock `mutex`, taking it over from a holder that panicked: what is behind
/// these locks is a log and some bookkeeping, never worth a second panic.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Shared {
    /// Record `notice` and queue it for routing beyond `legacy`. Never
    /// blocks on the vault: what is recorded here is written by [`run`].
    ///
    /// A legacy notice whose key matches an open one the other way in
    /// recorded within [`MERGE_WITHIN`] is merged into that one (see
    /// [`merge`]) and its id answered: one delivery, one notice. A notice
    /// the router delivers itself that asks what an open one under its key
    /// already asks is that one, brought up to date and not told again (see
    /// [`asking_the_same`]), and that one's id is answered.
    pub(crate) fn record(&self, notice: Notice, legacy: &[Channel]) -> NoticeId {
        self.record_via(notice, legacy, false)
    }

    /// [`Shared::record`] for a desktop notification the sink saw.
    pub(crate) fn record_notification(&self, notice: Notice, legacy: &[Channel]) -> NoticeId {
        self.record_via(notice, legacy, true)
    }

    fn record_via(&self, mut notice: Notice, legacy: &[Channel], via_sink: bool) -> NoticeId {
        notice.legacy = !legacy.is_empty() || notice.legacy;
        let at = Instant::now();
        let (id, merged) = {
            let mut loaded = lock(&self.log);
            // The same question again: routed already, or waiting to be.
            if let Some(same) = asking_the_same(&loaded.log, &notice) {
                if loaded.log.get_mut(same).is_some_and(|older| refresh(older, notice)) {
                    loaded.dirty = true;
                }
                return same;
            }
            loaded.recent.retain(|r| at.saturating_duration_since(r.at) <= MERGE_WITHIN);
            let twin = if notice.legacy { loaded.twin_of(&notice, via_sink) } else { None };
            match twin {
                Some(twin) => {
                    if let Some(older) = loaded.log.get_mut(twin) {
                        merge(older, notice, via_sink);
                    }
                    // A pair is merged once: a third record under the key is
                    // a newer notice, which replaces this one as usual.
                    loaded.recent.retain(|r| r.id != twin);
                    loaded.dirty = true;
                    (twin, true)
                }
                None => {
                    let id = notice.id;
                    loaded.log.push(notice);
                    loaded.recent.push_back(Recent { id, at, via_sink });
                    loaded.dirty = true;
                    (id, false)
                }
            }
        };
        {
            let mut queue = lock(&self.queue);
            let queued = if merged {
                queue
                    .iter_mut()
                    .find(|w| matches!(w, Work::Route { id: queued, .. } if *queued == id))
            } else {
                None
            };
            match queued {
                // Still waiting: route it once, knowing both paths' channels.
                Some(Work::Route { legacy: channels, .. }) => {
                    for channel in legacy {
                        if !channels.contains(channel) {
                            channels.push(*channel);
                        }
                    }
                }
                // Routed already, or new: route it (again). What was
                // delivered before counts as used, so nothing is said twice.
                None => queue.push_back(Work::Route { id, legacy: legacy.to_vec() }),
            }
        }
        self.wake.notify_one();
        id
    }

    /// Add `notice` to the log without routing it: one of the router's own
    /// notes (a batch, a request ended, "while you were out"), which the
    /// loop delivers itself, at once, on a channel it chose. Keyed as its
    /// own (see [`is_own_note`]), so what counts what came in leaves it
    /// out. The note as kept, to deliver.
    pub(crate) fn keep(&self, mut notice: Notice) -> Notice {
        notice.key = Some(format!("{}{}", sink::OWN_KEY_PREFIX, notice.id));
        let mut loaded = lock(&self.log);
        loaded.log.push(notice.clone());
        loaded.dirty = true;
        notice
    }

    /// Change the notice with `id`, if it is held, and mark the log dirty.
    /// Answers what `change` answered, or `None` when there is no such
    /// notice.
    pub(crate) fn update<T>(
        &self,
        id: NoticeId,
        change: impl FnOnce(&mut Notice) -> T,
    ) -> Option<T> {
        let mut loaded = lock(&self.log);
        let out = loaded.log.get_mut(id).map(change);
        if out.is_some() {
            loaded.dirty = true;
        }
        out
    }

    /// A copy of the log.
    pub(crate) fn snapshot(&self) -> NoticeLog {
        lock(&self.log).log.clone()
    }

    /// A copy of one notice.
    pub(crate) fn get(&self, id: NoticeId) -> Option<Notice> {
        lock(&self.log).log.get(id).cloned()
    }

    /// Make sure the log in memory is `vault`'s: the first call after an
    /// unlock reads what was saved and keeps anything recorded meanwhile.
    ///
    /// Nothing is marked as read unless the read worked: a locked vault (a
    /// question settled as the lock took its card down, a poll that came
    /// just after an auto-lock) or a failed read leaves the log unread, to
    /// be tried again, rather than taking "nothing could be read" for
    /// "nothing was saved" and later writing that over what was. Another
    /// vault's notices still in memory -- the person opened a second vault
    /// in the same window -- are dropped, never merged into this one.
    pub(crate) fn ensure_loaded(&self, vault: &Vault) {
        if !vault.is_unlocked() {
            return;
        }
        let mark = VaultMark::of(vault);
        let another = {
            let loaded = lock(&self.log);
            if loaded.vault.as_ref() == Some(&mark) {
                return;
            }
            loaded.owner.as_ref().is_some_and(|owner| *owner != mark.path)
        };
        if another {
            self.forget();
        }
        lock(&self.log).owner = Some(mark.path.clone());
        *lock(&self.apps_off) = vault.apps_off();
        let mut saved = match vault.notice_log() {
            Ok(saved) => saved,
            Err(e) => {
                tracing::debug!(error = %e, "the notices log could not be read; trying again later");
                return;
            }
        };
        let now = self.now();
        let mut loaded = lock(&self.log);
        // Read by another caller meanwhile, or another vault took over.
        if loaded.vault.as_ref() == Some(&mark) || loaded.owner.as_ref() != Some(&mark.path) {
            return;
        }
        let withdrawn = withdraw_questions(&mut saved, now);
        let recorded = std::mem::take(&mut loaded.log);
        let changed = withdrawn > 0 || !recorded.notices.is_empty();
        loaded.log = saved;
        // The same notice already in the saved log takes its own place (see
        // `NoticeLog::push`): a log read again after an unlock it was not
        // forgotten for is not doubled. A question raised again before the
        // saved log was read joins the saved one it repeats: its own id is
        // gone from the log, so the routing queued for it finds nothing.
        for notice in recorded.notices {
            match asking_the_same(&loaded.log, &notice) {
                Some(same) => {
                    if let Some(older) = loaded.log.get_mut(same) {
                        refresh(older, notice);
                    }
                }
                None => loaded.log.push(notice),
            }
        }
        loaded.vault = Some(mark);
        loaded.dirty = changed;
        // What was waiting for a batch when the process last stopped waits
        // for the next one now, rather than staying held for good.
        let waiting: Vec<(NoticeId, Timestamp)> = loaded
            .log
            .notices
            .iter()
            .filter(|n| n.is_open() && n.held)
            .filter_map(|n| {
                let hold = n.deliveries.iter().rev().find(|d| d.channel == Channel::Brief)?;
                hold.detail.contains(BATCHED).then_some((n.id, hold.at))
            })
            .collect();
        let held = &mut loaded.held;
        for (id, at) in waiting {
            if !held.batch.contains(&id) {
                held.batch.push(id);
            }
            held.batch_since = Some(held.batch_since.map_or(at, |since| since.min(at)));
        }
    }

    /// Forget the log in memory: the vault locked or closed. What was not
    /// saved yet is lost, which is a log line, never a missed delivery.
    /// Whose notices they were is kept: what is recorded while it is locked
    /// belongs to the same vault, and joins its log when it is read again.
    pub(crate) fn forget(&self) {
        {
            let mut loaded = lock(&self.log);
            let owner = loaded.owner.take();
            *loaded = Loaded { owner, ..Loaded::default() };
        }
        lock(&self.queue).clear();
        *lock(&self.presence) = Presence::default();
        *lock(&self.last_saved) = None;
        // Another vault's, or this one's from before a lock: read again at
        // the unlock (`Service::unlocked`) and when the log is next loaded.
        lock(&self.apps_off).clear();
    }

    /// The vault was unlocked: its saved log is read again at the next
    /// look, joined with what is in memory, before anything is written.
    pub(crate) fn unlocked(&self) {
        lock(&self.log).vault = None;
    }

    /// This router, by its address: how a sink it wrapped is known (see
    /// [`NoticeRouter::wrap`]).
    pub(crate) fn address(&self) -> usize {
        self as *const Shared as usize
    }

    /// Count a delivery of the notice `id` on `channel` as on its way until
    /// the [`Sending`] handed back is dropped -- and against the hourly
    /// limit meanwhile when it `counts`: the router chose it on its own
    /// account.
    pub(crate) fn sending(
        self: &Arc<Self>,
        id: NoticeId,
        channel: Channel,
        counts: bool,
    ) -> Sending {
        let going = Going { id, channel, counts };
        lock(&self.sending).push(going);
        Sending { shared: self.clone(), going }
    }

    /// The channels a delivery of the notice `id` is on its way on now.
    pub(crate) fn in_flight(&self, id: NoticeId) -> Vec<Channel> {
        lock(&self.sending).iter().filter(|g| g.id == id).map(|g| g.channel).collect()
    }

    /// Follow `clock` from now on: see [`Shared::clock`].
    pub(crate) fn set_clock(&self, clock: Arc<dyn Clock>) {
        *self.clock.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(clock);
    }

    /// Now, by the service's clock as last seen.
    pub(crate) fn now(&self) -> Timestamp {
        let clock = self.clock.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        clock.map_or_else(Timestamp::now, |c| c.now())
    }

    /// The router interrupted the person on its own account at `at` (see
    /// [`Shared::interruptions`]).
    pub(crate) fn interrupted(&self, at: Timestamp) {
        lock(&self.interruptions).push_back(at);
    }

    /// How many times the router interrupted the person on its own account
    /// in the hour before `now`, older ones let go -- and those on their way
    /// now, each counted from when it started: notices routed in one pass
    /// are weighed against the limit with the ones before them, not after
    /// them all have landed.
    pub(crate) fn interruptions_last_hour(&self, now: Timestamp) -> u32 {
        let hour_ago = now.checked_sub(SignedDuration::from_hours(1)).unwrap_or(now);
        let done = {
            let mut times = lock(&self.interruptions);
            while times.front().is_some_and(|t| *t <= hour_ago) {
                times.pop_front();
            }
            times.iter().filter(|t| **t <= now).count()
        };
        let going =
            lock(&self.sending).iter().filter(|g| g.counts && g.channel.interrupts()).count();
        (done + going) as u32
    }
}

/// A delivery on its way, from when it was started until it is done or
/// given up -- dropped with the task that makes it, whichever way that task
/// ends. Meanwhile one the router chose on its own account counts toward
/// the hourly limit, and a must-reach notice is not tried again while a
/// call about it is still ringing.
pub(crate) struct Sending {
    shared: Arc<Shared>,
    going: Going,
}

impl Drop for Sending {
    fn drop(&mut self) {
        let mut sending = lock(&self.shared.sending);
        if let Some(at) = sending.iter().position(|entry| *entry == self.going) {
            sending.remove(at);
        }
    }
}

/// Withdraw every question `saved` holds open (see [`QUESTION_ENDED`]):
/// its turn cannot outlive the process or the log in memory, and a
/// question nobody can answer or dismiss would stay in "Needs you" for
/// good. One a turn still waits on was recorded since, in memory, and is
/// kept. How many were withdrawn.
fn withdraw_questions(saved: &mut NoticeLog, now: Timestamp) -> usize {
    let mut withdrawn = 0;
    let open_questions = saved
        .notices
        .iter_mut()
        .filter(|n| n.is_open() && matches!(n.reply, Reply::Question { .. }));
    for notice in open_questions {
        notice.state = NoticeState::Withdrawn;
        notice.held = false;
        notice.delivered(Channel::Thread, false, QUESTION_ENDED, now);
        withdrawn += 1;
    }
    withdrawn
}

/// The open notice in `log` that `notice` asks the same thing as: from a
/// source the router delivers itself (neither is a legacy path's), under the
/// same key, both with answers, the answer going to the same place (the same
/// reply -- a helper's request by its id, the helpers a recovery is about).
/// Only a question: news under a key is newer news (see the module docs).
fn asking_the_same(log: &NoticeLog, notice: &Notice) -> Option<NoticeId> {
    if notice.legacy || notice.answers.is_empty() {
        return None;
    }
    let key = notice.key.as_deref()?;
    log.notices
        .iter()
        .rev()
        .find(|older| {
            older.id != notice.id
                && older.is_open()
                && !older.legacy
                && older.key.as_deref() == Some(key)
                && !older.answers.is_empty()
                && older.reply == notice.reply
        })
        .map(|older| older.id)
}

/// Bring `older` up to date with `newer`, the same question raised again
/// (see [`asking_the_same`]): its words and answers as they are now, the
/// more urgent of the two. Its id, its place, what was tried, whether it is
/// held, seen or being answered, all stay: it is not told again. Whether
/// anything changed.
fn refresh(older: &mut Notice, newer: Notice) -> bool {
    let before = older.clone();
    older.title = newer.title;
    older.text = newer.text;
    older.detail = newer.detail;
    older.about = newer.about;
    older.answers = newer.answers;
    older.recommended = newer.recommended;
    older.urgency = older.urgency.max(newer.urgency);
    older.deadline = newer.deadline.or(older.deadline);
    older.expires_at = newer.expires_at.or(older.expires_at);
    older.job = older.job.or(newer.job);
    older.conversation = older.conversation.or(newer.conversation);
    if older.domain != newer.domain {
        older.domain = Some("all".to_string());
    }
    for delivery in newer.deliveries {
        if !older.deliveries.contains(&delivery) {
            older.deliveries.push(delivery);
        }
    }
    let changed = *older != before;
    if changed {
        older.updated_at = older.updated_at.max(newer.updated_at);
    }
    changed
}

/// Whether `notice` is one of the router's own notes -- a batch, a standing
/// request ended, "while you were out" -- kept by [`Shared::keep`] rather
/// than handed over by a source.
pub(crate) fn is_own_note(notice: &Notice) -> bool {
    notice.key.as_deref().is_some_and(|key| key.starts_with(sink::OWN_KEY_PREFIX))
}

impl Loaded {
    /// The notice recorded a moment ago the other way in (`via_sink` says
    /// which way `notice` came) that `notice` is a second record of: open,
    /// under the same key.
    fn twin_of(&self, notice: &Notice, via_sink: bool) -> Option<NoticeId> {
        let key = notice.key.as_deref()?;
        self.recent.iter().rev().filter(|r| r.via_sink != via_sink).find_map(|r| {
            let older = self.log.get(r.id)?;
            (older.is_open() && older.key.as_deref() == Some(key)).then_some(r.id)
        })
    }
}

/// Merge `newer` into `older`, two records of one delivery, keeping
/// `older`'s id and place in the log. The path's own record (not the
/// notification the sink saw) is the base: it has the words, what it is
/// about, the job and the conversation. What the other has and the base
/// lacks is kept, and every delivery is kept once.
fn merge(older: &mut Notice, newer: Notice, newer_via_sink: bool) {
    let (mut base, other) =
        if newer_via_sink { (older.clone(), newer) } else { (newer, older.clone()) };
    base.id = older.id;
    if base.text.trim().is_empty() || (base.text == base.title && other.text != other.title) {
        base.text = other.text.clone();
    }
    if base.title.trim().is_empty() {
        base.title = other.title.clone();
    }
    if base.source == "other" {
        base.source = other.source.clone();
    }
    if base.about.is_empty() {
        base.about = other.about.clone();
    }
    if base.detail.chars().count() < other.detail.chars().count() {
        base.detail = other.detail.clone();
    }
    if base.answers.is_empty() && !other.answers.is_empty() {
        base.answers = other.answers.clone();
        base.recommended = other.recommended;
    }
    if base.reply.is_none() {
        base.reply = other.reply.clone();
    }
    base.urgency = base.urgency.max(other.urgency);
    base.job = base.job.or(other.job);
    base.conversation = base.conversation.or(other.conversation);
    base.deadline = base.deadline.or(other.deadline);
    base.expires_at = base.expires_at.or(other.expires_at);
    // Two readings of who may see it: the narrower, which is only a reader
    // holding every scope when they disagree.
    if base.domain != other.domain {
        base.domain = Some("all".to_string());
    }
    base.legacy = true;
    base.held = base.held || other.held;
    base.seen = base.seen || other.seen;
    base.updated_at = base.updated_at.max(other.updated_at);
    for delivery in other.deliveries {
        if !base.deliveries.iter().any(|d| d.channel == delivery.channel && d.ok == delivery.ok) {
            base.deliveries.push(delivery);
        }
    }
    *older = base;
}

/// The words for a notice no longer open, for "That one was already ...".
pub(crate) fn settled_words(state: NoticeState) -> &'static str {
    match state {
        NoticeState::Answered => "answered",
        _ => "settled",
    }
}

impl Service {
    /// The router: see the module docs.
    pub(crate) fn router(&self) -> &NoticeRouter {
        &self.notices
    }

    /// A notice from a source the router delivers itself: record it, and let
    /// [`run`]'s loop decide when and where it reaches the person. A
    /// question an open notice under its key already asks is that notice,
    /// whose id is answered: brought up to date, not told again (see the
    /// module docs).
    pub fn notice(&self, notice: Notice) -> NoticeId {
        self.notices.shared.set_clock(self.clock());
        self.notices.shared.record(notice, &[])
    }

    /// A notice today's own path already delivered, to `sent`: recorded, and
    /// given what the person asked for besides -- a standing request, being
    /// away. With neither, nothing more happens.
    pub fn notice_delivered(&self, mut notice: Notice, sent: &[Channel]) -> NoticeId {
        self.notices.shared.set_clock(self.clock());
        let at = notice.created_at;
        for channel in sent {
            notice.delivered(*channel, true, "", at);
        }
        notice.legacy = true;
        self.notices.shared.record(notice, sent)
    }

    /// Settle the open notice with `key`: resolved, withdrawn or expired,
    /// with why, and no longer held -- a batch, the brief or "while you were
    /// out" must not carry what is over. Whether there was one.
    pub fn settle_notice(&self, key: &str, state: NoticeState, why: &str) -> bool {
        // Read the saved log first when a vault is open, as `notices_now`
        // does: a notice settled after a restart is in the saved log, not
        // yet in memory.
        if let Some(vault) = self.get() {
            self.notices.shared.ensure_loaded(&vault);
        }
        let now = self.now();
        let mut loaded = lock(&self.notices.shared.log);
        let Some(notice) = loaded.log.open_with_key_mut(key) else { return false };
        notice.state = state;
        notice.held = false;
        notice.updated_at = now;
        if !why.is_empty() {
            notice.delivered(Channel::Thread, false, why.to_string(), now);
        }
        loaded.dirty = true;
        drop(loaded);
        // Saved at the loop's next pass rather than its next tick: an answer
        // that came just before a quit is not to come back as a question.
        self.notices.shared.wake.notify_one();
        true
    }

    /// Settle every open notice about `job` -- a follow job stopped, so its
    /// helpers' requests and news are no longer the router's to tell or take
    /// answers for. How many were settled.
    pub fn settle_notices_for_job(
        &self,
        job: jatayu_core::JobId,
        state: NoticeState,
        why: &str,
    ) -> usize {
        if let Some(vault) = self.get() {
            self.notices.shared.ensure_loaded(&vault);
        }
        let now = self.now();
        let mut loaded = lock(&self.notices.shared.log);
        let mut settled = 0;
        for notice in loaded.log.notices.iter_mut().filter(|n| n.is_open() && n.job == Some(job)) {
            notice.state = state;
            notice.held = false;
            notice.updated_at = now;
            if !why.is_empty() {
                notice.delivered(Channel::Thread, false, why.to_string(), now);
            }
            settled += 1;
        }
        if settled > 0 {
            loaded.dirty = true;
        }
        settled
    }

    /// Every notice the router holds for the open vault, oldest first.
    pub fn notices_now(&self) -> Vec<Notice> {
        if let Some(vault) = self.get() {
            self.notices.shared.ensure_loaded(&vault);
        }
        self.notices.shared.snapshot().notices
    }

    /// One notice, by id.
    pub fn notice_by_id(&self, id: NoticeId) -> Option<Notice> {
        if let Some(vault) = self.get() {
            self.notices.shared.ensure_loaded(&vault);
        }
        self.notices.shared.get(id)
    }

    /// Mark notices as looked at in the interface. Empty marks nothing.
    pub fn mark_notices_seen(&self, ids: &[NoticeId]) {
        for id in ids {
            self.notices.shared.update(*id, |n| n.seen = true);
        }
    }

    /// Answer the notice `id` with `answer` (a label or a value of one of
    /// its answers, or -- for one that takes words -- the words), given
    /// through `by`. Runs its reply action; the first answer wins, so a
    /// notice already answered or settled says so and does nothing.
    pub async fn answer_notice(
        self: &Arc<Self>,
        id: NoticeId,
        answer: &str,
        by: Channel,
    ) -> Result<String, String> {
        run::answer(self, id, answer, by).await
    }

    /// Where the person is, as far as the router can tell.
    pub async fn person_now(self: &Arc<Self>) -> PersonNow {
        situation::person_now(self).await
    }
}

/// Whether `notice` must keep being tried on the next channel until it is
/// answered or seen: [`jatayu_core::notice::plan`] said so when it routed
/// it (`escalating` -- a standing request or the person's choice may have
/// made it critical), or it is itself a must-reach notice from a source the
/// router delivers itself. A legacy notice is never escalated on its
/// source's default alone -- a medication reminder is critical by default,
/// and its own path decides how it reaches the person.
pub(crate) fn escalates(notice: &Notice, escalating: &HashSet<NoticeId>) -> bool {
    let must_reach =
        escalating.contains(&notice.id) || (!notice.legacy && notice.urgency == Urgency::Critical);
    must_reach && notice.is_open() && notice.answer.is_none() && !notice.seen && !notice.held
}
