//! Every string this crate seals a record's ciphertext under, or writes into
//! a clear index column, pinned to its literal spelling.
//!
//! These are not "does the code do what the code says" tests -- `format!`
//! reproducing its own format string would always pass. They pin the 1.0
//! labels: a record sealed under `jatayu.task.v1:<id>` has to keep opening
//! under that exact string, because the ciphertext already on disk was
//! sealed against it and a change to any label would orphan it.

//! Every expected value below is a string literal, not a value built from
//! the same pieces the function under test builds it from -- an expected
//! string assembled with the type's own `Display` or a `match` on its
//! variant names would drift in lockstep with a bug in either and prove
//! nothing. A fixed id, spelled out once at the top, stands in for "some
//! id" throughout.

use jatayu_core::id::*;
use jatayu_core::store;
use jatayu_core::{account, meeting, packstore, profile};

/// An arbitrary, fixed, well-formed UUID. Not a nil or all-same-digit id on
/// purpose: a bug that mishandled the nil UUID specifically, or that
/// transposed two identical hex groups, would still pass with one of those.
const FIXED: &str = "01234567-89ab-cdef-0123-456789abcdef";

fn id<T: From<uuid::Uuid>>() -> T {
    T::from(uuid::Uuid::parse_str(FIXED).unwrap())
}

/// `BlobId` is content-addressed, not a `typed_id!`, so it has no `From<Uuid>`
/// and no textual form that comes from a UUID at all -- its `Display` is 64
/// hex digits over the raw bytes. All-zero bytes are used here rather than a
/// hash of some fixed input, so the expected hex is checkable by inspection
/// rather than by trusting a second BLAKE3 computation in the test itself.
fn zero_blob_id() -> BlobId {
    BlobId([0u8; 32])
}

/// 32 zero bytes, hex-encoded, computed independently of `BlobId::to_hex` --
/// `"0".repeat(64)` rather than a hand-typed run of zeros, so there is no
/// hex digit count to miscount by hand and no dependence on the encoder
/// under test to produce it.
fn zero_hex_64() -> String {
    "0".repeat(64)
}

#[test]
fn zero_blob_id_hexes_to_sixty_four_zeros() {
    // A sanity check on the fixture above, not on production code.
    assert_eq!(zero_blob_id().to_hex().len(), 64);
    assert_eq!(zero_hex_64(), zero_blob_id().to_hex());
}

// ---- the journal domain (crate::store, top level) -------------------------

#[test]
fn journal_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::entry_aad(id::<EntryId>()),
        b"jatayu.entry.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::journal_aad(id::<JournalId>()),
        b"jatayu.journal.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::blob_aad(zero_blob_id()),
        format!("jatayu.blob.v1:{}", zero_hex_64()).into_bytes()
    );
}

// ---- accounts ---------------------------------------------------------

#[test]
fn account_aad_label_is_pinned() {
    assert_eq!(
        store::accounts::account_aad(id::<AccountId>()),
        b"jatayu.account.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

#[test]
fn account_secret_owner_kind_is_pinned() {
    // The `record_secrets.owner_kind` an `AccountSecret` is filed under.
    assert_eq!(account::ACCOUNT_SECRET_OWNER_KIND, "account");
}

// ---- the assistant's own domain ----------------------------------------

#[test]
fn agent_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::agent::conversation_aad(id::<ConversationId>()),
        b"jatayu.conversation.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::agent::message_aad(id::<MessageId>()),
        b"jatayu.message.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::agent::memory_aad(id::<MemoryId>()),
        b"jatayu.memory.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::agent::skill_aad(id::<SkillId>()),
        b"jatayu.skill.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::agent::memory_topic_aad(id::<jatayu_core::id::MemoryTopicId>()),
        b"jatayu.memory_topic.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::agent::change_aad(id::<jatayu_core::id::ChangeId>()),
        b"jatayu.change.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(store::agent::settings_aad(), b"jatayu.agent-settings.v1".to_vec());
    assert_eq!(store::agent::secret_aad(), b"jatayu.agent-secret.v1".to_vec());
}

// ---- calendars ----------------------------------------------------------

#[test]
fn calendar_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::calendars::calendar_aad(id::<CalendarId>()),
        b"jatayu.calendar.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::calendars::event_aad(id::<EventId>()),
        b"jatayu.event.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- the library domain --------------------------------------------------

#[test]
fn library_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::library::kind_aad(id::<KindId>()),
        b"jatayu.kind.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::library::item_aad(id::<ItemId>()),
        b"jatayu.item.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::library::log_aad(id::<LogId>()),
        b"jatayu.log.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- the feed -------------------------------------------------------------

#[test]
fn news_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::news::source_aad(id::<NewsSourceId>()),
        b"jatayu.news_source.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::news::story_aad(id::<StoryId>()),
        b"jatayu.story.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::news::story_body_aad(id::<StoryId>()),
        b"jatayu.story_body.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::news::fetch_state_aad(id::<NewsSourceId>()),
        b"jatayu.news_fetch.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(jatayu_core::news::NEWS_KEY_LABEL, "jatayu.news.key.v1");
}

