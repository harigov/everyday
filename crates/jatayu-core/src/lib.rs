//! Core of **Jatayu**, a private journal.
//!
//! This crate is the whole application minus its pixels: the domain model,
//! the encryption envelope, the pluggable storage abstraction, the search
//! index and the vault lifecycle. It has no UI, no platform and no async
//! runtime dependencies, which is what lets the same logic back a desktop
//! shell today and a mobile one later.
//!
//! ## Layers
//!
//! ```text
//!   Vault              lock / unlock, password changes, search index
//!     |
//!   JournalStore       trait: sqlite, postgres, ... (crate::store)
//!     +-- NoteStore      optional (crate::store::notes)
//!     +-- TaskStore      optional (crate::store::tasks)
//!     +-- CalendarStore  optional (crate::store::calendars)
//!     +-- LibraryStore   optional (crate::store::library)
//!     +-- TrackerStore   optional (crate::store::trackers)
//!     +-- PurposeStore   optional (crate::store::purpose)
//!     +-- RoutineStore   optional (crate::store::routines)
//!     +-- AgentStore     optional (crate::store::agent)
//!     +-- MeetingStore   optional (crate::store::meetings)
//!     |
//!   Cipher             trait: XChaCha20-Poly1305 or none (crate::crypto)
//! ```
//!
//! Every store past the first is optional, and a backend says which it
//! carries through [`Capabilities`]. The interface reads that and hides what
//! cannot work rather than failing at click time. The list is unnumbered on
//! purpose: they were once "the second domain", "the third", and the numbers
//! were wrong within two releases.
//!
//! ## Domains
//!
//! Journals and entries ([`model`]) are the original, and everything since is
//! another kind of thing a day can leave behind:
//!
//! - [`note`] — writing that is not filed under a day.
//! - [`task`] — projects, tasks and blocks of time: the todo app, and the
//!   records the calendar draws.
//! - [`calendar`] — subscribed calendars and the events read out of them.
//! - [`library`] — shelves, the things on them, and the log of what you did
//!   with them.
//! - [`tracker`] — what a day produced in numbers rather than in prose:
//!   habits, doses, symptoms, counts.
//! - [`purpose`] — the areas of your life and the goals under them, which is what
//!   lets any of the above answer "what was this *for*".
//! - [`routine`] — the assistant's standing work, and the log of what it did.
//! - [`agent`] — the assistant itself: its configuration, the threads you
//!   have had with it, and what you asked it to remember. The only domain
//!   that exists to act on the others rather than to record anything of its
//!   own.
//!
//! The calendar domain is the smallest of them on purpose. Time you schedule
//! for yourself was already a [`TimeBlock`] — a record in its own right, with
//! a planned/actual split and an ad-hoc subject, precisely so that a calendar
//! would not need a storage layer of its own. What [`calendar`] adds is the
//! part that genuinely was missing: *other people's* calendars, read from
//! iCalendar feeds by [`ics`].
//!
//! The library is the only domain that reaches outward for *content* rather
//! than for a feed: [`websearch`] looks a book or a film up and fills in the
//! metadata. It is built on the same principle as [`ics`] — this crate
//! composes the request and parses the reply, and something above it owns
//! the socket — so the whole of it is testable offline.
//! [`weather`] is the assistant's forecast, split the same way; [`air_quality`]
//! is what's in the air beside it.
//!
//! The tracking domain splits itself between two places for a reason worth
//! knowing: a [`Tracker`](tracker::Tracker) — the decision to record
//! something — is a vault record with its payload sealed, while a
//! [`Reading`](tracker::Reading) is a row of its own with its date, its
//! instant and its value in the clear. Definitions are few and must stay
//! private; readings are many and must stay scannable. A journal names the
//! trackers whose chips it draws and no more: the definitions used to live
//! inside the sealed journal record, which made a tracker belong to one
//! journal — see [`Journal::shown_trackers`](model::Journal::shown_trackers).

