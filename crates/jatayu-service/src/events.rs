//! What the service says without being asked.
//!
//! Three kinds of thing, one trait. The shell turns them into window events;
//! the server turns them into server-sent events; a test collects them in a
//! `Vec`. Nothing that raises one knows which of those is listening, which is
//! the property that lets the same command body serve a window and a wire.
//!
//! # Notifications
//!
//! The shell does work nobody asked for and nobody is watching -- refreshing
//! a subscribed calendar on a timer, most of all -- and before this existed
//! the only thing it could do about a result was write a log line.
//!
//! It only *emits*. Whether a notification should become a banner in the
//! operating system or a toast inside the window depends on whether the
//! window is in front of the user, on whether the notification carries a
//! button, and on whether permission was ever granted -- and the interface is
//! the only side that knows the first two. Answering that in two places would
//! mean answering it differently within a release. So this states the facts
//! and `ui/src/lib/notify.svelte.ts` decides where they go.
//!
//! # Changes
//!
//! A write that landed, named by what it touched. One window's save is
//! another window's stale list, and this is what lets the second one find
//! out. Stamped with the caller that made it so a client is not told about
//! its own writes and does not flicker.
//!
//! # Lock state
//!
//! The vault locked or unlocked. Not a change to a record and not a
//! notification: every client has to leave the screen it is on.
//!
//! # Meeting offers
//!
//! "Take notes for Design sync?" is neither a [`Change`] -- nothing has been
//! written, and an "ask" offer may never be acted on -- nor a plain
//! [`Notification`], which carries no structure for a listener to draw a
//! banner from (a title, a time range, which calendar) or to act on (the
//! desktop shell starting capture itself when "Always" chose for you). It
//! gets its own event, [`MeetingOffer`], raised by
//! `jatayu_service::meeting::watch` -- and, on the desktop shell, by the
//! microphone watcher's own answer from `meeting_now`. No ordinary
//! [`Notification`] goes alongside it: the desktop shell raises its own
//! actionable desktop notification for each offer, with buttons, so the offer
//! still reaches somebody who is not looking at the window; a client with no
//! shell just shows the banner.

use crate::ctx::Scope;
use jatayu_core::id::{CalendarId, EventId};
use jatayu_core::record::RecordKind;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// How loud a notification is. Mirrors `NotifyLevel` in the interface.
///
/// All four variants exist because this is one half of a wire contract, and a
/// mirror with holes in it is worse than no mirror.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}

/// How far a notification has to travel to have done its job.
///
/// `App` is about something the user is looking at and never leaves the
/// window. `User` is for what must reach a person who may not have this app
/// in front of them, and is the only reach allowed out to the operating
/// system. Defaulting to `App` is what keeps a chatty background task from
/// becoming a chatty notification centre.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    App,
    User,
}

/// What the service hands a listener. Mirrors `ShellNotification` in
/// `ui/src/lib/types.ts`.
///
/// No action button, on purpose: the service can say a calendar stopped
/// answering, but "Open settings" is a thing only the interface can do, and a
/// payload that could carry a callback would be a payload that could carry
/// anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notification {
    pub level: Level,
    pub reach: Reach,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    /// Identity for a condition that can recur, so a fault that is still a
    /// fault replaces its own message rather than stacking a second copy.
    #[serde(default)]
    pub key: Option<String>,
    /// The part of the vault this notice talks about: the scope a client
    /// has to hold to be told it. `None` for a notice nobody classified, and
    /// that is delivered to a client holding [`Scope::All`] only -- see
    /// [`Notification::domain`].
    ///
    /// Not on the wire. It decides who is *sent* the notice, and a client
    /// that receives one has already been judged to be allowed it; keeping
    /// it off the JSON also keeps `ShellNotification` in the interface
    /// exactly what it was.
    #[serde(skip)]
    pub domain: Option<Scope>,
    /// What the notice is about, structured, for a listener that draws more
    /// than a title and a line -- the desktop's panel, which shows a new
    /// message as a message with a box to reply in, and a meeting's notes
    /// with the action items found in them. Absent for a plain notice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<NoticeCard>,
}

/// A call ringing the person's phone, as an open app draws it: see
/// `crate::push::calls`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ring {
    /// The call, as `answer_call` and `decline_call` name it.
    pub id: String,
    /// What it is about, in a few words: the routine's or the notice's name.
    pub title: String,
    /// Where it carries on once answered.
    #[serde(default)]
    pub conversation: Option<jatayu_core::ConversationId>,
    /// Ringing now; `false` once it has been answered, declined or given up.
    pub ringing: bool,
}

