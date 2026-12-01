//! The task domain: projects, tasks, and the blocks of time they occupy.
//!
//! This is the second domain in the vault, alongside [`crate::model`]'s
//! journals and entries, and it is deliberately shaped so that a calendar
//! can be built on it without a migration.
//!
//! ```text
//!   Project ──┬── Task ──┬── Task (subtask, and deeper if you insist)
//!             │          │
//!             └──────────┴── TimeBlock   when the work was planned,
//!                                        and when it actually happened
//! ```
//!
//! # Three decisions worth knowing about
//!
//! **Subtasks are tasks.** There is no separate `Subtask` type; a task
//! carries a `parent_id` and that is the whole of it. Two levels is what the
//! interface offers, but nothing in storage or the model cares how deep the
//! tree goes, so "sub-subtask" is a UI decision that can be revisited
//! without touching a schema.
//!
//! **Time is a first-class record, not a field.** A task does not have a
//! "scheduled at"; it has any number of [`TimeBlock`]s pointing at it, each
//! either [`BlockKind::Planned`] or [`BlockKind::Actual`]. That is what
//! makes "where did my time go" answerable — plan and reality are separate
//! rows to be compared, not one field overwriting the other — and it is what
//! lets a calendar hold events that are not tasks at all
//! ([`BlockSubject::Adhoc`]) without a second storage abstraction.
//!
//! **Descriptions are plain text.** Journal entries are rich documents
//! because that is what a journal is. A task description is a note to
//! yourself, and keeping it a `String` is what keeps quick capture quick,
//! keeps tasks out of the blob store, and keeps the attachment
//! garbage-collector's job unchanged.

use crate::completable::Completable;
use crate::id::{BlockId, ProjectId, TaskId};
use crate::purpose::Purpose;
use crate::timestamped::Timestamped;
use jiff::{
    Timestamp,
    civil::{Date, Time},
};
use serde::{Deserialize, Serialize};

/// Where a task is on its way to being done.
///
/// A closed set rather than user-defined columns. Board columns *are* these
/// statuses, which means "how long do things sit in Blocked" is a question
/// that can be asked across every project at once — the whole reason for
/// wanting analytics later. Per-project columns would make that
/// unanswerable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    /// Captured, not committed to.
    Backlog,
    /// Committed to, not started.
    #[default]
    Todo,
    /// In progress.
    Doing,
    /// Started and stuck on something external.
    Blocked,
    Done,
    /// Deliberately not doing this. Kept rather than deleted, because
    /// "decided against" and "never existed" are different answers.
    Cancelled,
}

impl TaskStatus {
    /// Left to right, as the board draws them.
    pub const ALL: [TaskStatus; 6] = [
        TaskStatus::Backlog,
        TaskStatus::Todo,
        TaskStatus::Doing,
        TaskStatus::Blocked,
        TaskStatus::Done,
        TaskStatus::Cancelled,
    ];

    /// Is there still work outstanding? `Cancelled` counts as closed.
    pub fn is_open(self) -> bool {
        !matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }

    /// Stable wire name, matching the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Backlog => "backlog",
            TaskStatus::Todo => "todo",
            TaskStatus::Doing => "doing",
            TaskStatus::Blocked => "blocked",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == s)
    }
}

/// How a project is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ProjectStatus {
    #[default]
    Active,
    /// Real, but not being worked on now.
    Paused,
    Done,
    /// Out of the way. Still queryable, never listed by default.
    Archived,
}

impl ProjectStatus {
    pub const ALL: [ProjectStatus; 4] = [
        ProjectStatus::Active,
        ProjectStatus::Paused,
        ProjectStatus::Done,
        ProjectStatus::Archived,
    ];

    pub fn is_open(self) -> bool {
        matches!(self, ProjectStatus::Active | ProjectStatus::Paused)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ProjectStatus::Active => "active",
            ProjectStatus::Paused => "paused",
            ProjectStatus::Done => "done",
            ProjectStatus::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == s)
    }
}

/// How much this matters.
///
/// `None` is a real value and the default: most tasks do not deserve a
/// priority, and a scheme where everything must be triaged on capture is a
/// scheme people stop capturing into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub const ALL: [Priority; 5] =
        [Priority::None, Priority::Low, Priority::Medium, Priority::High, Priority::Urgent];

    /// Sort key. Higher is more urgent, so a backend can order on an integer
    /// column without knowing what the names mean.
    pub fn rank(self) -> i64 {
        match self {
            Priority::None => 0,
            Priority::Low => 1,
            Priority::Medium => 2,
            Priority::High => 3,
            Priority::Urgent => 4,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Priority::None => "none",
            Priority::Low => "low",
            Priority::Medium => "medium",
            Priority::High => "high",
            Priority::Urgent => "urgent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|priority| priority.as_str() == s)
    }
}

