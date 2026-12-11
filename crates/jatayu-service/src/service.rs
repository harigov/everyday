//! The open vault, and everything a caller can do to it.
//!
//! This is what the desktop shell's `AppState` was, minus the window. It holds
//! the vault, the sink its remarks go to, the confirmations the assistant is
//! waiting on, and the record of which requests have already been answered.
//!
//! Three entry points, because three kinds of thing cross the boundary and only
//! one of them is JSON: [`Service::call`] for every ordinary command in the
//! table -- which is most of the surface, and is why the number is not written
//! here; [`Service::put_blob`], [`Service::blob_len`] and
//! [`Service::blob_range`] for bytes; and [`Service::send_message`] for a turn
//! of the assistant, which answers with a stream rather than a value.
//!
//! # What is *not* here
//!
//! Opening a vault, creating one, and choosing which one this session is
//! about. Those decide what the service *is*, and they belong to whatever owns
//! the process -- the shell that has a file picker, or the `serve` command that
//! was given a path. A service is handed a vault; it does not go looking.

use crate::agent::Pending;
use crate::clock::{Clock, SystemClock};
use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{EventSink, Silent};
use crate::idempotency::{Claim, Idempotency};
use crate::runtime::mail::MailRuntime;
use crate::runtime::meeting::MeetingRuntime;
use crate::runtime::routine::RoutineRuntime;
use crate::signin::SignIns;
use crate::supervisor::Supervisor;
use crate::token_cache::TokenCache;
use crate::transfers::Transfers;
use crate::weather_cache::WeatherCache;
use jatayu_core::id::{AccountId, DraftId, MailMessageId, RecordingId, ThreadId};
use jatayu_core::mail::Origin;
use jatayu_core::mail::rate_limit::RateLimitRefusal;
use jatayu_core::{BlobId, CalendarId, Vault};
use jiff::Timestamp;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Instant;

/// The version of the command surface this build speaks.
///
/// A client and a server are the same binary, so skew is a matter of time
/// rather than of configuration. A mismatch is refused with both numbers
/// named, the way a newer database schema is refused rather than written into.
///
/// Bump it when a command is removed, an argument is removed or narrowed, or a
/// result changes shape. Adding a command, or an optional argument, does not:
/// an older client simply does not call it.
///
/// 2: roles became areas -- `list_roles` and the rest of its commands are
/// `list_areas` and so on, `roleId` is `areaId`, and a purpose naming one is
/// `{"type": "area"}`.
///
/// 3: Jatayu 1.0 -- `bring_in_attachments` and `set_transcriber_key` are gone
/// (the speech model's key is `set_model_key`), and `files_status` no longer
/// has `legacy`.
pub const PROTOCOL: u32 = 3;

/// How often a calendar that is failing is tried again. The refresher looks
/// every minute, which is right for one that works -- it is how a reminder's
/// calendar gets checked just before it goes out -- and too often to ask a
/// server that has just said no, most of all somebody else's feed.
const FEED_RETRY_SECS: i64 = 5 * 60;

/// Holds the open vault, if any.
///
/// `None` means no vault has been opened this session. A vault that is open but
/// *locked* is still `Some`: the vault's own lock state governs access, and
/// keeping the handle lets a lock screen name the vault it is guarding.
pub struct Service {
    vault: RwLock<Option<Arc<Vault>>>,
    last_path: RwLock<Option<PathBuf>>,
    events: RwLock<Arc<dyn EventSink>>,
    /// Where every `Timestamp::now()`/`Instant::now()` this service needs
    /// comes from, so a test can hand it one that does not move on its own.
    /// Defaults to [`SystemClock`], for the same reason `events` defaults to
    /// [`Silent`] -- see [`Service::set_clock`].
    clock: RwLock<Arc<dyn Clock>>,
    /// The keyed long-lived tasks this session runs -- mail's future sync
    /// tasks, and nothing yet. Defaults to a supervisor with nowhere to send
    /// its own announcements, exactly as `events` defaults to [`Silent`],
    /// because a `Service` exists for a moment before whatever constructs
    /// the scheduler beside it can hand this a real sink -- see
    /// [`Service::set_supervisor`].
    supervisor: RwLock<Arc<Supervisor>>,
    pending: Arc<Pending>,
    idempotency: Idempotency,
    /// Held across a lock or an unlock *and* the work that follows it.
    ///
    /// `Vault::lock` and [`Service::locked`] are two steps, and so are
    /// `Vault::unlock` and [`Service::unlocked`]. Left to interleave, an
    /// unlock arriving between a lock's two halves leaves a live key with the
    /// session's tasks stopped (or a locked vault with them running). One
    /// mutex makes each pair one step. See [`Service::lock_gate`].
    lock_gate: tokio::sync::Mutex<()>,
    /// Archives on their way out of this vault or into it.
    ///
    /// Here rather than in the domain that uses them for the reason the
    /// assistant's `pending` is: they are session state that has to be
    /// discarded when the vault locks, and the lock is this type's business.
    /// See [`crate::transfers`] for why they are held in memory at all.
    transfers: Arc<Transfers>,
    /// One per calendar that has synced. See [`Service::calendar_sync_turn`].
    calendar_sync: std::sync::Mutex<HashMap<CalendarId, Arc<tokio::sync::Mutex<()>>>>,
    /// The Feed's sources that have already said they are failing, so an
    /// outage is reported once rather than once per attempt -- the courtesy
    /// [`crate::trouble`] extends to a calendar.
    reported_news: RwLock<HashSet<jatayu_core::id::NewsSourceId>>,
    /// Podcasts' downloads and the ranker's pacing -- see
    /// [`crate::news::Listening`].
    pub(crate) listening: crate::news::Listening,
    /// Accounts whose sync has stopped, and what has been said about them.
    /// See [`crate::trouble`].
    sync_trouble: crate::trouble::SyncTrouble,
    /// Calendars with a reminder or a meeting coming round in the next few
    /// minutes, and when: what the reminder tick saw on its last read, for the
    /// calendar refresher. See [`Service::calendars_alerting_soon`].
    upcoming_alerts: std::sync::Mutex<Vec<(CalendarId, i64)>>,
    /// The names the wake word last listened for, so that every recogniser
    /// is told to expect them, not only the wake word's. See
    /// [`crate::speech::expect`].
    pub(crate) wake_names: std::sync::Mutex<Vec<String>>,
    /// How sure what is heard on this computer's microphone must be of being
    /// the owner's voice before it is transcribed, or `None` for not
    /// checking: the app's setting, told here. See [`crate::speech::owner`].
    pub(crate) voice_check: crate::speech::owner::VoiceCheck,
    /// This session's routine bookkeeping -- which runs it is claiming, the
    /// name of whichever is running right now, and which failures it has
    /// already reported. See [`crate::runtime::routine::RoutineRuntime`].
    routines: RoutineRuntime,
    /// OAuth sign-ins in flight, and the tokens a finished one is waiting
    /// under to be claimed into the vault -- see `signin.rs`'s module doc.
    /// Session state for the reason `pending` and `transfers` are: it holds
    /// bearer secrets that must not survive the key that would otherwise
    /// let them be written down.
    sign_ins: Arc<SignIns>,
    /// Cached access tokens, one per account, refreshed on demand. Outlives
    /// any one sign-in -- it is read every time an account's sync task
    /// needs a bearer token, not only while signing in -- but is exactly as
    /// disposable as `sign_ins` for the same reason: nothing in it is a
    /// secret that was not already handed over by a provider a refresh
    /// token can ask again for.
    token_cache: Arc<TokenCache>,
    /// Messages a person has said "show images just this once" to.
    ///
    /// Deliberately not a vault record: the plan's own words are "a
    /// per-message one-off allowance kept in memory" (`docs/plans/mail.md`),
    /// because the whole point of the one-off case is that it does not
    /// outlive the session that granted it -- reopening the app should ask
    /// again, exactly as it would for a sender nobody has trusted for good.
    /// See `mail::view::remote_images_allowed`, which reads this before the
    /// standing allow-list.
    remote_image_once: RwLock<HashSet<jatayu_core::id::MailMessageId>>,
    /// Mail's session state: the open pack store and search index, the
    /// outbox's wake handles and debounce timers, the rate limiter, the
    /// summary cache and the categorise/auto-draft budgets and cursors. See
    /// [`crate::runtime::mail::MailRuntime`], and
    /// [`Service::open_mail`]/[`Service::close_mail`] for the two moments
    /// that open and drop the state inside it.
    mail: MailRuntime,
    /// Documents' session state: the sealed cache of parsed text and the
    /// search index, opened for the vault on first use and dropped at lock.
    /// See [`crate::documents`].
    pub(crate) documents: crate::documents::Slot,
    /// The meeting watcher's and the spool's session state -- which offers
    /// have already been raised, when each recording last had a chunk
    /// appended, and which expiring recordings have already been warned
    /// about. See [`crate::runtime::meeting::MeetingRuntime`].
    meetings: MeetingRuntime,
    /// The meeting briefs prepared this session -- see
    /// [`crate::meeting::brief`]. Unlike `meetings`, cleared on lock and
    /// close: a brief is the vault's own facts.
    meeting_briefs: crate::meeting::brief::Briefs,
    /// This session's short memory of one place's forecast -- see
    /// [`crate::weather_cache`].
    weather_cache: WeatherCache,
    /// Spoken briefings of mail threads, keyed as the summary cache is: by
    /// thread and how many messages it had when the briefing was written. A
    /// briefing is not a summary -- it is written for the ear, at a length
    /// that scales with the thread -- so it has a cache of its own, which
    /// lives here rather than in [`crate::runtime::mail::MailRuntime`]
    /// because listening is not mail's session state. Cleared on
    /// [`Service::close`] exactly as the summary cache is: it is somebody's
    /// correspondence.
    listen_briefings: std::sync::Mutex<std::collections::HashMap<ThreadId, (u32, String)>>,
    /// How the person wants words said, as every voice built here reads them
    /// -- see [`Service::pronunciations`].
    pronunciations: crate::speech::script::Book,
    /// Karma's book being settled off the caller's thread -- see
    /// [`Service::start_refreshers`] -- each holding the vault until done.
    /// [`Service::close`] waits for them: one still running kept the vault's
    /// write lock, and opening it again came up read-only.
    karma_settling: std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The chat links' runner and the last status each reported. See
    /// [`crate::chat`].
    pub(crate) chat: crate::chat::ChatHub,
    /// The background-job worker's session state. See [`crate::jobs`].
    pub(crate) jobs: crate::jobs::JobRuntime,
    /// Where background updates go: the open voice sessions, and what is
    /// held for them during quiet hours. See [`crate::reach`].
    pub(crate) reach: crate::reach::ReachState,
    /// The notices router: everything the assistant tells the person goes
    /// through it. See `crate::notices`.
    pub(crate) notices: crate::notices::NoticeRouter,
    /// The phones that get pushes, and the calls ringing them. See
    /// `crate::push`.
    pub(crate) phones: crate::push::Phones,
    /// Money's session state: bank sign-ins in flight and one sync lock per
    /// link. See [`crate::money::MoneyRuntime`].
    pub(crate) money: crate::money::MoneyRuntime,
    /// The computer the app is running on, as the assistant reaches it:
    /// handed over by the app when it starts, and `None` in a server, the
    /// command line, or a test that did not set one. See [`crate::desk`].
    desk: RwLock<Option<Arc<dyn crate::desk::Desk>>>,
    /// The person at this computer, to ask -- see [`crate::asking`].
    desk_asker: RwLock<Option<Arc<dyn crate::asking::DeskAsker>>>,
    /// The desks of the person's other computers -- see [`crate::desk::hub`].
    pub(crate) desk_hub: crate::desk::hub::DeskHub,
    /// The timers the assistant has set, ringing through `desk`. See
    /// [`crate::desk::timers`].
    pub(crate) timers: crate::desk::timers::Timers,
    /// The proactive assistant's loop, between ticks. See
    /// [`crate::agent::proactive`].
    pub(crate) proactive: crate::agent::proactive::ProactiveRuntime,
    /// What used to be process-wide and is this person's -- see
    /// [`crate::userstate`].
    pub(crate) state: crate::userstate::UserState,
    /// Whose service this is, on a server holding several people's vaults;
    /// `None` on a personal installation. See [`Service::set_user`].
    user: RwLock<Option<jatayu_core::id::UserId>>,
    /// Where this person's files live on such a server, handed to each vault
    /// this service opens. See [`Service::set_layout`].
    layout: RwLock<Option<jatayu_core::host::UserLayout>>,
    /// What this device hears and speaks with instead of the vault's choice.
    /// See [`Service::set_device_speech`].
    device_speech: RwLock<jatayu_core::speech::DeviceSpeech>,
    /// The server's models, for the slots this person left to the server.
    /// See [`Service::set_shared_models`].
    shared_models: RwLock<Option<Arc<dyn jatayu_core::llm::SharedModels>>>,
}