/// The structured half of a [`Notification`]: see [`Notification::card`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum NoticeCard {
    /// One new message (`mail:{messageId}`). Boxed: a message's notice is
    /// several times the size of the other kinds, and every notification
    /// would otherwise carry its room.
    Mail(Box<MailNotice>),
    /// A meeting's notes written, and the action items proposed from them
    /// (`meeting:{recordingId}`).
    MeetingNotes(MeetingNotesNotice),
}

/// A new message, for a card that shows it and answers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailNotice {
    pub account_id: String,
    /// The vault's id for the message (`MailMessageId`), as `new_draft`'s
    /// `inReplyTo` and `respond_to_invite`'s `messageId` take it.
    pub message_id: String,
    pub thread_id: String,
    /// The sender's name, or their address where they gave none.
    pub from_name: String,
    pub from_address: String,
    pub subject: String,
    /// The first words of it; empty when the body was not fetched.
    #[serde(default)]
    pub snippet: String,
    pub date: Timestamp,
    /// The address it came to, where the account has several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_address: Option<String>,
    #[serde(default)]
    pub attachments: u32,
    /// An invitation the message carries (a REQUEST), to be answered on the
    /// card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<InviteNotice>,
}

/// An invitation, for a card that shows it and answers it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteNotice {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Timestamp>,
    #[serde(default)]
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// The organiser's name, or address.
    pub organizer: String,
    #[serde(default)]
    pub attendees: Vec<InviteeNotice>,
    /// The answer already given, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub my_response: Option<jatayu_core::mail::AttendeeResponse>,
}

/// Somebody invited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteeNotice {
    pub name: String,
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<jatayu_core::mail::AttendeeResponse>,
}

/// A meeting's notes, written, and what was proposed from them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingNotesNotice {
    pub recording_id: String,
    pub note_id: String,
    pub title: String,
    /// The first lines of the summary, for a glance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The task proposals made from the note's next steps, pending.
    #[serde(default)]
    pub proposals: Vec<String>,
}

impl Notification {
    pub fn new(level: Level, title: impl Into<String>) -> Self {
        Self {
            level,
            reach: Reach::App,
            title: title.into(),
            body: None,
            key: None,
            domain: None,
            card: None,
        }
    }

    /// Say what the notice is about, structured. See [`Notification::card`].
    pub fn card(mut self, card: NoticeCard) -> Self {
        self.card = Some(card);
        self
    }

    pub fn warning(title: impl Into<String>) -> Self {
        Self::new(Level::Warning, title)
    }

    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Mark this as something that must reach the user even if they are not
    /// looking at the window.
    pub fn for_user(mut self) -> Self {
        self.reach = Reach::User;
        self
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    /// Say which part of the vault this notice is about, so that a paired
    /// device or a browser is sent it only if it may read that part.
    ///
    /// A notice's title and body are written from the vault's contents -- a
    /// sender and the first words of a message, a medicine, a meeting and
    /// where to join it -- so one sent to every stream would hand a client
    /// that holds only `Tasks` the mail it was never given. A notice that is
    /// never classified reaches clients holding [`Scope::All`] and nobody
    /// else, which is why forgetting to call this loses a banner on a
    /// narrow device and never leaks anything.
    pub fn domain(mut self, domain: Scope) -> Self {
        self.domain = Some(domain);
        self
    }
}

/// What a write did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Created,
    Updated,
    Deleted,
}