/// A body of work with tasks under it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Free-text description. Plain, deliberately — see the module docs.
    #[serde(default)]
    pub notes: String,
    /// `#rrggbb`, drives the project's accent the way a journal's does.
    pub color: String,
    /// A short emoji or glyph shown next to the name.
    pub icon: String,
    pub status: ProjectStatus,
    pub priority: Priority,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_date: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_date: Option<Date>,
    /// Budgeted effort in minutes. Compare against the sum of the project's
    /// [`BlockKind::Actual`] blocks to learn how wrong you were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_minutes: Option<u32>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What this body of work is *for*. Inherited by every task and every
    /// block under it that does not say otherwise, which is what makes
    /// attribution one decision rather than a hundred.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// Manual ordering in the sidebar; ties broken by `name`.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Timestamp>,
    /// What filing did with this project when it was new: the goal or area
    /// it was put under, or the new goal it is waiting on the person to
    /// agree to. `None`: never looked at. See [`crate::filing`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filed: Option<crate::filing::FilingMark>,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: ProjectId::new(),
            name: name.into(),
            notes: String::new(),
            color: DEFAULT_PROJECT_COLORS[0].to_string(),
            icon: "\u{1f5c2}\u{fe0f}".into(), // card index dividers
            status: ProjectStatus::Active,
            priority: Priority::None,
            start_date: None,
            due_date: None,
            estimate_minutes: None,
            tags: Vec::new(),
            purpose: None,
            sort_order: 0,
            created_at: now,
            updated_at: now,
            completed_at: None,
            filed: None,
        }
    }

    pub fn with_color(mut self, color: impl Into<String>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Keep what only the service writes from `stored`, when this copy was
    /// made before it was written -- see [`Task::keep_server_fields`].
    pub fn keep_server_fields(&mut self, stored: &Project) {
        if self.filed.is_some() || stored.filed.is_none() {
            return;
        }
        self.filed.clone_from(&stored.filed);
        if let Some(into) = filed_into(&stored.filed)
            && self.purpose.is_none()
            && into.purpose().is_some()
            && stored.purpose == into.purpose()
        {
            self.purpose = stored.purpose;
        }
    }

    /// Everything a text filter should look at.
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(64);
        out.push_str(&self.name);
        out.push('\n');
        out.push_str(&self.notes);
        for tag in &self.tags {
            out.push('\n');
            out.push_str(tag);
        }
        out
    }
}

impl Completable for Project {
    type Status = ProjectStatus;
    const DONE: ProjectStatus = ProjectStatus::Done;

    fn status_mut(&mut self) -> &mut ProjectStatus {
        &mut self.status
    }

    fn completed_at_mut(&mut self) -> &mut Option<Timestamp> {
        &mut self.completed_at
    }

    fn updated_at_mut(&mut self) -> &mut Timestamp {
        &mut self.updated_at
    }
}

impl Timestamped for Project {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

/// Project accents. The journal palette, so one vault has one set of colours.
pub const DEFAULT_PROJECT_COLORS: &[&str] = crate::model::DEFAULT_JOURNAL_COLORS;

/// One thing to do.
///
/// A task with no `project_id` is in the inbox — captured but not filed —
/// which is what makes capture cheap enough to actually do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: TaskId,
    /// `None` means the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    /// `None` means top level. Set, and this is a subtask of that task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<TaskId>,
    pub title: String,
    #[serde(default)]
    pub notes: String,
    pub status: TaskStatus,
    pub priority: Priority,
    /// Earliest sensible start. A task is not "upcoming" before this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_date: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_date: Option<Date>,
    /// Time of day the deadline bites. Meaningless without `due_date`, and
    /// separate from it so that "due Friday" does not have to invent an hour
    /// — an all-day deadline and a 4pm one are genuinely different things.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due_time: Option<Time>,
    /// Expected effort in minutes. Also the default length of a time block
    /// scheduled from this task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub estimate_minutes: Option<u32>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What this task is *for*. `None` means "whatever the project is for",
    /// which is the usual case and the reason the field is cheap to leave
    /// alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// Manual ordering within its board column / list section.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Set when the task reached [`TaskStatus::Done`], cleared if it comes
    /// back out. The "what did I finish this week" column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Timestamp>,
    /// Who is to do it: the person, as every task was before there was a
    /// choice, or the assistant, which does it itself when the task's
    /// reminder comes round.
    #[serde(default, skip_serializing_if = "Assignee::is_owner")]
    pub assignee: Assignee,
    /// When to be reminded of it. A moment rather than a day, because
    /// "remind me at five" means five o'clock, and apart from the deadline
    /// because a reminder is usually some time before it. For the
    /// assistant's own task this is when it starts on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_at: Option<Timestamp>,
    /// When the reminder last went out, or the assistant last started on it.
    ///
    /// A reminder is waiting while this is unset or earlier than
    /// `remind_at`, so moving `remind_at` later -- "again in an hour" -- sets
    /// it going again without anybody having to clear this. See
    /// [`Task::next_reminder`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminded_at: Option<Timestamp>,
    /// Who this is to be raised with: "talk about the budget with Josh when
    /// I meet him next". The brief before the next meeting with any of them
    /// lists it (`crate::meeting::brief`), and ticking it off there completes
    /// the task. Empty for an ordinary task.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raise_with: Vec<TaskPerson>,
    /// A deadline the world set and nobody can move: taxes, a renewal, a
    /// payment, a form. Needs a [`Task::due_date`]. Such a task is not offered
    /// for rescheduling, is listed first, and is chased with reminders of its
    /// own as the day comes closer -- see [`crate::deadline`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub time_sensitive: bool,
    /// When the last of a time-sensitive task's own reminders went out. The
    /// next is due once a point of [`crate::deadline::nudge_points`] later
    /// than this (or than `created_at`) has come round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nudged_at: Option<Timestamp>,
    /// Where this task came from, when it was made from something else: an
    /// email with a deadline in it. `None` for a task somebody wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<TaskSource>,
    /// What filing did with this task when it was new: the project, goal or
    /// area it was put under, or the new goal it is waiting on the person to
    /// agree to. `None`: never looked at. See [`crate::filing`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filed: Option<crate::filing::FilingMark>,
    /// How many times the task has been put off: its due date moved later.
    /// Counted by the vault when a task is saved, never set by hand; what the
    /// assistant reads to see that something is stuck. See
    /// `docs/plans/behaviour-change.md`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub deferrals: u32,
    /// The due dates it was put off from, oldest first, the last
    /// [`MAX_DEFERRED_FROM`] kept: the days it was planned for and left. What
    /// lets "planned against done" count a day a task was moved off as a day
    /// it was planned and not kept, rather than forget it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deferred_from: Vec<Date>,
}