pub mod account;
pub mod agent;
pub mod air_quality;
pub mod backup;
pub mod blobstore;
pub mod brief;
pub mod calendar;
pub mod chat;
pub mod completable;
pub mod connection;
pub mod crypto;
pub mod deadline;
pub mod documents;
pub mod dream;
pub mod error;
pub mod files;
pub mod filing;
pub mod fsutil;
pub mod habit;
pub mod health;
pub mod hex;
pub mod hidden;
pub mod host;
pub mod ics;
pub mod id;
pub mod imagegen;
pub mod insights;
pub mod job;
pub mod karma;
pub mod keepintouch;
pub mod library;
pub mod llm;
pub mod lockfile;
pub mod mail;
pub mod mailsearch;
pub mod maps;
pub mod markup;
pub mod media;
pub mod meeting;
pub mod model;
pub mod money;
pub mod news;
pub mod note;
pub mod notice;
pub mod packstore;
pub mod profile;
pub mod prompt;
pub mod proposal;
pub mod purpose;
pub mod quick;
pub mod record;
pub mod recurrence;
pub mod richtext;
pub mod routine;
#[cfg(feature = "schema")]
pub mod schema;
pub mod screentime;
pub mod search;
pub mod server_backup;
pub mod setup;
pub mod speech;
pub mod store;
pub mod task;
pub mod template;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text;
pub mod timestamped;
pub mod tracker;
pub mod trash;
pub mod urlenc;
pub mod usage;
pub mod vault;
pub mod weather;
pub mod websearch;
pub mod writing;
pub mod zone;