/// What a write touched.
///
/// Coarser than a table on purpose. A listener uses this to decide which list
/// to reload, and the lists in the interface are per app, not per table -- so
/// "something in the task domain moved" is the useful granularity and "row
/// 4f3a of `time_blocks` was updated" is not.
///
/// Adding an app adds a variant here, and the interface's router gains one
/// arm. That is the whole cost of a new domain on this side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Journal,
    Entry,
    /// Writing that is not a day. See `jatayu_core::note`.
    Note,
    /// A shape an entry, a note or a meeting's notes start from. See
    /// `jatayu_core::template`.
    Template,
    Project,
    Task,
    Block,
    Calendar,
    Event,
    Shelf,
    Item,
    Log,
    Tracker,
    Reading,
    /// A part of a life. The axis every balance chart is drawn against.
    Area,
    /// An outcome under an area.
    Goal,
    /// A mailbox provider signed in to. See `jatayu_core::account`.
    Account,
    /// A folder or a Gmail label, synced from an account. See
    /// `jatayu_core::mail`.
    Mailbox,
    /// A conversation of mail messages -- not to be confused with
    /// [`Kind::Conversation`], the assistant's own.
    Thread,
    /// A message being written -- by a person, by the assistant, or by the
    /// auto-draft pass phase 7 adds.
    Draft,
    Conversation,
    /// The assistant's standing work.
    Routine,
    /// One run of it. What the count on the app bar is drawn from.
    RoutineRun,
    /// Work the assistant took on in the background. See
    /// `jatayu_core::job`.
    Job,
    /// Work the assistant prepared and did not do. See
    /// `jatayu_core::proposal`.
    Proposal,
    Memory,
    /// A process the assistant was given for a certain kind of request. See
    /// `jatayu_core::agent::Skill`.
    Skill,
    /// A topic in the tree the assistant's memories are filed under. See
    /// `jatayu_core::agent::topics`.
    MemoryTopic,
    /// Something the assistant changed on its own, kept to be undone. See
    /// `jatayu_core::agent::changes`.
    Change,
    /// A call being recorded, or the history row of one that was. See
    /// `jatayu_core::meeting`.
    Recording,
    /// What was said in a call, kept beside its note.
    Transcript,
    /// A voice the meetings feature can recognise.
    Voiceprint,
    /// Something followed in the Feed.
    NewsSource,
    /// A story in the Feed. A refresh raises one with no id, meaning
    /// "reload the list", as a mail sync pass does for threads.
    Story,
    /// Up Next changed. Something added in the background (a show's new
    /// episode, a top-up from Recommended) raises one with no id.
    Queue,
    /// Something was read, heard or watched -- progress recorded or
    /// forgotten.
    Consumption,
    /// A linked bank. Its sync state is not announced on its own: a sync
    /// that changed anything raises [`Kind::Txn`].
    BankLink,
    /// An account a bank brought, or one kept by hand.
    BankAccount,
    /// A transaction. A sync raises one with no id, meaning "reload".
    Txn,
    /// A spending or income category, with its budget.
    MoneyCategory,
    /// A rule that sorts transactions as they arrive.
    MoneyRule,
    /// A person's label for an app or a site in Screen time.
    ScreenApp,
    /// A category screen time is filed under.
    ScreenCategory,
    /// Screen time was recorded or forgotten. Never with an id: heartbeats
    /// arrive every half minute from every collector, and what a listener
    /// does about any of them is reload what it shows.
    ScreenSpan,
    /// A file in the files catalog. The reconciler raises one with no id,
    /// meaning "reload", after a pass that changed anything.
    File,
    /// An album of files.
    Album,
    /// A connection health data arrives through -- the Apple export, the
    /// phone's Health Auto Export.
    HealthSource,
    Workout,
    /// A medication or supplement.
    Medication,
    /// A dose taken or skipped.
    Dose,
    /// A condition and its care plan.
    Condition,
    LabResult,
    /// A clinical document.
    HealthDocument,
    Allergy,
    Food,
    Meal,
    /// Health samples arrived or were deleted. Never with an id, for
    /// [`Kind::ScreenSpan`]'s reason: a phone pushes every hour, and what a
    /// listener does about any of it is reload what it shows.
    HealthSample,
    /// The vault's own settings: auto-lock, the assistant's configuration.
    Settings,
    /// The assistant's book: the person's priorities and pauses, the
    /// picture, each time it reached them. Never with an id. See
    /// `crate::agent::proactive`.
    AssistantBook,
    /// One of [`crate::supervisor::Supervisor`]'s long-lived keyed tasks --
    /// today nothing but the tests, since phase 0 registers no factories;
    /// later, one IMAP account's sync.
    ///
    /// Not tied to any command's `change:` -- see `command.rs`'s module
    /// doc -- because nothing calls one yet. `ui/scripts/gen-api.mjs`
    /// therefore leaves it out of the generated `ChangeKind` union until a
    /// command exposes a task's status; the event still carries the string
    /// correctly over the wire in the meantime, a client simply has nothing
    /// typed to switch on. This is deliberate groundwork, not an oversight:
    /// the variant has to exist before the first task does, and the first
    /// task is mail's, not phase 0's.
    BackgroundTask,
    /// Something went into, came out of, or left Recently deleted -- see
    /// `jatayu_core::trash`. Raised beside the restored record's own change.
    Trash,
    /// The person's notices settings changed: a standing request made or
    /// ended, a source's choice, being away -- see `jatayu_core::notice`.
    /// Never raised by the router's own log, which is bookkeeping beside
    /// whatever raised a notice and is read by polling.
    Notice,
}