impl Default for Service {
    fn default() -> Self {
        Self::new()
    }
}

impl Service {
    pub fn new() -> Self {
        // Built before the rest of `Self`, rather than read back out of the
        // `clock` field below, because the two budgets below need a `now`
        // of their own before there is a `Self` to read `self.clock` from.
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        Self {
            vault: RwLock::new(None),
            last_path: RwLock::new(None),
            events: RwLock::new(Arc::new(Silent)),
            supervisor: RwLock::new(Arc::new(Supervisor::new(Arc::new(Silent)))),
            pending: Arc::default(),
            pronunciations: crate::speech::script::Book::default(),
            idempotency: Idempotency::default(),
            lock_gate: tokio::sync::Mutex::new(()),
            transfers: Arc::default(),
            calendar_sync: std::sync::Mutex::default(),
            reported_news: RwLock::new(HashSet::new()),
            listening: crate::news::Listening::default(),
            sync_trouble: crate::trouble::SyncTrouble::default(),
            upcoming_alerts: std::sync::Mutex::default(),
            wake_names: std::sync::Mutex::default(),
            voice_check: crate::speech::owner::VoiceCheck::default(),
            routines: RoutineRuntime::default(),
            sign_ins: Arc::new(SignIns::new()),
            token_cache: Arc::new(TokenCache::new()),
            remote_image_once: RwLock::new(HashSet::new()),
            mail: MailRuntime::new(
                clock.now(),
                Self::MAIL_CATEGORIZE_PER_MINUTE,
                Self::MAIL_AUTODRAFT_PER_MINUTE,
                Self::MAIL_SORT_PER_MINUTE,
            ),
            clock: RwLock::new(clock),
            documents: crate::documents::Slot::default(),
            meetings: MeetingRuntime::default(),
            meeting_briefs: crate::meeting::brief::Briefs::default(),
            chat: crate::chat::ChatHub::default(),
            jobs: crate::jobs::JobRuntime::default(),
            reach: crate::reach::ReachState::default(),
            notices: crate::notices::NoticeRouter::default(),
            phones: crate::push::Phones::default(),
            money: crate::money::MoneyRuntime::default(),
            desk: RwLock::new(None),
            desk_asker: RwLock::new(None),
            desk_hub: crate::desk::hub::DeskHub::default(),
            timers: crate::desk::timers::Timers::default(),
            proactive: crate::agent::proactive::ProactiveRuntime::default(),
            state: crate::userstate::UserState::default(),
            user: RwLock::new(None),
            layout: RwLock::new(None),
            device_speech: RwLock::default(),
            shared_models: RwLock::new(None),
            weather_cache: WeatherCache::new(),
            listen_briefings: std::sync::Mutex::default(),
            karma_settling: std::sync::Mutex::default(),
        }
    }

    /// How many threads `jatayu_service::mail::ai`'s categorisation pass may
    /// send to the quick model per rolling minute, across every account.
    pub const MAIL_CATEGORIZE_PER_MINUTE: u32 = 20;
    /// As above, for the auto-draft pass -- lower, because a draft is a
    /// bigger request than a label and a wrong one costs more to notice.
    pub const MAIL_AUTODRAFT_PER_MINUTE: u32 = 5;
    /// As above, for sorting on a decision model -- one short, cheap answer
    /// per thread, so a minute can carry many more of them.
    pub const MAIL_SORT_PER_MINUTE: u32 = 120;

    /// Take up to `want` tokens from the categorisation budget, right now,
    /// and say how many were actually available -- never more than `want`,
    /// and `0` when the budget is empty. What bounds one tick's batch size.
    pub fn mail_categorize_take(&self, want: u32) -> u32 {
        self.mail.categorize_take(self.now(), want)
    }

    pub fn mail_autodraft_take(&self, want: u32) -> u32 {
        self.mail.autodraft_take(self.now(), want)
    }

    /// As [`Service::mail_categorize_take`], for sorting on a decision model.
    pub fn mail_sort_take(&self, want: u32) -> u32 {
        self.mail.sort_take(self.now(), want)
    }

    /// `account`'s asked-for sort of older mail, while one runs.
    pub fn mail_older_sort(&self, account: AccountId) -> Option<crate::mail::sort::OlderSort> {
        self.mail.older_sort(account)
    }

    /// Every sort of older mail still running.
    pub fn mail_older_sorts(&self) -> Vec<(AccountId, crate::mail::sort::OlderSort)> {
        self.mail.older_sorts()
    }

    /// Move `account`'s sort of older mail on, if it is still run `run` --
    /// see `MailRuntime::update_older_sort`.
    pub fn update_mail_older_sort(
        &self,
        account: AccountId,
        run: u64,
        f: impl FnOnce(&mut crate::mail::sort::OlderSort) -> bool,
    ) {
        self.mail.update_older_sort(account, run, f);
    }

    /// When `account`'s recent mail was last read back to the window.
    pub fn mail_sort_full_look(&self, account: AccountId) -> Option<jiff::Timestamp> {
        self.mail.sort_full_look(account)
    }

    /// Remember (or, with `None`, forget) when `account`'s recent mail was
    /// last read back to the window.
    pub fn set_mail_sort_full_look(&self, account: AccountId, at: Option<jiff::Timestamp>) {
        self.mail.set_sort_full_look(account, at);
    }

    /// When `account`'s Inbox and Sent were last read back to the follow-up
    /// window -- see `crate::mail::followup`.
    pub fn mail_follow_up_full_look(&self, account: AccountId) -> Option<jiff::Timestamp> {
        self.mail.follow_up_full_look(account)
    }

    /// Remember (or, with `None`, forget) when `account`'s mail was last read
    /// back to the follow-up window.
    pub fn set_mail_follow_up_full_look(&self, account: AccountId, at: Option<jiff::Timestamp>) {
        self.mail.set_follow_up_full_look(account, at);
    }

    /// The threads the follow-up pass left for later in `account`'s mail --
    /// see `crate::mail::followup::SkipNote`.
    pub(crate) fn mail_follow_up_skips(
        &self,
        account: AccountId,
    ) -> std::collections::HashMap<ThreadId, crate::mail::followup::SkipNote> {
        self.mail.follow_up_skips(account)
    }

    pub(crate) fn set_mail_follow_up_skips(
        &self,
        account: AccountId,
        skips: std::collections::HashMap<ThreadId, crate::mail::followup::SkipNote>,
    ) {
        self.mail.set_follow_up_skips(account, skips);
    }

    /// What the follow-up pass has done for `account` since the app started
    /// -- see `crate::mail::followup::Tally`. Nothing, until its first look.
    pub(crate) fn mail_follow_up_tally(&self, account: AccountId) -> crate::mail::followup::Tally {
        self.mail.follow_up_tally(account)
    }

    pub(crate) fn set_mail_follow_up_tally(
        &self,
        account: AccountId,
        tally: crate::mail::followup::Tally,
    ) {
        self.mail.set_follow_up_tally(account, tally);
    }

    /// When the unattended learning pass last looked -- see
    /// `crate::mail::voicelearn`.
    pub(crate) fn mail_voice_learn_looked(&self) -> Option<Timestamp> {
        self.mail.voice_learn_looked()
    }

    pub(crate) fn set_mail_voice_learn_looked(&self, at: Option<Timestamp>) {
        self.mail.set_voice_learn_looked(at);
    }