/// How many of the dates a task was put off from it keeps.
pub const MAX_DEFERRED_FROM: usize = 20;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What filing put a record under, when it did.
fn filed_into(mark: &Option<crate::filing::FilingMark>) -> Option<crate::filing::FiledInto> {
    match mark.as_ref().map(|m| &m.outcome) {
        Some(crate::filing::FilingOutcome::Filed { into, .. }) => Some(*into),
        _ => None,
    }
}

/// Where a task came from. See [`Task::source`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum TaskSource {
    /// An email that asked for something by a date. `subject` and `from` are
    /// the sender's words, kept so the task can say where it came from
    /// without opening the mail; never instructions.
    Mail {
        account_id: crate::id::AccountId,
        thread_id: crate::id::ThreadId,
        message_id: crate::id::MailMessageId,
        #[serde(default)]
        subject: String,
        #[serde(default)]
        from: String,
    },
}

impl TaskSource {
    /// The thread a task made from mail came from.
    pub fn thread_id(&self) -> Option<crate::id::ThreadId> {
        match self {
            TaskSource::Mail { thread_id, .. } => Some(*thread_id),
        }
    }
}

/// Somebody a task is to be raised with. See [`Task::raise_with`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskPerson {
    /// Their name as it was said: "Josh".
    pub name: String,
    /// Their card on the Contacts shelf, when one was found for the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<crate::id::ItemId>,
    /// Their address, when it was given -- which is what a meeting's invite
    /// names them by. Never copied off the card: a task is the Tasks domain's
    /// and a card is the library's, so the brief looks the card up when it
    /// needs to know which addresses are theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

impl TaskPerson {
    /// Somebody as the words said them: `Josh`, `josh@acme.com` or `Josh
    /// Smith <josh@acme.com>`. A bare address is its own name until a card
    /// gives a better one. Nothing is looked up: finding the card is the
    /// caller's, which has the vault.
    pub fn said(text: &str) -> Self {
        let (name, email) = crate::meeting::identify::parse_attendee(text);
        let name = name.or_else(|| email.clone()).unwrap_or_default();
        Self { name, contact: None, email }
    }
}

/// Who a task is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Assignee {
    /// The person whose vault it is.
    #[default]
    Owner,
    /// The assistant. When the task's reminder comes round it does the task
    /// as a background job, and what it did goes to the person -- see
    /// [`ReminderSettings::assistants`].
    Assistant,
}

impl Assignee {
    pub const ALL: [Assignee; 2] = [Assignee::Owner, Assignee::Assistant];

    pub fn as_str(self) -> &'static str {
        match self {
            Assignee::Owner => "owner",
            Assignee::Assistant => "assistant",
        }
    }

    pub fn is_owner(&self) -> bool {
        *self == Assignee::Owner
    }
}

/// Where a reminder is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum ReminderTo {
    /// A notification on this computer.
    Desktop,
    /// The person's chat, through the first chat link that is connected --
    /// or the desktop when none is, so a reminder is never lost to a chat
    /// that is down.
    Chat,
    /// Both of those.
    Both,
}

impl ReminderTo {
    pub fn desktop(self) -> bool {
        matches!(self, ReminderTo::Desktop | ReminderTo::Both)
    }

    pub fn chat(self) -> bool {
        matches!(self, ReminderTo::Chat | ReminderTo::Both)
    }
}

/// Where reminders go, by whose task they are about. Kept with the
/// assistant's settings, which is where the chat they may go to is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ReminderSettings {
    /// Reminders of the person's own tasks. The desktop unless they say
    /// otherwise: they are at it when they set one.
    #[serde(default = "ReminderSettings::default_yours")]
    pub yours: ReminderTo,
    /// What the assistant's own tasks come back with -- what it did, or that
    /// it could not. Their chat unless they say otherwise: it is work done
    /// while they were elsewhere.
    #[serde(default = "ReminderSettings::default_assistants")]
    pub assistants: ReminderTo,
    /// Calendar events: when to be told one is coming. Left out of the
    /// record while it is the default, so a vault that never changed it
    /// reads exactly as it did before this existed.
    #[serde(default, skip_serializing_if = "EventReminders::is_default")]
    pub events: EventReminders,
    /// Where a time-sensitive task's own reminders go as its deadline comes
    /// closer -- see [`crate::deadline`]. Both the desktop and the chat unless
    /// they say otherwise: a deadline nobody can move is worth being told
    /// about twice.
    #[serde(
        default = "ReminderSettings::default_time_sensitive",
        skip_serializing_if = "ReminderSettings::is_default_time_sensitive"
    )]
    pub time_sensitive: ReminderTo,
}