impl Kind {
    /// The scope a client must hold to be told about a change of this kind,
    /// or `None` for a kind no single scope covers.
    ///
    /// A change names no content -- a kind, an operation, perhaps an id --
    /// but "a transaction was written" and "a dose was taken" are still
    /// things a token that may read neither has no business learning, and an
    /// id is something to ask for by. The answer is the scope of the
    /// commands that raise the kind, from the command table.
    ///
    /// `Settings` and `BackgroundTask` are `None`: the first is raised under
    /// a dozen different scopes, the second is a supervisor task's status
    /// (a mailbox's sync, a bank link's) that no client other than a whole
    /// copy of the application draws. A `None` kind reaches only a client
    /// holding [`Scope::All`]. An exhaustive match with no wildcard, so a
    /// kind added without an answer here does not compile.
    pub fn scope(self) -> Option<Scope> {
        match self {
            Kind::Journal | Kind::Entry => Some(Scope::Journals),
            Kind::Note => Some(Scope::Notes),
            Kind::Template => Some(Scope::Templates),
            Kind::Project | Kind::Task | Kind::Block => Some(Scope::Tasks),
            Kind::Calendar | Kind::Event => Some(Scope::Calendars),
            Kind::Shelf | Kind::Item | Kind::Log => Some(Scope::Library),
            Kind::Tracker | Kind::Reading => Some(Scope::Trackers),
            Kind::Area | Kind::Goal => Some(Scope::Purpose),
            Kind::Account => Some(Scope::Accounts),
            Kind::Mailbox | Kind::Thread | Kind::Draft => Some(Scope::Mail),
            Kind::Conversation
            | Kind::Routine
            | Kind::RoutineRun
            | Kind::Job
            | Kind::Proposal
            | Kind::Memory
            | Kind::Skill
            | Kind::MemoryTopic
            | Kind::Change
            | Kind::AssistantBook
            | Kind::Notice => Some(Scope::Agent),
            Kind::Recording | Kind::Transcript | Kind::Voiceprint => Some(Scope::Meetings),
            Kind::NewsSource | Kind::Story | Kind::Queue | Kind::Consumption => Some(Scope::News),
            Kind::BankLink
            | Kind::BankAccount
            | Kind::Txn
            | Kind::MoneyCategory
            | Kind::MoneyRule => Some(Scope::Money),
            Kind::ScreenApp | Kind::ScreenCategory | Kind::ScreenSpan => Some(Scope::ScreenTime),
            Kind::File | Kind::Album => Some(Scope::Files),
            Kind::HealthSource
            | Kind::Workout
            | Kind::Medication
            | Kind::Dose
            | Kind::Condition
            | Kind::LabResult
            | Kind::HealthDocument
            | Kind::Allergy
            | Kind::Food
            | Kind::Meal
            | Kind::HealthSample => Some(Scope::Health),
            // Entries of every domain: only a whole copy of the app is told.
            Kind::Settings | Kind::BackgroundTask | Kind::Trash => None,
        }
    }
}

/// [`Kind`] is coarser than [`RecordKind`] on the mail side (a mail message
/// or a mail op never gets its own change event -- both are reported as
/// `Kind::Thread`, see `domains::mail`) and carries two things that are not
/// records at all (`Settings`, `BackgroundTask`). So neither direction is
/// total; both are still an exhaustive match with no wildcard, so a variant
/// added to either enum without a line here fails to compile rather than
/// silently falling through.
impl TryFrom<Kind> for RecordKind {
    type Error = ();

