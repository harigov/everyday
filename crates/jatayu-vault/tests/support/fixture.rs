//! Builds one record of every kind the [`Vault`] API can write, with fixed
//! ids and fixed timestamps, so the bytes it produces are reproducible.
//!
//! This is Phase 0.3's fixture: `jatayu-vault/tests/fixture_writer.rs`
//! calls [`build`] once to make the vaults checked into `tests/fixtures/`,
//! and `jatayu-vault/tests/frozen_vault.rs` calls it a second time, at a
//! different [`Ids`]/[`Clock`] base, to prove today's write path still
//! produces a readable result after the fixture was frozen. Both callers
//! run the same function so the two can never quietly drift apart.
//!
//! # Why ids and timestamps are hand-rolled here
//!
//! Every `X::new(...)` constructor in the domain calls `Timestamp::now()`
//! and `XId::new()` calls `Uuid::now_v7()` -- right for the application,
//! wrong for a fixture that has to read back identically however many times
//! it is regenerated. [`Ids`] and [`Clock`] are deterministic stand-ins for
//! both, so every record built here gets a fixed id and a fixed
//! `created_at`/`updated_at` instead. Nothing in this file calls a mutator
//! that stamps `Timestamp::now()` on its own (`Journal::show`,
//! `Task::set_status`, and so on) -- fields are set directly instead, for
//! the same reason.

#![allow(dead_code)]

use jatayu_core::account::{Account, AccountSecret, Provider as MailAccountProvider};
use jatayu_core::agent::{
    AgentSettings, Conversation, Memory, MemoryOrigin, Message as ChatMessage,
};
use jatayu_core::calendar::{AccountCalendarSource, Calendar, CalendarOrigin, Event, EventStatus};
use jatayu_core::id::{
    AccountId, AreaId, BlockId, CalendarId, ConversationId, DraftId, EntryId, EventId, GoalId,
    ItemId, JobId, JournalId, KindId, LogId, MailMessageId, MailboxId, MemoryId, MessageId,
    NewsSourceId, NoteId, OpId, ProjectId, ProposalId, ReadingId, RecordingId, RoutineId,
    RoutineRunId, StoryId, TaskId, TemplateId, ThreadId, TrackerId, TranscriptId, VoiceprintId,
};
use jatayu_core::job::{Job, JobStatus};
use jatayu_core::library::{Item, ItemStatus, Kind, LogEntry, LogEvent};
use jatayu_core::llm::{LLMConfig, LLMModelConfig, LLMProviderConfig, ModelSettings, ModelTier};
use jatayu_core::mail::{
    Address, Body, CategorySource, Draft, Mailbox, MailboxRole, Message as MailMessage,
    MessageFlags, Op, OpKind, OpState, OpTarget, Origin,
};
use jatayu_core::meeting::{Recording, Stage, Transcript, Voiceprint};
use jatayu_core::model::{Attachment, Entry, Journal, Location, MediaKind};
use jatayu_core::news::{
    BodyOrigin, FetchState, HnList, NewsImage, NewsSource, SourceKind, Story, StoryBody,
};
use jatayu_core::note::Note;
use jatayu_core::packstore::PackRef;
use jatayu_core::proposal::{Payload, Proposal, ProposedRecord};
use jatayu_core::purpose::{Area, Goal, GoalStatus, Purpose};
use jatayu_core::richtext::{MEDIA_NODE, RichDoc};
use jatayu_core::routine::{Outcome, Routine, RoutineRun, Trigger};
use jatayu_core::store::mail::IngestMessage;
use jatayu_core::task::{
    BlockKind, BlockSubject, Priority, Project, ProjectStatus, Task, TaskStatus, TimeBlock,
};
use jatayu_core::tracker::{Reading, Tracker, TrackerKind};
use jatayu_core::{PackId, Vault};
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

use jatayu_core::QueuePlace;
use jatayu_core::account::{Identity, MailAi, Services};
use jatayu_core::agent::Skill;
use jatayu_core::agent::growth::{Growth, GrowthFocus, GrowthReview, GrowthTheme};
use jatayu_core::agent::proactive::{
    AssistantBook, Channel as ProactiveChannel, Contact, ContactOutcome, DayBounds, DayThread,
    Floor, LastSeen, NextWake, Pause, Spent, Stated, StatedPriorities,
};
use jatayu_core::backup::{BackupReport, BackupSettings, BackupStatus, Destination, S3Keys};
use jatayu_core::chat::{ChatLink, ChatSecret, ChatService, MatrixLink};
use jatayu_core::connection::{
    AuthMethod as ConnectionAuth, Connection, ConnectionSecret, ConnectionState, OAuthGrant,
    RemoteTool, ServerInfo, TokenAuth, ToolHints, ToolPolicy, Transport,
};
use jatayu_core::files::{
    Album, FileEntry, FileKind, FileOrigin, FileStatus, FileStorage, FilesSettings, MediaInfo,
    PropValue, RefKind, RefOwner,
};
use jatayu_core::health::{
    Activity, Allergy, AllergyKind, AutomationSeen, CarePlan, CareTarget, Code, Condition,
    ConditionStatus, Connector, DocFile, DocKind, DocSource, Dose, DoseChange, DoseOrigin,
    DoseStatus, ExtractionState, FhirEntry, Food, FoodSource, HealthDocument, HealthKeys,
    HealthSource, LabFlag, LabOrigin, LabResult, LabSchedule, ManualReading, Meal, MealItem,
    MealSlot, Measure, MedKind, MedRule, MedSchedule, MedStatus, Medication, Metric, Nutrients,
    RoutePoint, Serving, Severity, SourceStatus, Stat, Supply, TemplateKey, Workout,
};
use jatayu_core::id::{
    AlbumId, AllergyId, BankAccountId, BankLinkId, ChatLinkId, ConditionId, ConnectionId,
    ConsumptionId, DoseId, FileId, FoodId, HealthDocumentId, HealthSourceId, LabResultId, MealId,
    MedicationId, MoneyCategoryId, MoneyRuleId, NoticeId, QueueEntryId, ScreenAppId,
    ScreenCategoryId, ScreenSpanId, SkillId, TrashId, TxnId, WorkoutId, WritingId,
};
use jatayu_core::job::JobUpdate;
use jatayu_core::karma::{
    KarmaBook, KarmaCounts, Rank as KarmaRank, RankReached, SettledDay, Siddhi, SiddhiEarned,
};
use jatayu_core::keepintouch::{Circle, KeepInTouchSettings, PassReport, TrackedTask};
use jatayu_core::mail::Category;
use jatayu_core::mail::{
    AttendeeResponse, CategoryRules, ContactBook, DraftAttachment, DraftCalendarPart,
    DraftServerCopy, DraftState, FollowUp, FollowUpKind, FollowUpMark, GmailMeta, Invite,
    InviteAttendee, InviteMethod, ListUnsubscribe, MailContact, MailSorting, MailWriting,
    OfferedReplies, PartRef, RemoteImage, RemoteImageSettings, SendCheck, SortCategory, SortMark,
    VoiceLearning,
};
use jatayu_core::meeting::{CalendarFilter, MeetingSettings, Offer};
use jatayu_core::money::{
    AccessToken, AccountKind, BalanceSnapshot, BankAccount, BankLink, CategorizedBy, CategoryKind,
    LinkProvider, LinkState, MoneyCategory, MoneyRule, PlaidCredentials, PlaidEnvironment, Txn,
    TxnOrigin,
};
use jatayu_core::news::{
    AddedBy, Also, Automation, ConsumeMode, Consumption, ContentRef, DownloadPolicy, Enclosure,
    KeepPolicy, PodcastSettings, QueueEntry, Rank, RankAnswer, Retention, Span, TranscribePolicy,
};
use jatayu_core::note::NoteOrigin;
use jatayu_core::notice::{
    Away, Channel as NoticeChannel, HelperAsk, Notice, NoticeAnswer, NoticeAnswered, NoticeLog,
    NoticeState, Reply, SourcePref, StandingRequest, Until, Urgency,
};
use jatayu_core::proposal::PROPOSAL_DAYS;
use jatayu_core::screentime::{
    ScreenApp, ScreenCategory, ScreenSpan, ScreenTimeSettings, SiteLimit, SpanKind,
};
use jatayu_core::setup::{Audience, FamilyMember, InterviewAnswers, SetupProgress};
use jatayu_core::template::{Template, TemplateUse};
use jatayu_core::tracker::{Period, Target, TrackerSource};
use jatayu_core::trash::agent::TrashedSkill;
use jatayu_core::trash::notes::TrashedTemplate;
use jatayu_core::trash::{TrashEntry, TrashKind, TrashSummary, Trashed};
use jatayu_core::writing::{WritingAction, WritingAssist, WritingOutcome};

/// Fixed test password for the encrypted fixture vault. Not a secret worth
/// protecting -- it unlocks a vault that holds nothing but this file's own
/// fabricated data -- but named once so `fixture_writer.rs` and
/// `frozen_vault.rs` cannot say two different things.
pub const ENCRYPTED_PASSWORD: &str = "fixture-vault-password";

/// The id base [`build`] is called with to make the checked-in fixture.
pub const GEN_FROZEN: u128 = 1;

/// The id base `frozen_vault.rs` calls [`build`] with a second time, to add
/// "one more of everything" into a copy of the fixture. Far enough from
/// [`GEN_FROZEN`] that the two generations' ids never collide, however many
/// records either one grows to.
pub const GEN_APPENDED: u128 = 1_000_000;

/// Seconds since the epoch [`build`] starts stamping `created_at`/
/// `updated_at` from, for the [`GEN_FROZEN`] generation.
pub const TS_FROZEN: i64 = 1_700_000_000; // 2023-11-14T22:13:20Z

/// As [`TS_FROZEN`], for [`GEN_APPENDED`]. Comfortably past the other
/// generation's own span so the two eras of timestamps in a dump sort
/// apart, which makes a diff easier to read.
pub const TS_APPENDED: i64 = 1_800_000_000; // 2027-01-15T06:13:20Z

/// A deterministic id allocator. Every `next::<XId>()` call mints the next
/// id in sequence, formatted as a UUID, so one generation's ids are dense,
/// ordered and reproducible instead of random.
pub struct Ids {
    next: u128,
}

impl Ids {
    pub fn new(base: u128) -> Self {
        Self { next: base }
    }

    /// Mint the next id as `T`, whatever `typed_id!` type that is -- every
    /// one of them implements `FromStr` over a UUID's canonical text form,
    /// which is all this needs.
    pub fn next<T: std::str::FromStr>(&mut self) -> T
    where
        T::Err: std::fmt::Debug,
    {
        let n = self.next;
        self.next += 1;
        let hex = format!("{n:032x}");
        let text = format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        );
        text.parse().unwrap_or_else(|e| panic!("{text:?} did not parse as an id: {e:?}"))
    }
}

/// A deterministic clock. Every `next()` call returns the next second in
/// sequence, so a fixture's timestamps are fixed and yet each one is
/// distinct -- useful when a golden diff needs to say which field moved.
pub struct Clock {
    next: i64,
}

impl Clock {
    pub fn new(base: i64) -> Self {
        Self { next: base }
    }

    pub fn next(&mut self) -> Timestamp {
        let s = self.next;
        self.next += 1;
        Timestamp::from_second(s).unwrap()
    }
}