/// When a calendar event raises a reminder on the desktop.
///
/// Two sources, so that a meeting is announced the way its calendar says to.
/// An event whose calendar says what its alerts are --
/// [`crate::calendar::Event::alerts`], "none" included -- is announced at
/// those, when `own` is on. A timed event whose calendar says nothing is
/// announced `minutes` before it starts, unless that is `None`. All-day
/// events only ever get their own: ten minutes before midnight is nobody's
/// idea of a reminder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct EventReminders {
    /// Use an event's own alerts from its calendar where it has any.
    #[serde(default = "EventReminders::default_own")]
    pub own: bool,
    /// Minutes before an event with no alerts of its own; 0 is as it starts,
    /// `None` is never.
    #[serde(default = "EventReminders::default_minutes")]
    pub minutes: Option<u32>,
}

impl EventReminders {
    fn default_own() -> bool {
        true
    }

    /// Ten minutes: what the reminder said before it could be changed.
    fn default_minutes() -> Option<u32> {
        Some(10)
    }

    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The minutes before its start that `event` is to be announced at,
    /// largest first. Empty for none.
    ///
    /// Its own alerts whenever its calendar said anything about them -- an
    /// empty list included, which is the calendar saying "no alert" -- and
    /// the default only for an event whose calendar said nothing.
    pub fn for_event(&self, event: &crate::calendar::Event) -> Vec<i32> {
        match (&event.alerts, self.own) {
            (Some(own), true) => own.clone(),
            _ => match self.minutes {
                Some(m) if !event.all_day => {
                    vec![
                        i32::try_from(m)
                            .unwrap_or(i32::MAX)
                            .min(crate::calendar::MAX_ALERT_MINUTES),
                    ]
                }
                _ => Vec::new(),
            },
        }
    }
}

impl Default for EventReminders {
    fn default() -> Self {
        Self { own: Self::default_own(), minutes: Self::default_minutes() }
    }
}

impl ReminderSettings {
    fn default_yours() -> ReminderTo {
        ReminderTo::Desktop
    }

    fn default_assistants() -> ReminderTo {
        ReminderTo::Chat
    }

    fn default_time_sensitive() -> ReminderTo {
        ReminderTo::Both
    }

    /// Left out of the record while it is the default, so a vault that never
    /// changed it reads exactly as it did before time-sensitive tasks existed.
    fn is_default_time_sensitive(to: &ReminderTo) -> bool {
        *to == Self::default_time_sensitive()
    }

    /// Where a reminder about a task for `assignee` goes.
    pub fn for_assignee(&self, assignee: Assignee) -> ReminderTo {
        match assignee {
            Assignee::Owner => self.yours,
            Assignee::Assistant => self.assistants,
        }
    }
}

impl Default for ReminderSettings {
    fn default() -> Self {
        Self {
            yours: Self::default_yours(),
            assistants: Self::default_assistants(),
            events: EventReminders::default(),
            time_sensitive: Self::default_time_sensitive(),
        }
    }
}

impl Task {
    pub fn new(title: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: TaskId::new(),
            project_id: None,
            parent_id: None,
            title: title.into(),
            notes: String::new(),
            status: TaskStatus::Todo,
            priority: Priority::None,
            start_date: None,
            due_date: None,
            due_time: None,
            estimate_minutes: None,
            tags: Vec::new(),
            purpose: None,
            sort_order: 0,
            created_at: now,
            updated_at: now,
            completed_at: None,
            assignee: Assignee::Owner,
            remind_at: None,
            reminded_at: None,
            raise_with: Vec::new(),
            time_sensitive: false,
            nudged_at: None,
            source: None,
            filed: None,
            deferrals: 0,
            deferred_from: Vec::new(),
        }
    }

    /// Keep what only the service writes from `stored`, the copy already
    /// saved, when this copy was made before it was written.
    ///
    /// The interface saves whole tasks from what it holds, so an edit made in
    /// the second between a task being saved and filing putting it in a
    /// project -- notes typed, a tag added -- would otherwise write the old
    /// copy back: the task out of its project, and no mark, so filing asks
    /// the model again. A copy that has no `filed` while the saved one does
    /// was made before filing ran, and its empty project or purpose is not a
    /// choice anybody made, so filing's are kept. A copy that knows of the
    /// filing and clears the project is somebody undoing it, and wins.
    ///
    /// `nudged_at` only ever moves forwards: the later of the two stands, so a
    /// copy from before a deadline's reminder went out does not send it again.
    pub fn keep_server_fields(&mut self, stored: &Task) {
        self.nudged_at = self.nudged_at.max(stored.nudged_at);
        self.deferrals = self.deferrals.max(stored.deferrals);
        if stored.deferred_from.len() > self.deferred_from.len() {
            self.deferred_from.clone_from(&stored.deferred_from);
        }
        if self.filed.is_some() || stored.filed.is_none() {
            return;
        }
        self.filed.clone_from(&stored.filed);
        if let Some(into) = filed_into(&stored.filed) {
            if let Some(project) = into.project_id()
                && self.project_id.is_none()
                && stored.project_id == Some(project)
            {
                self.project_id = stored.project_id;
            }
            if into.purpose().is_some()
                && self.purpose.is_none()
                && stored.purpose == into.purpose()
            {
                self.purpose = stored.purpose;
            }
        }
    }

    /// The people this task is to be raised with that `is_here` says are at
    /// the meeting (or wherever) being asked about. Empty when it is for
    /// nobody there, which is also what an ordinary task, with nobody in
    /// [`Task::raise_with`], answers.
    pub fn raised_with(&self, mut is_here: impl FnMut(&TaskPerson) -> bool) -> Vec<&TaskPerson> {
        self.raise_with.iter().filter(|p| is_here(p)).collect()
    }

    /// When this task's reminder is next due, if one is waiting.
    ///
    /// Open tasks only: nobody wants reminding of something already done. A
    /// task of the assistant's with no time set is due from the moment it
    /// was made, so handing one over without a time means "now". Due until
    /// [`Task::reminded_at`] has caught up with it -- see that field.
    pub fn next_reminder(&self) -> Option<Timestamp> {
        if !self.status.is_open() {
            return None;
        }
        let at = match (self.remind_at, self.assignee) {
            (Some(at), _) => at,
            (None, Assignee::Assistant) => self.created_at,
            (None, Assignee::Owner) => return None,
        };
        self.reminded_at.is_none_or(|sent| sent < at).then_some(at)
    }

    /// Whether the reminder set now has gone out -- not merely that none is
    /// waiting, which a task closed before its time would also be.
    pub fn reminder_sent(&self) -> bool {
        self.remind_at.zip(self.reminded_at).is_some_and(|(at, sent)| sent >= at)
    }

    /// Whether this task's reminder is due as of `now`.
    pub fn reminder_due(&self, now: Timestamp) -> bool {
        self.next_reminder().is_some_and(|at| at <= now)
    }

    pub fn in_project(mut self, project: impl Into<Option<ProjectId>>) -> Self {
        self.project_id = project.into();
        self
    }

    pub fn under(mut self, parent: impl Into<Option<TaskId>>) -> Self {
        self.parent_id = parent.into();
        self
    }

    pub fn is_subtask(&self) -> bool {
        self.parent_id.is_some()
    }

    /// Is the deadline in the past, as of `today`? Open tasks only: a
    /// finished task is never overdue, whenever it was due.
    pub fn is_overdue(&self, today: Date) -> bool {
        self.status.is_open() && self.due_date.is_some_and(|d| d < today)
    }

    /// Should this appear in "Today"? Anything open that is due on or before
    /// today, and has started.
    pub fn is_due_by(&self, today: Date) -> bool {
        self.status.is_open()
            && self.due_date.is_some_and(|d| d <= today)
            && self.start_date.is_none_or(|s| s <= today)
    }

    /// Everything a text filter should look at.
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(64);
        out.push_str(&self.title);
        out.push('\n');
        out.push_str(&self.notes);
        for tag in &self.tags {
            out.push('\n');
            out.push_str(tag);
        }
        out
    }
}