// ---- money ----------------------------------------------------------------

#[test]
fn money_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::money::bank_link_aad(id::<BankLinkId>()),
        b"jatayu.bank_link.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::money::link_state_aad(id::<BankLinkId>()),
        b"jatayu.bank_link_state.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::money::bank_account_aad(id::<BankAccountId>()),
        b"jatayu.bank_account.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::money::balance_aad(id::<BankAccountId>(), jiff::civil::date(2026, 11, 5)),
        b"jatayu.balance.v1:01234567-89ab-cdef-0123-456789abcdef:2026-11-05".to_vec()
    );
    assert_eq!(
        store::money::txn_aad(id::<TxnId>()),
        b"jatayu.txn.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::money::money_category_aad(id::<MoneyCategoryId>()),
        b"jatayu.money_category.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::money::money_rule_aad(id::<MoneyRuleId>()),
        b"jatayu.money_rule.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(jatayu_core::money::MONEY_KEY_LABEL, "jatayu.money.key.v1");
    assert_eq!(jatayu_core::money::PLAID_KEYS_OWNER_KIND, "plaid-keys");
    assert_eq!(jatayu_core::money::PLAID_KEYS_OWNER_ID, "vault");
    assert_eq!(jatayu_core::money::BANK_LINK_SECRET_OWNER_KIND, "bank_link");
}

// ---- health ---------------------------------------------------------------