/// Build one record of every kind the [`Vault`] API can write, with ids
/// minted from `base` and timestamps from `ts_base`.
///
/// Self-contained: every record made here is new (its own journal, its own
/// account, its own everything), so calling this twice against the same
/// vault with two different `(base, ts_base)` pairs adds a second,
/// independent tree of records rather than colliding with the first.
///
/// Returns the fixed blob bytes behind the one entry's attachment, so a
/// caller can check them against what [`Vault::blob`] hands back without
/// this function needing to expose every id it minted.
pub fn build(vault: &Vault, base: u128, ts_base: i64) -> Vec<u8> {
    let mut ids = Ids::new(base);
    let mut clock = Clock::new(ts_base);
    let tag = format!("{base:x}");

    // ---- purpose: area and goal, first, so everything else can point at
    // them ------------------------------------------------------------

    let area_id: AreaId = ids.next();
    // Still named as it was when the frozen vaults were written, so the
    // records appended to them sit beside their own kind.
    let mut area = Area::new(format!("Fixture role {tag}"));
    area.id = area_id;
    area.created_at = clock.next();
    area.updated_at = area.created_at;
    vault.save_area(&area).unwrap();

    let goal_id: GoalId = ids.next();
    let mut goal = Goal::new(area.id, format!("Fixture goal {tag}"));
    goal.id = goal_id;
    goal.status = GoalStatus::Active;
    goal.created_at = clock.next();
    goal.updated_at = goal.created_at;
    vault.save_goal(&goal).unwrap();

    // ---- tracker and reading ------------------------------------------

    let tracker_id: TrackerId = ids.next();
    let mut tracker = Tracker::new(format!("Fixture tracker {tag}"), TrackerKind::Amount);
    tracker.id = tracker_id;
    tracker.purpose = Some(Purpose::Area { id: area.id });
    tracker.created_at = clock.next();
    tracker.updated_at = tracker.created_at;
    vault.save_tracker(&tracker).unwrap();

    let reading_date = fixture_date(base);
    let reading_id: ReadingId = ids.next();
    let mut reading = Reading::on(tracker.id, reading_date, 42.0);
    reading.id = reading_id;
    reading.note = format!("fixture reading {tag}");
    reading.created_at = clock.next();
    reading.updated_at = reading.created_at;
    vault.save_reading(&reading).unwrap();

    // ---- journal, and an entry with an attached blob -------------------

    let journal_id: JournalId = ids.next();
    let mut journal = Journal::new(format!("Fixture journal {tag}"));
    journal.id = journal_id;
    journal.shown_trackers = vec![tracker.id];
    journal.created_at = clock.next();
    journal.updated_at = journal.created_at;
    vault.save_journal(&journal).unwrap();

    let blob_bytes = blob_bytes_for(base);
    let blob_id = vault.put_blob(&blob_bytes).unwrap();

    let entry_id: EntryId = ids.next();
    let mut entry = Entry::new(journal.id, "UTC");
    entry.id = entry_id;
    entry.title = format!("Fixture entry {tag}");
    entry.body = RichDoc(json!({
        "type": "doc",
        "content": [
            {"type": "paragraph", "content": [{"type": "text", "text": "A fixture entry."}]},
            {"type": MEDIA_NODE, "attrs": {
                "blob": blob_id.to_hex(), "kind": "image", "mime": "image/png",
                "filename": "fixture.png", "caption": "a fixture attachment"}},
        ]
    }));
    entry.local_date = reading_date;
    entry.tags = vec!["fixture".into()];
    entry.starred = true;
    entry.location = Some(Location {
        latitude: 51.5,
        longitude: -0.1,
        place_name: Some("Fixture Place".into()),
        locality: Some("Fixture City".into()),
        country: Some("Fixtureland".into()),
    });
    entry.attachments = vec![Attachment {
        blob: blob_id,
        kind: MediaKind::Image,
        mime: "image/png".into(),
        filename: "fixture.png".into(),
        byte_len: blob_bytes.len() as u64,
        width: Some(10),
        height: Some(10),
        duration_ms: None,
        caption: "a fixture attachment".into(),
    }];
    entry.purpose = Some(Purpose::Goal { id: goal.id });
    entry.created_at = clock.next();
    entry.updated_at = entry.created_at;
    vault.save_entry(&entry, None).unwrap();

    // ---- note, and the meeting note a transcript hangs off of -----------

    let note_id: NoteId = ids.next();
    let mut note = Note::new(format!("Fixture note {tag}"));
    note.body = RichDoc::from_plain_text("A fixture note.");
    note.tags = vec!["fixture".into()];
    note.pinned = true;
    note.purpose = Some(Purpose::Goal { id: goal.id });
    note.created_at = clock.next();
    note.updated_at = note.created_at;
    note.id = note_id;
    vault.save_note(&note, None).unwrap();

    // ---- tasks: project, task, subtask, and a time block -----------------

    let project_id: ProjectId = ids.next();
    let mut project = Project::new(format!("Fixture project {tag}"));
    project.id = project_id;
    project.status = ProjectStatus::Active;
    project.priority = Priority::Medium;
    project.purpose = Some(Purpose::Goal { id: goal.id });
    project.created_at = clock.next();
    project.updated_at = project.created_at;
    vault.save_project(&project).unwrap();

    let task_id: TaskId = ids.next();
    let mut task = Task::new(format!("Fixture task {tag}")).in_project(project.id);
    task.id = task_id;
    task.status = TaskStatus::Doing;
    task.priority = Priority::High;
    task.purpose = Some(Purpose::Area { id: area.id });
    task.created_at = clock.next();
    task.updated_at = task.created_at;
    vault.save_task(&task).unwrap();

    let subtask_id: TaskId = ids.next();
    let mut subtask =
        Task::new(format!("Fixture subtask {tag}")).in_project(project.id).under(task.id);
    subtask.id = subtask_id;
    subtask.status = TaskStatus::Done;
    subtask.completed_at = Some(clock.next());
    subtask.created_at = clock.next();
    subtask.updated_at = subtask.created_at;
    vault.save_task(&subtask).unwrap();

    let block_id: BlockId = ids.next();
    let block_start = clock.next();
    let mut block = TimeBlock::new(BlockSubject::Task { id: task.id }, block_start, 30, "UTC");
    block.id = block_id;
    block.kind = BlockKind::Planned;
    block.purpose = Some(Purpose::Goal { id: goal.id });
    block.created_at = clock.next();
    block.updated_at = block.created_at;
    vault.save_block(&block).unwrap();

    // ---- library: a shelf, an item on it, and a log entry ---------------

    let kind_id: KindId = ids.next();
    let kind_slug = format!("fixture-kind-{tag}");
    let mut kind = Kind::new(&kind_slug, "Fixtures", "Fixture");
    kind.id = kind_id;
    kind.created_at = clock.next();
    kind.updated_at = kind.created_at;
    vault.save_kind(&kind).unwrap();

    let item_id: ItemId = ids.next();
    let mut item = Item::new(kind.id, format!("Fixture item {tag}"));
    item.id = item_id;
    item.status = ItemStatus::Active;
    item.purpose = Some(Purpose::Goal { id: goal.id });
    item.created_at = clock.next();
    item.updated_at = item.created_at;
    vault.save_item(&item).unwrap();

    let log_id: LogId = ids.next();
    let mut log = LogEntry::new(item.id, LogEvent::Finished, reading_date, "UTC");
    log.id = log_id;
    log.note = format!("fixture log {tag}");
    log.created_at = clock.next();
    log.updated_at = log.created_at;
    vault.save_log(&log).unwrap();

    // ---- an account, its secret, and a calendar with one event ----------

    let account_id: AccountId = ids.next();
    let mut account =
        Account::new(MailAccountProvider::Custom, format!("fixture-{tag}@example.com"));
    account.id = account_id;
    account.display_name = format!("Fixture Account {tag}");
    account.created_at = clock.next();
    account.updated_at = account.created_at;
    vault.save_account(&account).unwrap();

    let secret = AccountSecret {
        refresh_token: Some(format!("fixture-refresh-token-{tag}")),
        access_token: Some((format!("fixture-access-token-{tag}"), clock.next())),
        password: None,
        client_secret: None,
    };
    vault.save_account_secret(account.id, &secret).unwrap();

    let calendar_id: CalendarId = ids.next();
    let mut calendar = Calendar::from_account(
        account.id,
        MailAccountProvider::Custom,
        AccountCalendarSource::CalDav,
        format!("fixture-remote-cal-{tag}"),
        format!("Fixture Calendar {tag}"),
    );
    calendar.id = calendar_id;
    calendar.area_id = Some(area.id);
    calendar.created_at = clock.next();
    calendar.updated_at = calendar.created_at;

    let event_id: EventId = ids.next();
    let event_start = clock.next();
    let event = Event {
        id: event_id,
        calendar_id: calendar.id,
        uid: format!("fixture-event-{tag}"),
        title: format!("Fixture event {tag}"),
        description: "A fixture event.".into(),
        location: "Fixtureland".into(),
        start: event_start,
        end: event_start + jiff::SignedDuration::from_mins(30),
        local_date: reading_date,
        end_date: reading_date,
        tz: "UTC".into(),
        all_day: false,
        status: EventStatus::Confirmed,
        organizer: "organizer@example.com".into(),
        attendees: vec!["attendee@example.com".into()],
        guests: Vec::new(),
        url: String::new(),
        busy: true,
        series: None,
        own: None,
        alerts: None,
        updated_at: clock.next(),
    };
    // Through `with_store`, not `sync_account_calendar`: that method calls
    // `Calendar::mark_synced`, which stamps `Timestamp::now()` internally
    // and would make this fixture non-reproducible. Going straight to the
    // `CalendarStore` accessor keeps every timestamp the one this function
    // chose. See `Vault::with_store`'s own docs: this is the escape hatch
    // it exists for.
    vault
        .with_store(|s| {
            let calendars = s.calendars().expect("sqlite backend supports calendars");
            calendars.put_calendar(&calendar)?;
            calendars.upsert_events(calendar.id, &[event], &[])
        })
        .unwrap();

    // ---- routine and a run -----------------------------------------------

    let routine_id: RoutineId = ids.next();
    let mut routine =
        Routine::new(format!("Fixture routine {tag}"), "Do the fixture thing.", Trigger::Manual);
    routine.id = routine_id;
    routine.created_at = clock.next();
    routine.updated_at = routine.created_at;
    vault.save_routine(&routine).unwrap();

    let run_id: RoutineRunId = ids.next();
    let mut run = RoutineRun::new(&routine, None);
    run.id = run_id;
    run.started_at = clock.next();
    run.finished_at = Some(clock.next());
    run.outcome = Outcome::Done;
    run.summary = format!("Fixture run summary {tag}");
    vault.save_run(&run).unwrap();

    // ---- a proposal (a task the assistant prepared, undone) --------------

    let proposal_id: ProposalId = ids.next();
    let mut proposed_task = Task::new(format!("Fixture proposed task {tag}"));
    // The proposed record's own id is unrelated to the proposal's -- it is
    // what the task would be saved under if this were accepted, and never
    // is in this fixture.
    proposed_task.id = ids.next();
    proposed_task.created_at = clock.next();
    proposed_task.updated_at = proposed_task.created_at;
    let proposal_now = clock.next();
    let mut proposal = Proposal::new(
        Payload::Create { record: ProposedRecord::Task(Box::new(proposed_task)) },
        format!("Fixture proposal {tag}"),
        proposal_now,
        "UTC",
    );
    proposal.id = proposal_id;
    proposal.why = "because this is a fixture".into();
    vault.save_proposal(&proposal).unwrap();

    // ---- assistant: a conversation, a message, and a memory --------------

    let conversation_id: ConversationId = ids.next();
    let mut conversation = Conversation::new();
    conversation.id = conversation_id;
    conversation.title = format!("Fixture conversation {tag}");
    conversation.created_at = clock.next();
    conversation.updated_at = conversation.created_at;
    vault.save_conversation(&conversation).unwrap();

    let message_id: MessageId = ids.next();
    let mut message = ChatMessage::user(conversation.id, format!("Fixture message {tag}"));
    message.id = message_id;
    message.created_at = clock.next();
    vault.save_message(&message).unwrap();

    let memory_id: MemoryId = ids.next();
    let mut memory = Memory::new(format!("Fixture memory {tag}"));
    memory.id = memory_id;
    memory.source_id = Some(conversation.id);
    memory.origin = MemoryOrigin::Told;
    memory.created_at = clock.next();
    memory.updated_at = memory.created_at;
    vault.save_memory(&memory).unwrap();

    // ---- agent settings, the models, and their keys -----------------------
    //
    // A vault written before the models were application settings has its
    // model in the assistant's record and one key beside it; the frozen
    // fixture is one of those, and reading it back is what carries them
    // over. What is written here is the shape since: a large model at an
    // endpoint of its own, so two keys are stored, one per endpoint.

    let settings = AgentSettings {
        enabled: true,
        name: format!("Fixture Assistant {tag}"),
        instructions: "Be a fixture.".into(),
        ..AgentSettings::default()
    };
    vault.save_agent_settings(&settings).unwrap();
    let models = ModelSettings {
        large: Some(LLMConfig {
            connection: LLMProviderConfig {
                base_url: Some("https://openrouter.ai/api/v1".into()),
                ..LLMProviderConfig::default()
            },
            model: LLMModelConfig {
                model: format!("fixture-large-{tag}"),
                ..LLMModelConfig::large()
            },
        }),
        ..ModelSettings::default()
    };
    vault.save_model_settings(&models).unwrap();
    vault.set_model_key(ModelTier::Medium, &format!("fixture-agent-key-{tag}")).unwrap();
    vault.set_model_key(ModelTier::Large, &format!("fixture-large-key-{tag}")).unwrap();

    // ---- mail: mailbox, message, body, thread, draft, outbox op ----------

    let mailbox_id: MailboxId = ids.next();
    let mut mailbox = Mailbox::new(account.id, "INBOX", MailboxRole::Inbox);
    mailbox.id = mailbox_id;
    vault.save_mailbox(&mailbox).unwrap();

    let mail_message_id: MailMessageId = ids.next();
    let thread_id: ThreadId = ids.next();
    let mail_date = clock.next();
    let mail_message = MailMessage {
        id: mail_message_id,
        account_id: account.id,
        thread_id,
        message_id_header: format!("<fixture-{tag}@example.com>"),
        date: mail_date,
        from: Address::new("Fixture Sender", format!("sender-{tag}@example.com")),
        to: vec![Address::new("Fixture Recipient", format!("fixture-{tag}@example.com"))],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: format!("Fixture subject {tag}"),
        snippet: "A fixture message.".into(),
        flags: MessageFlags { seen: true, ..MessageFlags::default() },
        labels: vec!["fixture".into()],
        has_attachments: false,
        size: 128,
        category: None,
        category_source: CategorySource::Rules,
        pack: PackRef {
            account: account.id.to_string(),
            pack: ids.next::<PackId>(),
            offset: 0,
            len: 0,
        },
        gmail: None,
        invite: None,
        unsubscribe: None,
    };
    vault
        .ingest_mail(
            account.id,
            vec![IngestMessage { message: mail_message, mailbox: mailbox.id, uid: 1 }],
        )
        .unwrap();

    let body = Body {
        message_id: mail_message_id,
        html_sanitised: String::new(),
        text: format!("A fixture message body, generation {tag}."),
        quoted_ranges: Vec::new(),
        signature_range: None,
        parts: Vec::new(),
        remote_images: Vec::new(),
    };
    vault.save_body(&body).unwrap();

    let draft_id: DraftId = ids.next();
    let mut draft = Draft::new(account.id, account.address.clone(), Origin::Person);
    draft.id = draft_id;
    draft.to = vec![Address::bare(format!("draft-recipient-{tag}@example.com"))];
    draft.subject = format!("Fixture draft {tag}");
    draft.body_html = "<p>A fixture draft.</p>".into();
    draft.created_at = clock.next();
    draft.updated_at = draft.created_at;
    vault.save_draft(&draft).unwrap();

    let op_id: OpId = ids.next();
    let mut op = Op::new(account.id, OpKind::MarkRead, OpTarget::Thread(thread_id), Origin::Person);
    op.id = op_id;
    op.not_before = clock.next();
    op.state = OpState::Pending;
    op.created_at = clock.next();
    op.updated_at = op.created_at;
    vault.update_op(&op).unwrap();

    // ---- meetings: a recording, a transcript on the note above, a voice --

    let template_id: TemplateId = ids.next();
    let recording_id: RecordingId = ids.next();
    let mut recording = Recording::new(format!("Fixture recording {tag}"), None, template_id);
    recording.id = recording_id;
    recording.started_at = clock.next();
    recording.ended_at = Some(clock.next());
    recording.stage = Stage::Done;
    recording.note_id = Some(note.id);
    recording.updated_at = recording.started_at;
    vault.save_recording(&recording).unwrap();

    let transcript_id: TranscriptId = ids.next();
    let transcript = Transcript {
        id: transcript_id,
        note_id: note.id,
        recording_id: Some(recording.id),
        language: Some("en".into()),
        backend: "fixture".into(),
        speakers: Vec::new(),
        segments: Vec::new(),
        room: false,
        created_at: clock.next(),
        updated_at: clock.next(),
    };
    vault.save_transcript(&transcript).unwrap();

    let voiceprint_id: VoiceprintId = ids.next();
    let voiceprint = Voiceprint {
        id: voiceprint_id,
        name: format!("Fixture voice {tag}"),
        email: Some(format!("voice-{tag}@example.com")),
        is_owner: false,
        model: "fixture-embedding-model".into(),
        centroids: vec![vec![0.1, 0.2, 0.3]],
        samples: 1,
        voice_sample: None,
        created_at: clock.next(),
        updated_at: clock.next(),
    };
    vault.save_voiceprint(&voiceprint).unwrap();

    // ---- the feed: two sources, what was learned, a story and its body ----

    let source_id: NewsSourceId = ids.next();
    let mut source = NewsSource::new(
        SourceKind::Web { url: format!("https://fixture-{tag}.example/feed.xml") },
        format!("Fixture feed {tag}"),
    );
    source.id = source_id;
    source.folder = "Fixtures".into();
    source.site_url = format!("https://fixture-{tag}.example");
    source.mute = vec!["sponsored".into()];
    source.created_at = clock.next();
    source.updated_at = source.created_at;
    vault.save_news_source(&source).unwrap();

    let hn_id: NewsSourceId = ids.next();
    let mut hn =
        NewsSource::new(SourceKind::HackerNews { list: HnList::Top, min_points: 100 }, "HN");
    hn.id = hn_id;
    hn.created_at = clock.next();
    hn.updated_at = hn.created_at;
    vault.save_news_source(&hn).unwrap();

    let mut state = FetchState::new(source.id);
    state.etag = Some(format!("\"fixture-{tag}\""));
    state.last_ok = Some(clock.next());
    state.interval_minutes = 60;
    state.next_at = clock.next();
    vault.save_news_fetch_state(&state).unwrap();

    let story_id: StoryId = ids.next();
    let key = vault.news_key(&format!("https://fixture-{tag}.example/posts/1")).unwrap();
    let mut story = Story::new(source.id, key, format!("Fixture story {tag}"), clock.next());
    story.id = story_id;
    story.fetched_at = clock.next();
    story.url = format!("https://fixture-{tag}.example/posts/1");
    story.author = "Fixture Author".into();
    story.summary = format!("The fixture story for generation {tag}.");
    story.score = Some(128);
    story.has_body = true;
    let body = StoryBody {
        byline: None,
        site_name: None,
        story_id,
        html: format!("<p>The whole of fixture story {tag}.</p>"),
        text: format!("The whole of fixture story {tag}."),
        origin: BodyOrigin::Feed,
        images: vec![NewsImage {
            token: format!("fixture-token-{tag}"),
            url: format!("https://fixture-{tag}.example/a.png"),
            cached_blob: None,
        }],
    };
    vault.insert_stories(&[(story.clone(), Some(body))]).unwrap();
    vault.set_stories_saved(&[story.id], true).unwrap();

    // ---- a background job, finished, with its note -----------------------

    let mut job = Job::research(
        format!("Fixture question {tag}"),
        format!("Fixture brief {tag}"),
        Some(conversation_id),
    );
    job.id = ids.next::<JobId>();
    job.created_at = clock.next();
    job.started_at = Some(clock.next());
    job.attempts = 1;
    job.steps = 3;
    job.progress = format!("Fixture progress {tag}");
    job.add_note(note.id);
    job.status = JobStatus::Done;
    job.summary = format!("Fixture job summary {tag}");
    job.finished_at = Some(clock.next());
    vault.save_job(&job).unwrap();

    // ---- profile: the vault-wide singleton --------------------------------

    let mut profile = vault.profile().unwrap_or_default();
    profile.first_name = "Fixture".into();
    profile.last_name = format!("Person {tag}");
    profile.gender = "unspecified".into();
    profile.location = "Fixtureland".into();
    profile.about = format!("A fixture profile, generation {tag}.");
    profile.updated_at = Some(clock.next());
    vault.save_profile(&profile).unwrap();

    // ---- everything the vault stores beyond the first generation's kinds --
    //
    // Appended, never interleaved: the ids and times above are minted in the
    // order they always were, so a vault written before this section existed
    // still reads back, record for record, as it did.
    let made = Made {
        area: area.id,
        goal: goal.id,
        tracker: tracker.id,
        journal: journal.id,
        entry: entry.id,
        note: note.id,
        project: project.id,
        task: task.id,
        item: item.id,
        account: account.id,
        mailbox: mailbox.id,
        calendar: calendar.id,
        event: event_id,
        conversation: conversation.id,
        story: story_id,
        source: source.id,
        job: job.id,
        date: reading_date,
        mail_message: mail_message_id,
        thread: thread_id,
    };
    let mut more = More {
        vault,
        ids: &mut ids,
        clock: &mut clock,
        m: made,
        tag: &tag,
        base,
        files_made: Vec::new(),
        mail_two: None,
    };
    more.notes_and_settings();
    more.files();
    more.calendars();
    more.mail();
    more.feed();
    more.assistant_state();
    more.health();
    more.money();
    more.screen_time();
    more.secrets_and_connections();
    more.trash_and_traces();

    blob_bytes
}