pub use account::{
    Account, AccountSecret, AccountStatus, AgentCaller, AgentMailAccess, AuthMethod, Endpoint,
    EndpointSecurity, Identity, Permission as MailPermission, Preset as AccountPreset, Services,
};
pub use agent::{
    AgentSettings, Conversation, Memory, MemoryOrigin, Message, QuietHours, Role as MessageRole,
    Skill, ToolCall,
};
pub use blobstore::FileBlobStore;
pub use calendar::{Calendar, CalendarOrigin, CalendarProvider, Event, EventStatus, SyncReport};
pub use completable::Completable;
pub use error::{Error, Result};
pub use files::{
    Album, AlbumView, FileEntry, FileFilter, FileKind, FileOrigin, FilePage, FileQuery, FileSort,
    FileStatus, FileStorage, FileUpdate, FileUse, FilesSettings, FolderListing, FolderState,
    ImportOptions, MediaInfo,
};
pub use id::{
    AccountId, AlbumId, AllergyId, AreaId, BankAccountId, BankLinkId, BlobId, BlockId, CalendarId,
    ChangeId, ChatLinkId, ConditionId, ConnectionId, ConsumptionId, ConversationId, DoseId,
    DraftId, EntryId, EventId, FileId, FoodId, GoalId, HealthDocumentId, HealthSourceId, ItemId,
    JobId, JournalId, KindId, LabResultId, LogId, MailMessageId, MailboxId, MealId, MedicationId,
    MemoryId, MemoryTopicId, MessageId, MoneyCategoryId, MoneyRuleId, NewsSourceId, NoteId,
    NoticeId, OpId, PackId, ProjectId, ProposalId, QueueEntryId, ReadingId, RecordingId, RoutineId,
    RoutineRunId, ScreenAppId, ScreenCategoryId, ScreenSpanId, SkillId, StoryId, TaskId,
    TemplateId, ThreadId, TrackerId, TranscriptId, TrashId, TxnId, VoiceprintId, WorkoutId,
    WritingId,
};
pub use job::{Job, JobKind, JobOutput, JobRules, JobStatus, JobUpdate, Observed, Probe};
pub use library::{
    ExternalRating, FieldDef, FieldType, Item, ItemStatus, Kind, KindCount, LibraryStats, Link,
    LogEntry, LogEvent, Progress, Verbs,
};
pub use llm::{
    LLMConfig, LLMModelConfig, LLMProviderConfig, ModelAccess, ModelSettings, ModelTier, Provider,
};
pub use mail::{
    Address as MailAddress, Body as MailBody, Category as MailCategory, Draft as MailDraft,
    DraftState as MailDraftState, GmailMeta, Mailbox, MailboxRole, Message as MailMessage,
    MessageFlags, Op as MailOp, OpKind as MailOpKind, OpState as MailOpState,
    OpTarget as MailOpTarget, Origin as MailOrigin, PartRef as MailPartRef, Thread as MailThread,
};
pub use mailsearch::{
    Clause, DateBound, Hit, MailDoc, MailQuery, MailSearch, MessageKey, Op as QueryOp, QueryGroup,
    RelUnit, SearchCursor, SearchPage, TextMatch, ThreadKey,
};
pub use model::{Attachment, Entry, EntrySummary, Journal, Location, MediaKind, Weather};
pub use money::{
    AccountKind, BalanceSnapshot, BankAccount, BankLink, CategorizedBy, CategoryKind, LinkProvider,
    MoneyCategory, MoneyRule, PlaidEnvironment, Txn, TxnOrigin, TxnQuery,
};
pub use news::{
    Also, BodyOrigin, ConsumeMode, Consumption, ContentRef, Enclosure, FeedSettings, FetchState,
    HnList, NewsImage, NewsSource, PodcastSettings, QueueEntry, Retention, SourceKind,
    SourceSummary, Story, StoryBody, StoryFiles,
};
pub use note::{Note, NoteOrigin, NoteSummary};
pub use notice::{
    Channel as NoticeChannel, Notice, NoticeLog, NoticeSettings, NoticeState, StandingRequest,
    Until, Urgency,
};
pub use profile::Profile;
pub use proposal::{
    Payload, Proposal, ProposalKind, ProposalPolicy, ProposalSource, ProposalState, ProposedRecord,
};
pub use purpose::{
    Area, AreaEventMinutes, Goal, GoalActivity, GoalStatus, Purpose, PurposeMinutes,
};
pub use quick::{Prompt as QuickPrompt, QuickApp, QuickAsk, QuickContext, QuickPolicy};
pub use record::{RecordDescriptor, RecordKind};
pub use richtext::RichDoc;
pub use routine::{
    Delivered, DeliveredTo, Delivery, DreamScope, Due, Outcome, Routine, RoutineKind, RoutineRun,
    Trigger, Weekday,
};
pub use screentime::{
    Heartbeat, HeartbeatBatch, IngestReport, ScreenApp, ScreenCategory, ScreenQuery, ScreenReport,
    ScreenSpan, ScreenTimeSettings, SpanKind,
};
pub use store::accounts::AccountStore;
pub use store::agent::{AgentStore, ConversationQuery};
pub use store::calendars::{CalendarStore, EventQuery};
pub use store::files::FilesStore;
pub use store::health::HealthStore;
pub use store::jobs::{JobQuery, JobStore};
pub use store::library::{ItemQuery, ItemSort, LibraryStore, LogQuery};
pub use store::mail::{
    IngestMessage, MailStore, ThreadFilter, ThreadPage, UNREAD_BADGE_WINDOW, UnreadBadge,
    UnreadTarget,
};
pub use store::meetings::{MeetingStore, RecordingQuery};
pub use store::money::MoneyStore;
pub use store::news::{NewsStore, StoryCursor, StoryPage, StoryQuery};
pub use store::notes::{NoteQuery, NoteSort, NoteStore};
pub use store::proposals::{ProposalQuery, ProposalStore};
pub use store::purpose::{GoalQuery, PurposeStore, PurposeWindow};
pub use store::routines::RunQuery;
pub use store::screentime::ScreenTimeStore;
pub use store::tasks::{BlockQuery, ParentScope, ProjectScope, TaskQuery, TaskSort, TaskStore};
pub use store::trackers::{ReadingQuery, TrackerDay, TrackerStore};
pub use store::writing::{WritingQuery, WritingStore};
pub use store::{
    BackendInfo, BackendRegistry, BackendSettings, Capabilities, EntryQuery, JournalStore,
    SettingSpec, SortOrder, StoreContext, StoreFactory, StoreStats,
};
pub use task::{
    Assignee, BlockKind, BlockSubject, EventReminders, Priority, Project, ProjectStatus,
    ProjectTaskCount, ReminderSettings, ReminderTo, Task, TaskSource, TaskStats, TaskStatus,
    TimeBlock,
};
pub use template::{JournalTemplates, Template, TemplateRule, TemplateUse, When};
pub use timestamped::Timestamped;
pub use tracker::{
    Aggregate, Period, Reading, Standing, Tally, Target, Tracker, TrackerKind, TrackerSource,
};
pub use vault::{
    DeviceWrap, QueuePlace, RecoveryCode, UploadState, Vault, VaultConfig, VaultHeader, VaultStatus,
};
pub use websearch::{Fetcher, SearchRequest, SearchResult, Source, WebSearch};
pub use writing::{WritingAction, WritingAssist, WritingOutcome};