    fn try_from(kind: Kind) -> Result<RecordKind, ()> {
        match kind {
            Kind::Journal => Ok(RecordKind::Journal),
            Kind::Entry => Ok(RecordKind::Entry),
            Kind::Note => Ok(RecordKind::Note),
            Kind::Template => Ok(RecordKind::Template),
            Kind::Project => Ok(RecordKind::Project),
            Kind::Task => Ok(RecordKind::Task),
            Kind::Block => Ok(RecordKind::Block),
            Kind::Calendar => Ok(RecordKind::Calendar),
            Kind::Event => Ok(RecordKind::Event),
            Kind::Shelf => Ok(RecordKind::Kind),
            Kind::Item => Ok(RecordKind::Item),
            Kind::Log => Ok(RecordKind::Log),
            Kind::Tracker => Ok(RecordKind::Tracker),
            Kind::Reading => Ok(RecordKind::Reading),
            Kind::Area => Ok(RecordKind::Area),
            Kind::Goal => Ok(RecordKind::Goal),
            Kind::Account => Ok(RecordKind::Account),
            Kind::Mailbox => Ok(RecordKind::Mailbox),
            Kind::Thread => Ok(RecordKind::Thread),
            Kind::Draft => Ok(RecordKind::Draft),
            Kind::Conversation => Ok(RecordKind::Conversation),
            Kind::Routine => Ok(RecordKind::Routine),
            Kind::RoutineRun => Ok(RecordKind::RoutineRun),
            Kind::Job => Ok(RecordKind::Job),
            Kind::Proposal => Ok(RecordKind::Proposal),
            Kind::Memory => Ok(RecordKind::Memory),
            Kind::Skill => Ok(RecordKind::Skill),
            Kind::MemoryTopic => Ok(RecordKind::MemoryTopic),
            Kind::Change => Ok(RecordKind::Change),
            Kind::Recording => Ok(RecordKind::Recording),
            Kind::Transcript => Ok(RecordKind::Transcript),
            Kind::Voiceprint => Ok(RecordKind::Voiceprint),
            Kind::NewsSource => Ok(RecordKind::NewsSource),
            Kind::Story => Ok(RecordKind::Story),
            Kind::Queue | Kind::Consumption => Err(()),
            Kind::BankLink => Ok(RecordKind::BankLink),
            Kind::BankAccount => Ok(RecordKind::BankAccount),
            Kind::Txn => Ok(RecordKind::Txn),
            Kind::MoneyCategory => Ok(RecordKind::MoneyCategory),
            Kind::MoneyRule => Ok(RecordKind::MoneyRule),
            Kind::ScreenApp => Ok(RecordKind::ScreenApp),
            Kind::ScreenCategory => Ok(RecordKind::ScreenCategory),
            Kind::File => Ok(RecordKind::File),
            Kind::Album => Ok(RecordKind::Album),
            // Not a record kind: spans are written by the thousand and
            // never one at a time by a person.
            Kind::HealthSource => Ok(RecordKind::HealthSource),
            Kind::Workout => Ok(RecordKind::Workout),
            Kind::Medication => Ok(RecordKind::Medication),
            Kind::Dose => Ok(RecordKind::Dose),
            Kind::Condition => Ok(RecordKind::Condition),
            Kind::LabResult => Ok(RecordKind::LabResult),
            Kind::HealthDocument => Ok(RecordKind::HealthDocument),
            Kind::Allergy => Ok(RecordKind::Allergy),
            Kind::Food => Ok(RecordKind::Food),
            Kind::Meal => Ok(RecordKind::Meal),
            Kind::ScreenSpan => Err(()),
            // Not a record kind either: samples are filed by the thousand
            // into series days.
            Kind::HealthSample => Err(()),
            // Not a record: the vault's own settings.
            Kind::Settings => Err(()),
            // Not a record either: the assistant's book is one sealed row.
            Kind::AssistantBook => Err(()),
            // Not a record: a supervisor task's status.
            Kind::BackgroundTask => Err(()),
            Kind::Trash => Err(()),
            // Not a record: the notices row is one sealed singleton.
            Kind::Notice => Err(()),
        }
    }
}

/// The reverse of [`TryFrom<Kind> for RecordKind`]. `Err(())` for the three
/// kinds no `Change` is ever raised for by their own name: a mail message
/// and a mail op are both folded into `Kind::Thread`, and the assistant's
/// own message is folded into `Kind::Conversation` -- see `agent.rs`'s
/// `written` and `domains::mail`.
impl TryFrom<RecordKind> for Kind {
    type Error = ();