/// The fixed bytes [`build`] stores as the one entry's attachment, for
/// generation `base`. Exposed so a caller can check [`Vault::blob`] against
/// them independently of the JSON dump -- see `frozen_vault.rs`.
pub fn blob_bytes_for(base: u128) -> Vec<u8> {
    format!("fixture attachment bytes for generation {base:x}").into_bytes()
}

/// A fixed civil date, distinct per generation but always the same for a
/// given `base` -- what entries, readings, logs and events are filed under.
fn fixture_date(base: u128) -> Date {
    // 2024-01-01 plus `base` days, wrapped into the range `jiff::civil::Date`
    // accepts. The exact day carries no meaning; only that it is fixed.
    let day_of_year = 1 + (base % 300) as i16;
    Date::new(2024, 1, 1)
        .unwrap()
        .checked_add(jiff::Span::new().days(i64::from(day_of_year)))
        .unwrap()
}

// ---------------------------------------------------------------------------
// Everything below was added when the vault grew far past the kinds the first
// fixture knew. It is one More per generation: each method writes one of
// every record kind of a family, with ids and times from the same Ids and
// Clock as [`build`], through the Vault's public API wherever that API does
// not stamp the wall clock -- and straight through the store (the way
// [`build`] already writes the calendar) where it does. A record whose save
// stamps `Timestamp::now()` would make the appended generation differ on
// every run; see each method for which door it took and why.
// ---------------------------------------------------------------------------

/// The ids [`build`] made that the later records point at.
struct Made {
    area: AreaId,
    goal: GoalId,
    tracker: TrackerId,
    journal: JournalId,
    entry: EntryId,
    note: NoteId,
    project: ProjectId,
    task: TaskId,
    item: ItemId,
    account: AccountId,
    mailbox: MailboxId,
    calendar: CalendarId,
    event: EventId,
    conversation: ConversationId,
    story: StoryId,
    source: NewsSourceId,
    job: JobId,
    date: Date,
    mail_message: MailMessageId,
    thread: ThreadId,
}

struct More<'a> {
    vault: &'a Vault,
    ids: &'a mut Ids,
    clock: &'a mut Clock,
    m: Made,
    tag: &'a str,
    base: u128,
    /// The sealed file and the plain one [`More::files`] makes, for what
    /// later sections point at.
    files_made: Vec<FileId>,
    /// The second mail message, which a Feed story is.
    mail_two: Option<MailMessageId>,
}

/// A picture address in the scheme the app uses today, for the bodies that
/// hold HTML: what a later rewrite of an older scheme has to leave alone.
fn picture(route: &str) -> String {
    format!("jatayu://{route}")
}

impl More<'_> {
    /// Templates, the meetings' settings, a skill, writing help, a second
    /// note with a picture, a second tracker and more jobs.
    fn notes_and_settings(&mut self) {
        let (vault, tag) = (self.vault, self.tag);

        // Straight through the store: `Vault::save_template` first moves the
        // meeting settings' starter template into the table, stamping the
        // wall clock on it.
        let template_id: TemplateId = self.ids.next();
        let mut template = Template::new(format!("Fixture template {tag}"));
        template.id = template_id;
        template.uses = vec![TemplateUse::Journal, TemplateUse::Notes];
        template.title = format!("Fixture day {tag}");
        template.body = "## Highlights\n\n- A fixture.".into();
        template.tags = vec!["fixture".into()];
        template.created_at = self.clock.next();
        template.updated_at = template.created_at;

        let meeting_template_id: TemplateId = self.ids.next();
        let mut meeting_template = Template::new(format!("Fixture meeting template {tag}"));
        meeting_template.id = meeting_template_id;
        meeting_template.uses = vec![TemplateUse::Meetings];
        meeting_template.body = "## Decisions\n\n## Actions".into();
        meeting_template.created_at = self.clock.next();
        meeting_template.updated_at = meeting_template.created_at;
        vault
            .with_store(|s| {
                let notes = s.notes().expect("sqlite backend supports notes");
                notes.put_template(&template)?;
                notes.put_template(&meeting_template)
            })
            .unwrap();

        // The meetings' settings, put straight into the store:
        // `Vault::save_meeting_settings` would stamp the wall clock.
        let settings = MeetingSettings {
            enabled: true,
            offer: Offer::Always,
            mic_offer: false,
            calendars: CalendarFilter {
                calendar_ids: vec![self.m.calendar],
                area_ids: vec![self.m.area],
            },
            skipped_series: BTreeSet::from([format!("fixture-series-{tag}")]),
            default_template: Some(meeting_template_id),
            voiceprints: true,
            auto_stop: false,
            auto_record: true,
            summary_budget: Some(500),
            vocabulary: vec![format!("Fixturetron{tag}")],
            ..MeetingSettings::default()
        };
        vault
            .with_store(|s| {
                s.meetings()
                    .expect("sqlite backend supports meetings")
                    .put_meeting_settings(&settings)
            })
            .unwrap();

        let skill_id: SkillId = self.ids.next();
        let mut skill = Skill::new(format!("Fixture skill {tag}"));
        skill.id = skill_id;
        skill.description = "Does the fixture thing.".into();
        skill.instructions = "Always answer with a fixture.".into();
        skill.created_at = self.clock.next();
        skill.updated_at = skill.created_at;
        vault.save_skill(&skill).unwrap();

        let assist_id: WritingId = self.ids.next();
        let mut assist = WritingAssist::new(
            WritingAction::Improve,
            format!("fixture text {tag}"),
            Some("Fixture App".into()),
        );
        assist.id = assist_id;
        assist.created_at = self.clock.next();
        assist.result = "A better fixture text.".into();
        assist.model = "fixture-model".into();
        assist.outcome = WritingOutcome::Replaced;
        assist.updated_at = self.clock.next();
        vault.save_writing_assist(&assist).unwrap();

        let failed_id: WritingId = self.ids.next();
        let mut failed = WritingAssist::new(WritingAction::Custom, "fixture words", None)
            .with_instruction(Some(format!("make it rhyme {tag}")));
        failed.id = failed_id;
        failed.created_at = self.clock.next();
        failed.outcome = WritingOutcome::Failed;
        failed.error = Some("the fixture model was away".into());
        failed.updated_at = self.clock.next();
        vault.save_writing_assist(&failed).unwrap();

        // A note that is the assistant's and carries a picture of its own.
        let picture_bytes = format!("fixture note picture {tag}").into_bytes();
        let blob = vault.put_blob(&picture_bytes).unwrap();
        let note_id: NoteId = self.ids.next();
        let mut note = Note::new(format!("Fixture picture note {tag}"));
        note.id = note_id;
        note.body = RichDoc(json!({
            "type": "doc",
            "content": [
                {"type": "paragraph", "content": [{"type": "text", "text": "A picture note."}]},
                {"type": MEDIA_NODE, "attrs": {
                    "blob": blob.to_hex(), "kind": "image", "mime": "image/png",
                    "filename": "note.png", "caption": "a note picture"}},
            ]
        }));
        note.tags = vec!["fixture".into(), "picture".into()];
        note.origin = Some(NoteOrigin::Assistant);
        note.attachments = vec![Attachment {
            blob,
            kind: MediaKind::Image,
            mime: "image/png".into(),
            filename: "note.png".into(),
            byte_len: picture_bytes.len() as u64,
            width: Some(4),
            height: Some(4),
            duration_ms: None,
            caption: "a note picture".into(),
        }];
        note.created_at = self.clock.next();
        note.updated_at = note.created_at;
        vault.save_note(&note, None).unwrap();

        // A tracker that measures something on its own, with a target and
        // a Karma weight; `save_tracker` stamps only `updated_at`, which the
        // dump leaves out.
        let tracker_id: TrackerId = self.ids.next();
        let mut tracker = Tracker::new(format!("Fixture steps {tag}"), TrackerKind::Amount);
        tracker.id = tracker_id;
        tracker.source = TrackerSource::Health { metric: Metric::Steps, stat: Stat::Auto };
        tracker.targets = vec![Target {
            min: Some(8000.0),
            max: None,
            per: Period::Day,
            tally: Default::default(),
            tiny: Some(1000.0),
        }];
        tracker.karma = Some(-1);
        tracker.purpose = Some(Purpose::Goal { id: self.m.goal });
        tracker.created_at = self.clock.next();
        tracker.updated_at = tracker.created_at;
        vault.save_tracker(&tracker).unwrap();

        // Two more jobs: a project that waits and a follow of a connection's
        // helpers.
        let mut project_job = Job::project(
            format!("Fixture goal {tag}"),
            "Do it in three steps.",
            Some(self.m.conversation),
        );
        project_job.id = self.ids.next::<JobId>();
        project_job.created_at = self.clock.next();
        project_job.status = JobStatus::Waiting;
        project_job.wake_at = Some(self.clock.next());
        project_job.updates = vec![JobUpdate {
            at: self.clock.next(),
            text: format!("Fixture update {tag}"),
            delivered: true,
            sent_to: vec!["chat".into()],
        }];
        vault.save_job(&project_job).unwrap();

        let now = self.clock.next();
        let mut follow = Job::follow(format!("Fixture connection {tag}"), None, now);
        follow.id = self.ids.next::<JobId>();
        follow.wake_at = Some(self.clock.next());
        follow.seen = true;
        vault.save_job(&follow).unwrap();
    }
}