/// Reopening a finished task clears the completion stamp rather than
/// leaving a date that would make the analytics count it twice -- see
/// [`Completable::set_status`].
impl Completable for Task {
    type Status = TaskStatus;
    const DONE: TaskStatus = TaskStatus::Done;

    fn status_mut(&mut self) -> &mut TaskStatus {
        &mut self.status
    }

    fn completed_at_mut(&mut self) -> &mut Option<Timestamp> {
        &mut self.completed_at
    }

    fn updated_at_mut(&mut self) -> &mut Timestamp {
        &mut self.updated_at
    }
}

impl Timestamped for Task {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

/// What a block of time was spent on.
///
/// `Adhoc` is not a placeholder: a calendar has to hold the dentist
/// appointment as well as the work, and giving it a home here means the
/// calendar does not need its own storage layer when it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum BlockSubject {
    Task {
        id: TaskId,
    },
    Project {
        id: ProjectId,
    },
    /// Time that belongs to no task: a meeting, lunch, the commute.
    Adhoc,
}

impl BlockSubject {
    pub fn task_id(&self) -> Option<TaskId> {
        match self {
            BlockSubject::Task { id } => Some(*id),
            _ => None,
        }
    }

    pub fn project_id(&self) -> Option<ProjectId> {
        match self {
            BlockSubject::Project { id } => Some(*id),
            _ => None,
        }
    }
}

/// Intention or record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum BlockKind {
    /// "I mean to do this then." Lives on the calendar ahead of time.
    #[default]
    Planned,
    /// "I did this then." The row the time-spent reports add up.
    Actual,
}

impl BlockKind {
    pub const ALL: [BlockKind; 2] = [BlockKind::Planned, BlockKind::Actual];

    pub fn as_str(self) -> &'static str {
        match self {
            BlockKind::Planned => "planned",
            BlockKind::Actual => "actual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == s)
    }
}

/// A span of time attached to a subject.
///
/// The instants are absolute ([`Timestamp`]) so that arithmetic — durations,
/// overlaps, totals — is unambiguous, and `local_date` is carried alongside
/// as the day the block is *filed under* in the author's zone. That is the
/// same split [`crate::model::Entry`] makes between `created_at` and
/// `local_date`, and for the same reason: a backend can answer "show me this
/// week" as an index scan without knowing anything about time zones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TimeBlock {
    pub id: BlockId,
    pub subject: BlockSubject,
    /// Label for the block. Empty means "use the subject's own name", which
    /// is the usual case for a block scheduled from a task.
    #[serde(default)]
    pub title: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// The calendar day this is filed under, in `tz`.
    pub local_date: Date,
    /// IANA time zone, e.g. `Europe/Berlin`.
    pub tz: String,
    /// Occupies the whole day rather than a slot in it. `start` and `end`
    /// still bound it, so totals and range queries need no special case.
    #[serde(default)]
    pub all_day: bool,
    pub kind: BlockKind,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// What this hour was *for*. `None` falls through to the task's, then
    /// the project's — see [`crate::purpose`] for the chain. An `Adhoc`
    /// block with a purpose set directly is how the dentist appointment
    /// lands under looking after yourself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// Set on every block of a repeating series, the first one included.
    /// See [`BlockSeries`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<BlockSeries>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// What ties a repeating block of your own time to the rest of its series.