    fn try_from(kind: RecordKind) -> Result<Kind, ()> {
        match kind {
            RecordKind::Journal => Ok(Kind::Journal),
            RecordKind::Entry => Ok(Kind::Entry),
            RecordKind::Note => Ok(Kind::Note),
            RecordKind::Template => Ok(Kind::Template),
            RecordKind::Project => Ok(Kind::Project),
            RecordKind::Task => Ok(Kind::Task),
            RecordKind::Block => Ok(Kind::Block),
            RecordKind::Calendar => Ok(Kind::Calendar),
            RecordKind::Event => Ok(Kind::Event),
            RecordKind::Kind => Ok(Kind::Shelf),
            RecordKind::Item => Ok(Kind::Item),
            RecordKind::Log => Ok(Kind::Log),
            RecordKind::Tracker => Ok(Kind::Tracker),
            RecordKind::Reading => Ok(Kind::Reading),
            RecordKind::Area => Ok(Kind::Area),
            RecordKind::Goal => Ok(Kind::Goal),
            RecordKind::Account => Ok(Kind::Account),
            RecordKind::Mailbox => Ok(Kind::Mailbox),
            RecordKind::Thread => Ok(Kind::Thread),
            RecordKind::Draft => Ok(Kind::Draft),
            RecordKind::Conversation => Ok(Kind::Conversation),
            RecordKind::Routine => Ok(Kind::Routine),
            RecordKind::RoutineRun => Ok(Kind::RoutineRun),
            RecordKind::Job => Ok(Kind::Job),
            RecordKind::Proposal => Ok(Kind::Proposal),
            RecordKind::Memory => Ok(Kind::Memory),
            RecordKind::Skill => Ok(Kind::Skill),
            RecordKind::MemoryTopic => Ok(Kind::MemoryTopic),
            RecordKind::Change => Ok(Kind::Change),
            RecordKind::Recording => Ok(Kind::Recording),
            RecordKind::Transcript => Ok(Kind::Transcript),
            RecordKind::Voiceprint => Ok(Kind::Voiceprint),
            RecordKind::NewsSource => Ok(Kind::NewsSource),
            RecordKind::Story => Ok(Kind::Story),
            RecordKind::BankLink => Ok(Kind::BankLink),
            RecordKind::BankAccount => Ok(Kind::BankAccount),
            RecordKind::Txn => Ok(Kind::Txn),
            RecordKind::MoneyCategory => Ok(Kind::MoneyCategory),
            RecordKind::MoneyRule => Ok(Kind::MoneyRule),
            RecordKind::ScreenApp => Ok(Kind::ScreenApp),
            RecordKind::ScreenCategory => Ok(Kind::ScreenCategory),
            RecordKind::File => Ok(Kind::File),
            RecordKind::Album => Ok(Kind::Album),
            RecordKind::HealthSource => Ok(Kind::HealthSource),
            RecordKind::Workout => Ok(Kind::Workout),
            RecordKind::Medication => Ok(Kind::Medication),
            RecordKind::Dose => Ok(Kind::Dose),
            RecordKind::Condition => Ok(Kind::Condition),
            RecordKind::LabResult => Ok(Kind::LabResult),
            RecordKind::HealthDocument => Ok(Kind::HealthDocument),
            RecordKind::Allergy => Ok(Kind::Allergy),
            RecordKind::Food => Ok(Kind::Food),
            RecordKind::Meal => Ok(Kind::Meal),
            // Folded into `Kind::Thread` -- see this impl's docs.
            RecordKind::MailMessage | RecordKind::Op => Err(()),
            // Folded into `Kind::Conversation` -- see this impl's docs.
            RecordKind::Message => Err(()),
            // Never announced: nothing on screen lists writing help yet. See
            // `domains::writing`'s command table.
            RecordKind::WritingAssist => Err(()),
        }
    }
}

/// Does a [`Change`] announced as `kind` cover a write the collector saw
/// against `record`?
///
/// Almost always the single [`RecordKind`] `TryFrom<Kind>` names -- but
/// `Kind` is coarser than `RecordKind` in exactly the two places
/// `TryFrom<RecordKind> for Kind`'s own doc names: a mail message and an
/// `Op` both surface as `Kind::Thread`, and the assistant's own message
/// surfaces as `Kind::Conversation`. Shared by [`command::assert_declared_matches_touched`](crate::command)
/// and [`emit_touched`], so the two cannot answer this question
/// differently from each other.
pub(crate) fn kind_covers(kind: Kind, record: RecordKind) -> bool {
    match kind {
        Kind::Thread => {
            matches!(record, RecordKind::Thread | RecordKind::MailMessage | RecordKind::Op)
        }
        Kind::Conversation => matches!(record, RecordKind::Conversation | RecordKind::Message),
        other => RecordKind::try_from(other) == Ok(record),
    }
}