#[test]
fn health_domain_aad_labels_are_pinned() {
    let day = jiff::civil::date(2026, 11, 15);
    assert_eq!(
        store::health::health_series_aad("0123456789abcdef0123456789abcdef", day),
        b"jatayu.health_series.v1:0123456789abcdef0123456789abcdef:2026-11-15".to_vec()
    );
    assert_eq!(
        store::health::health_summary_aad("0123456789abcdef0123456789abcdef", day),
        b"jatayu.health_summary.v1:0123456789abcdef0123456789abcdef:2026-11-15".to_vec()
    );
    assert_eq!(store::health::health_settings_aad(), b"jatayu.health-settings.v1".to_vec());
    assert_eq!(
        store::health::health_source_aad(id::<HealthSourceId>()),
        b"jatayu.health_source.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::workout_aad(id::<WorkoutId>()),
        b"jatayu.workout.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::medication_aad(id::<MedicationId>()),
        b"jatayu.medication.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::dose_aad(id::<DoseId>()),
        b"jatayu.dose.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::condition_aad(id::<ConditionId>()),
        b"jatayu.condition.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::lab_result_aad(id::<LabResultId>()),
        b"jatayu.lab_result.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::health_document_aad(id::<HealthDocumentId>()),
        b"jatayu.health_document.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::allergy_aad(id::<AllergyId>()),
        b"jatayu.allergy.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::food_aad(id::<FoodId>()),
        b"jatayu.food.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::health::meal_aad(id::<MealId>()),
        b"jatayu.meal.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

/// The label every series hash, workout key and dose key is derived under,
/// and the owner the food-lookup keys are sealed for. A change to either
/// orphans every stored day of samples, or the stored keys.
#[test]
fn health_key_label_and_secret_owner_are_pinned() {
    assert_eq!(jatayu_core::health::HEALTH_KEY_LABEL, "jatayu.health.key.v1");
    assert_eq!(jatayu_core::health::HEALTH_KEYS_OWNER_KIND, "health-keys");
}

// ---- mail -----------------------------------------------------------------

#[test]
fn mail_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::mail::mailbox_aad(id::<MailboxId>()),
        b"jatayu.mailbox.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::message_aad(id::<MailMessageId>()),
        b"jatayu.mail_message.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::thread_aad(id::<ThreadId>()),
        b"jatayu.thread.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::body_aad(id::<MailMessageId>()),
        b"jatayu.mail_body.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::category_rules_aad(id::<AccountId>()),
        b"jatayu.mail_category_rules.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::draft_aad(id::<DraftId>()),
        b"jatayu.draft.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::op_aad(id::<OpId>()),
        b"jatayu.op.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::mail::remote_image_settings_aad(),
        b"jatayu.mail_remote_image_settings.v1".to_vec()
    );
    assert_eq!(store::mail::contacts_aad(), b"jatayu.mail_contacts.v1".to_vec());
    assert_eq!(store::mail::mail_sorting_aad(), b"jatayu.mail_sorting.v1".to_vec());
    assert_eq!(store::mail::mail_writing_aad(), b"jatayu.mail_writing.v1".to_vec());
    assert_eq!(store::mail::voice_learning_aad(), b"jatayu.mail_voice_learning.v1".to_vec());
}

// ---- notes ------------------------------------------------------------