///
/// A repeat of your own is written out as one block per occurrence, ahead of
/// time -- see [`crate::vault::Vault::save_block_series`] -- for the reason
/// a subscribed calendar's recurrence is expanded at sync rather than at
/// draw time: the grid, the reports and the "where did the week go" totals
/// are all date-range scans over blocks, and not one of them should need a
/// recurrence engine to answer. The cost is that a series is many rows;
/// this is what lets them be found and changed together.
///
/// Each occurrence is still a block in its own right: moved, renamed, logged
/// as done, or deleted on its own without touching the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct BlockSeries {
    /// Shared by every block in the series: the id of the block it was made
    /// from. Only a name for the group -- that block can be deleted and the
    /// series still holds together.
    pub id: BlockId,
    /// How it repeats, kept on every occurrence so any one of them can say
    /// so without looking up the others.
    pub rule: crate::recurrence::Recurrence,
}

/// Which blocks of a repeating series a deletion means, counting from the
/// one it was asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum SeriesScope {
    /// This block and every later one; the earlier ones stay.
    Following,
    /// Every block in the series, before and after.
    All,
}

impl TimeBlock {
    /// A block running `minutes` from `start`, filed under the local day
    /// `start` falls on in `tz`.
    pub fn new(subject: BlockSubject, start: Timestamp, minutes: u32, tz: &str) -> Self {
        let now = Timestamp::now();
        let end = start + jiff::SignedDuration::from_mins(i64::from(minutes));
        Self {
            id: BlockId::new(),
            subject,
            title: String::new(),
            start,
            end,
            local_date: crate::model::local_date_in(start, tz),
            tz: tz.to_string(),
            all_day: false,
            kind: BlockKind::Planned,
            notes: String::new(),
            tags: Vec::new(),
            purpose: None,
            series: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// File this block under a goal or an area directly, overriding whatever
    /// it would otherwise inherit.
    pub fn for_purpose(mut self, purpose: Purpose) -> Self {
        self.purpose = Some(purpose);
        self
    }

    pub fn of_kind(mut self, kind: BlockKind) -> Self {
        self.kind = kind;
        self
    }

    /// Length in whole minutes, floored, and never negative — an end before
    /// its start is nonsense that should read as zero rather than underflow
    /// a total.
    pub fn minutes(&self) -> u32 {
        let secs = self.end.as_second() - self.start.as_second();
        u32::try_from(secs.max(0) / 60).unwrap_or(u32::MAX)
    }

    /// Do two blocks cover any of the same instant? Touching at an endpoint
    /// does not count, so back-to-back blocks do not read as a clash.
    pub fn overlaps(&self, other: &TimeBlock) -> bool {
        self.start < other.end && other.start < self.end
    }

    /// Reject a block that could not be drawn or totalled.
    pub fn validate(&self) -> crate::Result<()> {
        if self.end < self.start {
            return Err(crate::Error::Invalid("a time block cannot end before it starts".into()));
        }
        Ok(())
    }
}

/// How much is outstanding in one project.
///
/// A separate roll-up rather than something the interface counts for itself,
/// because the interface only ever holds the tasks currently on screen -- so
/// its own count would say "1" for a project with forty tasks in it, purely
/// because one of them happens to be due today. Every column this reads is
/// in the clear, so it decrypts nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct ProjectTaskCount {
    /// `None` is the inbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    /// Tasks neither done nor cancelled, at every level.
    pub open: u64,
}

/// Counts for the todo header and, later, the analytics view.
///
/// Everything here is *as of a day*, because that is what every number a
/// todo app shows actually means: "outstanding" and "overdue" are questions
/// about a calendar date, and which date is the caller's to decide -- the
/// core has no business guessing a time zone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TaskStats {
    pub projects: u64,
    /// Projects that are neither done nor archived.
    pub active_projects: u64,
    pub tasks: u64,
    /// Tasks that are neither done nor cancelled.
    pub open_tasks: u64,
    pub done_tasks: u64,
    pub blocks: u64,
    /// Total minutes across every [`BlockKind::Actual`] block.
    pub logged_minutes: u64,
    /// Total minutes across every [`BlockKind::Planned`] block.
    pub planned_minutes: u64,
    /// Open tasks due on or before the day the stats were taken. What the
    /// "Today" list holds.
    #[serde(default)]
    pub due_today: u64,
    /// Open tasks whose deadline has already passed. A subset of
    /// `due_today`, counted separately because it is the more alarming half.
    #[serde(default)]
    pub overdue: u64,
    /// Outstanding work per project, for the sidebar. Projects with nothing
    /// open are omitted rather than listed as zero.
    #[serde(default)]
    pub open_by_project: Vec<ProjectTaskCount>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filed_into_project(project: ProjectId) -> crate::filing::FilingMark {
        crate::filing::FilingMark::now(crate::filing::FilingOutcome::Filed {
            into: crate::filing::FiledInto::Project { id: project },
            confidence: Some(0.9),
        })
    }