    /// Hold this across a read, change and write of the learned voice -- see
    /// `crate::mail::voicelearn`. A plain lock, never held over an `.await`.
    pub(crate) fn voice_learning_lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.mail.voice_learning_lock()
    }

    /// Start, move on or (with `None`) finish `account`'s sort of older mail.
    pub fn set_mail_older_sort(
        &self,
        account: AccountId,
        sort: Option<crate::mail::sort::OlderSort>,
    ) {
        self.mail.set_older_sort(account, sort);
    }

    /// Where `account`'s next categorisation pass should page from -- see
    /// [`crate::runtime::mail::MailRuntime`]'s own docs on the field this
    /// reads.
    pub fn mail_categorize_cursor(&self, account: AccountId) -> Option<String> {
        self.mail.categorize_cursor(account)
    }

    /// Remember `cursor` for `account`'s next categorisation pass, or forget
    /// it (wrapping back to the newest page) when `cursor` is `None`.
    pub fn set_mail_categorize_cursor(&self, account: AccountId, cursor: Option<String>) {
        self.mail.set_categorize_cursor(account, cursor);
    }

    /// As [`Service::mail_categorize_cursor`], for the auto-draft pass.
    pub fn mail_autodraft_cursor(&self, account: AccountId) -> Option<String> {
        self.mail.autodraft_cursor(account)
    }

    /// As [`Service::set_mail_categorize_cursor`], for the auto-draft pass.
    pub fn set_mail_autodraft_cursor(&self, account: AccountId, cursor: Option<String>) {
        self.mail.set_autodraft_cursor(account, cursor);
    }

    /// As [`Service::mail_categorize_cursor`], for the priority pass.
    pub fn mail_priority_cursor(&self, account: AccountId) -> Option<String> {
        self.mail.priority_cursor(account)
    }

    /// As [`Service::set_mail_categorize_cursor`], for the priority pass.
    pub fn set_mail_priority_cursor(&self, account: AccountId, cursor: Option<String>) {
        self.mail.set_priority_cursor(account, cursor);
    }

    /// `account`'s cached [`VoiceProfile`](jatayu_core::mail::voice::VoiceProfile),
    /// if one was read no longer than `max_age` ago -- see
    /// `jatayu_service::mail::voice`.
    pub fn mail_voice_cached(
        &self,
        account: AccountId,
        max_age: jiff::SignedDuration,
    ) -> Option<Arc<jatayu_core::mail::voice::VoiceProfile>> {
        self.mail.voice_cached(account, self.now(), max_age)
    }

    pub fn mail_voice_cache_put(
        &self,
        account: AccountId,
        profile: Arc<jatayu_core::mail::voice::VoiceProfile>,
    ) {
        self.mail.voice_cache_put(account, self.now(), profile);
    }

    /// `thread`'s cached reply suggestions, if `message_count` still matches
    /// what they were written against and they are recent enough that a time
    /// one of them offers is still likely to be free.
    pub fn mail_replies_cached(
        &self,
        thread: ThreadId,
        message_count: u32,
    ) -> Option<Vec<crate::mail::write::ReplySuggestion>> {
        let oldest = self.now() - jiff::SignedDuration::from_hours(1);
        self.mail.replies_cached(thread, message_count, oldest)
    }

    pub fn mail_replies_cache_put(
        &self,
        thread: ThreadId,
        message_count: u32,
        replies: Vec<crate::mail::write::ReplySuggestion>,
    ) {
        self.mail.replies_cache_put(thread, message_count, self.now(), replies);
    }

    /// Whether `thread`'s newest message, `message`, waits on the person's
    /// reply, if the decision model was asked this session -- see
    /// [`crate::mail::followup::waits_on_reply`].
    pub fn mail_reply_wanted(&self, thread: ThreadId, message: MailMessageId) -> Option<bool> {
        self.mail.reply_wanted(thread, message)
    }

    pub fn set_mail_reply_wanted(&self, thread: ThreadId, message: MailMessageId, waits: bool) {
        self.mail.set_reply_wanted(thread, message, waits);
    }

    /// When asking the decision model whether a thread waits on a reply last
    /// failed, if it has since the last time it answered.
    pub fn mail_reply_question_failed(&self) -> Option<jiff::Timestamp> {
        self.mail.reply_question_failed()
    }

    pub fn set_mail_reply_question_failed(&self, at: Option<jiff::Timestamp>) {
        self.mail.set_reply_question_failed(at);
    }

    /// Forget what was measured of `account`'s writing, for when what that was
    /// measured with has changed: a signature, which is not their writing, may
    /// be in it otherwise as their sign-off.
    pub fn mail_voice_cache_forget(&self, account: AccountId) {
        self.mail.voice_cache_forget(account);
    }

    /// Forget every suggested reply: what they were written from has changed,
    /// and a person who just changed it reopens a thread to see the difference.
    pub fn mail_replies_cache_clear(&self) {
        self.mail.replies_cache_clear();
    }

    /// `thread`'s cached summary, if one exists and `message_count` still
    /// matches what it was written against -- see
    /// [`crate::runtime::mail::MailRuntime`]'s own docs on the field this
    /// reads.
    pub fn mail_summary_cached(&self, thread: ThreadId, message_count: u32) -> Option<String> {
        self.mail.summary_cached(thread, message_count)
    }

    pub fn mail_summary_cache_put(&self, thread: ThreadId, message_count: u32, summary: String) {
        self.mail.summary_cache_put(thread, message_count, summary);
    }

    /// `thread`'s cached spoken briefing, if one was written against
    /// `message_count` messages -- the same rule as
    /// [`Self::mail_summary_cached`].
    pub fn listen_briefing_cached(&self, thread: ThreadId, message_count: u32) -> Option<String> {
        let cache = self.listen_briefings.lock().unwrap();
        cache.get(&thread).filter(|(n, _)| *n == message_count).map(|(_, s)| s.clone())
    }

    pub fn listen_briefing_cache_put(&self, thread: ThreadId, message_count: u32, text: String) {
        self.listen_briefings.lock().unwrap().insert(thread, (message_count, text));
    }

    /// A still-fresh cached forecast for `place` -- see
    /// [`crate::weather_cache::WeatherCache`]'s own doc on how long "fresh"
    /// is and why it exists.
    pub fn weather_cached(&self, place: &str) -> Option<jatayu_core::weather::Report> {
        self.weather_cache.get(place, self.now())
    }

    pub fn weather_cache_put(&self, place: &str, report: jatayu_core::weather::Report) {
        self.weather_cache.put(place, self.now(), report);
    }

    /// OAuth sign-ins this session is driving, or has already finished
    /// driving and is holding tokens for -- see `signin.rs`.
    pub fn sign_ins(&self) -> Arc<SignIns> {
        self.sign_ins.clone()
    }

    /// This session's cached access tokens -- see `token_cache.rs`.
    pub fn token_cache(&self) -> Arc<TokenCache> {
        self.token_cache.clone()
    }

    /// Mail's pack store, if the vault is unlocked and it opened cleanly.
    /// What `jatayu-app`'s protocol routes and the outbox's attachment
    /// paths reach raw messages through -- see `mail::sync::wiring`.
    pub fn packs(&self) -> Option<Arc<dyn jatayu_core::packstore::PackStore>> {
        self.mail.packs()
    }

    /// Mail's search index, if the vault is unlocked and it opened cleanly.
    /// What `search_mail` and the interface's search box both reach through
    /// -- see `mailsearch`'s module docs on why the two must never disagree.
    pub fn mail_index(&self) -> Option<Arc<dyn jatayu_core::MailSearch>> {
        self.mail.index()
    }

    /// Every account's sync progress, if the vault is unlocked. `None` only
    /// when no vault has ever been unlocked this session; once opened, the
    /// registry itself answers an account nobody has synced yet with
    /// [`crate::mail::sync::status::Phase::Idle`] rather than being absent.
    pub fn mail_statuses(&self) -> Option<crate::mail::sync::status::StatusRegistry> {
        self.mail.statuses()
    }

    /// The cached answer to `unread_counts`, if the vault is unlocked --
    /// see `mail::sync::unread_cache`'s module docs for what it caches and
    /// the two writes that invalidate it.
    pub fn mail_unread_cache(&self) -> Option<Arc<crate::mail::sync::unread_cache::UnreadCache>> {
        self.mail.unread_cache()
    }

    /// The contact index `suggest_addresses` reads, if the vault is
    /// unlocked -- see `mail::sync::contacts`'s module docs.
    pub fn mail_contacts(&self) -> Option<Arc<crate::mail::sync::contacts::ContactIndex>> {
        self.mail.contacts()
    }

    /// `account`'s unread count per mailbox, through the cache
    /// [`Service::mail_unread_cache`] answers -- what a future
    /// `unread_counts` command, and the assistant's own mail tools, should
    /// read instead of calling `Vault::mail_unread_counts` directly.
    pub fn mail_unread_counts(
        &self,
        account: AccountId,
    ) -> CommandResult<Vec<(jatayu_core::id::MailboxId, u64)>> {
        let vault = self.require()?;
        let cache = self
            .mail_unread_cache()
            .ok_or_else(|| CommandError::new(codes::NO_VAULT, "mail is not open"))?;
        Ok(cache.get_or_compute(account, || vault.mail_unread_counts(account))?)
    }

    /// Replace what [`Service::packs`], [`Service::mail_index`] and
    /// [`Service::mail_statuses`] answer. `mail::sync::wiring`'s own door into
    /// this session state -- see it for why the field itself stays private.
    pub(crate) fn set_mail_state(&self, state: Option<crate::mail::sync::wiring::MailState>) {
        self.mail.set_state(state);
    }

    /// Open mail's pack store and search index against `vault`, and -- if
    /// this process holds the vault's write claim -- register a supervised
    /// sync task for every account with `services.mail` on. See
    /// `mail::sync::wiring::open`.
    ///
    /// Idempotent: opening what is already open (an unlock racing a second
    /// call, or `Service::set` catching a vault that was already unlocked)
    /// replaces the state with an equivalent fresh copy rather than erroring,
    /// the same tolerance [`crate::supervisor::Supervisor::ensure`] has for
    /// asking twice.
    pub(crate) fn open_mail(self: &Arc<Self>, vault: &Arc<jatayu_core::Vault>) {
        // `wiring::open`'s return value is the handle of a one-time refill
        // it queues when the index started empty -- see that function's own
        // docs. Dropped here deliberately: it is meant to run detached, and
        // is returned at all only so a test can await it directly.
        let _ = crate::mail::sync::wiring::open(self, vault);
    }

    /// Drop mail's pack store and search index. See `mail::sync::wiring::close`.
    pub(crate) fn close_mail(&self) {
        crate::mail::sync::wiring::close(self);
    }

    /// Send what this service has to say somewhere.
    ///
    /// Settable after construction rather than taken in `new`, because the
    /// shell's sink needs an `AppHandle` that does not exist until Tauri has
    /// built the app, and the service has to exist before that to be handed to
    /// it. A service with no sink drops its remarks, which is the right
    /// behaviour for the CLI.
    pub fn set_events(&self, sink: Arc<dyn EventSink>) {
        // Every desktop notification passes the notices router on its way
        // through, which records it and hands it on unchanged -- see
        // `crate::notices::sink`.
        let sink = self.notices.wrap(sink);
        *self.events.write().unwrap() = sink.clone();
        // The supervisor raises its own change events -- see `set_events`'s
        // own doc -- and `jatayu-app` composes a fresh fanout every time a
        // paired device or an MCP client connects, so the sink this started
        // with is not the only one it will ever need.
        self.supervisor().set_events(sink);
    }

    pub fn events(&self) -> Arc<dyn EventSink> {
        self.events.read().unwrap().clone()
    }

    /// Replace the clock this service reads "now" from.
    ///
    /// Only a test calls this -- see `jatayu_service::clock`'s module doc
    /// for why a fake clock, not `tokio::time::pause`, is how a time-dependent
    /// service behaviour (a proposal's expiry, a routine's due check) is
    /// proven without an actual sleep.
    pub fn set_clock(&self, clock: Arc<dyn Clock>) {
        let now = clock.now();
        *self.clock.write().unwrap() = clock.clone();
        // The notices router keeps its own handle, for the sink's records
        // made outside any `Service` call.
        self.notices.shared.set_clock(clock);
        // The mail budgets were seeded from whichever clock was current when
        // this service was built, and a token bucket will not refill from a
        // moment earlier than the one it last saw. Left alone, a clock set in
        // the past would let the categorise and auto-draft passes spend their
        // opening capacity and then hand out nothing for the rest of the run,
        // with no error to explain why the work stopped.
        self.mail.reseed_budgets(now);
    }

    /// Hand over this computer's desktop, so that a turn somebody takes at
    /// it may act on it. The app's, once, as it starts. See [`crate::desk`].
    pub fn set_desk(&self, desk: Arc<dyn crate::desk::Desk>) {
        *self.desk.write().unwrap_or_else(|e| e.into_inner()) = Some(desk);
    }

    /// This computer's desktop, when the app has handed it over.
    pub fn desk(&self) -> Option<Arc<dyn crate::desk::Desk>> {
        self.desk.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Hand over a way to ask the person at this computer, so the assistant's
    /// questions reach them on the panel as well as in their chat. The app's,
    /// once, as it starts. See [`crate::asking`].
    pub fn set_desk_asker(&self, asker: Arc<dyn crate::asking::DeskAsker>) {
        *self.desk_asker.write().unwrap_or_else(|e| e.into_inner()) = Some(asker);
    }

    /// The way to ask the person at this computer, when the app has handed one
    /// over and the person wants the assistant's questions there
    /// ([`crate::asking::DeskAsker::wanted`]).
    pub fn desk_asker(&self) -> Option<Arc<dyn crate::asking::DeskAsker>> {
        let desk = self.desk_asker.read().unwrap_or_else(|e| e.into_inner()).clone();
        desk.filter(|desk| desk.wanted())
    }

    pub fn clock(&self) -> Arc<dyn Clock> {
        self.clock.read().unwrap().clone()
    }

    /// Wall-clock time, through this service's clock. What every call site
    /// that used to read `jiff::Timestamp::now()` directly now reads instead.
    pub fn now(&self) -> Timestamp {
        self.clock().now()
    }

    /// Make this the service of `user`, on a server holding several people's
    /// vaults. Set once, before the vault is opened; a personal installation
    /// never calls it.
    pub fn set_user(&self, user: jatayu_core::id::UserId) {
        *self.user.write().unwrap() = Some(user);
    }

    /// Whose service this is, or `None` on a personal installation.
    pub fn user(&self) -> Option<jatayu_core::id::UserId> {
        *self.user.read().unwrap()
    }

    /// Where this person's files live on a server -- see
    /// [`jatayu_core::host::UserLayout`]. Set before the vault is opened.
    pub fn set_layout(&self, layout: jatayu_core::host::UserLayout) {
        self.state.browser.set_profiles(Some(layout.scratch.join("browser")));
        *self.layout.write().unwrap() = Some(layout);
    }

    /// This person's layout, or `None` on a personal installation.
    pub fn layout(&self) -> Option<jatayu_core::host::UserLayout> {
        self.layout.read().unwrap().clone()
    }

    /// The server's models, for the slots this person has not set -- see
    /// [`jatayu_core::llm::SharedModels`]. Handed to the vault now if one is
    /// open, and to every vault opened after.
    pub fn set_shared_models(&self, shared: Option<Arc<dyn jatayu_core::llm::SharedModels>>) {
        if let Some(vault) = self.get() {
            vault.set_shared_models(shared.clone());
        }
        *self.shared_models.write().unwrap() = shared;
    }

    /// What this device hears and speaks with instead of the vault's choice,
    /// as the app that runs on it keeps it: handed to the vault now if one is
    /// open, and to every vault opened after. See
    /// [`Vault::set_device_speech`].
    pub fn set_device_speech(&self, choice: jatayu_core::speech::DeviceSpeech) {
        if let Some(vault) = self.get() {
            vault.set_device_speech(choice.clone());
        }
        *self.device_speech.write().unwrap() = choice;
    }

    /// The person's time zone: the open vault's [`Vault::zone`], or the
    /// machine's when no vault is open. On a personal installation always the
    /// machine's, exactly as before servers held several people.
    pub fn zone(&self) -> jiff::tz::TimeZone {
        self.get().map(|vault| vault.zone()).unwrap_or_else(jiff::tz::TimeZone::system)
    }

    /// The IANA name of [`Service::zone`], or `"UTC"`: what a record's `tz`
    /// field is stamped with.
    pub fn zone_name(&self) -> String {
        self.zone().iana_name().unwrap_or("UTC").to_string()
    }

    /// Today in [`Service::zone`], by this service's clock -- so a test's
    /// fake clock moves it too.
    pub fn today(&self) -> jiff::civil::Date {
        self.now().to_zoned(self.zone()).date()
    }

    /// Now in [`Service::zone`], by this service's clock.
    pub fn now_zoned(&self) -> jiff::Zoned {
        self.now().to_zoned(self.zone())
    }

    /// Monotonic time, through this service's clock. What every call site
    /// that used to read `std::time::Instant::now()` directly now reads
    /// instead.
    pub fn instant(&self) -> Instant {
        self.clock().instant()
    }

    /// Replace the supervisor this service hooks lock and unlock to.
    ///
    /// Called once, wherever the scheduler is spawned -- `jatayu-app`'s
    /// `setup` and the CLI's `serve` -- because that is the earliest point
    /// either owns both a `Service` whose sink is final and a runtime to
    /// spawn a supervised task's first attempt on. Nothing before that
    /// point can lock or unlock a vault for real, so the placeholder
    /// [`Service::new`] built has nothing to have missed.
    pub fn set_supervisor(&self, supervisor: Arc<Supervisor>) {
        *self.supervisor.write().unwrap() = supervisor;
    }

    pub fn supervisor(&self) -> Arc<Supervisor> {
        self.supervisor.read().unwrap().clone()
    }

    pub fn pending(&self) -> Arc<Pending> {
        self.pending.clone()
    }

    /// The person's pronunciations, shared by every voice built here
    /// ([`Service::speech_synthesiser`]): filled from the vault as each voice
    /// is built, and changed at once when a pronunciation is saved or
    /// removed, so a voice in use -- a conversation in which the person has
    /// just said how a name is said -- says it their way from its next
    /// sentence.
    pub fn pronunciations(&self) -> crate::speech::script::Book {
        self.pronunciations.clone()
    }

    pub fn transfers(&self) -> Arc<Transfers> {
        self.transfers.clone()
    }

    /// Say the vault has locked, and act on it.
    ///
    /// Every path that locks calls this rather than raising the event itself,
    /// because there is now something that *must* happen alongside the event:
    /// an export in flight is a plaintext copy of the vault held in memory,
    /// and it has to go when the key does. One method rather than a rule to
    /// remember in three places, one of which is a scheduler nobody is
    /// watching.
    ///
    /// Every one of this session's supervised tasks stops too, because a
    /// locked vault has no key for a sync task to write with -- see
    /// `supervisor.rs`'s module doc. Their factories stay registered, so
    /// [`Service::unlocked`] starts the same ones again.
    pub async fn locked(&self) {
        // Answers kept for retries are the vault's own words, held in the
        // clear; a retry after a lock must run, not be answered from them.
        self.idempotency.clear();
        // Recordings decrypted to be transcribed: the key is gone, and so
        // must the plaintext be, a crash or a long-running transcription
        // notwithstanding.
        if let Some(vault) = self.get() {
            let root = match vault.layout() {
                Some(layout) => layout.scratch,
                None => jatayu_core::files::disk::scratch_base(vault.path()),
            };
            crate::scratch::clear_decrypted(&root);
            crate::extract::queue::clear_scratch(&root);
        }
        self.transfers.clear();
        self.sign_ins.clear();
        // A bank sign-in in flight holds a Plaid link token, a bearer
        // credential for as long as it lives.
        self.money.on_lock();
        // A brief is the vault's own facts -- mail, notes, who somebody is.
        self.meeting_briefs.clear();
        // This person's, and only this person's: scaled copies of covers and
        // pictures held in the clear; the assistant's browsers (whatever a
        // page has open in one is part of a conversation the key no longer
        // unlocks); live MCP clients, which hold tokens read out of the
        // vault; and a backup, which holds keys derived from the vault's --
        // it stops at its next look, and leaves what it sent for the next
        // one. See `UserState::on_lock`.
        self.state.on_lock();
        // Unsubscribe headers read back out of message bytes, kept in the
        // clear for the life of the process.
        crate::mail::unsubscribe::forget_read_back();
        self.token_cache.clear().await;
        self.supervisor().stop_all().await;
        // After the tasks that were writing through it have stopped, never
        // before: a pack store or index pulled out from under a sync task
        // still mid-batch is a bug this ordering exists to make impossible
        // rather than a race to get right twice.
        self.close_mail();
        self.documents.close();
        // The decrypted copies of sealed files opened in other programs are
        // gone too, but not by anything here: `Vault::lock`, which every path
        // that reaches this has just called, deletes them.
        self.events().lock_state(true);
    }

    /// Start what keeps the open vault's subscriptions current: the Feed's
    /// refresher and the calendars', one supervised task each, started on the
    /// first unlock and restarted by `restart_registered` on every one after.
    /// Only where this process may write, as with chat: a refresh stores what it
    /// fetched.
    ///
    /// [`Service::unlocked`] calls this, and so does a shell after setting a vault
    /// that is already usable, which is never unlocked: one with no password, or
    /// one just created. Not [`Service::set`], which every test calls, most of
    /// them with no runtime to start a task on.
    pub fn start_refreshers(self: &Arc<Self>) {
        let Some(vault) = self.get() else { return };
        if vault.is_unlocked() && vault.is_writable() {
            crate::news::ensure_task(self, &vault);
            crate::news::downloads::ensure_task(self, &vault);
            crate::news::rank::ensure_task(self, &vault);
            crate::news::transcribe::ensure_task(self, &vault);
            crate::news::audio::ensure_task(self, &vault);
            crate::calendar_refresh::ensure_task(self, &vault);
            crate::money::ensure_task(self, &vault);
            crate::backup::task::ensure_task(self, &vault);
            crate::files::task::ensure_task(self, &vault);
            crate::documents::task::ensure_task(self, &vault);
            crate::extract::queue::ensure_task(self, &vault);
            crate::catalogue::task::ensure_task(self, &vault);
            // Karma's book: started on the first of these, and the days old
            // enough to settle settled -- the only writes Karma makes, kept
            // out of the report, which is a read. Off the caller's thread,
            // since a long absence is a few weeks of records to score.
            // The person's own day, not the machine's: on a server in another
            // zone the machine's midnight would settle a day still going.
            let today = self.today();
            let settling = tokio::task::spawn_blocking(move || {
                if let Err(e) = vault.settle_karma(today) {
                    tracing::warn!(error = %e, "could not settle Karma");
                }
            });
            let mut pending = self.karma_settling.lock().unwrap();
            pending.retain(|settle| !settle.is_finished());
            pending.push(settling);
        }
    }

    /// Take the one lock that makes a vault's lock-and-clean-up (or
    /// unlock-and-start) a single step, held until the guard is dropped.
    pub(crate) async fn lock_gate(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock_gate.lock().await
    }

    /// [`Service::lock_gate`] for a caller on a thread of its own (the app's
    /// start-up and keychain auto-unlock run in `spawn_blocking`), so the
    /// unlock and the start of the supervised tasks that follows it cannot be
    /// split by a lock or the idle auto-lock. Never call it from async code:
    /// it blocks the thread, and tokio refuses that on a runtime thread.
    pub fn lock_gate_blocking(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock_gate.blocking_lock()
    }

    /// Say the vault has unlocked, and act on it.
    ///
    /// The other half of [`Service::locked`]: every task that was running
    /// when the vault locked, and nothing else, starts again. A vault
    /// nobody has ever registered a task on -- every vault today, since
    /// phase 0 wires this mechanism without using it -- does nothing here,
    /// which is the point: this is where mail's account tasks will start
    /// once there is an account to start one for, and nothing about that
    /// day needs this method to change.
    pub fn unlocked(self: &Arc<Self>) {
        let Some(vault) = self.get() else { return };
        // Which apps are switched off, before anything below can notify: the
        // router's sink holds back a notification about one of them, and the
        // first mail sync can post one before the router's own loop looks.
        self.router().apps_changed(vault.apps_off());
        // Before the tasks that write through it start, mirroring
        // `locked`'s own ordering: an account's sync task registered by
        // `open_mail` reaches `Service::packs`/`Service::mail_index` on its
        // very first poll, and both must already answer `Some`.
        self.open_mail(&vault);
        self.supervisor().restart_registered();
        self.start_refreshers();
        // Chat links, last of the supervised tasks, because it has the final
        // say: `restart_registered` brings back every task that was stopped
        // by the lock, including one whose link has since been switched off
        // or removed (the supervisor cannot forget a factory), and
        // `reconcile` stops those again and starts whichever the settings
        // ask for that nothing has registered yet. Only a process that holds
        // the vault's write claim does it, the way mail's account tasks are
        // registered: a reply the bot sends is a write, and a second window
        // that merely reads must not answer the same phone.
        if vault.is_writable() {
            crate::chat::reconcile(self, &vault);
            // Dreams made before every dream thought hard -- on the large
            // model, at `DREAM_EFFORT` -- brought up to date, once each.
            if vault.supports_routines()
                && let Err(e) = vault.upgrade_dream_routines()
            {
                tracing::warn!(error = %e, "could not bring the dreams up to date");
            }
        }
        // A recording stuck in `Stage::Recording` with nothing left to
        // capture it -- the app quit, the machine slept through a lock,
        // this is a fresh process -- is found and moved on here, the same
        // moment mail's own account tasks pick back up. See
        // `jatayu_service::meeting::spool::recover`.
        crate::meeting::spool::recover(self, &vault);
        // Background jobs queued while the vault was locked, or left
        // half-done by a process that stopped: the worker looks now rather
        // than at its next fallback tick.
        self.wake_jobs();
        self.events().lock_state(false);
    }

    // ---- the outbox -------------------------------------------------------
    //
    // Three small pieces of session state `jatayu_service::domains::mail`'s
    // write commands and the sync agent's per-account task both reach for --
    // see `crates/jatayu-service/src/mail/outbox.rs`'s module docs for exactly
    // how the sync agent is meant to call `drain_outbox` alongside these.

    /// The [`tokio::sync::Notify`] `account`'s sync task should
    /// `.notified().await` on between polls, woken by
    /// [`Service::notify_outbox`]. Get-or-create: whichever of the sync task
    /// or a write command asks first creates the handle, and the other
    /// shares it.
    pub fn outbox_notify(&self, account: AccountId) -> Arc<tokio::sync::Notify> {
        self.mail.outbox_notify(account)
    }

    /// Wake `account`'s sync task to drain the outbox now, rather than
    /// leaving whatever it just enqueued to wait for the next `IDLE` wake or
    /// timer tick. Every write command that touches the outbox calls this
    /// once per distinct account it enqueued an op for.
    pub fn notify_outbox(&self, account: AccountId) {
        self.outbox_notify(account).notify_one();
    }

    /// The one place "a mail write just happened for `account`" is said,
    /// shared by a person's own click (`domains::mail`'s `batch_op` and
    /// `send_draft`) and an assistant's or MCP's, through
    /// [`jatayu_core::agent::tools::ToolContext::after_mail_write`]
    /// (wired to this in `agent.rs` and `domains::meta`). Two things,
    /// always together: [`Service::notify_outbox`], so the write's own
    /// outbox op (if it enqueued one) is drained the moment it can be
    /// rather than at the next `IDLE` wake or timer tick, and dropping
    /// `account`'s cached unread counts, so the next read recomputes them
    /// rather than answering with what was true before this write.
    ///
    /// Invalidating unconditionally, even for a write that could not
    /// possibly have moved the read/unread line, is the same cheap,
    /// always-correct choice `domains::mail::batch_op`'s own comment
    /// already made for exactly that reason: a `match` on what changed,
    /// kept in step by hand with every mutating mail tool that exists, costs
    /// more to get right than one avoidable recompute ever does. Called
    /// from two doors rather than duplicated in each, per the finding that
    /// added this: a person's write and an agent's write must not be able
    /// to drift on what "after a mail write" means.
    pub fn notify_mail_write(&self, account: AccountId) {
        self.notify_outbox(account);
        if let Some(cache) = self.mail_unread_cache() {
            cache.invalidate(account);
        }
    }

    /// Should this draft append to the server's Drafts folder right now?
    /// `true` no more than once every thirty seconds per draft -- the
    /// coalescing `docs/plans/mail.md`'s phase 3 section asks `save_draft`
    /// to do, so that autosaving on every keystroke does not flood the
    /// account's Drafts folder with one `APPEND` per keystroke. Answering
    /// `true` also records `now` as this draft's last append, so the very
    /// next call within the window answers `false`.
    pub fn draft_append_due(&self, draft: DraftId, now: Timestamp) -> bool {
        self.mail.draft_append_due(draft, now)
    }

    /// The one gate every mail-op enqueue passes through, per the plan's
    /// risk table: *"the assistant floods the outbox... exceeding it is an
    /// error the model reads."* `origin` and `turn` are exactly
    /// [`jatayu_core::mail::RateLimitState::check`]'s own two arguments; this only adds the
    /// per-caller bucket, keyed by the conversation or client
    /// [`Origin::is_rate_limited`](jatayu_core::mail::Origin::is_rate_limited)
    /// names, and the numbers below.
    ///
    /// `Origin::Person` and `Origin::Routine` return `Ok(())` immediately,
    /// without ever touching the limiter or reading `turn` -- see
    /// `Origin::is_rate_limited`'s own docs for why a person's clicking and
    /// a routine's rare, bounded run are not the flood risk this exists
    /// for. Nothing in phase 3 constructs an `Assistant` or `Mcp` origin --
    /// that arrives with phase 5 -- but every write command already calls
    /// this before it enqueues, so the day one does, it is already checked.
    pub fn check_mail_rate_limit(&self, origin: &Origin, turn: &str) -> CommandResult<()> {
        if !origin.is_rate_limited() {
            return Ok(());
        }
        let key = match origin {
            Origin::Assistant { conversation } => format!("assistant:{conversation}"),
            Origin::Mcp { client } => format!("mcp:{client}"),
            Origin::Person | Origin::Routine { .. } => return Ok(()),
        };
        let now = self.now();
        self.mail.check_rate_limit(key, turn, now).map_err(|refusal| {
            let message = match refusal {
                RateLimitRefusal::PerTurn => {
                    "too many mail actions in this turn; wait for the next one"
                }
                RateLimitRefusal::PerMinute => {
                    "too many mail actions in the last minute; slow down"
                }
            };
            CommandError::new(codes::RATE_LIMITED, message)
        })
    }

    // ---- the vault ------------------------------------------------------

    /// Make `vault` the one this service is about.
    ///
    /// Does not record it as the vault to reopen: that pointer lives in the
    /// user's own config directory, and every test that builds a `Service`
    /// calls this. Only the desktop shell reopens a vault from the pointer, so
    /// only the desktop shell writes it -- see [`Service::remember`].
    pub fn set(self: &Arc<Self>, vault: Vault) -> Arc<Vault> {
        // On a server holding several people's vaults: where this person's
        // files go, and whose models fill the slots they left -- told to the
        // vault before anything below reads a path or a model.
        if let Some(layout) = self.layout() {
            vault.set_layout(layout);
        }
        if let Some(shared) = self.shared_models.read().unwrap().clone() {
            vault.set_shared_models(Some(shared));
        }
        vault.set_device_speech(self.device_speech.read().unwrap().clone());
        let vault = Arc::new(vault);
        *self.vault.write().unwrap() = Some(vault.clone());
        // Decrypted copies of sealed files, and staged sealed uploads, that a
        // run which quit without locking (a crash, a kill, a power cut) left in
        // the cache directory. Cleared here, as the vault is opened and
        // whether or not it is ever unlocked this time: the files task's own
        // sweep only runs unlocked, and an hour in. They are named by the
        // vault's path, so no key is needed to find them. Best effort; the
        // hourly sweep tries again.
        if let Err(e) = vault.sweep_left_behind_plaintext(crate::files::task::STALE_PLAINTEXT) {
            tracing::debug!(error = %e, "files: could not clear plaintext left from an earlier run");
        }
        // An unencrypted vault -- and one an OS keychain unlocks moments
        // after this returns, see `jatayu-app`'s `bootstrap` -- is usable
        // the instant it is set, before anything calls `Service::unlocked`
        // for it. Mail's storage, and the sync tasks that write through it,
        // must start exactly as promptly as everything else does.
        if vault.is_unlocked() {
            self.open_mail(&vault);
            // Chat links likewise -- see `crate::chat::reconcile`. A no-op
            // until a runner is installed, which the shells do after setting
            // the vault; `set_chat_runner` reconciles again then.
            if vault.is_writable() {
                crate::chat::reconcile(self, &vault);
            }
        }
        vault
    }

    /// Close the open vault, releasing its write lock.
    ///
    /// Must happen *before* another vault is opened, and matters even when the
    /// other vault is the same one. The lock is an OS lock on an open file
    /// description, so a second `open` of a path this process already holds
    /// conflicts with itself: without this, choosing the currently-open vault
    /// from the picker would quietly reopen it read-only.
    ///
    /// Only this handle is dropped. A command already running still holds its
    /// own `Arc`, and the lock goes when that finishes -- which is why the open
    /// that follows must tolerate losing the race and coming up read-only
    /// rather than failing.
    ///
    /// `async`, and stops every one of this session's supervised tasks
    /// before anything else -- the same ordering [`Service::locked`] keeps,
    /// and for the same reason: a mail account's sync task writes through
    /// the pack store and search index [`Service::close_mail`] is about to
    /// drop, and letting one keep running against storage that has just
    /// gone out from under it is a bug this ordering exists to make
    /// impossible rather than a race to get right twice. Matters here even
    /// though `close` does not itself lock a vault, because a window
    /// switching to a different vault, or going remote (`jatayu-app`'s
    /// `AppState::connect`), leaves this process holding no vault at all --
    /// and an account task that outlived that would be writing through
    /// storage nothing points at any more.
    pub async fn close(&self) {
        self.transfers.clear();
        self.sign_ins.clear();
        self.state.hub.close_all();
        self.money.on_lock();
        self.token_cache.try_clear();
        self.calendar_sync.lock().unwrap().clear();
        self.reported_news.write().unwrap().clear();
        self.listening.clear();
        self.sync_trouble.clear();
        self.upcoming_alerts.lock().unwrap().clear();
        self.routines.on_lock();
        self.remote_image_once.write().unwrap().clear();
        // Nothing to do, today -- see `MeetingRuntime::on_lock`'s own doc
        // for why meeting session state outlives a close, and why this is
        // called anyway.
        self.meetings.on_lock();
        self.meeting_briefs.clear();
        self.state.covers.forget();
        // The scheduler's once-in-a-while marks belong to the vault being let
        // go: the next one looks a week ahead and sweeps at its first chance.
        self.state.sched.reset();
        self.supervisor().stop_all().await;
        self.close_mail();
        // An index open that began a moment ago holds the vault until it is
        // done; the vault must be let go before this returns.
        let opens = self.state.search_opens.clone();
        let _ = tokio::task::spawn_blocking(move || opens.wait()).await;
        self.documents.close();
        self.mail.on_lock();
        self.listen_briefings.lock().unwrap().clear();
        self.forget_wake_names();
        let settling = std::mem::take(&mut *self.karma_settling.lock().unwrap());
        for settle in settling {
            let _ = settle.await;
        }
        let previous = self.vault.write().unwrap().take();
        if let Some(vault) = &previous {
            // Drop the key and the decrypted index now rather than whenever the
            // last `Arc` happens to go. This also deletes the decrypted copies
            // of sealed files that other programs were given, and the staged
            // sealed uploads: see `Vault::lock`.
            vault.lock();
        }
        drop(previous);
    }

    pub fn get(&self) -> Option<Arc<Vault>> {
        self.vault.read().unwrap().clone()
    }

    /// The open vault, or a `no_vault` error a caller can route on.
    pub fn require(&self) -> CommandResult<Arc<Vault>> {
        self.get().ok_or_else(|| CommandError::new(codes::NO_VAULT, "no vault is open"))
    }

    /// The open vault, refusing if it is locked.
    ///
    /// For the commands that put a request on the network. A locked vault is
    /// not a technical obstacle to a web search -- nothing about it touches
    /// storage -- but the lock screen must not be a place from which requests
    /// leave the machine.
    pub fn require_unlocked(&self) -> CommandResult<Arc<Vault>> {
        let vault = self.require()?;
        if !vault.is_unlocked() {
            return Err(CommandError::from(jatayu_core::Error::Locked));
        }
        Ok(vault)
    }

    /// `require`, then `blocking`, for the command body that is only ever
    /// those two steps around one call to the vault.
    ///
    /// The shape this replaces was written out by hand well over a hundred
    /// times: `let vault = svc.require()?;` followed by a `blocking` call
    /// whose closure does nothing but call one method and let `?` turn its
    /// error into a [`CommandError`]. Naming the pair turns that into one
    /// line, and leaves alone the bodies that are not that shape -- a check
    /// before the vault call, or two calls to it -- because those still have
    /// something of their own to say about the order the two steps happen in.
    pub async fn on_vault<T, F>(&self, f: F) -> CommandResult<T>
    where
        F: FnOnce(&Vault) -> jatayu_core::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        let vault = self.require()?;
        blocking(move || Ok(f(&vault)?)).await
    }

    /// The vault to open on startup: the one this session already touched, or
    /// the one the previous session left behind.
    pub fn last_path(&self) -> Option<PathBuf> {
        let in_memory = self.last_path.read().unwrap().clone();
        in_memory.or_else(jatayu_vault::last_vault)
    }

    /// Record `path` as the vault to reopen, in memory and on disk.
    ///
    /// Failing to write the pointer is not worth failing the open that prompted
    /// it: the vault is fine, the next launch just starts at the default
    /// location.
    pub fn remember(&self, path: &Path) {
        *self.last_path.write().unwrap() = Some(path.to_path_buf());
        if let Err(e) = jatayu_vault::remember_vault(path) {
            tracing::warn!(error = %e, "could not record the last vault path");
        }
    }

    // ---- feeds ----------------------------------------------------------

    /// Note that `id`'s refresh failed at `now` -- `unreachable` when it never
    /// reached the server. True when the outage is worth saying now: it has
    /// gone on for [`crate::trouble::OUTAGE_WORTH_SAYING`], has not been said,
    /// and, if the server could not be reached, something else has been since
    /// it began -- a machine with no network is not every calendar failing.
    /// See [`crate::trouble`]. [`Service::feed_said`] records it once it is.
    pub fn feed_failed(&self, id: CalendarId, now: Timestamp, unreachable: bool) -> bool {
        let trouble = &self.sync_trouble;
        trouble.calendars().failed(id, now, unreachable, trouble.reached()).is_some()
    }

    /// Record that `id`'s outage has been said.
    pub fn feed_said(&self, id: CalendarId) {
        self.sync_trouble.calendars().said(id);
    }

    /// Whether a calendar may be tried now: always, unless its last attempt
    /// failed less than [`FEED_RETRY_SECS`] ago.
    pub fn feed_retry_due(&self, id: CalendarId, now: Timestamp) -> bool {
        self.sync_trouble.calendars().retry_due(id, now, FEED_RETRY_SECS)
    }

    /// Note that `id`'s refresh worked, so the next outage is news again --
    /// and that the network is there.
    pub fn feed_recovered(&self, id: CalendarId) {
        self.sync_trouble.note_reached(self.now());
        self.sync_trouble.calendars().ended(id);
    }

    /// Held while `id` syncs, and read the calendar only once it is held: the
    /// background pass, a press of Refresh and a write's own resync all move the
    /// same sync token, and one that started from an older token would store its
    /// older answer over a newer one, or announce a new event a second time. Per
    /// calendar, so a press of Refresh does not wait on some other server.
    pub(crate) fn calendar_sync_turn(&self, id: CalendarId) -> Arc<tokio::sync::Mutex<()>> {
        self.calendar_sync.lock().unwrap().entry(id).or_default().clone()
    }

    /// Record what is coming round soon -- each calendar with a reminder or a
    /// meeting's start, and the second it comes -- as the reminder tick just
    /// read it. See `arrivals::tick_calendars`.
    pub(crate) fn set_upcoming_alerts(&self, upcoming: Vec<(CalendarId, i64)>) {
        *self.upcoming_alerts.lock().unwrap() = upcoming;
    }

    /// The calendars with a reminder or a meeting coming round from `now` on,
    /// as the reminder tick last saw them: what the calendar refresher checks
    /// first, so a meeting moved since the last refresh is reminded at its new
    /// time, and a cancelled one not at all. Read from what the tick already
    /// unsealed, rather than unsealing the same days' events again.
    pub fn calendars_alerting_soon(&self, now: Timestamp) -> HashSet<CalendarId> {
        let now = now.as_second();
        self.upcoming_alerts
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, at)| *at >= now)
            .map(|(id, _)| *id)
            .collect()
    }

    /// What this session has said about accounts that stopped syncing. See
    /// [`crate::trouble`].
    pub fn sync_trouble(&self) -> &crate::trouble::SyncTrouble {
        &self.sync_trouble
    }

    /// Note that one of the Feed's sources has failed. True the first time,
    /// so the refresher says something once per outage, as `feed_failed`
    /// does for a calendar.
    pub fn news_failed(&self, id: jatayu_core::id::NewsSourceId) -> bool {
        self.reported_news.write().unwrap().insert(id)
    }

    /// Note that a source answered again, so its next outage is news.
    pub fn news_recovered(&self, id: jatayu_core::id::NewsSourceId) {
        self.reported_news.write().unwrap().remove(&id);
    }

    // ---- mail: remote images ---------------------------------------------

    /// "Show images just this once" for `id`. Session-only -- see
    /// [`Service::remote_image_once`]'s own docs.
    pub fn allow_remote_images_once(&self, id: jatayu_core::id::MailMessageId) {
        self.remote_image_once.write().unwrap().insert(id);
    }

    /// Has `id` already been granted a one-off "show images" this session?
    pub fn remote_images_allowed_once(&self, id: jatayu_core::id::MailMessageId) -> bool {
        self.remote_image_once.read().unwrap().contains(&id)
    }

    // ---- routines --------------------------------------------------------

    /// Note that a routine's run failed. True the first time, so a routine
    /// whose endpoint has been unreachable every morning for a week says so
    /// once rather than seven times. The same courtesy `feed_failed` extends
    /// to a calendar that has stopped answering, and the same session scope:
    /// cleared when the vault closes, so the next outage is news again.
    pub fn routine_failed(&self, id: String) -> bool {
        self.routines.failed(id)
    }

    /// Note that a routine ran, so its next failure is news.
    pub fn routine_recovered(&self, id: String) {
        self.routines.recovered(&id);
    }

    // ---- meetings: the watcher's and the spool's session state ------------

    /// Mark `(calendar, uid)` as offered (or dismissed) this session, and
    /// say whether it was new -- `true` the first time, `false` on every
    /// later ask. What keeps `jatayu_service::meeting::watch`'s minute
    /// tick from raising the same offer again every time it sees the same
    /// event still starting "now", and what `dismiss_meeting_offer` calls
    /// directly so "Not now" has the same effect without waiting for the
    /// next tick to notice.
    pub fn meeting_offer_seen(&self, calendar: CalendarId, uid: &str) -> bool {
        self.meetings.offer_seen(calendar, uid)
    }

    /// The meeting briefs prepared this session. See [`crate::meeting::brief`].
    pub(crate) fn meeting_briefs(&self) -> &crate::meeting::brief::Briefs {
        &self.meeting_briefs
    }

    /// Record a reminder of `(calendar, key)` for an alert due `at`, and say
    /// whether it is news. See
    /// [`crate::runtime::meeting::MeetingRuntime::reminder_due`].
    pub fn calendar_reminder_due(&self, calendar: CalendarId, key: &str, at: Timestamp) -> bool {
        self.meetings.reminder_due(calendar, key, at)
    }

    /// Record that `id` had a chunk appended just now, in this process.
    pub fn meeting_touch_append(&self, id: RecordingId) {
        self.meetings.touch_append(id, self.instant());
    }

    /// How long ago `id` last had a chunk appended, in this process -- or
    /// `None` if it never has been, which after a restart is true of every
    /// recording still open. See [`crate::runtime::meeting::MeetingRuntime`]'s
    /// own docs for why recovery treats the two alike.
    pub fn meeting_since_append(&self, id: RecordingId) -> Option<std::time::Duration> {
        self.meetings.since_append(id)
    }

    /// Forget `id`'s append time -- called once a recording leaves
    /// `Stage::Recording`, so a long-finished call's id does not sit in this
    /// map for the rest of the session.
    pub fn meeting_forget_append(&self, id: RecordingId) {
        self.meetings.forget_append(id);
    }

    /// Mark `id` as warned about its coming deletion, and say whether this
    /// was the first time -- `true` the first call, `false` after.
    pub fn meeting_expiry_warn_once(&self, id: RecordingId) -> bool {
        self.meetings.expiry_warn_once(id)
    }

    /// Take this run for the life of the returned guard.
    ///
    /// Released on drop, including on a panic or an early return, which is
    /// what makes "this process is carrying it out" a fact rather than a flag
    /// somebody has to remember to clear.
    pub fn claim_run(self: &Arc<Self>, id: String) -> RunClaim {
        self.routines.claim(id.clone());
        RunClaim { service: self.clone(), id }
    }

    /// Is this process carrying out that run?
    pub fn claims_run(&self, id: &str) -> bool {
        self.routines.claims(id)
    }

    /// Say which routine is running, or `None` when none is.
    ///
    /// Read by the tray, so that a process staying resident to keep its
    /// appointments can say what it is doing rather than merely being there.
    pub fn set_running_routine(&self, name: Option<String>) {
        self.routines.set_running(name);
    }

    pub fn running_routine(&self) -> Option<String> {
        self.routines.running()
    }

    /// One routine has finished running, whatever others still are.
    pub(crate) fn routine_finished_running(&self, name: &str) {
        self.routines.finished_running(name);
    }

    /// Carry a run out beside the scheduler's tick. See
    /// `RoutineRuntime::detach`.
    pub(crate) fn detach_run(
        &self,
        routine: Option<jatayu_core::RoutineId>,
        run: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        self.routines.detach(routine, run);
    }

    /// Sort the threads of `messages`, new inbox mail that just arrived,
    /// ahead of everything else the model's passes have to do, and announce
    /// each one the moment its answer is in -- see
    /// `crate::mail::ai::sort_new_mail`. Its own lane beside
    /// [`Service::run_mail_passes`], which may be half way through follow-ups,
    /// drafts or an older sort; those passes run once more when this lane is
    /// done, for what they make of the new mail.
    ///
    /// One lane for every account, taking them in the order their mail came:
    /// a model on this computer answers one question at a time anyway.
    pub(crate) fn sort_new_mail(
        self: &Arc<Self>,
        account: AccountId,
        messages: Vec<MailMessageId>,
    ) {
        if !self.mail.queue_new_mail(account, messages) {
            return;
        }
        /// Marks the lane stopped if it is aborted -- the vault locking --
        /// rather than finished, or nothing would ever start it again. Made
        /// before the task is spawned and moved into it, so an abort before
        /// its first poll, which drops the future unrun, still drops this.
        struct Lane(Arc<Service>, bool);
        impl Lane {
            /// It ran to its end, and `next_new_mail` has already said so.
            fn finish(&mut self) {
                self.1 = true;
            }
        }
        impl Drop for Lane {
            fn drop(&mut self) {
                if !self.1 {
                    self.0.mail.new_mail_stopped();
                }
            }
        }
        let mut lane = Lane(self.clone(), false);
        self.routines.detach(None, async move {
            let svc = lane.0.clone();
            while let Some((account, messages)) = svc.mail.next_new_mail() {
                crate::mail::ai::sort_new_mail(&svc, account, messages).await;
            }
            lane.finish();
            svc.run_mail_passes(true);
        });
    }

    /// Mark `threads` as being asked about by one sorting pass -- the
    /// new-mail lane's or the minute's -- and answer the ones no other pass
    /// already was, which are the only ones the caller should ask about.
    pub(crate) fn claim_mail_sorts(&self, threads: &[ThreadId]) -> Vec<ThreadId> {
        self.mail.claim_sorts(threads)
    }

    pub(crate) fn release_mail_sorts(&self, threads: &[ThreadId]) {
        self.mail.release_sorts(threads);
    }

    /// Whether a sorting pass is asking about `thread` right now -- see
    /// [`Service::claim_mail_sorts`].
    pub(crate) fn mail_sorting_now(&self, thread: ThreadId) -> bool {
        self.mail.sorting_now(thread)
    }

    /// Start loading the decision model, if it is one on this computer and
    /// not already in memory, so the sorting new mail is about to need does
    /// not wait for it after the mail has downloaded. Nothing else waits on
    /// this; a load that fails says so to the sorting as it always does.
    pub(crate) fn warm_decision_model(&self) {
        let Some(vault) = self.get() else { return };
        let Ok(decision) = vault.decision_access() else { return };
        let Some(model) = decision.config.local_model() else { return };
        if crate::local::decide::ready(model) {
            tokio::spawn(crate::local::decide::warm(model));
        }
    }

    /// Carry the model's passes over mail -- sorting, priority, drafts --
    /// out beside the scheduler's tick, or, if the last ones are still going,
    /// have them go again as soon as they end. The scheduler asks every
    /// minute; a mail sync that has just stored new inbox mail asks at once,
    /// so a message somebody wants to hear about once it is sorted is not
    /// left waiting for the next tick. See
    /// `RoutineRuntime::detach_mail_passes`.
    ///
    /// `after_new_mail` is the sync's ask: while the passes are going it has
    /// them run once more when they end. The tick's ask is dropped instead.
    pub(crate) fn run_mail_passes(self: &Arc<Self>, after_new_mail: bool) {
        let svc = self.clone();
        self.routines.detach_mail_passes(after_new_mail, move || {
            let svc = svc.clone();
            async move {
                crate::mail::ai::categorize_tick(&svc).await;
                crate::mail::ai::auto_draft_tick(&svc).await;
            }
        });
        // Learning from sent replies asks the medium model for up to a minute,
        // once a day: beside the passes rather than in them, so new mail is
        // never announced late for it. It returns at once when not due.
        let learner = self.clone();
        self.detach_run(None, async move { crate::mail::voicelearn::learn_tick(&learner).await });
    }

    /// Whether a run of `routine` is going on beside the tick.
    pub(crate) fn routine_in_flight(&self, routine: jatayu_core::RoutineId) -> bool {
        self.routines.in_flight(routine)
    }

    /// Wait for every run going on beside the tick to finish.
    pub(crate) async fn settle_runs(&self) {
        self.routines.settle().await;
    }

    /// Turns true when runs waiting on somebody's answer should stop waiting.
    pub(crate) fn runs_withdrawn(&self) -> tokio::sync::watch::Receiver<bool> {
        self.routines.withdrawn()
    }

    /// Tell every run waiting on somebody's answer to stop waiting.
    pub(crate) fn withdraw_run_questions(&self) {
        self.routines.withdraw();
    }

    // ---- dispatch -------------------------------------------------------

    /// Run a command by name.
    ///
    /// The scope check, the idempotency record and the change event all happen
    /// here rather than in any command body, which is what stops the eighty-first
    /// command forgetting one of them.
    pub async fn call(self: &Arc<Self>, ctx: Ctx, name: &str, args: Value) -> CommandResult<Value> {
        // On a server holding several people's vaults the router picks the
        // service from the caller's device; a call naming somebody else is a
        // routing mistake, refused rather than served from the wrong vault.
        if let (Some(mine), Some(theirs)) = (self.user(), ctx.user)
            && mine != theirs
        {
            return Err(CommandError::new(codes::FORBIDDEN, "this call is for another person"));
        }
        let Some(command) = command::find(name) else {
            return Err(CommandError::new(
                codes::UNKNOWN_COMMAND,
                format!("no command called {name:?}"),
            ));
        };
        if command.streams {
            return Err(CommandError::new(
                codes::UNKNOWN_COMMAND,
                format!("{name} answers with a stream and cannot be called for a value"),
            ));
        }

        // Only writes are worth recording. A repeated read is cheap and
        // answering it from a cache would mean serving a stale list to whoever
        // retried, which is the opposite of what they asked for.
        let key = match (&ctx.request_id, command.effect.is_write()) {
            // The command and its arguments are part of the key: the id is
            // the client's to mint, and a reused or colliding one must not
            // answer a different request with the first one's result.
            (Some(id), true) => Some(format!(
                "{}:{id}:{name}:{:016x}",
                ctx.caller.origin().unwrap_or("anonymous"),
                crate::idempotency::args_hash(&args)
            )),
            _ => None,
        };

        let Some(key) = key else {
            return command.invoke(self.clone(), ctx, args).await;
        };

        let slot = match self.idempotency.claim(&key) {
            Claim::Mine(slot) => slot,
            Claim::Theirs(slot) => return crate::idempotency::wait(slot).await,
        };
        // The guard is what makes a *cancelled* request safe.
        //
        // A future that is dropped mid-await -- which is what a client hanging
        // up looks like, and axum drops the handler -- would otherwise leave
        // the slot claimed and unanswered for ever, and the retry that
        // followed would park in `wait` and never come back. The guard
        // abandons it on the way out unless it was fulfilled, so the retry is
        // told to ask again rather than left waiting.
        let guard = self.idempotency.guard(&key, slot);
        let answer = command.invoke(self.clone(), ctx, args).await;
        guard.fulfil(answer.clone());
        answer
    }

    /// Say something to the assistant, streaming what it says back.
    ///
    /// The one command that does not answer with a value. A turn takes seconds
    /// and runs tools while it does, and a caller that could draw none of that
    /// until the end would read as a hang -- so events go to `sink` as they
    /// happen and this resolves when the turn is over.
    ///
    /// Separate from [`Service::call`] rather than a variant of it because the
    /// two have genuinely different shapes, and a `call` that could sometimes
    /// answer with a stream would oblige every caller to handle a case almost
    /// none of them can reach.
    pub async fn send_message(
        self: &Arc<Self>,
        ctx: Ctx,
        args: Value,
        sink: crate::agent::Sink,
    ) -> CommandResult<()> {
        // The assistant's own scope, or the browser extension's narrower
        // one -- which buys a turn that only reads, whatever it asks for.
        let asks_only = !ctx.holds(crate::ctx::Scope::Agent);
        if asks_only {
            ctx.require(crate::ctx::Scope::Ask)?;
        }
        let args: crate::domains::assistant::SendMessage =
            crate::command::parse("send_message", args)?;
        // A caller that may only ask has no way to hand the assistant a file
        // from the catalog (Files is a private domain, and a picture among
        // them would be shown to the model) or a stored picture: refused
        // whole rather than quietly dropped, like a picture that is missing.
        if asks_only && (!args.files.is_empty() || !args.attachments.is_empty()) {
            return Err(CommandError::new(
                crate::error::codes::FORBIDDEN,
                "this connection may ask a question, not send files or pictures",
            ));
        }
        // A page, an asked-for read-only turn, or a caller that may only ask:
        // the turn reads and answers, and does nothing else. See
        // `agent::page` for why a page always means this.
        let read_only = args.read_only || args.page.is_some() || asks_only;
        // What such a turn may not read, besides what the caller may not:
        // the private domains, which a browser has no business asking about.
        let mut caller_withheld =
            if asks_only { Vec::new() } else { crate::domains::meta::withheld_domains(&ctx, None) };
        if read_only {
            for domain in jatayu_core::agent::tools::PRIVATE_DOMAINS {
                if !caller_withheld.contains(domain) {
                    caller_withheld.push(*domain);
                }
            }
        }
        let vault = self.require()?;
        // A caller that may only ask continues only a thread it started: any
        // other's history is replayed to the model, and with it whatever was
        // read there -- a mail, a figure from Money -- which its narrow token
        // must never have handed back. A new thread is made here, marked as
        // the browser's, before the turn would make it unmarked.
        if asks_only {
            let (vault, id) = (vault.clone(), args.conversation_id);
            blocking(move || match vault.conversation(id) {
                Ok(thread) if thread.from_browser => Ok(()),
                Ok(_) => Err(CommandError::new(
                    crate::error::codes::FORBIDDEN,
                    "the browser may continue only a conversation it started",
                )),
                Err(jatayu_core::Error::NotFound { .. }) => {
                    Ok(vault.save_conversation(&jatayu_core::agent::Conversation {
                        id,
                        from_browser: true,
                        ..jatayu_core::agent::Conversation::new()
                    })?)
                }
                Err(e) => Err(e.into()),
            })
            .await?;
        }
        // Pictures the interface says it stored, checked against the vault
        // before anything is written: a message that names a picture that
        // is not there, or not one a model takes, is refused whole rather
        // than sent without it.
        //
        // Files from the catalog are checked the same way, and a picture
        // among them gets the small copy a model is shown -- unless the
        // interface already sent one under the same name.
        let (pictures, files) =
            crate::pictures::with_files(&vault, args.attachments, args.files).await?;
        // Recordings, films and pictures handed over are read at once, so
        // their words are ready when the model reaches for them.
        crate::extract::queue::prefetch_later(self, &vault, files.clone());
        let turned = crate::agent::run_turn_routed(crate::agent::Turn {
            caller_withheld,
            spoken_confidence: None,
            service: self.clone(),
            vault,
            pending: self.pending(),
            conversation: args.conversation_id,
            prompt: args.prompt,
            pictures,
            files,
            on_screen: args
                .on_screen
                .as_ref()
                .and_then(jatayu_core::agent::onscreen::OnScreen::lenient),
            page: args.page,
            channel: sink,
            // Somebody is sitting in front of this one, so a destructive call
            // stops and asks them.
            unattended: None,
            // Only a dream drafts. This is somebody typing in the rail.
            drafting: None,
            // Typed in the rail, not sent from a chat.
            via: None,
            spoken: false,
            voice_approves: false,
            woken: false,
            // Not a scheduled run. A desk only for somebody sitting at one:
            // typing in a window of this process, or at a paired desktop that
            // lent its desk -- that desktop's, and nobody else's. Never a
            // phone or the web over the tailnet. See `Service::desk_for`.
            reach: crate::agent::Reach {
                desk: self.desk_for(&ctx.caller),
                ..crate::agent::Reach::default()
            },
            job: None,
            follow_up: None,
            about_job: None,
            max_steps: None,
            tier: None,
            read_only,
            effort: None,
        })
        .await?;
        self.announce_turn(&turned, args.conversation_id, ctx.origin());
        Ok(())
    }

    /// Say what a finished assistant turn did, to everyone who did not do it.
    ///
    /// The tail of a turn, shared by [`Service::send_message`] (somebody
    /// typing in the rail) and [`Service::chat_turn`] (somebody writing from
    /// a phone) because it is the half of a turn that must not differ between
    /// them: both are the assistant writing into a vault with a window open
    /// in front of somebody, and a window refreshes from what it is told.
    /// `origin` is the only thing that does -- the caller's own for the rail,
    /// `"chat"` for a chat -- so a window can tell a write it made from one
    /// made on its behalf.
    ///
    /// What its tools wrote comes first, then the thread itself. The
    /// assistant reaches the vault directly rather than back through
    /// [`Service::call`], so these are writes nothing else on this path can
    /// see -- and the list a person asked it to add a task to is open in front
    /// of them.
    pub(crate) fn announce_turn(
        &self,
        turned: &crate::agent::Turned,
        conversation: jatayu_core::ConversationId,
        origin: Option<String>,
    ) {
        for (kind, ids) in &turned.wrote {
            // One or the other, never both -- `Change`'s own contract, and
            // the same split every `command!` row with a `change:` makes
            // between its `id` and `ids` forms.
            let (id, ids) = match ids.as_slice() {
                [only] => (Some(only.clone()), Vec::new()),
                _ => (None, ids.clone()),
            };
            self.events().changed(crate::events::Change {
                kind: *kind,
                op: crate::events::Op::Updated,
                id,
                ids,
                origin: origin.clone(),
            });
        }
        self.events().changed(crate::events::Change {
            kind: crate::events::Kind::Conversation,
            op: crate::events::Op::Updated,
            id: Some(conversation.to_string()),
            ids: Vec::new(),
            origin,
        });
    }

    // ---- bytes ----------------------------------------------------------

    /// Largest file accepted as an attachment.
    ///
    /// Not a storage limit -- the blob store chunks and streams happily past
    /// this -- but a bound on the single allocation this makes, since the
    /// payload arrives as one buffer.
    pub const MAX_ATTACHMENT_BYTES: usize = 512 * 1024 * 1024;

    pub async fn put_blob(&self, ctx: &Ctx, bytes: Vec<u8>) -> CommandResult<String> {
        ctx.require(crate::ctx::Scope::Journals)?;
        if bytes.len() > Self::MAX_ATTACHMENT_BYTES {
            return Err(CommandError::new(
                codes::TOO_LARGE,
                format!(
                    "attachment is {} MB; the limit is {} MB",
                    bytes.len() / 1_048_576,
                    Self::MAX_ATTACHMENT_BYTES / 1_048_576
                ),
            ));
        }
        let vault = self.require()?;
        blocking(move || Ok(vault.put_blob(&bytes)?.to_hex())).await
    }

    /// How long an attachment is, for a range request's arithmetic.
    pub fn blob_len(&self, id: BlobId) -> CommandResult<u64> {
        let vault = self.require()?;
        Ok(vault.with_store(|s| s.blob_len(id))?)
    }

    /// Part of an attachment. Decrypts the chunks the range touches and no
    /// others, which is what lets a video seek.
    pub fn blob_range(&self, id: BlobId, offset: u64, len: u64) -> CommandResult<Vec<u8>> {
        let vault = self.require()?;
        Ok(vault.with_store(|s| s.get_blob_range(id, offset, len))?)
    }
}