/// Raise one [`Change`] for every id the collector saw touched under
/// `kind`'s own family (see [`kind_covers`]), batching them exactly the way
/// a command's own `change:` row does: `id` alone for one, `ids` for more
/// than one, and nothing at all when there is nothing to report.
///
/// What replaces a hand-built [`Change`] whose `id`/`ids` used to be
/// computed from a return value or a closure's own bookkeeping -- see
/// `docs/plans/architecture-refactor.md`'s Phase 7. The *kind* and *op* are
/// still named at the call site: which family of record a write announces,
/// and whether it reads as created, updated or deleted, are decisions this
/// function has no business making.
pub fn emit_touched(
    sink: &dyn EventSink,
    origin: Option<String>,
    touched: &[(RecordKind, String)],
    kind: Kind,
    op: Op,
) {
    let mut ids: Vec<String> =
        touched.iter().filter(|(k, _)| kind_covers(kind, *k)).map(|(_, id)| id.clone()).collect();
    match ids.len() {
        0 => {}
        1 => sink.changed(Change { kind, op, id: ids.pop(), ids: Vec::new(), origin }),
        _ => sink.changed(Change { kind, op, id: None, ids, origin }),
    }
}

/// One write, on its way to everyone who did not make it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub kind: Kind,
    pub op: Op,
    /// The record, when there is exactly one. Absent for a batch -- a board
    /// reorder writes forty tasks and the useful statement is "tasks moved".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The records, when a single write touched more than one -- the board
    /// reorder above, or a mailbox's sync landing a page of messages at
    /// once. Empty rather than `id` filled with the first of many: a client
    /// that only reads `id` must not quietly act as though the rest were
    /// never written, and an empty array is what `#[serde(default)]` gives
    /// an older client that has never heard of this field, which is exactly
    /// the "batch: no single id" case it already had to handle.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ids: Vec<String>,
    /// Who made it. A client compares this with its own id and ignores a
    /// match, so a save does not make the window that saved it reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

impl Change {
    pub fn new(kind: Kind, op: Op) -> Self {
        Self { kind, op, id: None, ids: Vec::new(), origin: None }
    }
}

/// "Take notes for Design sync?" -- a meeting starting now, or one the
/// microphone says is under way. Mirrors
/// the TS `MeetingOfferPayload` in `ui/src/lib/api.ts`, minus the shell-only
/// `recordingId` that type also carries: this event exists before any
/// recording does, and the desktop shell is what fills that field in once
/// (and if) one starts.
///
/// Raised by `jatayu_service::meeting::watch`, never stored: a listener
/// that missed one because no window was open missed nothing worth
/// recovering, unlike a [`Change`] to a record.
///
/// Carries `calendar_id` and `uid` alongside `event_id` on purpose:
/// `event_id` is what starts a recording (`begin_recording` looks the event
/// up by it, to read its attendees and title), but it is a feed event's own
/// id, not stable across a resync -- see `meeting::watch`'s own doc. A
/// dismissal that arrived after a resync had changed it would look up the
/// wrong event, or none. `dismiss_meeting_offer` is built against the pair
/// that *is* durable instead, the same one `meeting::watch::already_recorded`
/// already keys a recording's own history lookup by.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingOffer {
    pub event_id: EventId,
    pub calendar_id: CalendarId,
    pub uid: String,
    /// The event's own `Event::series` (`jatayu_core::calendar::Event`),
    /// carried along so `dismiss_meeting_offer` can compute the same series
    /// key `meeting::watch`'s own tick checked the event against, rather
    /// than only ever being able to derive one from `uid` -- which, for a
    /// recurring Google or Graph event, is unique per occurrence and would
    /// only ever let "never for this meeting" skip the one occurrence it
    /// was pressed on. See `detect::series_key_of`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    pub title: String,
    pub start: Timestamp,
    pub end: Timestamp,
    pub calendar_name: String,
    /// Detected on a calendar set to "Always": the shell has already begun
    /// recording, and this is a toast rather than a question.
    pub automatic: bool,
    /// The event's join link, if it has one (`detect::join_link`), for a
    /// "Join & take notes" button.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join_url: Option<String>,
    /// Whether a recording can start now: meeting notes are on and the
    /// speech model is usable. `false` makes the offer a prompt to set
    /// meeting notes up, and never [`MeetingOffer::automatic`].
    #[serde(default = "ready_by_default")]
    pub ready: bool,
    /// [`jatayu_core::meeting::MeetingSettings::auto_record`], and only
    /// while the offer is asking rather than recording on its own. Absent
    /// on an older service, which is the same as off.
    #[serde(default)]
    pub auto_record: bool,
}

fn ready_by_default() -> bool {
    true
}

/// Where the service's own remarks go.
///
/// Implemented by the shell (window events), the server (server-sent events)
/// and tests (a vector). The default implementations do nothing, so a
/// listener that cares about one kind is not obliged to write four methods.
pub trait EventSink: Send + Sync {
    fn notify(&self, notification: Notification) {
        let _ = notification;
    }