impl More<'_> {
    /// The Files catalogue: its settings, a sealed file, two plain ones that
    /// were never on a disk here, an album, and what refers to what.
    ///
    /// Written through the store: `Vault::import_bytes` mints a random id and
    /// token for each file and `Vault::save_album` stamps the wall clock, and
    /// a plain file would need a real folder on this computer to import into.
    fn files(&mut self) {
        let (vault, tag) = (self.vault, self.tag);

        let settings = FilesSettings {
            encrypted: vec![FileOrigin::Files, FileOrigin::Journal],
            trash_days: 14,
            assistant_access: false,
            name_places: true,
            index_documents: false,
            index_folders: vec![format!("Fixtures {tag}")],
            ..FilesSettings::default()
        };
        vault.save_files_settings(&settings).unwrap();

        let sealed_bytes = format!("fixture sealed file {tag}").into_bytes();
        let sealed_blob = vault.put_blob(&sealed_bytes).unwrap();
        let thumbnail = vault.put_blob(format!("fixture thumbnail {tag}").as_bytes()).unwrap();
        let hash = "ab".repeat(32);

        let sealed_id: FileId = self.ids.next();
        let sealed = FileEntry {
            id: sealed_id,
            storage: FileStorage::Sealed { blob: sealed_blob },
            name: format!("sealed-{tag}.txt"),
            kind: FileKind::Document,
            mime: "text/plain".into(),
            size: sealed_bytes.len() as u64,
            hash: hash.clone(),
            modified_at: self.clock.next(),
            added_at: self.clock.next(),
            updated_at: self.clock.next(),
            origin: FileOrigin::Files,
            status: FileStatus::Present,
            media: MediaInfo { width: Some(8), height: Some(8), ..MediaInfo::default() },
            thumbnail: Some(thumbnail),
            caption: "A sealed fixture file.".into(),
            tags: vec!["fixture".into()],
            rating: Some(4),
            favourite: true,
            hidden: false,
            people: vec!["Fixture Person".into()],
            place: Some("Fixture Place".into()),
            stack: None,
            properties: BTreeMap::from([
                ("user.mood".to_string(), PropValue::Text("fixed".into())),
                ("user.count".to_string(), PropValue::Number(3.0)),
            ]),
            folder: None,
        };

        let plain_id: FileId = self.ids.next();
        let plain = FileEntry {
            id: plain_id,
            storage: FileStorage::Plain { path: format!("Fixtures/plain-{tag}.png") },
            name: format!("plain-{tag}.png"),
            kind: FileKind::Image,
            mime: "image/png".into(),
            size: 2048,
            hash: "cd".repeat(32),
            modified_at: self.clock.next(),
            added_at: self.clock.next(),
            updated_at: self.clock.next(),
            origin: FileOrigin::Found,
            status: FileStatus::Present,
            media: MediaInfo::default(),
            thumbnail: None,
            caption: String::new(),
            tags: Vec::new(),
            rating: None,
            favourite: false,
            hidden: false,
            people: Vec::new(),
            place: None,
            stack: Some(sealed_id),
            properties: BTreeMap::new(),
            folder: None,
        };

        let missing_id: FileId = self.ids.next();
        let missing = FileEntry {
            id: missing_id,
            storage: FileStorage::Plain { path: format!("Fixtures/gone-{tag}.txt") },
            name: format!("gone-{tag}.txt"),
            kind: FileKind::Other,
            mime: "text/plain".into(),
            size: 12,
            hash: "ef".repeat(32),
            modified_at: self.clock.next(),
            added_at: self.clock.next(),
            updated_at: self.clock.next(),
            origin: FileOrigin::Notes,
            status: FileStatus::Missing { since: self.clock.next() },
            media: MediaInfo::default(),
            thumbnail: None,
            caption: String::new(),
            tags: Vec::new(),
            rating: None,
            favourite: false,
            hidden: true,
            people: Vec::new(),
            place: None,
            stack: None,
            properties: BTreeMap::new(),
            folder: None,
        };

        let album_id: AlbumId = self.ids.next();
        let album = Album {
            id: album_id,
            name: format!("Fixture album {tag}"),
            description: "An album of fixtures.".into(),
            cover: Some(sealed_id),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        vault
            .with_store(|s| {
                let files = s.files().expect("sqlite backend supports files");
                files.put_files(&[sealed, plain, missing])?;
                files.put_album(&album)?;
                files.add_to_album(album_id, &[sealed_id, plain_id])
            })
            .unwrap();

        // What refers to which file: a note, and a health document made in
        // the health section's own turn.
        vault
            .set_file_refs(&RefOwner::new(RefKind::Note, self.m.note), &[sealed_id, plain_id])
            .unwrap();
        self.files_made = vec![sealed_id, plain_id];
    }
}

impl More<'_> {
    /// A second account, a second mailbox, a second thread that has every
    /// optional part a message can carry (a Gmail identity, an invitation, an
    /// unsubscribe, a real raw copy in the pack store, a body with pictures
    /// and parts), the marks a thread can wear, a draft with attachments, two
    /// more outbox operations, and the mail settings.
    fn mail(&mut self) {
        let (vault, tag) = (self.vault, self.tag);
        let account = self.m.account;
        let inbox = self.m.mailbox;

        // ---- a Google account, with identities and a signature ----------
        let google_id: AccountId = self.ids.next();
        let mut google =
            Account::new(MailAccountProvider::Google, format!("google-{tag}@example.com"));
        google.id = google_id;
        google.display_name = format!("Fixture Google {tag}");
        google.identities = vec![Identity {
            name: format!("Fixture Alias {tag}"),
            address: format!("alias-{tag}@example.com"),
            signature_html: format!(
                "<p>Fixture signature</p><img src=\"{}\">",
                picture(&format!("mail/img/signature/{tag}"))
            ),
        }];
        google.signature_html = "<p>-- Fixture</p>".into();
        google.services = Services { mail: true, calendar: true };
        google.mail_ai =
            MailAi { categorize: true, auto_draft: true, summaries: true, writing: true };
        google.attachment_cap_bytes = Some(1_000_000);
        google.sync_minutes = Some(7);
        google.created_at = self.clock.next();
        google.updated_at = google.created_at;
        vault.save_account(&google).unwrap();
        vault
            .save_account_secret(
                google.id,
                &AccountSecret {
                    refresh_token: Some(format!("fixture-google-refresh-{tag}")),
                    access_token: None,
                    password: Some(format!("fixture-password-{tag}")),
                    client_secret: Some(format!("fixture-client-secret-{tag}")),
                },
            )
            .unwrap();

        let mut rules = CategoryRules::default();
        rules.set_sender(&format!("rule-sender-{tag}@example.com"), Category::Priority);
        rules.set_domain(&format!("rule-{tag}.example"), Category::Promotion);
        vault.save_category_rules(google.id, &rules).unwrap();
        vault.save_category_rules(account, &rules).unwrap();

        // ---- a Trash mailbox ------------------------------------------------
        let trash_id: MailboxId = self.ids.next();
        let mut trash = Mailbox::new(account, "Trash", MailboxRole::Trash);
        trash.id = trash_id;
        trash.uidvalidity = 7;
        trash.uidnext = 2;
        trash.highest_modseq = 99;
        vault.save_mailbox(&trash).unwrap();

        // ---- the second message, whole and in the pack store ---------------
        let message_id: MailMessageId = self.ids.next();
        let thread_id: ThreadId = self.ids.next();
        let date = self.clock.next();
        let header = format!("<fixture-two-{tag}@example.com>");
        let raw = format!(
            "From: Fixture Newsletter <news-{tag}@example.com>\r\nTo: fixture-{tag}@example.com\r\n\
             Subject: Fixture newsletter {tag}\r\nMessage-ID: {header}\r\n\
             Date: Tue, 14 Nov 2023 22:13:20 +0000\r\n\r\nThe whole of the second fixture message.\r\n"
        );
        let pack = vault
            .with_mail_packs(|p| {
                Ok(p.append_batch(&account.to_string(), &[raw.as_bytes()])?.remove(0))
            })
            .unwrap();
        let message = MailMessage {
            id: message_id,
            account_id: account,
            thread_id,
            message_id_header: header.clone(),
            date,
            from: Address::new("Fixture Newsletter", format!("news-{tag}@example.com")),
            to: vec![Address::new("Fixture Recipient", format!("fixture-{tag}@example.com"))],
            cc: vec![Address::bare(format!("cc-{tag}@example.com"))],
            bcc: vec![Address::bare(format!("bcc-{tag}@example.com"))],
            reply_to: vec![Address::bare(format!("reply-{tag}@example.com"))],
            subject: format!("Fixture newsletter {tag}"),
            snippet: "The second fixture message.".into(),
            flags: MessageFlags {
                seen: false,
                answered: true,
                flagged: true,
                ..MessageFlags::default()
            },
            labels: vec!["fixture".into(), "newsletter".into()],
            has_attachments: true,
            size: raw.len() as u64,
            category: Some(Category::Newsletter),
            category_source: CategorySource::Model,
            pack,
            gmail: Some(GmailMeta {
                thread_id: Some(format!("fixture-gmail-thread-{tag}")),
                message_id: Some(format!("fixture-gmail-message-{tag}")),
            }),
            invite: Some(Invite {
                uid: format!("fixture-invite-{tag}"),
                method: InviteMethod::Request,
                summary: format!("Fixture invitation {tag}"),
                start: self.clock.next(),
                end: self.clock.next(),
                all_day: false,
                location: Some("Fixtureland".into()),
                organizer: Address::new("Organizer", format!("organizer-{tag}@example.com")),
                attendees: vec![InviteAttendee {
                    address: Address::bare(format!("fixture-{tag}@example.com")),
                    response: AttendeeResponse::NeedsAction,
                }],
                my_response: Some(AttendeeResponse::Accepted),
                recurrence: Some("FREQ=WEEKLY;COUNT=3".into()),
            }),
            unsubscribe: Some(ListUnsubscribe {
                links: vec![
                    format!("https://unsubscribe-{tag}.example/one"),
                    format!("mailto:unsubscribe-{tag}@example.com"),
                ],
                one_click: true,
                asked_at: Some(self.clock.next()),
            }),
        };
        vault
            .ingest_mail(
                account,
                vec![
                    IngestMessage { message: message.clone(), mailbox: inbox, uid: 2 },
                    IngestMessage { message, mailbox: trash_id, uid: 1 },
                ],
            )
            .unwrap();

        self.mail_two = Some(message_id);
        let part_bytes = format!("fixture mail part {tag}").into_bytes();
        let part_blob = vault.put_blob(&part_bytes).unwrap();
        let image_blob = vault.put_blob(format!("fixture mail image {tag}").as_bytes()).unwrap();
        let html = format!(
            "<p>The whole of the second fixture message.</p>\
             <img src=\"{}\"><a href=\"{}\">attachment</a>\
             <blockquote>quoted</blockquote><p>-- signature</p>",
            picture(&format!("mail/img/{message_id}/token-{tag}")),
            picture(&format!("mail/part/{message_id}/1")),
        );
        vault
            .save_body(&Body {
                message_id,
                html_sanitised: html,
                text: "The whole of the second fixture message.\n> quoted\n-- signature".into(),
                quoted_ranges: vec![(41, 49)],
                signature_range: Some((50, 63)),
                parts: vec![PartRef {
                    cid: Some(format!("cid-{tag}")),
                    filename: Some("part.txt".into()),
                    mime_type: "text/plain".into(),
                    size: part_bytes.len() as u64,
                    blob: Some(part_blob),
                    attached: true,
                }],
                remote_images: vec![RemoteImage {
                    original_url: format!("https://images-{tag}.example/pic.png"),
                    token: format!("token-{tag}"),
                    cached_blob: Some(image_blob),
                }],
            })
            .unwrap();

        // ---- the marks a thread can wear ------------------------------------
        let mark = |count: u32, at: Timestamp| FollowUpMark {
            message: message_id,
            message_count: count,
            at,
        };
        vault.sort_mail_message(message_id, Category::Newsletter, "newsletters").unwrap();
        vault.set_thread_priority(thread_id, true).unwrap();
        vault.set_thread_ai_categorize_asked(thread_id, 1).unwrap();
        vault.set_thread_ai_auto_draft_asked(thread_id, 1).unwrap();
        vault.set_thread_ai_priority_asked(thread_id, 1).unwrap();
        let at = self.clock.next();
        vault.set_thread_ai_sorted(thread_id, SortMark { message_count: 1, at }).unwrap();
        let since = self.clock.next();
        vault
            .set_thread_follow_up(
                thread_id,
                mark(1, since),
                Some(FollowUp { kind: FollowUpKind::Reply, message: message_id, since }),
            )
            .unwrap();
        let asked = self.clock.next();
        vault.set_thread_deadline_asked(thread_id, mark(1, asked)).unwrap();
        // Hidden from the Trash it is also filed in, as a delete leaves a
        // thread the person has already moved on from.
        vault
            .with_store(|s| {
                s.mail()
                    .expect("sqlite backend supports mail")
                    .hide_thread_from_mailbox(thread_id, trash_id)
            })
            .unwrap();

        // ---- a draft in reply, with a calendar part and an attachment ------
        let attachment =
            vault.put_blob(format!("fixture draft attachment {tag}").as_bytes()).unwrap();
        let draft_id: DraftId = self.ids.next();
        let op_id: OpId = self.ids.next();
        let mut draft = Draft::new(
            account,
            format!("fixture-{tag}@example.com"),
            Origin::Assistant { conversation: self.m.conversation.to_string() },
        );
        draft.id = draft_id;
        draft.in_reply_to = Some(message_id);
        draft.to = vec![Address::new("Fixture Newsletter", format!("news-{tag}@example.com"))];
        draft.cc = vec![Address::bare(format!("draft-cc-{tag}@example.com"))];
        draft.bcc = vec![Address::bare(format!("draft-bcc-{tag}@example.com"))];
        draft.subject = format!("Re: Fixture newsletter {tag}");
        draft.body_html = format!(
            "<p>A fixture reply.</p><img src=\"{}\"><blockquote>quoted</blockquote>",
            picture(&format!("mail/part/{message_id}/0")),
        );
        draft.attachments = vec![DraftAttachment {
            blob: attachment,
            filename: "reply.txt".into(),
            mime_type: "text/plain".into(),
        }];
        draft.server_copy = Some(DraftServerCopy {
            mailbox: "Drafts".into(),
            uid: 3,
            message_id: Some(format!("<fixture-draft-{tag}@example.com>")),
        });
        draft.calendar_part = Some(DraftCalendarPart {
            method: "REPLY".into(),
            ics: format!("BEGIN:VCALENDAR\r\nMETHOD:REPLY\r\nEND:VCALENDAR\r\n# {tag}\r\n")
                .into_bytes(),
        });
        draft.message_id = Some(format!("<fixture-draft-{tag}@example.com>"));
        draft.state = DraftState::Queued { op: op_id };
        draft.recipients_changed_by = Some(Origin::Person);
        draft.send_error = Some("the fixture server was away".into());
        draft.unsubscribes = Some(message_id);
        draft.created_at = self.clock.next();
        draft.updated_at = self.clock.next();
        vault.save_draft(&draft).unwrap();

        let mut send = Op::new(account, OpKind::Send, OpTarget::Draft(draft_id), Origin::Person);
        send.id = op_id;
        send.not_before = self.clock.next();
        send.attempts = 2;
        send.last_error = Some("the fixture server was away".into());
        send.state = OpState::InFlight;
        send.created_at = self.clock.next();
        send.updated_at = self.clock.next();
        vault.update_op(&send).unwrap();

        let snooze_id: OpId = self.ids.next();
        let until = self.clock.next();
        let mut snooze = Op::new(
            account,
            OpKind::Snooze { until },
            OpTarget::Thread(thread_id),
            Origin::Mcp { client: format!("fixture-client-{tag}") },
        );
        snooze.id = snooze_id;
        snooze.not_before = self.clock.next();
        snooze.created_at = self.clock.next();
        snooze.updated_at = self.clock.next();
        vault.update_op(&snooze).unwrap();

        // ---- the settings mail keeps ------------------------------------------
        vault
            .save_remote_image_settings(&RemoteImageSettings {
                senders: vec![format!("images-{tag}@example.com")],
                domains: vec![format!("images-{tag}.example")],
            })
            .unwrap();
        let mut sorting = MailSorting { window_days: 45, ..MailSorting::default() };
        sorting.categories.push(SortCategory {
            id: format!("fixture-{tag}"),
            name: format!("Fixture {tag}"),
            description: "Mail about fixtures.".into(),
            treat_as: Category::Important,
        });
        vault.save_mail_sorting(&sorting).unwrap();
        vault
            .save_mail_writing(&MailWriting {
                instructions: format!("Write like a fixture {tag}."),
                use_calendar: true,
                learn: false,
                send_checks: vec![SendCheck { text: "Is the fixture attached?".into(), on: true }],
            })
            .unwrap();
        vault
            .save_voice_learning(&VoiceLearning {
                notes: format!("Short, warm, fixed {tag}."),
                learned_at: Some(self.clock.next()),
                replies_read: 12,
                learned_through: Some(self.clock.next()),
                edited: true,
                offered: vec![OfferedReplies {
                    account,
                    thread: thread_id,
                    message: message_id,
                    at: self.clock.next(),
                    replies: vec!["Thanks!".into(), "Sounds good.".into()],
                }],
            })
            .unwrap();
        vault
            .save_mail_contacts(&ContactBook {
                contacts: vec![MailContact {
                    address: format!("news-{tag}@example.com"),
                    name: "Fixture Newsletter".into(),
                    sent_to: 2,
                    received_from: 5,
                }],
                backfilled: true,
            })
            .unwrap();
    }
}