/// Run blocking vault work off the async runtime.
///
/// Every command that touches storage goes through here. Vault operations
/// touch disk and, when unlocking, deliberately burn ~64 MiB of memory in
/// Argon2; doing that on the runtime's async threads would stall every other
/// task, and in the desktop shell doing it inline would freeze the window
/// mid-keystroke.
///
/// What stays off it is only what never touches storage -- reading a status
/// word, stamping activity against an atomic, or minting a record in memory
/// for a caller to fill in -- where a hop to another thread and back would cost
/// more than the work.
///
/// Also where every [`jatayu_core::vault::touched::touch`] call `f` makes
/// is collected and handed to [`crate::touched::merge`] -- see that module's
/// doc for why the collecting has to happen here, on the blocking-pool
/// thread, rather than around the `.await` below.
///
/// The closure and its return value are both boxed before they reach
/// [`spawn_erased`]. `spawn_blocking` is generic over the closure it runs,
/// and Tokio's task type brings a drop glue -- and a mangled name the length
/// of that type -- for every distinct closure. This function is the one path
/// a command takes to the vault, so that was one copy per call site,
/// hundreds of them, and erasing only the closure still left one copy per
/// return type, which is most of them. The string tables and the incremental
/// query cache, not the machine code, were most of a debug build of this
/// crate, and a few days of those builds is what fills `target/` by the
/// hundred gigabytes. One shared instantiation, and two allocations, against
/// a call that was already crossing onto another thread.
pub async fn blocking<T, F>(f: F) -> CommandResult<T>
where
    F: FnOnce() -> CommandResult<T> + Send + 'static,
    T: Send + 'static,
{
    let work: Box<dyn FnOnce() -> BlockingProduct + Send> = Box::new(move || {
        let (result, touched) = jatayu_core::vault::touched::collect(f);
        (
            match result {
                Ok(value) => Ok(Box::new(value)),
                Err(error) => Err(error),
            },
            touched,
        )
    });
    let (result, touched) = spawn_erased(work)
        .await
        .map_err(|e| CommandError::new(codes::PANIC, format!("background task failed: {e}")))?;
    crate::touched::merge(touched);
    match result {
        Ok(value) => match value.downcast::<T>() {
            Ok(value) => Ok(*value),
            // Boxed as `T` just above. A miss means this function boxed one
            // type and asked for another, which is a bug here.
            Err(_) => {
                Err(CommandError::new(codes::PANIC, "background task returned an unexpected type"))
            }
        },
        Err(error) => Err(error),
    }
}