    fn changed(&self, change: Change) {
        let _ = change;
    }

    fn lock_state(&self, locked: bool) {
        let _ = locked;
    }

    fn meeting_offer(&self, offer: MeetingOffer) {
        let _ = offer;
    }

    /// A meeting's brief is ready -- see [`crate::meeting::brief`]. The
    /// desktop shell puts it on the meeting card; nothing else listens.
    fn meeting_brief(&self, brief: jatayu_core::meeting::brief::MeetingBrief) {
        let _ = brief;
    }

    /// A call to the person is ringing their phone, or has stopped ringing
    /// -- see `crate::push::calls`. An open app shows an Answer / Decline
    /// card while it rings; a sink that hands on to others passes it on.
    fn ring(&self, ring: Ring) {
        let _ = ring;
    }

    /// The notices router this sink records for, by its address, when the
    /// sink is that router's own wrapper: a shell that hands back the sink
    /// it read from `Service::events` must not have it wrapped a second
    /// time, which would record every notification twice (see
    /// `crate::notices::NoticeRouter::wrap`). A sink that hands on to
    /// others answers `None`: what it wraps is not what it is.
    fn notice_router(&self) -> Option<usize> {
        None
    }
}

/// A sink that drops everything. What a service runs with until one is set.
pub struct Silent;

impl EventSink for Silent {}

#[cfg(test)]
mod tests {
    //! Phase 6's `Kind` <-> `RecordKind` conversions. Both `TryFrom` impls
    //! are exhaustive matches with no wildcard, so the compiler already
    //! proves every variant is accounted for; these tests pin *where* each
    //! one goes, and that the exceptions on both sides are exactly the ones
    //! the docs on those impls name.
    use super::*;

    const RECORD_KINDS: [Kind; 52] = [
        Kind::Journal,
        Kind::Entry,
        Kind::Note,
        Kind::Template,
        Kind::Project,
        Kind::Task,
        Kind::Block,
        Kind::Calendar,
        Kind::Event,
        Kind::Shelf,
        Kind::Item,
        Kind::Log,
        Kind::Tracker,
        Kind::Reading,
        Kind::Area,
        Kind::Goal,
        Kind::Account,
        Kind::Mailbox,
        Kind::Thread,
        Kind::Draft,
        Kind::Conversation,
        Kind::Routine,
        Kind::RoutineRun,
        Kind::Job,
        Kind::Proposal,
        Kind::Memory,
        Kind::Recording,
        Kind::Transcript,
        Kind::Voiceprint,
        Kind::NewsSource,
        Kind::Story,
        Kind::BankLink,
        Kind::BankAccount,
        Kind::Txn,
        Kind::MoneyCategory,
        Kind::MoneyRule,
        Kind::ScreenApp,
        Kind::ScreenCategory,
        Kind::File,
        Kind::Album,
        Kind::HealthSource,
        Kind::Workout,
        Kind::Medication,
        Kind::Dose,
        Kind::Condition,
        Kind::LabResult,
        Kind::HealthDocument,
        Kind::Allergy,
        Kind::Food,
        Kind::Meal,
        Kind::MemoryTopic,
        Kind::Change,
    ];

    #[test]
    fn every_record_backed_change_kind_round_trips_through_record_kind() {
        for kind in RECORD_KINDS {
            let record = RecordKind::try_from(kind).unwrap_or_else(|()| {
                panic!("{kind:?} is one of the 48 record-backed kinds and should convert")
            });
            assert_eq!(Kind::try_from(record), Ok(kind), "{kind:?}");
        }
    }

    #[test]
    fn settings_and_background_task_name_no_record() {
        assert_eq!(RecordKind::try_from(Kind::Settings), Err(()));
        assert_eq!(RecordKind::try_from(Kind::BackgroundTask), Err(()));
    }

    #[test]
    fn a_mail_message_a_mail_op_and_the_assistants_own_message_have_no_change_kind_of_their_own() {
        // All three are real record kinds -- see `RecordDescriptor` in
        // `jatayu-core` -- but no `Change` is ever raised under their own
        // name; a mail message and a mail op both surface as
        // `Kind::Thread`, and the assistant's own message as
        // `Kind::Conversation`. See `TryFrom<RecordKind> for Kind`'s docs.
        assert_eq!(Kind::try_from(RecordKind::MailMessage), Err(()));
        assert_eq!(Kind::try_from(RecordKind::Op), Err(()));
        assert_eq!(Kind::try_from(RecordKind::Message), Err(()));
    }
}