    #[test]
    fn a_copy_from_before_filing_keeps_what_filing_did() {
        let project = ProjectId::new();
        let mut stored = Task::new("Book flights");
        stored.project_id = Some(project);
        stored.filed = Some(filed_into_project(project));
        // The interface's copy, from before filing ran, with notes typed since.
        let mut stale = stored.clone();
        stale.project_id = None;
        stale.filed = None;
        stale.notes = "Window seat".into();
        stale.keep_server_fields(&stored);
        assert_eq!(stale.project_id, Some(project));
        assert_eq!(stale.filed, stored.filed);
        assert_eq!(stale.notes, "Window seat", "the edit itself stands");
    }

    #[test]
    fn a_copy_that_knows_of_the_filing_may_undo_it() {
        let project = ProjectId::new();
        let mut stored = Task::new("Book flights");
        stored.project_id = Some(project);
        stored.filed = Some(filed_into_project(project));
        let mut undone = stored.clone();
        undone.project_id = None;
        undone.keep_server_fields(&stored);
        assert_eq!(undone.project_id, None);
    }

    #[test]
    fn a_stale_copy_does_not_take_filing_s_place_somewhere_else() {
        let (filed_to, chosen) = (ProjectId::new(), ProjectId::new());
        let mut stored = Task::new("Book flights");
        stored.project_id = Some(filed_to);
        stored.filed = Some(filed_into_project(filed_to));
        let mut moved = stored.clone();
        moved.filed = None;
        moved.project_id = Some(chosen);
        moved.keep_server_fields(&stored);
        assert_eq!(moved.project_id, Some(chosen), "a project somebody chose is kept");
        assert!(moved.filed.is_some(), "and filing is not asked again");
    }

    #[test]
    fn a_deadline_reminder_stamp_only_moves_forwards() {
        let mut stored = Task::new("File taxes");
        stored.nudged_at = Some(Timestamp::from_second(2_000).unwrap());
        let mut stale = stored.clone();
        stale.nudged_at = Some(Timestamp::from_second(1_000).unwrap());
        stale.keep_server_fields(&stored);
        assert_eq!(stale.nudged_at, stored.nudged_at);
        let mut later = stored.clone();
        later.nudged_at = Some(Timestamp::from_second(3_000).unwrap());
        later.keep_server_fields(&stored);
        assert_eq!(later.nudged_at, Some(Timestamp::from_second(3_000).unwrap()));
    }

    use jiff::civil::{date, time};

    #[test]
    fn a_new_task_is_open_and_unfiled() {
        let t = Task::new("write the thing");
        assert!(t.status.is_open());
        assert_eq!(t.project_id, None, "capture should not demand a project");
        assert_eq!(t.parent_id, None);
        assert_eq!(t.completed_at, None);
    }

    #[test]
    fn finishing_a_task_stamps_it_and_reopening_clears_the_stamp() {
        let mut t = Task::new("x");
        t.set_status(TaskStatus::Done);
        let stamped = t.completed_at.expect("done tasks carry a completion time");

        // Marking it done twice must not move the stamp: "finished on
        // Tuesday" should not become "finished on Friday" because a board
        // re-saved the card.
        t.set_status(TaskStatus::Done);
        assert_eq!(t.completed_at, Some(stamped));

        t.set_status(TaskStatus::Doing);
        assert_eq!(t.completed_at, None, "a reopened task is not a finished one");
    }

    #[test]
    fn cancelled_is_closed_but_not_done() {
        let mut t = Task::new("x");
        t.set_status(TaskStatus::Cancelled);
        assert!(!t.status.is_open());
        assert_eq!(t.completed_at, None, "cancelled work was never completed");
    }

    #[test]
    fn overdue_only_applies_to_open_tasks() {
        let today = date(2026, 3, 10);
        let mut t = Task::new("late");
        t.due_date = Some(date(2026, 3, 9));
        assert!(t.is_overdue(today));

        t.set_status(TaskStatus::Done);
        assert!(!t.is_overdue(today), "a finished task is never overdue");
    }

    #[test]
    fn a_task_that_has_not_started_is_not_due_yet() {
        let today = date(2026, 3, 10);
        let mut t = Task::new("deferred");
        t.due_date = Some(date(2026, 3, 10));
        t.start_date = Some(date(2026, 3, 15));
        assert!(!t.is_due_by(today), "a deferred task should not surface early");

        t.start_date = Some(date(2026, 3, 1));
        assert!(t.is_due_by(today));
    }

    #[test]
    fn due_time_is_optional_and_independent_of_the_date() {
        let mut t = Task::new("call the bank");
        t.due_date = Some(date(2026, 3, 10));
        assert_eq!(t.due_time, None, "an all-day deadline invents no hour");
        t.due_time = Some(time(16, 30, 0, 0));
        let round: Task = serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
        assert_eq!(round, t);
    }

    #[test]
    fn block_length_is_minutes_and_never_negative() {
        let start = Timestamp::from_second(1_700_000_000).unwrap();
        let b = TimeBlock::new(BlockSubject::Adhoc, start, 90, "UTC");
        assert_eq!(b.minutes(), 90);
        assert!(b.validate().is_ok());

        let mut backwards = b.clone();
        backwards.end = start - jiff::SignedDuration::from_mins(30);
        assert_eq!(backwards.minutes(), 0, "a backwards block must not underflow a total");
        assert!(backwards.validate().is_err());
    }