impl More<'_> {
    /// The Feed beyond a web source and a story: a podcast with its own
    /// policy, a newsletter followed through Mail, an episode with files and
    /// a story that is a mail message, Up Next, what was read, what was
    /// ranked, and the Feed's settings.
    fn feed(&mut self) {
        let (vault, tag) = (self.vault, self.tag);
        let [sealed, plain] = self.files_made[..] else { panic!("files() comes before feed()") };

        let show_id: NewsSourceId = self.ids.next();
        let mut show = NewsSource::new(
            SourceKind::Web { url: format!("https://podcast-{tag}.example/feed.xml") },
            format!("Fixture podcast {tag}"),
        );
        show.id = show_id;
        show.folder = "Podcasts".into();
        show.images = false;
        show.full_text = true;
        show.retention = Some(Retention { read_days: 7, unread_days: 30 });
        show.paused = true;
        show.sort_order = 5;
        show.added_by_assistant = true;
        show.podcast = Some(PodcastSettings {
            download: Some(DownloadPolicy::Newest { count: 3 }),
            keep: Some(KeepPolicy::AfterPlayed { days: 7 }),
            queue_new: Some(true),
            transcribe: Some(TranscribePolicy::WhenPlayed),
            speed: Some(1.25),
            skip_intro_s: Some(15),
            author: "Fixture Host".into(),
            directory_id: Some(format!("fixture-directory-{tag}")),
        });
        show.found = true;
        show.automation = Automation { summarize: Some(true), audio: true };
        show.created_at = self.clock.next();
        show.updated_at = show.created_at;
        vault.save_news_source(&show).unwrap();

        let letter_id: NewsSourceId = self.ids.next();
        let mut letter = NewsSource::new(
            SourceKind::Mail {
                sender: format!("news-{tag}@example.com"),
                name: "Fixture Newsletter".into(),
            },
            "Fixture newsletter",
        );
        letter.id = letter_id;
        letter.keep_out_of_inbox = true;
        letter.trash_mail = true;
        letter.created_at = self.clock.next();
        letter.updated_at = letter.created_at;
        vault.save_news_source(&letter).unwrap();

        let all_id: NewsSourceId = self.ids.next();
        let mut all = NewsSource::new(SourceKind::Newsletters, "Fixture newsletters");
        all.id = all_id;
        all.created_at = self.clock.next();
        all.updated_at = all.created_at;
        vault.save_news_source(&all).unwrap();

        // The episode.
        let episode_id: StoryId = self.ids.next();
        let url = format!("https://podcast-{tag}.example/episodes/1");
        let key = vault.news_key(&url).unwrap();
        let mut episode =
            Story::new(show_id, key, format!("Fixture episode {tag}"), self.clock.next());
        episode.id = episode_id;
        episode.fetched_at = self.clock.next();
        episode.url = url;
        episode.author = "Fixture Host".into();
        episode.summary = "An episode of fixtures.".into();
        episode.image_url = format!("https://podcast-{tag}.example/cover.jpg");
        episode.comments = Some(4);
        episode.discussion_url = format!("https://podcast-{tag}.example/episodes/1/comments");
        episode.also = vec![Also {
            source_id: self.m.source,
            score: Some(9),
            comments: Some(2),
            discussion_url: format!("https://news-{tag}.example/item/1"),
        }];
        episode.media = Some(Enclosure {
            url: format!("https://podcast-{tag}.example/episodes/1.mp3"),
            mime: "audio/mpeg".into(),
            length: Some(1_234_567),
            duration_ms: Some(1_800_000),
            transcript_url: format!("https://podcast-{tag}.example/episodes/1.vtt"),
            transcript_mime: "text/vtt".into(),
            episode: Some(1),
            season: Some(2),
        });
        episode.has_body = true;
        let body = StoryBody {
            story_id: episode_id,
            html: format!(
                "<p>Show notes for fixture episode {tag}.</p><img src=\"{}\">",
                picture(&format!("news/img/{episode_id}/token-{tag}"))
            ),
            text: format!("Show notes for fixture episode {tag}."),
            origin: BodyOrigin::Extracted,
            images: vec![NewsImage {
                token: format!("token-{tag}"),
                url: format!("https://podcast-{tag}.example/notes.png"),
                cached_blob: None,
            }],
            byline: Some("Fixture Host".into()),
            site_name: Some(format!("Fixture podcast {tag}")),
        };
        vault.insert_stories(&[(episode, Some(body))]).unwrap();
        vault
            .update_story_files(episode_id, |files| {
                files.media = Some(sealed);
                files.text = Some(plain);
            })
            .unwrap();
        vault.set_stories_read(&[episode_id], true).unwrap();

        // A story that is a message in Mail.
        let issue_id: StoryId = self.ids.next();
        let key = vault.news_key(&format!("mail:{tag}")).unwrap();
        let mut issue =
            Story::new(letter_id, key, format!("Fixture newsletter {tag}"), self.clock.next());
        issue.id = issue_id;
        issue.fetched_at = self.clock.next();
        issue.mail_message = self.mail_two;
        issue.summary = "An issue that is a message.".into();
        vault.insert_stories(&[(issue, None)]).unwrap();

        // Up Next, what was read, and what the ranking made of it.
        let mut queued =
            QueueEntry::new(ContentRef::Story(episode_id), format!("Fixture episode {tag}"), 1024);
        queued.id = self.ids.next::<QueueEntryId>();
        queued.source = format!("Fixture podcast {tag}");
        queued.mode = ConsumeMode::Listen;
        queued.duration_ms = Some(1_800_000);
        queued.added_by = AddedBy::Recommended;
        queued.added_at = self.clock.next();
        vault.add_to_queue(queued, QueuePlace::End).unwrap();

        let mut heard = Consumption::new(
            ContentRef::Story(episode_id),
            format!("Fixture episode {tag}"),
            ConsumeMode::Listen,
        );
        heard.id = self.ids.next::<ConsumptionId>();
        heard.source = format!("Fixture podcast {tag}");
        heard.url = format!("https://podcast-{tag}.example/episodes/1");
        heard.first_at = self.clock.next();
        heard.last_at = self.clock.next();
        heard.progress = 0.75;
        heard.finished = true;
        heard.finished_at = Some(self.clock.next());
        heard.position_ms = Some(1_350_000);
        heard.duration_ms = Some(1_800_000);
        heard.heard = vec![
            Span { start_ms: 0, end_ms: 900_000 },
            Span { start_ms: 1_000_000, end_ms: 1_450_000 },
        ];
        heard.text_file = Some(plain);
        heard.media_file = Some(sealed);
        vault.save_consumption(&heard).unwrap();

        let mut watched = Consumption::new(
            ContentRef::Item(self.m.item),
            format!("Fixture item {tag}"),
            ConsumeMode::Watch,
        );
        watched.id = self.ids.next::<ConsumptionId>();
        watched.first_at = self.clock.next();
        watched.last_at = self.clock.next();
        vault.save_consumption(&watched).unwrap();

        vault
            .save_ranks(&[Rank {
                what: ContentRef::Story(episode_id),
                score: 0.75,
                answers: vec![RankAnswer { criterion: "fixtures".into(), yes: 0.5 }],
                fingerprint: format!("fixture-fingerprint-{tag}"),
                at: self.clock.next(),
            }])
            .unwrap();

        let mut settings = vault.feed_settings().unwrap();
        settings.keep_read = false;
        settings.autofill = Some(5);
        settings.autoplay = false;
        settings.resume_after_voice = false;
        vault.save_feed_settings(&settings).unwrap();
    }
}