#[test]
fn note_aad_label_is_pinned() {
    assert_eq!(
        store::notes::note_aad(id::<NoteId>()),
        b"jatayu.note.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

#[test]
fn template_aad_label_is_pinned() {
    assert_eq!(
        store::notes::template_aad(id::<TemplateId>()),
        b"jatayu.template.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- proposals ----------------------------------------------------------

#[test]
fn proposal_aad_label_is_pinned() {
    assert_eq!(
        store::proposals::proposal_aad(id::<ProposalId>()),
        b"jatayu.proposal.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- the purpose domain ---------------------------------------------------

#[test]
fn purpose_domain_aad_labels_are_pinned() {
    assert_eq!(
        // An area's label says `role`, the word storage spells it with.
        store::purpose::area_aad(id::<AreaId>()),
        b"jatayu.role.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::purpose::goal_aad(id::<GoalId>()),
        b"jatayu.goal.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

#[test]
fn purpose_kind_str_and_from_columns_are_pinned() {
    use jatayu_core::purpose::Purpose;

    let goal_id: GoalId = id();
    let area_id: AreaId = id();
    let goal = Purpose::Goal { id: goal_id };
    let area = Purpose::Area { id: area_id };

    assert_eq!(goal.kind_str(), "goal");
    // The `purposes.purpose_kind` column says `role`, and the reports group
    // by it.
    assert_eq!(area.kind_str(), "role");

    assert_eq!(
        Purpose::from_columns(Some("goal"), Some(&goal_id.to_string())),
        Some(Purpose::Goal { id: goal_id })
    );
    assert_eq!(
        Purpose::from_columns(Some("role"), Some(&area_id.to_string())),
        Some(Purpose::Area { id: area_id })
    );
}

// ---- routines ---------------------------------------------------------

#[test]
fn routine_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::routines::routine_aad(id::<RoutineId>()),
        b"jatayu.routine.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::routines::run_aad(id::<RoutineRunId>()),
        b"jatayu.run.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- background jobs ----------------------------------------------------

#[test]
fn writing_assist_aad_label_is_pinned() {
    assert_eq!(
        store::writing::writing_assist_aad(id::<WritingId>()),
        b"jatayu.writing_assist.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

#[test]
fn job_aad_label_is_pinned() {
    assert_eq!(
        store::jobs::job_aad(id::<JobId>()),
        b"jatayu.job.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    // A job and a routine's run are both "work the assistant did", sealed in
    // tables of the same shape, and a record that opened under the other's
    // label would be a record read as the wrong thing.
    let job = store::jobs::job_aad(id::<JobId>());
    let run = store::routines::run_aad(id::<RoutineRunId>());
    assert_ne!(job, run);
}

// ---- per-record secrets -------------------------------------------------

#[test]
fn record_secret_aad_label_is_pinned() {
    assert_eq!(
        store::secrets::record_secret_aad("account", "1234"),
        b"jatayu.record-secret.v1:account:1234".to_vec()
    );
}

// ---- tasks ------------------------------------------------------------

#[test]
fn task_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::tasks::project_aad(id::<ProjectId>()),
        b"jatayu.project.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::tasks::task_aad(id::<TaskId>()),
        b"jatayu.task.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::tasks::block_aad(id::<BlockId>()),
        b"jatayu.block.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- trackers -----------------------------------------------------------

#[test]
fn tracker_domain_aad_labels_are_pinned() {
    assert_eq!(
        store::trackers::reading_aad(id::<ReadingId>()),
        b"jatayu.reading.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::trackers::tracker_aad(id::<TrackerId>()),
        b"jatayu.tracker.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- meeting notes ------------------------------------------------------

#[test]
fn meeting_domain_aad_labels_are_pinned() {
    assert_eq!(
        meeting::recording_aad(id::<RecordingId>()),
        b"jatayu.recording.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        meeting::transcript_aad(id::<TranscriptId>()),
        b"jatayu.transcript.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        meeting::voiceprint_aad(id::<VoiceprintId>()),
        b"jatayu.voiceprint.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        meeting::chunk_aad(id::<RecordingId>(), meeting::Track::Mic, 7),
        b"jatayu.chunk.v1:01234567-89ab-cdef-0123-456789abcdef:mic:7".to_vec()
    );
    assert_eq!(meeting::SETTINGS_AAD.to_vec(), b"jatayu.meeting-settings.v1".to_vec());
}

// ---- the mail pack file ---------------------------------------------------

#[test]
fn pack_aad_label_is_pinned() {
    assert_eq!(
        packstore::pack_aad(id::<PackId>(), 42),
        b"jatayu.mailpack.v1:01234567-89ab-cdef-0123-456789abcdef:42".to_vec()
    );
}

// ---- the profile singleton ------------------------------------------------

#[test]
fn profile_aad_label_is_pinned() {
    assert_eq!(profile::profile_aad(), b"jatayu.profile.v1".to_vec());
}

// ---- every typed id's KIND word -------------------------------------------

/// `typed_id!`'s `KIND` is a record kind's wire spelling, and is folded
/// straight into every `Debug` impl the macro generates -- so a value here
/// changing is a change to what a panic message says an id's type is, not
/// only a persistence concern. Pinned one per id.
#[test]
fn every_typed_id_kind_is_pinned() {
    assert_eq!(JournalId::KIND, "journal");
    assert_eq!(EntryId::KIND, "entry");
    assert_eq!(NoteId::KIND, "note");
    assert_eq!(RoutineId::KIND, "routine");
    assert_eq!(RoutineRunId::KIND, "run");
    assert_eq!(JobId::KIND, "job");
    assert_eq!(WritingId::KIND, "writing");
    assert_eq!(ProposalId::KIND, "proposal");
    assert_eq!(RecordingId::KIND, "recording");
    assert_eq!(TranscriptId::KIND, "transcript");
    assert_eq!(VoiceprintId::KIND, "voiceprint");
    assert_eq!(TemplateId::KIND, "template");
    assert_eq!(ProjectId::KIND, "project");
    assert_eq!(TaskId::KIND, "task");
    assert_eq!(BlockId::KIND, "block");
    assert_eq!(CalendarId::KIND, "calendar");
    assert_eq!(EventId::KIND, "event");
    assert_eq!(KindId::KIND, "kind");
    assert_eq!(ItemId::KIND, "item");
    assert_eq!(LogId::KIND, "log");
    assert_eq!(TrackerId::KIND, "tracker");
    assert_eq!(ReadingId::KIND, "reading");
    assert_eq!(AreaId::KIND, "role");
    assert_eq!(GoalId::KIND, "goal");
    assert_eq!(ConversationId::KIND, "conversation");
    assert_eq!(MessageId::KIND, "message");
    assert_eq!(MemoryId::KIND, "memory");
    assert_eq!(SkillId::KIND, "skill");
    assert_eq!(PackId::KIND, "pack");
    assert_eq!(AccountId::KIND, "account");
    assert_eq!(MailboxId::KIND, "mailbox");
    assert_eq!(MailMessageId::KIND, "mail_message");
    assert_eq!(ThreadId::KIND, "thread");
    assert_eq!(DraftId::KIND, "draft");
    assert_eq!(OpId::KIND, "op");
}

// ---- karma (crate::karma) ---------------------------------------------------

#[test]
fn karma_book_aad_label_is_pinned() {
    assert_eq!(jatayu_core::karma::book_aad(), b"jatayu.karma-book.v1");
}

// ---- the assistant's book (crate::agent::proactive) -------------------------

#[test]
fn assistant_book_aad_label_is_pinned() {
    assert_eq!(jatayu_core::agent::proactive::book_aad(), b"jatayu.assistant-book.v1");
}

#[test]
fn setup_progress_aad_label_is_pinned() {
    assert_eq!(jatayu_core::setup::setup_aad(), b"jatayu.setup-progress.v1");
}

// ---- backups (crate::backup) ------------------------------------------------

#[test]
fn backup_settings_aad_labels_are_pinned() {
    use jatayu_core::backup;
    assert_eq!(backup::settings_aad(), b"jatayu.backup-settings.v1");
    assert_eq!(backup::status_aad(), b"jatayu.backup-status.v1");
    assert_eq!(backup::BACKUP_SECRET_OWNER_KIND, "backup");
    assert_eq!(backup::BACKUP_SECRET_OWNER_ID, "s3");
}

/// The labels a backup's keys are derived under, and the associated data its
/// chunks and manifests are sealed against, pinned by their effect: a chunk
/// sealed today must open tomorrow, and must be named the same, or every
/// backup ever made stops opening -- or stops sharing chunks with the next.
/// Computed here from the literal labels, independently of the module.
#[test]
fn backup_key_labels_and_chunk_aad_are_pinned() {
    use jatayu_core::backup::BackupKeys;
    use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
    let vault = AeadCipher::new(&SecretKey::from_bytes([7u8; 32]));
    let keys = BackupKeys::from_cipher(&vault, "2026-11-14T03:05:12Z");

    let name_key = vault.derive_subkey("jatayu.backup.name.v1");
    let expected_name = blake3::keyed_hash(name_key.expose(), b"chunk").to_hex()[..32].to_string();
    assert_eq!(keys.chunk_name(b"chunk"), expected_name);
    let expected_repo =
        blake3::keyed_hash(name_key.expose(), b"jatayu.backup.repository\x002026-11-14T03:05:12Z")
            .to_hex()[..32]
            .to_string();
    assert_eq!(keys.repository_id(), expected_repo);

    let seal = AeadCipher::new(&vault.derive_subkey("jatayu.backup.seal.v1"));
    let sealed = keys.seal_chunk(&expected_name, b"chunk").unwrap();
    let aad = format!("jatayu.backup.chunk.v1:{expected_name}");
    assert_eq!(seal.open(aad.as_bytes(), &sealed).unwrap(), b"chunk");
    let manifest = keys.seal_manifest("2026-11-14T030512Z", b"{}").unwrap();
    assert_eq!(
        seal.open(b"jatayu.backup.snapshot.v1:2026-11-14T030512Z", &manifest).unwrap(),
        b"{}"
    );
}

// ---- connections, files settings and the feed ---------------------------
//
// Each is associated data the record is sealed against, and the rows already
// on disk open under nothing else.

#[test]
fn connection_aad_labels_are_pinned() {
    use jatayu_core::connection;
    assert_eq!(connection::settings_aad(), b"jatayu.connection-settings.v1".to_vec());
    assert_eq!(connection::states_aad(), b"jatayu.connection-states.v1".to_vec());
}

#[test]
fn files_settings_aad_label_is_pinned() {
    assert_eq!(store::files::files_settings_aad(), b"jatayu.files-settings.v1".to_vec());
}

#[test]
fn feed_listening_aad_labels_are_pinned() {
    use jatayu_core::news::ContentRef;
    assert_eq!(store::news::feed_settings_aad(), b"jatayu.feed_settings.v1".to_vec());
    assert_eq!(
        store::news::queue_entry_aad(id::<QueueEntryId>()),
        b"jatayu.queue_entry.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::news::consumption_aad(id::<ConsumptionId>()),
        b"jatayu.consumption.v1:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
    assert_eq!(
        store::news::rank_aad(&ContentRef::Story(id::<StoryId>())),
        b"jatayu.rank.v1:story:01234567-89ab-cdef-0123-456789abcdef".to_vec()
    );
}

// ---- several people on one server -------------------------------------------
//
// Spelled out here so that a later change cannot move what a recovery slot or
// a device's unlock wrap was sealed against: both are stored, and a wrap on a
// server's disk opens under nothing else.

#[test]
fn recovery_and_device_unlock_labels_are_pinned() {
    use jatayu_core::vault;
    assert_eq!(vault::RECOVERY_LABEL, "jatayu.recovery.v1");
    assert_eq!(vault::DEVICE_UNLOCK_LABEL, "jatayu.device-unlock.v1");
    assert_eq!(
        vault::device_unlock_aad(id::<uuid::Uuid>(), "01234567-0000-0000-0000-000000000001", "dev"),
        b"jatayu.device-unlock.v1:01234567-89ab-cdef-0123-456789abcdef:\
          01234567-0000-0000-0000-000000000001:dev"
            .to_vec()
    );
    // The header's slot kind is a word in a file that outlives the build.
    assert_eq!(vault::SLOT_RECOVERY, "recovery");
}

// ---- backups a server makes for people who may be locked -------------------
//
// The key a person's backups are sealed under, and the associated data each
// chunk, manifest and header is bound to, pinned by their effect and computed
// here from the literals: a chunk uploaded today must open when the
// administrator restores it in a year. `jatayu.server-backup.*` keeps these
// apart from the `jatayu.backup.*` labels a person's own backups use, which
// are pinned above.

#[test]
fn server_backup_labels_and_code_prefix_are_pinned() {
    use jatayu_core::server_backup as sb;
    assert_eq!(sb::SERVER_BACKUP_USER_LABEL, "jatayu.server-backup.user.v1");
    assert_eq!(sb::SERVER_BACKUP_SEAL_LABEL, "jatayu.server-backup.seal.v1");
    assert_eq!(sb::SERVER_BACKUP_NAME_LABEL, "jatayu.server-backup.name.v1");
    assert_eq!(sb::SERVER_BACKUP_CODE_LABEL, "jatayu.server-backup.code.v1");
    assert_eq!(sb::SERVER_BACKUP_REPOSITORY_LABEL, "jatayu.server-backup.repository");
    assert_eq!(sb::SERVER_BACKUP_KEY_OWNER_ID, "server-key");
    assert_eq!(sb::SERVER_BACKUP_CODE_PREFIX, "JBK1");
    assert_eq!(jatayu_core::backup::BACKUP_SECRET_OWNER_KIND, "backup");
}

#[test]
fn server_backup_keys_names_and_aad_are_pinned_by_effect() {
    use jatayu_core::backup::{BackupKeys, Scheme};
    use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
    use jatayu_core::server_backup::ServerBackupKey;
    let user: UserId = id();
    let server = ServerBackupKey::from_bytes([7u8; 32]);
    let keys = BackupKeys::from_server_key(&server.for_user(&user));
    assert_eq!(keys.scheme(), Scheme::Server);

    // K_u, then the two subkeys, from the literal labels.
    let mut material = vec![7u8; 32];
    material.extend_from_slice(FIXED.parse::<uuid::Uuid>().unwrap().as_bytes());
    let k_u = blake3::derive_key("jatayu.server-backup.user.v1", &material);
    let name_key = blake3::derive_key("jatayu.server-backup.name.v1", &k_u);
    let seal = AeadCipher::new(&SecretKey::from_bytes(blake3::derive_key(
        "jatayu.server-backup.seal.v1",
        &k_u,
    )));

    let expected_name = blake3::keyed_hash(&name_key, b"chunk").to_hex()[..32].to_string();
    assert_eq!(keys.chunk_name(b"chunk"), expected_name);
    let mut repo_input = b"jatayu.server-backup.repository\0".to_vec();
    repo_input.extend_from_slice(FIXED.as_bytes());
    assert_eq!(
        keys.repository_id(),
        blake3::keyed_hash(&name_key, &repo_input).to_hex()[..32].to_string()
    );

    let sealed = keys.seal_chunk(&expected_name, b"chunk").unwrap();
    let aad = format!("jatayu.server-backup.chunk.v1:{expected_name}");
    assert_eq!(seal.open(aad.as_bytes(), &sealed).unwrap(), b"chunk");
    let manifest = keys.seal_manifest("2026-11-14T030512Z", b"{}").unwrap();
    assert_eq!(
        seal.open(b"jatayu.server-backup.snapshot.v1:2026-11-14T030512Z", &manifest).unwrap(),
        b"{}"
    );
    let header = keys.seal_header(b"header").unwrap();
    let aad = format!("jatayu.server-backup.header.v1:{FIXED}");
    assert_eq!(seal.open(aad.as_bytes(), &header).unwrap(), b"header");
}

#[test]
fn the_server_backup_code_spelling_is_pinned() {
    use jatayu_core::server_backup::ServerBackupKey;
    // 32 bytes of key and four of checksum, five bits a character: 58 after
    // the prefix, grouped by six when shown.
    let code = ServerBackupKey::from_bytes([0u8; 32]).to_code();
    assert!(code.as_str().starts_with("JBK1"));
    assert_eq!(code.as_str().len(), 4 + 58);
    assert!(code.display().starts_with("JBK1-"));
    // An all-zero key spells as zeros until its checksum begins.
    assert!(code.as_str()["JBK1".len()..].starts_with(&"0".repeat(51)));
}

// ---- limits on the server's models ---------------------------------------

#[test]
fn quota_refusal_mark_and_code_are_pinned() {
    assert_eq!(jatayu_core::usage::QUOTA_MARK, "quota_reached:");
    assert_eq!(jatayu_core::Error::QuotaReached(String::new()).code(), "quota_reached");
    // The wire spelling of a kind and a limit's unit.
    assert_eq!(serde_json::to_value(jatayu_core::usage::Kind::Decision).unwrap(), "decision");
    assert_eq!(serde_json::to_value(jatayu_core::usage::Metric::Units).unwrap(), "units");
    assert_eq!(
        serde_json::to_value(jatayu_core::usage::Caps {
            large_units: Some(1),
            ..Default::default()
        })
        .unwrap()["largeUnits"],
        1
    );
}

#[test]
fn notice_aad_labels_are_pinned() {
    assert_eq!(jatayu_core::notice::settings_aad(), b"jatayu.notice-settings.v1".to_vec());
    assert_eq!(jatayu_core::notice::log_aad(), b"jatayu.notice-log.v1".to_vec());
}