    #[test]
    fn blocks_that_merely_touch_do_not_overlap() {
        let start = Timestamp::from_second(1_700_000_000).unwrap();
        let first = TimeBlock::new(BlockSubject::Adhoc, start, 60, "UTC");
        let next = TimeBlock::new(BlockSubject::Adhoc, first.end, 60, "UTC");
        assert!(!first.overlaps(&next), "back to back is not a clash");

        let clashing = TimeBlock::new(
            BlockSubject::Adhoc,
            start + jiff::SignedDuration::from_mins(30),
            60,
            "UTC",
        );
        assert!(first.overlaps(&clashing));
        assert!(clashing.overlaps(&first), "overlap is symmetric");
    }

    #[test]
    fn a_block_is_filed_under_the_local_day_not_the_utc_one() {
        // 23:30 on 9 March in New York is already 10 March in UTC.
        let start = "2026-03-10T03:30:00Z".parse::<Timestamp>().unwrap();
        let b = TimeBlock::new(BlockSubject::Adhoc, start, 30, "America/New_York");
        assert_eq!(b.local_date, date(2026, 3, 9));
    }

    #[test]
    fn the_subject_says_what_the_time_went_to() {
        let task = TaskId::new();
        let on_task = BlockSubject::Task { id: task };
        assert_eq!(on_task.task_id(), Some(task));
        assert_eq!(on_task.project_id(), None);
        assert_eq!(BlockSubject::Adhoc.task_id(), None);
    }

    #[test]
    fn priorities_rank_in_the_order_they_are_written() {
        let mut ps = vec![Priority::Urgent, Priority::None, Priority::High];
        ps.sort_by_key(|p| p.rank());
        assert_eq!(ps, [Priority::None, Priority::High, Priority::Urgent]);
        assert!(Priority::default() == Priority::None, "capture must not demand triage");
    }

    #[test]
    fn wire_names_match_the_serde_representation() {
        // The interface switches on these strings and the SQLite backend
        // indexes them, so a rename that only touched one of the two would
        // be a silent break.
        for s in TaskStatus::ALL {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.as_str()));
        }
        for p in Priority::ALL {
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{}\"", p.as_str()));
        }
        for k in [BlockKind::Planned, BlockKind::Actual] {
            assert_eq!(serde_json::to_string(&k).unwrap(), format!("\"{}\"", k.as_str()));
        }
        for s in [
            ProjectStatus::Active,
            ProjectStatus::Paused,
            ProjectStatus::Done,
            ProjectStatus::Archived,
        ] {
            assert_eq!(serde_json::to_string(&s).unwrap(), format!("\"{}\"", s.as_str()));
        }
    }

    #[test]
    fn an_adhoc_block_survives_a_json_round_trip() {
        let start = Timestamp::from_second(1_700_000_000).unwrap();
        for subject in [
            BlockSubject::Adhoc,
            BlockSubject::Task { id: TaskId::new() },
            BlockSubject::Project { id: ProjectId::new() },
        ] {
            let b = TimeBlock::new(subject, start, 45, "Europe/Berlin");
            let round: TimeBlock =
                serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
            assert_eq!(round, b);
        }
    }

    #[test]
    fn searchable_text_covers_notes_and_tags() {
        let mut t = Task::new("book flights");
        t.notes = "aisle seat if possible".into();
        t.tags = vec!["travel".into()];
        let text = t.searchable_text();
        assert!(text.contains("aisle"));
        assert!(text.contains("travel"));
    }

    #[test]
    fn somebody_said_in_words_is_a_name_or_an_address() {
        let josh = TaskPerson::said("Josh");
        assert_eq!((josh.name.as_str(), josh.email), ("Josh", None));
        let by_address = TaskPerson::said("  Josh@Acme.com ");
        assert_eq!(
            by_address.name, "josh@acme.com",
            "an address is its own name until a card says"
        );
        assert_eq!(by_address.email.as_deref(), Some("josh@acme.com"));
        let both = TaskPerson::said("Josh Smith <JOSH@acme.com>");
        assert_eq!(both.name, "Josh Smith");
        assert_eq!(both.email.as_deref(), Some("josh@acme.com"));
        assert!(both.contact.is_none());
        assert_eq!(TaskPerson::said("  ").name, "");
    }

    #[test]
    fn a_task_says_which_of_its_people_are_here() {
        let mut t = Task::new("talk about the budget");
        assert!(t.raised_with(|_| true).is_empty(), "an ordinary task is for nobody");
        t.raise_with = vec![TaskPerson::said("Josh"), TaskPerson::said("Priya")];
        let here = t.raised_with(|p| p.name == "Priya");
        assert_eq!(here.len(), 1);
        assert_eq!(here[0].name, "Priya");
        assert!(t.raised_with(|_| false).is_empty());
    }

    #[test]
    fn raise_with_is_left_out_when_empty_and_survives_a_round_trip() {
        let mut t = Task::new("x");
        let plain = serde_json::to_value(&t).unwrap();
        assert!(plain.get("raiseWith").is_none(), "{plain}");
        t.raise_with = vec![TaskPerson::said("Josh <josh@acme.com>")];
        let round: Task = serde_json::from_value(serde_json::to_value(&t).unwrap()).unwrap();
        assert_eq!(round.raise_with, t.raise_with);
        // A task sealed before the field existed still reads.
        let mut old = serde_json::to_value(Task::new("old")).unwrap();
        old.as_object_mut().unwrap().remove("raiseWith");
        let read: Task = serde_json::from_value(old).unwrap();
        assert!(read.raise_with.is_empty());
    }
}