impl More<'_> {
    /// What the assistant keeps about itself and the person: its book, the
    /// Karma book, keeping in touch, the notices, the setup wizard's progress
    /// and the chat link -- the singletons nothing else points at.
    fn assistant_state(&mut self) {
        let (vault, tag, date) = (self.vault, self.tag, self.m.date);

        // ---- the assistant's book ------------------------------------------
        let stated =
            |text: String, clock: &mut Clock| Stated { text, set_on: date, at: clock.next() };
        let book = AssistantBook {
            priorities: StatedPriorities {
                month: Some(stated(format!("Ship the fixture {tag}"), self.clock)),
                week: Some(stated("Write more fixtures".into(), self.clock)),
                day: None,
            },
            pauses: vec![Pause {
                from: date,
                to: date.saturating_add(jiff::Span::new().days(3)),
                why: "away".into(),
            }],
            picture: Some(self.m.note),
            thread: Some(DayThread { date, conversation: self.m.conversation }),
            next_wake: Some(NextWake {
                at: self.clock.next(),
                reason: format!("check the fixture {tag}"),
            }),
            contacts: vec![Contact {
                id: format!("fixture-contact-{tag}"),
                at: self.clock.next(),
                channel: ProactiveChannel::Phone,
                text: "Fixture check-in".into(),
                spoken: Some("A fixture check in".into()),
                choices: vec!["Yes".into(), "Later".into()],
                why_now: "because of the fixture".into(),
                about: Some("fixtures".into()),
                floor: Some(Floor::Start),
                expects_reply: true,
                outcome: ContactOutcome::Answered,
                answer: Some("Yes".into()),
                settled_at: Some(self.clock.next()),
            }],
            days: vec![DayBounds { date, first: self.clock.next(), last: self.clock.next() }],
            last_seen: LastSeen {
                desk: Some(self.clock.next()),
                chat: Some(self.clock.next()),
                ..LastSeen::default()
            },
            spent: Spent { date: Some(date), checks: 3, deep: 1, contacts: 2 },
            growth: Growth {
                focus: vec![GrowthFocus {
                    id: format!("fixture-focus-{tag}"),
                    text: "Finish what is started".into(),
                    set_on: date,
                }],
                notes: Vec::new(),
                week: Some(GrowthTheme {
                    text: "Fixtures".into(),
                    why: "they are fixed".into(),
                    week_of: date,
                    at: self.clock.next(),
                }),
                review: Some(GrowthReview {
                    markdown: format!("A fixture month {tag}."),
                    month: date,
                    at: self.clock.next(),
                }),
                writing: None,
            },
        };
        vault
            .update_assistant_book(|b| {
                *b = book.clone();
                Ok(())
            })
            .unwrap();

        // ---- the Karma book, written whole -----------------------------------
        // `Vault::settle_karma` settles from the live vault and the real
        // calendar; a book of its own pins what every field of one looks like.
        let mut karma = KarmaBook::new(date);
        karma.settled_through = Some(date.saturating_add(jiff::Span::new().days(2)));
        karma.settled = vec![
            SettledDay { date, earned: 7, lost: 2, net: 5 },
            SettledDay {
                date: date.saturating_add(jiff::Span::new().days(1)),
                earned: 3,
                lost: 0,
                net: 3,
            },
        ];
        karma.ranks = vec![RankReached { rank: KarmaRank::Abhyasi, on: date }];
        karma.siddhis = vec![SiddhiEarned {
            siddhi: Siddhi::FirstGoodDay,
            on: date,
            evidence: format!("Fixture day {tag}"),
        }];
        karma.counts = KarmaCounts { returns: 1, good_days: 2, journal_days: 1, tasks: 3, run: 2 };
        vault.with_store(|s| s.put_karma_book(&karma)).unwrap();

        // ---- keeping in touch -------------------------------------------------
        let mut kit =
            KeepInTouchSettings { enabled: true, per_week: 2, ..KeepInTouchSettings::default() };
        kit.circles.push(Circle { name: format!("Fixture circle {tag}"), every_days: 45 });
        vault.save_keep_in_touch_settings(&kit).unwrap();
        vault
            .update_keep_in_touch(|k| {
                k.last_run = Some(date);
                k.read_up_to = Some(self.clock.next());
                k.retry = vec![self.m.entry];
                k.scanned_up_to = Some(date);
                k.last_report = Some(PassReport {
                    entries_read: 3,
                    logged: 1,
                    asked: 1,
                    suggested: 2,
                    occasions: 1,
                    journal_problem: Some("none".into()),
                });
                k.suggested = BTreeMap::from([(self.m.item, date)]);
                k.tracked = vec![TrackedTask {
                    task_id: self.m.task,
                    people: vec![self.m.item],
                    made_on: date,
                }];
                k.ignored_names = vec![format!("Nobody {tag}")];
                k.dismissed = vec![(self.m.item, format!("entry:{}@{date}", self.m.entry))];
            })
            .unwrap();

        // ---- the notices -----------------------------------------------------
        let now = self.clock.next();
        let standing = StandingRequest {
            id: format!("fixture-standing-{tag}"),
            source: "helpers".into(),
            about: "fixtures".into(),
            channel: Some(NoticeChannel::Voice),
            urgency: Some(Urgency::High),
            until: Until::At { at: now },
            ends_at: Some(now),
            said: format!("tell me about fixtures {tag}"),
            created_at: self.clock.next(),
            ended_at: Some(self.clock.next()),
            ended_why: "stopped".into(),
        };
        let away = Away {
            said: "off for the weekend".into(),
            since: self.clock.next(),
            until: Some(self.clock.next()),
        };
        vault
            .update_notice_settings(|n| {
                n.add(standing.clone());
                n.prefs = vec![SourcePref {
                    source: "mail".into(),
                    urgency: Some(Urgency::Low),
                    channel: Some(NoticeChannel::Brief),
                    muted: true,
                }];
                n.away = Some(away.clone());
                n.limit_per_hour = 5;
                Ok(())
            })
            .unwrap();
        let mut notice = Notice::new(
            "helpers",
            format!("Fixture notice {tag}"),
            "Something needs you.",
            Urgency::High,
            self.clock.next(),
        )
        .with_about("fixtures")
        .with_detail("The long version of the fixture notice.")
        .with_key(format!("fixture-key-{tag}"))
        .with_domain(Some("mail"))
        .with_answers(
            vec![
                NoticeAnswer::new("Carry on", "carry-on"),
                NoticeAnswer::new("Start again", "again"),
            ],
            Some(0),
        )
        .with_reply(Reply::Helper {
            connection: "paseo".into(),
            helper: "agent-1".into(),
            ask: HelperAsk::Question,
            request: Some("which one?".into()),
        })
        .with_job(Some(self.m.job))
        .with_conversation(Some(self.m.conversation))
        .with_deadline(Some(self.clock.next()));
        notice.id = self.ids.next::<NoticeId>();
        notice.expires_at = Some(self.clock.next());
        notice.state = NoticeState::Answered;
        notice.delivered(NoticeChannel::Desktop, true, "shown", self.clock.next());
        notice.delivered(NoticeChannel::Chat, false, "the chat was away", self.clock.next());
        notice.answer = Some(NoticeAnswered {
            value: "carry-on".into(),
            by: NoticeChannel::Chat,
            at: self.clock.next(),
            outcome: "went on".into(),
        });
        notice.legacy = true;
        notice.held = true;
        notice.seen = true;
        notice.updated_at = self.clock.next();
        let mut log = NoticeLog::default();
        log.push(notice);
        vault.save_notice_log(&log).unwrap();

        // ---- the setup wizard, written without the wall clock ---------------
        let progress = SetupProgress {
            done: vec!["ai".into(), "you".into()],
            skipped: vec!["backup".into()],
            finished: true,
            dismissed: true,
            audience: Audience::Household,
            devices: true,
            apps_off: vec!["money".into()],
            answers: Some(InterviewAnswers {
                call_me: format!("Fixture {tag}"),
                city: "Fixture City".into(),
                tone: vec!["warm".into()],
                family: vec![FamilyMember {
                    name: "Fixture Kin".into(),
                    relationship: "sibling".into(),
                    birthday: "1990-02-03".into(),
                }],
                ..InterviewAnswers::default()
            }),
            updated_at: Some(self.clock.next()),
        };
        vault.with_store(|s| s.put_setup_progress(&progress)).unwrap();

        // ---- a chat link and what signs it in --------------------------------
        let link_id: ChatLinkId = self.ids.next();
        let link = ChatLink {
            id: link_id,
            enabled: true,
            service: ChatService::Matrix(MatrixLink {
                homeserver: "https://matrix.example".into(),
                user_id: format!("@bot-{tag}:matrix.example"),
                owner: format!("@owner-{tag}:matrix.example"),
                trusted_devices: vec![format!("DEVICE{tag}")],
            }),
            fresh_after_minutes: 90,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let mut chat = vault.chat_settings().unwrap();
        chat.links.push(link);
        vault.save_chat_settings(&chat).unwrap();
        vault
            .save_chat_secret(
                link_id,
                &ChatSecret {
                    password: Some(format!("fixture-chat-password-{tag}")),
                    session: Some(json!({"access_token": format!("fixture-session-{tag}")})),
                    recovery_key: Some(format!("fixture-recovery-key-{tag}")),
                },
            )
            .unwrap();
    }
}