/// What [`spawn_erased`] carries back: the closure's result with its `Ok`
/// type erased, and whatever the vault reported it had written.
type BlockingProduct =
    (CommandResult<Box<dyn std::any::Any + Send>>, Vec<(jatayu_core::record::RecordKind, String)>);

/// The one `spawn_blocking` this crate's vault calls compile.
///
/// Not generic, and not inlined. A generic caller that inlined this would
/// build the task type again for every closure, which is the cost the box
/// was meant to remove.
#[inline(never)]
fn spawn_erased(
    f: Box<dyn FnOnce() -> BlockingProduct + Send>,
) -> tokio::task::JoinHandle<BlockingProduct> {
    tokio::task::spawn_blocking(f)
}

/// A run this process has taken, released when it is dropped.
///
/// See [`Service::claim_run`]. The whole value of it is the `Drop`: a claim
/// that had to be released by hand would be a claim somebody eventually
/// forgets to release on the error path, and the symptom would be a run stuck
/// on the app bar until the application was restarted.
pub struct RunClaim {
    service: Arc<Service>,
    id: String,
}

impl Drop for RunClaim {
    fn drop(&mut self) {
        self.service.routines.release(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::supervisor::Outcome;
    use std::time::Duration;

    /// `Service::close` must stop every supervised task before it drops
    /// mail's pack store and search index -- see `close`'s own docs on why
    /// that ordering matters. A task that never notices a stop signal on
    /// its own (deaf to it, the same fixture `Supervisor`'s own tests use
    /// for "ignores the signal") proves this: `close` still returns
    /// promptly, because the supervisor aborts it after its grace period,
    /// and the task ends up `Stopped` either way.
    #[tokio::test(start_paused = true)]
    async fn close_stops_every_supervised_task() {
        let svc = Arc::new(Service::new());
        svc.set_supervisor(Arc::new(Supervisor::new(Arc::new(Silent))));
        svc.supervisor().ensure("deaf", |_stop| {
            Box::pin(async move {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok(Outcome::Done)
            })
        });

        // `tokio::time::sleep` needs a moment to actually be polled before
        // its task shows as `Running` -- the same settling every other
        // supervisor test in this tree does.
        for _ in 0..50 {
            if matches!(svc.supervisor().state("deaf"), Some(crate::supervisor::TaskState::Running))
            {
                break;
            }
            tokio::task::yield_now().await;
        }

        // `close` is spawned rather than awaited directly, on the same
        // reasoning `crate::supervisor`'s own
        // `stop_all_completes_promptly_even_if_a_task_ignores_the_signal`
        // test gives: it is itself waiting on a paused `STOP_GRACE` timer,
        // and nothing advances a paused clock while the only task on the
        // runtime is the one blocked waiting for it to move.
        let svc2 = svc.clone();
        let closing = tokio::spawn(async move { svc2.close().await });
        tokio::time::advance(crate::supervisor::STOP_GRACE).await;
        closing.await.expect("close's task panicked");

        assert_eq!(
            svc.supervisor().state("deaf"),
            Some(crate::supervisor::TaskState::Stopped),
            "close must stop a task even one that never notices the signal"
        );
    }

    /// The closure and the value it returns are both type-erased on the way
    /// to the blocking pool. Each call has to come back as itself: a mix-up
    /// in the downcast would hand one command another's answer.
    #[tokio::test]
    async fn blocking_returns_each_closures_own_result() {
        assert_eq!(blocking(|| Ok::<u32, CommandError>(7)).await.unwrap(), 7);
        let captured = 3u32;
        assert_eq!(blocking(move || Ok::<u32, CommandError>(captured + 1)).await.unwrap(), 4);
        assert_eq!(blocking(|| Ok::<String, CommandError>("fine".into())).await.unwrap(), "fine");
        let err = blocking(|| Err::<u32, _>(CommandError::new(codes::NO_VAULT, "none")))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::NO_VAULT);
    }
}