impl More<'_> {
    /// Health: its settings and keys, two sources, readings, a workout with
    /// a route, a medication with a dose, an allergy, a condition, a lab, a
    /// document, a food and a meal.
    ///
    /// Every record goes through the store: each of `Vault`'s own saves here
    /// stamps `Timestamp::now()` on `created_at`/`updated_at`. The readings
    /// are the exception -- `Vault::add_health_reading` stamps nothing, and
    /// the series is sealed under a key only the vault holds.
    fn health(&mut self) {
        let (vault, tag, date) = (self.vault, self.tag, self.m.date);
        let [sealed, _plain] = self.files_made[..] else { panic!("files() comes before health()") };

        let mut settings = vault.health_settings().unwrap();
        settings.units.weight = "lb".into();
        settings.goals.steps = 9000.0;
        settings.nutrition.kcal = Some(2200.0);
        settings.nutrition.protein_g = Some(120.0);
        settings.priority = vec![format!("Fixture Watch {tag}")];
        settings.priority_by_metric =
            BTreeMap::from([(Metric::Steps, vec!["Fixture Phone".to_string()])]);
        settings.glucose_low = Some(70.0);
        settings.glucose_high = Some(180.0);
        settings.dose_reminders = false;
        settings.stale_hours = 12;
        vault.save_health_settings(&settings).unwrap();
        vault.save_health_keys(&HealthKeys { fdc_key: format!("fixture-fdc-key-{tag}") }).unwrap();

        // ---- sources -----------------------------------------------------------
        let manual_id: HealthSourceId = self.ids.next();
        let phone_id: HealthSourceId = self.ids.next();
        let created = self.clock.next();
        let sources = [
            HealthSource {
                id: manual_id,
                connector: Connector::Manual,
                name: format!("Typed in {tag}"),
                paused: false,
                status: SourceStatus::default(),
                token_id: String::new(),
                created_at: created,
                updated_at: created,
            },
            HealthSource {
                id: phone_id,
                connector: Connector::AppleHealth,
                name: format!("Fixture iPhone {tag}"),
                paused: true,
                status: SourceStatus {
                    last_received_at: Some(self.clock.next()),
                    newest_sample_at: Some(self.clock.next()),
                    last_error: "the fixture phone was away".into(),
                    samples_total: 42,
                    automations: vec![AutomationSeen {
                        id: format!("fixture-automation-{tag}"),
                        name: "Fixture export".into(),
                        period: "daily".into(),
                        aggregation: "minutes".into(),
                        last_at: Some(self.clock.next()),
                        last_count: 7,
                    }],
                    devices: vec![format!("Fixture Watch {tag}"), "Fixture Phone".into()],
                },
                token_id: format!("fixture-token-{tag}"),
                created_at: created,
                updated_at: self.clock.next(),
            },
        ];
        vault
            .with_store(|s| {
                let health = s.health().expect("sqlite backend supports health");
                sources.iter().try_for_each(|source| health.put_source(source))
            })
            .unwrap();

        // ---- readings: the one door that stamps nothing ------------------------
        for (metric, value, second) in [
            (Metric::Weight, 70.5, None),
            (Metric::BloodPressureSystolic, 120.0, Some(80.0)),
            (Metric::Steps, 4321.0, None),
        ] {
            vault
                .add_health_reading(&ManualReading {
                    metric,
                    at: self.clock.next(),
                    value,
                    unit: String::new(),
                    second,
                    tz: "UTC".into(),
                })
                .unwrap();
        }

        // ---- a workout with its route ------------------------------------------
        let route = vault
            .put_blob(
                serde_json::to_vec(&[RoutePoint {
                    at: self.clock.next(),
                    lat: 51.5,
                    lon: -0.1,
                    alt: Some(11.0),
                }])
                .unwrap()
                .as_slice(),
            )
            .unwrap();
        let workout_id: WorkoutId = self.ids.next();
        let start = self.clock.next();
        let workout = Workout {
            id: workout_id,
            activity: Activity::Running,
            name: format!("Fixture run {tag}"),
            start,
            end: start + jiff::SignedDuration::from_mins(30),
            offset_min: 0,
            active_energy_kcal: Some(300.0),
            total_energy_kcal: Some(350.0),
            distance_m: Some(5000.0),
            elevation_up_m: Some(40.0),
            avg_hr: Some(150.0),
            max_hr: Some(175.0),
            effort: Some(6.5),
            indoor: Some(false),
            source: format!("Fixture Watch {tag}"),
            source_id: Some(phone_id),
            external_id: format!("fixture-external-{tag}"),
            route: Some(route),
            note: "A fixture run.".into(),
            key: format!("fixture-workout-key-{tag}"),
            hidden: false,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        vault
            .with_store(|s| {
                s.health().expect("health").put_workouts(std::slice::from_ref(&workout))
            })
            .unwrap();

        // ---- care: condition, medication, dose, allergy, lab -----------------
        let condition_id: ConditionId = self.ids.next();
        let condition = Condition {
            id: condition_id,
            name: format!("Fixture condition {tag}"),
            template: Some(TemplateKey::Hypothyroidism),
            status: ConditionStatus::Remission,
            diagnosed: Some(date),
            codes: vec![Code {
                system: "icd10".into(),
                code: "E03".into(),
                display: "Hypothyroidism".into(),
            }],
            plan: CarePlan {
                watch: vec![Measure::Metric { metric: Metric::Weight, stat: Stat::Last }],
                targets: vec![CareTarget {
                    label: "Weight".into(),
                    measure: Measure::Metric { metric: Metric::Weight, stat: Stat::Mean },
                    low: Some(60.0),
                    high: Some(80.0),
                    use_reference_range: false,
                    window_days: 30,
                    note: "steady".into(),
                }],
                labs: vec![LabSchedule {
                    code: "3016-3".into(),
                    name: "TSH".into(),
                    every_days: 90,
                    after_change_days: Some(42),
                    after_change_tag: "thyroid".into(),
                }],
                med_rules: BTreeMap::from([(
                    "thyroid".to_string(),
                    vec![MedRule::EmptyStomach { minutes: 30 }],
                )]),
                tracker_ids: vec![self.m.tracker],
                template_version: 1,
            },
            notes: "A fixture condition.".into(),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let medication_id: MedicationId = self.ids.next();
        let medication = Medication {
            id: medication_id,
            name: format!("Fixture medication {tag}"),
            kind: MedKind::Supplement,
            form: "tablet".into(),
            strength: "50 mcg".into(),
            dose: 1.0,
            dose_unit: "tablet".into(),
            schedule: MedSchedule::Daily { times: vec![jiff::civil::Time::constant(8, 0, 0, 0)] },
            rules: vec![
                MedRule::ApartFrom { tags: vec!["calcium".into()], hours: 4.0 },
                MedRule::WithFood { minutes: 15 },
            ],
            tags: vec!["thyroid".into()],
            status: MedStatus::Active,
            started: Some(date),
            stopped: None,
            stop_reason: String::new(),
            history: vec![DoseChange {
                on: date,
                dose: 1.0,
                strength: "50 mcg".into(),
                note: "started".into(),
            }],
            condition_ids: vec![condition_id],
            prescriber: "Dr Fixture".into(),
            pharmacy: "Fixture Pharmacy".into(),
            supply: Some(Supply { remaining: 29.0, refill_days: 7, last_refill: Some(date) }),
            remind: false,
            codes: vec![Code {
                system: "rxnorm".into(),
                code: "10582".into(),
                display: "levothyroxine".into(),
            }],
            source_names: vec!["Levothyroxine".into()],
            notes: "Take in the morning.".into(),
            sort_order: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let dose_id: DoseId = self.ids.next();
        let scheduled = self.clock.next();
        let dose = Dose {
            id: dose_id,
            medication_id,
            scheduled_at: Some(scheduled),
            at: self.clock.next(),
            status: DoseStatus::Taken,
            amount: Some(1.0),
            origin: DoseOrigin::Source,
            note: "with water".into(),
            key: format!("fixture-dose-key-{tag}"),
            hidden: false,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let allergy_id: AllergyId = self.ids.next();
        let allergy = Allergy {
            id: allergy_id,
            substance: format!("Fixture dust {tag}"),
            kind: AllergyKind::Environment,
            reaction: "sneezing".into(),
            severity: Severity::Moderate,
            noted: Some(date),
            notes: "since childhood".into(),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let document_id: HealthDocumentId = self.ids.next();
        let lab_id: LabResultId = self.ids.next();
        let lab = LabResult {
            id: lab_id,
            code: "3016-3".into(),
            name: "TSH".into(),
            value: Some(2.1),
            text: String::new(),
            unit: "mIU/L".into(),
            ref_low: Some(0.4),
            ref_high: Some(4.0),
            ref_text: "0.4-4.0".into(),
            flag: LabFlag::Normal,
            collected: date,
            collected_at: Some(self.clock.next()),
            lab: "Fixture Lab".into(),
            panel: "Thyroid".into(),
            document_id: Some(document_id),
            origin: LabOrigin::Extracted,
            note: "fasting".into(),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let source_blob =
            vault.put_blob(format!("fixture health document {tag}").as_bytes()).unwrap();
        let document = HealthDocument {
            id: document_id,
            title: format!("Fixture lab report {tag}"),
            kind: DocKind::LabReport,
            date: Some(date),
            provider: "Fixture Lab".into(),
            files: vec![DocFile {
                file: sealed,
                name: "report.pdf".into(),
                mime: "application/pdf".into(),
                size: 10,
            }],
            source: Some(DocSource {
                blob: source_blob,
                name: "report.fhir".into(),
                mime: "application/fhir+json".into(),
                size: 20,
            }),
            text: "TSH 2.1 mIU/L".into(),
            fhir: vec![FhirEntry {
                resource_type: "Observation".into(),
                display: "TSH".into(),
                date: Some(date),
                codes: vec![Code {
                    system: "loinc".into(),
                    code: "3016-3".into(),
                    display: "TSH".into(),
                }],
                value: "2.1 mIU/L".into(),
            }],
            extraction: ExtractionState::Done,
            extraction_error: String::new(),
            pending_labs: Vec::new(),
            condition_ids: vec![condition_id],
            external_id: format!("fixture-external-document-{tag}"),
            notes: "Looks fine.".into(),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        // ---- food and a meal ----------------------------------------------------
        let nutrients = Nutrients {
            kcal: 52.0,
            protein_g: 0.3,
            carbs_g: 14.0,
            fat_g: 0.2,
            fiber_g: Some(2.4),
            sugar_g: Some(10.0),
            sat_fat_g: Some(0.0),
            sodium_mg: Some(1.0),
            extra: BTreeMap::from([("vitamin_c_mg".to_string(), 4.6)]),
        };
        let food_id: FoodId = self.ids.next();
        let meal_at = self.clock.next();
        let food = Food {
            id: food_id,
            name: format!("Fixture apple {tag}"),
            brand: "Fixture Farm".into(),
            barcode: "0123456789012".into(),
            source: FoodSource::Usda { fdc_id: 171688 },
            per_100g: nutrients.clone(),
            servings: vec![Serving { name: "1 medium".into(), grams: 182.0 }],
            favorite: true,
            last_used: Some(meal_at),
            use_count: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let meal_id: MealId = self.ids.next();
        let meal = Meal {
            id: meal_id,
            at: meal_at,
            offset_min: 0,
            slot: MealSlot::Breakfast,
            name: format!("Fixture breakfast {tag}"),
            items: vec![MealItem {
                food_id: Some(food_id),
                name: "Fixture apple".into(),
                amount: 1.0,
                unit: "1 medium".into(),
                grams: Some(182.0),
                nutrients,
                estimated: true,
                doubt: "might be a pear".into(),
            }],
            photo: Some(sealed),
            note: "quick".into(),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        vault
            .with_store(|s| {
                let health = s.health().expect("health");
                health.put_condition(&condition)?;
                health.put_medication(&medication)?;
                health.put_doses(std::slice::from_ref(&dose))?;
                health.put_allergy(&allergy)?;
                health.put_document(&document)?;
                health.put_labs(std::slice::from_ref(&lab))?;
                health.put_food(&food)?;
                health.put_meal(&meal)
            })
            .unwrap();
        vault
            .set_file_refs(&RefOwner::new(RefKind::HealthDocument, document_id), &[sealed])
            .unwrap();
        vault.set_file_refs(&RefOwner::new(RefKind::Meal, meal_id), &[sealed]).unwrap();
    }
}

impl More<'_> {
    /// Money: Plaid keys, a bank link with its token and sync state, two
    /// accounts, balances, a category, a rule and two transactions. All
    /// through the store, for the same reason as health: the `Vault`'s saves
    /// stamp the wall clock.
    fn money(&mut self) {
        let (vault, tag, date) = (self.vault, self.tag, self.m.date);

        vault
            .set_plaid_credentials(&PlaidCredentials {
                client_id: format!("fixture-plaid-client-{tag}"),
                secret: format!("fixture-plaid-secret-{tag}"),
                environment: PlaidEnvironment::Sandbox,
            })
            .unwrap();

        let link_id: BankLinkId = self.ids.next();
        let link = BankLink {
            id: link_id,
            provider: LinkProvider::Plaid {
                item_id: format!("fixture-item-{tag}"),
                institution_id: "ins_fixture".into(),
                environment: PlaidEnvironment::Sandbox,
            },
            name: format!("Fixture Bank {tag}"),
            paused: true,
            sort_order: 2,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        // The token goes in through the vault, the one door that seals it
        // beside the link; the link's own rows are then written over with
        // the fixed times.
        vault.add_bank_link(&link, &AccessToken(format!("fixture-access-token-{tag}"))).unwrap();
        let state = LinkState {
            link_id,
            cursor: format!("fixture-cursor-{tag}"),
            last_ok: Some(self.clock.next()),
            last_error: Some("the fixture bank was away".into()),
            needs_login: true,
            failures: 3,
            historical_done: true,
            next_at: self.clock.next(),
        };

        let checking_id: BankAccountId = self.ids.next();
        let checking = BankAccount {
            id: checking_id,
            link_id: Some(link_id),
            provider_account_id: format!("fixture-provider-account-{tag}"),
            name: format!("Fixture checking {tag}"),
            official_name: "Fixture Bank Checking".into(),
            mask: "1234".into(),
            kind: AccountKind::Cash,
            subtype: "checking".into(),
            currency: "USD".into(),
            balance: Some(123_456),
            available: Some(120_000),
            limit: None,
            balance_at: Some(self.clock.next()),
            hidden: false,
            sort_order: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let card_id: BankAccountId = self.ids.next();
        let card = BankAccount {
            id: card_id,
            link_id: None,
            provider_account_id: String::new(),
            name: format!("Fixture card {tag}"),
            official_name: String::new(),
            mask: "9876".into(),
            kind: AccountKind::Credit,
            subtype: "credit card".into(),
            currency: "EUR".into(),
            balance: Some(25_000),
            available: None,
            limit: Some(500_000),
            balance_at: None,
            hidden: true,
            sort_order: 2,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let category_id: MoneyCategoryId = self.ids.next();
        let category = MoneyCategory {
            id: category_id,
            name: format!("Fixture food {tag}"),
            group: "Food".into(),
            kind: CategoryKind::Expense,
            budget: Some(40_000),
            color: "green".into(),
            archived: false,
            sort_order: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let income_id: MoneyCategoryId = self.ids.next();
        let income = MoneyCategory {
            id: income_id,
            name: format!("Fixture pay {tag}"),
            group: String::new(),
            kind: CategoryKind::Income,
            budget: None,
            color: String::new(),
            archived: true,
            sort_order: 2,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let rule_id: MoneyRuleId = self.ids.next();
        let rule = MoneyRule {
            id: rule_id,
            text: format!("fixture grocer {tag}"),
            exact: true,
            account_id: Some(checking_id),
            min_amount: Some(-100_000),
            max_amount: Some(-1),
            category: Some(category_id),
            rename: "Fixture Grocer".into(),
            exclude: false,
            sort_order: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        let spend_id: TxnId = self.ids.next();
        let spend = Txn {
            id: spend_id,
            account_id: checking_id,
            key: vault.money_key(&format!("fixture-txn-one-{tag}")).unwrap(),
            provider_id: format!("fixture-provider-txn-{tag}"),
            date,
            amount: -4_250,
            currency: "USD".into(),
            payee: format!("fixture grocer {tag}"),
            description: "FIXTURE GROCER #1 CARD PURCHASE".into(),
            pending: false,
            bank_category: "FOOD_AND_DRINK/FOOD_AND_DRINK_GROCERIES".into(),
            origin: TxnOrigin::Bank,
            category: Some(category_id),
            categorized_by: CategorizedBy::Rule { rule_id },
            payee_override: "Fixture Grocer".into(),
            note: "weekly shop".into(),
            excluded: false,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let pay_id: TxnId = self.ids.next();
        let pay = Txn {
            id: pay_id,
            account_id: card_id,
            key: vault.money_key(&format!("fixture-txn-two-{tag}")).unwrap(),
            provider_id: String::new(),
            date,
            amount: 100_000,
            currency: "EUR".into(),
            payee: "Fixture Employer".into(),
            description: "SALARY".into(),
            pending: true,
            bank_category: String::new(),
            origin: TxnOrigin::Manual,
            category: Some(income_id),
            categorized_by: CategorizedBy::Person,
            payee_override: String::new(),
            note: String::new(),
            excluded: true,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };

        vault
            .with_store(|s| {
                let money = s.money().expect("sqlite backend supports money");
                money.put_link(&link)?;
                money.put_link_state(&state)?;
                money.put_account(&checking)?;
                money.put_account(&card)?;
                money.put_category(&category)?;
                money.put_category(&income)?;
                money.put_rule(&rule)?;
                money.put_txns(&[spend, pay])?;
                money.put_balance(&BalanceSnapshot {
                    account_id: checking_id,
                    day: date,
                    balance: 123_456,
                    available: Some(120_000),
                })?;
                money.put_balance(&BalanceSnapshot {
                    account_id: card_id,
                    day: date,
                    balance: 25_000,
                    available: None,
                })
            })
            .unwrap();
    }

    /// Screen time: two categories, an app and a site label, settings with a
    /// limit, and a span each.
    fn screen_time(&mut self) {
        let (vault, tag) = (self.vault, self.tag);

        let work_id: ScreenCategoryId = self.ids.next();
        let work = ScreenCategory {
            id: work_id,
            name: format!("Fixture work {tag}"),
            color: "#2563eb".into(),
            builtin: "work".into(),
            sort_order: 1,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let play_id: ScreenCategoryId = self.ids.next();
        let play = ScreenCategory {
            id: play_id,
            name: format!("Fixture play {tag}"),
            color: String::new(),
            builtin: String::new(),
            sort_order: 2,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let app_id: ScreenAppId = self.ids.next();
        let app = ScreenApp {
            id: app_id,
            key: format!("app:fixture-editor-{tag}"),
            kind: SpanKind::App,
            name: "Fixture Editor".into(),
            category: Some(work_id),
            uncategorized: false,
            ignored: false,
            split: false,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let site_id: ScreenAppId = self.ids.next();
        let site = ScreenApp {
            id: site_id,
            key: format!("site:fixture-{tag}.example"),
            kind: SpanKind::Site,
            name: String::new(),
            category: None,
            uncategorized: true,
            ignored: true,
            split: true,
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let first_start = self.clock.next();
        let app_span = ScreenSpan {
            id: self.ids.next::<ScreenSpanId>(),
            device: format!("fixture-laptop-{tag}"),
            collector: "focus".into(),
            kind: SpanKind::App,
            app: format!("fixture-editor-{tag}"),
            name: "Fixture Editor".into(),
            host: String::new(),
            title: format!("fixture.rs - Fixture {tag}"),
            start: first_start,
            end: first_start + jiff::SignedDuration::from_mins(20),
        };
        let second_start = self.clock.next();
        let site_span = ScreenSpan {
            id: self.ids.next::<ScreenSpanId>(),
            device: format!("fixture-laptop-{tag}"),
            collector: "browser".into(),
            kind: SpanKind::Site,
            app: format!("fixture-{tag}.example"),
            name: String::new(),
            host: format!("www.fixture-{tag}.example"),
            title: "A fixture page".into(),
            start: second_start,
            end: second_start + jiff::SignedDuration::from_mins(5),
        };
        vault
            .with_store(|s| {
                let screen = s.screentime().expect("sqlite backend supports screen time");
                screen.put_category(&work)?;
                screen.put_category(&play)?;
                screen.put_app(&app)?;
                screen.put_app(&site)?;
                screen.put_spans("focus", &[app_span])?;
                screen.put_spans("browser", &[site_span])
            })
            .unwrap();

        let mut settings = ScreenTimeSettings {
            idle_minutes: 7,
            keep_titles: false,
            title_days: 30,
            ..ScreenTimeSettings::default()
        };
        settings.browsers = vec![format!("fixture-browser-{tag}")];
        settings.limits = Some(vec![SiteLimit {
            id: format!("fixture-limit-{tag}"),
            name: "Fixture limit".into(),
            sites: vec![format!("fixture-{tag}.example")],
            apps: vec![format!("app:fixture-editor-{tag}")],
            enabled: true,
            daily_minutes: Some(60),
            session_minutes: Some(20),
            sessions_per_day: Some(3),
            cooldown_minutes: Some(10),
            days: vec![1, 2, 3],
            window_start: Some("09:00".into()),
            window_end: Some("17:00".into()),
        }]);
        vault.save_screen_settings(&settings).unwrap();
    }
}

impl More<'_> {
    /// Connections (an MCP client's list, its learned tools, its sealed
    /// secret) and the backup settings, status and keys.
    fn secrets_and_connections(&mut self) {
        let (vault, tag) = (self.vault, self.tag);

        // Straight through the store: `Vault::save_connection` stamps the
        // wall clock on every save.
        let connection_id: ConnectionId = self.ids.next();
        let connection = Connection {
            id: connection_id,
            name: format!("Fixture connection {tag}"),
            preset: Some("fixture".into()),
            transport: Transport::Http {
                url: format!("https://mcp-{tag}.example/mcp"),
                headers: vec!["X-Fixture".into()],
            },
            auth: ConnectionAuth::OAuth {
                client_id: Some(format!("fixture-client-{tag}")),
                scopes: vec!["read".into(), "write".into()],
                redirect_port: Some(8765),
            },
            enabled: true,
            unattended: true,
            policies: BTreeMap::from([
                ("read_thing".to_string(), ToolPolicy::Allow),
                ("write_thing".to_string(), ToolPolicy::Ask),
                ("delete_thing".to_string(), ToolPolicy::Off),
            ]),
            created_at: self.clock.next(),
            updated_at: self.clock.next(),
        };
        let mut settings = vault.connection_settings().unwrap();
        settings.connections.push(connection);
        let mut states = vault.connection_states().unwrap();
        states.states.insert(
            connection_id,
            ConnectionState {
                server: Some(ServerInfo {
                    name: "Fixture MCP".into(),
                    version: "1.2.3".into(),
                    protocol_version: "2025-06-18".into(),
                    instructions: Some(format!("Use the fixture tools {tag}.")),
                }),
                tools: vec![RemoteTool {
                    name: "read_thing".into(),
                    title: Some("Read a thing".into()),
                    description: "Reads a thing.".into(),
                    input_schema: json!({"type": "object", "properties": {"id": {"type": "string"}}}),
                    hints: ToolHints { read_only: Some(true), destructive: Some(false), idempotent: Some(true), open_world: None },
                }],
                tools_at: Some(self.clock.next()),
                last_ok: Some(self.clock.next()),
                last_error: Some("the fixture server was away".into()),
                needs_sign_in: true,
            },
        );
        vault
            .with_store(|s| {
                s.put_connection_settings(&settings)?;
                s.put_connection_states(&states)
            })
            .unwrap();
        vault
            .set_connection_secret(
                connection_id,
                &ConnectionSecret {
                    bearer: Some(format!("fixture-bearer-{tag}")),
                    headers: BTreeMap::from([(
                        "X-Fixture".to_string(),
                        format!("fixture-header-{tag}"),
                    )]),
                    env: BTreeMap::from([(
                        "FIXTURE_KEY".to_string(),
                        format!("fixture-env-{tag}"),
                    )]),
                    client_secret: Some(format!("fixture-client-secret-{tag}")),
                    grant: Some(OAuthGrant {
                        client_id: format!("fixture-client-{tag}"),
                        client_secret: Some(format!("fixture-grant-secret-{tag}")),
                        token_endpoint: format!("https://mcp-{tag}.example/token"),
                        token_auth: TokenAuth::ClientSecretPost,
                        resource: Some(format!("https://mcp-{tag}.example/mcp")),
                        access_token: format!("fixture-access-{tag}"),
                        refresh_token: Some(format!("fixture-refresh-{tag}")),
                        expires_at: Some(self.clock.next()),
                        scope: Some("read write".into()),
                    }),
                },
            )
            .unwrap();

        // ---- backups ---------------------------------------------------------------
        vault
            .save_backup_settings(&BackupSettings {
                enabled: true,
                destination: Some(Destination::S3 {
                    bucket: "fixture-bucket".into(),
                    prefix: format!("fixtures/{tag}"),
                    region: Some("us-east-1".into()),
                    endpoint: Some("https://s3.fixture.example".into()),
                    profile: None,
                    credentials: Default::default(),
                }),
                every_hours: 24,
                keep: 5,
                include_config: false,
            })
            .unwrap();
        let attempt = self.clock.next();
        vault
            .save_backup_status(&BackupStatus {
                destination: Some(format!("s3://fixture-bucket/fixtures/{tag}")),
                last_attempt: Some(attempt),
                last_success: Some(self.clock.next()),
                last_error: Some("the fixture bucket was away".into()),
                failing_since: Some(attempt),
                last_report: Some(BackupReport {
                    snapshot: format!("fixture-snapshot-{tag}"),
                    files: 12,
                    bytes: 3456,
                    uploaded_bytes: 789,
                    uploaded_chunks: 3,
                    removed_snapshots: 1,
                    removed_chunks: 2,
                    seconds: 1.5,
                    skipped: vec!["fixture.tmp".into()],
                    files_folder_unavailable: true,
                }),
                stopped_at: Some(self.clock.next()),
                used: vec![format!("s3://fixture-bucket/fixtures/{tag}")],
            })
            .unwrap();
        vault
            .set_backup_s3_keys(Some(&S3Keys {
                access_key_id: format!("FIXTUREKEYID{tag}"),
                secret_access_key: format!("fixture-secret-access-key-{tag}"),
            }))
            .unwrap();
    }

    /// Recently deleted, and what purging a proposal leaves behind.
    fn trash_and_traces(&mut self) {
        let (vault, tag) = (self.vault, self.tag);

        // Straight through the store: `Vault::keep_deleted` mints a random
        // `TrashId` and stamps the wall clock as the time of the deletion.
        let trashed_template: TemplateId = self.ids.next();
        let mut template = Template::new(format!("Fixture deleted template {tag}"));
        template.id = trashed_template;
        template.body = "Deleted.".into();
        template.created_at = self.clock.next();
        template.updated_at = template.created_at;
        let skill_id: SkillId = self.ids.next();
        let mut skill = Skill::new(format!("Fixture deleted skill {tag}"));
        skill.id = skill_id;
        skill.created_at = self.clock.next();
        skill.updated_at = skill.created_at;
        let entries = [
            TrashEntry {
                summary: TrashSummary {
                    id: self.ids.next::<TrashId>(),
                    kind: TrashKind::Template,
                    record_id: trashed_template.to_string(),
                    title: template.name.clone(),
                    detail: None,
                    deleted_at: self.clock.next(),
                    purge_at: None,
                },
                payload: Trashed::Template(TrashedTemplate { template }),
            },
            TrashEntry {
                summary: TrashSummary {
                    id: self.ids.next::<TrashId>(),
                    kind: TrashKind::Skill,
                    record_id: skill_id.to_string(),
                    title: skill.name.clone(),
                    detail: Some("with nothing else".into()),
                    deleted_at: self.clock.next(),
                    purge_at: None,
                },
                payload: Trashed::Skill(TrashedSkill { skill }),
            },
        ];
        vault
            .with_store_writing(|s| entries.iter().try_for_each(|entry| s.put_trashed(entry)))
            .unwrap();

        // A proposal old enough to purge, made at one fixed moment whatever
        // generation this is, and purged just after it ages out: only it goes
        // (the other proposals are all younger), leaving its trace. The
        // proposal's own times are in the fixture's past, before every
        // generation's first timestamp.
        let made = Timestamp::from_second(TS_FROZEN - 45 * 86_400).unwrap();
        let mut stale_task = Task::new(format!("Fixture stale proposed task {tag}"));
        stale_task.id = self.ids.next();
        stale_task.created_at = made;
        stale_task.updated_at = made;
        let mut stale = Proposal::new(
            Payload::Create { record: ProposedRecord::Task(Box::new(stale_task)) },
            format!("Fixture stale proposal {tag}"),
            made,
            "UTC",
        );
        stale.id = self.ids.next();
        vault.save_proposal(&stale).unwrap();
        vault
            .purge_proposals(made + jiff::SignedDuration::from_hours(24 * (PROPOSAL_DAYS + 1)))
            .unwrap();
    }
}

impl More<'_> {
    /// Two more calendars -- a subscription by address and an imported file --
    /// with an all-day event in a series, one with its own alerts and guests
    /// and one that was cancelled, written the way [`build`] writes its own
    /// calendar: `Vault::sync_account_calendar` and `Vault::sync_calendar_from_ics`
    /// both stamp the wall clock.
    fn calendars(&mut self) {
        let (vault, tag, date) = (self.vault, self.tag, self.m.date);

        let subscription_id: CalendarId = self.ids.next();
        let mut subscription = Calendar::from_account(
            self.m.account,
            MailAccountProvider::Custom,
            AccountCalendarSource::CalDav,
            "unused",
            "unused",
        );
        subscription.id = subscription_id;
        subscription.name = format!("Fixture subscription {tag}");
        subscription.color = "#10b981".into();
        subscription.origin =
            CalendarOrigin::Url { url: format!("https://calendar-{tag}.example/feed.ics") };
        subscription.visible = false;
        subscription.refresh_minutes = 45;
        subscription.last_synced_at = Some(self.clock.next());
        subscription.last_error = Some("the fixture calendar was away".into());
        subscription.this_computer_off = true;
        subscription.read_only = true;
        subscription.created_at = self.clock.next();
        subscription.updated_at = subscription.created_at;

        let file_id: CalendarId = self.ids.next();
        let mut file = subscription.clone();
        file.id = file_id;
        file.name = format!("Fixture file calendar {tag}");
        file.origin = CalendarOrigin::File { label: format!("fixture-{tag}.ics") };
        file.visible = true;
        file.last_error = None;
        file.this_computer_off = false;
        file.read_only = false;
        file.area_id = Some(self.m.area);
        file.created_at = self.clock.next();
        file.updated_at = file.created_at;

        let day = |n: i64| {
            let start = date.saturating_add(jiff::Span::new().days(n));
            (start, start.at(0, 0, 0, 0).in_tz("UTC").unwrap().timestamp())
        };
        let (series_date, series_start) = day(1);
        let all_day = Event {
            id: self.ids.next::<EventId>(),
            calendar_id: subscription_id,
            uid: format!("fixture-series-{tag}"),
            title: format!("Fixture all-day {tag}"),
            description: String::new(),
            location: String::new(),
            start: series_start,
            end: series_start + jiff::SignedDuration::from_hours(24),
            local_date: series_date,
            end_date: series_date,
            tz: "UTC".into(),
            all_day: true,
            status: EventStatus::Tentative,
            organizer: String::new(),
            attendees: Vec::new(),
            guests: Vec::new(),
            url: format!("https://calendar-{tag}.example/events/1"),
            busy: false,
            series: Some(format!("fixture-series-{tag}")),
            own: Some(false),
            alerts: None,
            updated_at: self.clock.next(),
        };
        let (own_date, own_start) = day(2);
        let own = Event {
            id: self.ids.next::<EventId>(),
            calendar_id: file_id,
            uid: format!("fixture-own-{tag}"),
            title: format!("Fixture own event {tag}"),
            description: "With alerts and guests.".into(),
            location: "Fixtureland".into(),
            start: own_start,
            end: own_start + jiff::SignedDuration::from_mins(90),
            local_date: own_date,
            end_date: own_date,
            tz: "UTC".into(),
            all_day: false,
            status: EventStatus::Confirmed,
            organizer: format!("organizer-{tag}@example.com"),
            attendees: vec![format!("attendee-{tag}@example.com")],
            guests: vec![jatayu_core::calendar::Attendee {
                email: format!("guest-{tag}@example.com"),
                name: "Fixture Guest".into(),
                response: Some(AttendeeResponse::Tentative),
            }],
            url: String::new(),
            busy: true,
            series: None,
            own: Some(true),
            alerts: Some(vec![-15, 0]),
            updated_at: self.clock.next(),
        };
        let (cancelled_date, cancelled_start) = day(3);
        let cancelled = Event {
            id: self.ids.next::<EventId>(),
            calendar_id: file_id,
            uid: format!("fixture-cancelled-{tag}"),
            title: format!("Fixture cancelled event {tag}"),
            description: String::new(),
            location: String::new(),
            start: cancelled_start,
            end: cancelled_start + jiff::SignedDuration::from_mins(30),
            local_date: cancelled_date,
            end_date: cancelled_date,
            tz: "UTC".into(),
            all_day: false,
            status: EventStatus::Cancelled,
            organizer: String::new(),
            attendees: Vec::new(),
            guests: Vec::new(),
            url: String::new(),
            busy: false,
            series: None,
            own: None,
            alerts: Some(Vec::new()),
            updated_at: self.clock.next(),
        };
        vault
            .with_store(|s| {
                let calendars = s.calendars().expect("sqlite backend supports calendars");
                calendars.put_calendar(&subscription)?;
                calendars.put_calendar(&file)?;
                calendars.upsert_events(subscription_id, &[all_day], &[])?;
                calendars.upsert_events(file_id, &[own, cancelled], &[])
            })
            .unwrap();
    }
}

#[cfg(test)]
mod determinism_probe {
    use super::*;
    use jatayu_core::VaultConfig;
    use jatayu_core::crypto::KdfParams;

    fn probe(config: impl Fn() -> VaultConfig, password: Option<&str>) {
        let scratch = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(scratch.path(), config()).unwrap();
        build(&vault, GEN_FROZEN, TS_FROZEN);
        let frozen = tempfile::tempdir().unwrap();
        vault.backup(frozen.path()).unwrap();

        let mut dumps = Vec::new();
        for _ in 0..2 {
            let work = tempfile::tempdir().unwrap();
            jatayu_core::fsutil::copy_tree(frozen.path(), work.path()).unwrap();
            let vault = jatayu_vault::open(work.path()).unwrap();
            if let Some(password) = password {
                vault.unlock(Some(password)).unwrap();
            }
            let before = super::super::dump::dump(&vault);
            build(&vault, GEN_APPENDED, TS_APPENDED);
            let after = super::super::dump::dump(&vault);
            dumps.push((before, after));
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        let mut total = 0;
        for (name, a, b) in
            [("frozen", &dumps[0].0, &dumps[1].0), ("appended", &dumps[0].1, &dumps[1].1)]
        {
            let (a, b): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
            let mut shown = 0;
            for i in 0..a.len().max(b.len()) {
                let (x, y) =
                    (a.get(i).copied().unwrap_or("<none>"), b.get(i).copied().unwrap_or("<none>"));
                if x != y && shown < 60 {
                    eprintln!("{name} line {i}:\n  {x}\n  {y}");
                    shown += 1;
                }
            }
            total += shown;
        }
        assert!(total == 0, "{total} differing lines (first 60 of each shown)");
    }

    /// What `frozen_vault.rs` does with the checked-in fixture: a copy of a
    /// vault written once is added to by [`build`] a second time, and must
    /// dump the same however many seconds later that happens. A record whose
    /// save stamps the wall clock shows up here as a differing line.
    #[test]
    #[ignore = "builds the fixture three times and sleeps; run when this file changes: \
                `-p jatayu-vault --test frozen_vault -- --ignored appended_generation`"]
    fn appended_generation_dumps_the_same_on_two_runs_plaintext() {
        probe(|| VaultConfig { password: None, ..Default::default() }, None);
    }

    #[test]
    #[ignore = "builds the fixture three times and sleeps; see the plaintext twin"]
    fn appended_generation_dumps_the_same_on_two_runs_encrypted() {
        probe(
            || VaultConfig {
                password: Some(ENCRYPTED_PASSWORD.into()),
                kdf: KdfParams::insecure_fast(),
                ..Default::default()
            },
            Some(ENCRYPTED_PASSWORD),
        );
    }
}
