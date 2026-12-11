//! Configuring the assistant, and reading its threads back.
//!
//! The smallest domain, and deliberately: almost everything the assistant can
//! do it does through its *tools*, which live in the core and are reached from
//! [`crate::agent`] rather than from here. What is left is configuration, the
//! threads, and the two halves of one exchange -- `send_message`, which answers
//! with a stream and so is served by [`crate::service::Service::send_message`],
//! and the two things a person can say back while it runs: the confirmation
//! that answers a card, and `cancel_turn`, which stops it.

use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Kind, Op};
use crate::service::{Service, blocking};
use jatayu_core::agent::changes::{Change as AppliedChange, ChangeQuery, RecordRef};
use jatayu_core::agent::topics::MemoryTopic;
use jatayu_core::agent::{AgentSettings, Conversation, Memory, Message, Skill, skill_library};
use jatayu_core::id::BlobId;
use jatayu_core::model::Attachment;
use jatayu_core::store::agent::ConversationQuery;
use jatayu_core::{ChangeId, ConversationId, FileId, MemoryId, MemoryTopicId, SkillId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::Nothing;

/// One row per thread for the history list, with how long each one is.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    #[serde(flatten)]
    pub conversation: Conversation,
    pub messages: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSettings {
    pub settings: AgentSettings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversations {
    #[serde(default)]
    pub limit: Option<u32>,
    /// Include the transcripts of routine runs.
    ///
    /// Off by default, which is what the rail's history list wants: a week of
    /// morning briefs is not a list of conversations somebody had. The
    /// Assistant app asks for a run's transcript by its run rather than by
    /// finding it in here.
    #[serde(default)]
    pub include_runs: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationRef {
    pub id: ConversationId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Confirm {
    pub call_id: String,
    pub approved: bool,
    /// Park the call as a proposal instead of running or refusing it. Added
    /// after `approved`, and defaulted, so an older client that has never
    /// heard of "later" keeps sending exactly what it always has and
    /// `approved` keeps its old meaning. See `docs/plans/dreaming.md`'s
    /// Phase 5 and `jatayu_service::agent::ConfirmAnswer`.
    #[serde(default)]
    pub later: bool,
    /// Yes, and always allow the question's website -- see
    /// `ConfirmAnswer::TrustSite`. Only with `approved`: without it the
    /// answer is no, whatever this says. Defaulted for the same reason as
    /// `later`.
    #[serde(default)]
    pub always: bool,
}

/// A website for `trust_site` or `untrust_site`: an address or a host.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SiteArg {
    pub site: String,
}

/// How a word is said, for `set_pronunciation`: see
/// [`jatayu_core::speech::Pronunciation`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PronunciationArg {
    pub word: String,
    pub say: String,
}

/// A word whose pronunciation `remove_pronunciation` forgets.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordArg {
    pub word: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelTurn {
    pub conversation_id: ConversationId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMemory {
    pub memory: Memory,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRef {
    pub id: MemoryId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryOriginArgs {
    pub id: MemoryId,
    pub origin: jatayu_core::MemoryOrigin,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMemoryTopic {
    pub topic: MemoryTopic,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteMemoryTopic {
    pub id: MemoryTopicId,
    /// Where its memories and subtopics go: another topic, or (absent) its
    /// own parent -- the inbox and the top level, for a top topic.
    #[serde(default)]
    pub into: Option<MemoryTopicId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileMemory {
    pub id: MemoryId,
    /// Absent unfiles it.
    #[serde(default)]
    pub topic_id: Option<MemoryTopicId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListChanges {
    #[serde(default)]
    pub query: ChangeQuery,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRef {
    pub id: ChangeId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSkill {
    pub skill: Skill,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRef {
    pub id: SkillId,
}

/// One ready-made skill from [`jatayu_core::agent::skill_library`], and
/// whether the person already has it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkillEntry {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    /// The person's skill that was added from this one, if they have it.
    pub added: Option<SkillId>,
    /// Whether that skill still says exactly what this one ships with.
    /// False when it is not added at all.
    pub unchanged: bool,
    /// Not added, and a skill the person wrote already has this name -- so
    /// it cannot be added beside it.
    pub name_taken: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySkillRef {
    pub slug: String,
}

/// What a turn needs. Not reachable through `call` -- see the module docs --
/// but declared here so the shape is in one place and appears in the catalogue.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    pub conversation_id: ConversationId,
    pub prompt: String,
    /// What the person has on screen, by reference -- see
    /// [`jatayu_core::agent::onscreen`] for why it is ids and not a
    /// sentence. Turned into prose by the turn itself, where the vault and
    /// the mail gate are.
    ///
    /// Held as JSON until then and read with
    /// [`jatayu_core::agent::onscreen::OnScreen::lenient`], so a
    /// reference this build cannot read -- an app or a kind added by a newer
    /// interface -- costs the context rather than refusing the message.
    #[serde(default)]
    pub on_screen: Option<serde_json::Value>,
    /// Pictures sent with `prompt`, each stored first through
    /// `prepare_picture`. Checked against the vault before the turn begins
    /// -- see [`crate::pictures::checked`]. Defaulted, so a client that has
    /// never sent one sends exactly what it always has.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Files from the files catalog handed over with `prompt`, by id --
    /// picked from the composer's file picker or the Files app. Checked
    /// against the catalog before the turn begins, and kept with the
    /// message: see [`crate::pictures::with_files`]. A picture among them
    /// also becomes one of the pictures the model is shown; every file is
    /// named to the model, which reads one with `read_file`. Defaulted, so a
    /// client that has never sent one sends exactly what it always has.
    #[serde(default)]
    pub files: Vec<FileId>,
    /// The web page the person is asking about, from the browser
    /// extension's side panel. Makes the turn read-only, whatever
    /// [`SendMessage::read_only`] says -- see [`crate::agent::page`].
    #[serde(default)]
    pub page: Option<crate::agent::PageContext>,
    /// Asked for a turn that only reads and answers: no tool that changes
    /// anything or reaches past the vault, and none of the private domains
    /// (Money, Screen time, Files, Health). What the browser extension
    /// always asks for; a caller holding [`Scope::Ask`] and not
    /// [`Scope::Agent`] gets it whatever it asks.
    ///
    /// [`Scope::Ask`]: crate::ctx::Scope::Ask
    /// [`Scope::Agent`]: crate::ctx::Scope::Agent
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparePicture {
    /// The picture as it came, already in the vault through `put_blob`.
    pub blob: BlobId,
    /// What it was called where it came from, for the thread to show.
    #[serde(default)]
    pub filename: String,
}

/// How the assistant is configured. Which model it runs on, and the key, are
/// `models`'s -- see [`jatayu_core::llm`].
async fn agent_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<AgentSettings> {
    svc.on_vault(move |vault| vault.agent_settings()).await
}

async fn save_agent_settings(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SaveSettings,
) -> CommandResult<AgentSettings> {
    let vault = svc.require()?;
    let settings = blocking(move || {
        // The safe websites are `trust_site`'s and `untrust_site`'s to change,
        // the quick asks `set_quick_ask`'s, the pronunciations
        // `set_pronunciation`'s and feedback's settings `save_growth_settings`':
        // a pane opened before any changed -- "always allow" answered in a
        // chat, a switch flicked in another window, a word the assistant was
        // told how to say, feedback switched off in About you -- would
        // otherwise put back what it had by saving.
        let mut dreaming_before = false;
        vault.update_agent_settings(|stored| {
            dreaming_before = stored.dreaming;
            let kept = (
                std::mem::take(&mut stored.safe_sites),
                std::mem::take(&mut stored.quick_asks),
                std::mem::take(&mut stored.pronunciations),
                stored.growth,
            );
            *stored = args.settings.clone();
            (stored.safe_sites, stored.quick_asks, stored.pronunciations, stored.growth) = kept;
            Ok(())
        })?;

        // The dream routines. `set_dreaming` is idempotent, so it is only
        // worth calling when something might actually change: the switch
        // moved, or dreaming is on but the three are somehow missing --
        // which happens the very first time anybody turns it on, since
        // nothing else in this application ever creates them.
        if vault.supports_routines() {
            let missing_while_on =
                args.settings.dreaming && !vault.routines()?.iter().any(|r| r.kind.is_dream());
            if dreaming_before != args.settings.dreaming || missing_while_on {
                vault.set_dreaming(args.settings.dreaming)?;
            }
        }

        // Read back rather than echoing what was sent, so the pane is told
        // what was stored rather than what it asked for.
        Ok(vault.agent_settings()?)
    })
    .await?;

    // A batch `Change` rather than one per routine, matching `events.rs`'s
    // own "the board reorder" rule: the closure above does not collect which
    // routines it touched for itself -- the collector already saw the same
    // writes, in the same order, so `emit_touched` raises the identical
    // batch from that: `ids` rather than `id` the moment there is more than
    // one, nothing at all when there is nothing to report.
    let origin = ctx.origin();
    let touched = crate::touched::current();
    crate::events::emit_touched(
        svc.events().as_ref(),
        origin,
        &touched,
        Kind::Routine,
        Op::Updated,
    );
    Ok(settings)
}

async fn list_conversations(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: Conversations,
) -> CommandResult<Vec<ConversationSummary>> {
    let vault = svc.require()?;
    blocking(move || {
        let query =
            ConversationQuery { limit: args.limit, offset: 0, chats_only: !args.include_runs };
        vault
            .conversations(&query)?
            .into_iter()
            .map(|c| {
                let messages = vault.message_count(c.id)?;
                Ok(ConversationSummary { conversation: c, messages })
            })
            .collect()
    })
    .await
}

/// Mint a thread, without saving it. The id is the core's to allocate, for the
/// reason given on `new_journal`.
async fn new_conversation(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Conversation> {
    let _ = svc.require()?;
    Ok(Conversation::new())
}

async fn conversation_messages(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ConversationRef,
) -> CommandResult<Vec<Message>> {
    svc.on_vault(move |vault| vault.messages(args.id)).await
}

async fn delete_conversation(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ConversationRef,
) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_conversation(args.id)).await
}

/// Answer a confirmation the assistant is waiting on.
///
/// Returns whether anything was still waiting: a turn that was cancelled
/// between the question and the click leaves a card on screen with nothing
/// behind it, and the panel dismisses it rather than showing an error.
async fn confirm_tool_call(svc: Arc<Service>, _ctx: Ctx, args: Confirm) -> CommandResult<bool> {
    let answer = if args.later {
        crate::agent::ConfirmAnswer::Later
    } else if args.approved && args.always {
        crate::agent::ConfirmAnswer::TrustSite
    } else if args.approved {
        crate::agent::ConfirmAnswer::Confirm
    } else {
        crate::agent::ConfirmAnswer::Decline
    };
    Ok(svc.pending().answer(&args.call_id, answer))
}

/// Let the assistant open pages on `site` without asking -- see
/// `jatayu_core::agent::sites` -- and answer with the settings as stored.
async fn trust_site(svc: Arc<Service>, _ctx: Ctx, args: SiteArg) -> CommandResult<AgentSettings> {
    svc.on_vault(move |vault| vault.trust_site(&args.site)).await
}

/// Take `site` off the websites the assistant may open without asking.
async fn untrust_site(svc: Arc<Service>, _ctx: Ctx, args: SiteArg) -> CommandResult<AgentSettings> {
    svc.on_vault(move |vault| vault.untrust_site(&args.site)).await
}

/// Have every voice say `word` as `say`, and answer with the settings as
/// stored. A word already there is said the new way -- by a voice already
/// speaking too, from its next sentence.
async fn set_pronunciation(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: PronunciationArg,
) -> CommandResult<AgentSettings> {
    let settings =
        svc.on_vault(move |vault| vault.set_pronunciation(&args.word, &args.say)).await?;
    svc.pronunciations().set(&settings.pronunciations);
    Ok(settings)
}

/// Let the voices say `word` as they would by themselves again.
async fn remove_pronunciation(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: WordArg,
) -> CommandResult<AgentSettings> {
    let settings = svc.on_vault(move |vault| vault.remove_pronunciation(&args.word)).await?;
    svc.pronunciations().set(&settings.pronunciations);
    Ok(settings)
}

/// Stop whatever the assistant is doing on a conversation.
///
/// Returns whether a turn was running there. The turn itself does the rest:
/// it stops reading from the model, keeps what it had said and done by
/// then, and ends with `finished` rather than `failed` -- see
/// `jatayu_service::agent`'s "Stopping a turn". No change is raised here,
/// because nothing has changed yet: the turn's own `send_message` raises
/// the thread's change when it winds up, exactly as it would have anyway.
async fn cancel_turn(svc: Arc<Service>, _ctx: Ctx, args: CancelTurn) -> CommandResult<bool> {
    Ok(svc.pending().cancel(args.conversation_id))
}

async fn list_memories(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Vec<Memory>> {
    svc.on_vault(move |vault| vault.memories()).await
}

/// Write a memory by hand, which also pins it: a fact somebody typed is not one
/// the assistant's own housekeeping may drop.
/// Mint a memory without saving it.
///
/// The id is the core's to allocate; see `new_routine` for the whole
/// argument. `pinned` is set, because the one caller is somebody typing a
/// fact by hand and a fact somebody typed is not one the assistant's own
/// housekeeping should evict to make room. They can clear it again.
async fn new_memory(_svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Memory> {
    Ok(Memory { pinned: true, ..Memory::new(String::new()) })
}

/// Write a memory.
///
/// This used to force `pinned: true`, on the argument that a fact somebody
/// typed is not one the assistant's own housekeeping may drop. The argument
/// still holds and has moved to where it belongs: the Memory pane sets the
/// flag when it adds one, and can clear it again. Forcing it here meant a
/// person could not unpin a fact they had pinned by accident, and meant the
/// pane's own switch did nothing.
///
/// Who stands behind a memory is not this command's to change. That is
/// `set_memory_origin`'s job, and it refuses what this must refuse too: a
/// struck-out memory quietly becoming a standing instruction again, or a
/// person's own fact being relabelled as something a dream noticed. So the
/// origin, and the date an inference was last supported, are taken from
/// what is stored -- whatever the request says -- with one exception and one
/// default, both about *who this request is* rather than about storage:
///
/// - If what is stored was `Inferred` and the text arriving now differs, the
///   save becomes `Confirmed`. Rewriting what a dream noticed is standing
///   behind it, which is a stronger claim than the dream itself made.
/// - If nothing is stored under this id yet, it is `Told`, whatever it
///   arrived as. Only a dream infers, and only a person's answer to a dream
///   confirms or rejects; a fact typed into the pane is exactly what `Told`
///   means. Coerced rather than refused, so the pane never has to retype it.
async fn save_memory(svc: Arc<Service>, _ctx: Ctx, args: SaveMemory) -> CommandResult<Vec<Memory>> {
    svc.on_vault(move |vault| {
        let mut memory = args.memory;
        let stored = vault.memories()?.into_iter().find(|m| m.id == memory.id);
        let (origin, last_supported) = provenance_for_save(stored.as_ref(), &memory);
        memory.origin = origin;
        memory.last_supported = last_supported;
        vault.save_memory(&memory)
    })
    .await
}

/// The origin and last-supported date a hand-made save may carry. See
/// `save_memory`.
fn provenance_for_save(
    stored: Option<&Memory>,
    incoming: &Memory,
) -> (jatayu_core::MemoryOrigin, Option<jiff::civil::Date>) {
    use jatayu_core::MemoryOrigin;
    match stored {
        None => (MemoryOrigin::Told, None),
        // Rewording what the assistant worked out, or changing what it rests
        // on or what it predicts, makes it theirs: from then on a dream files
        // it but never merges, rewrites or retires it. Kind, topic and the
        // like are filing, and change nothing about whose words they are.
        Some(old)
            if old.origin == MemoryOrigin::Inferred
                && (old.text != incoming.text
                    || old.evidence != incoming.evidence
                    || old.prediction != incoming.prediction) =>
        {
            (MemoryOrigin::Confirmed, old.last_supported)
        }
        Some(old) => (old.origin, old.last_supported),
    }
}

/// Confirm an inferred memory, or strike it out. See
/// `jatayu_core::agent::MemoryOrigin`.
async fn set_memory_origin(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MemoryOriginArgs,
) -> CommandResult<Memory> {
    svc.on_vault(move |vault| vault.set_memory_origin(args.id, args.origin)).await
}

async fn delete_memory(svc: Arc<Service>, _ctx: Ctx, args: MemoryRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_memory(args.id)).await
}

async fn list_memory_topics(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<MemoryTopic>> {
    svc.on_vault(move |vault| vault.memory_topics()).await
}

/// A blank topic with an id, at the top level. Unsaved.
async fn new_memory_topic(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<MemoryTopic> {
    let _ = svc.require()?;
    Ok(MemoryTopic::new(String::new(), None))
}

/// Save a topic from the Memory view.
///
/// A summary the owner rewrote is theirs from then on: it arrives pinned,
/// whatever the editor sent, so the next dream adds beside it rather than
/// rewriting it. An unchanged summary keeps whatever pin the request asks
/// for, which is how the owner hands one back.
async fn save_memory_topic(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SaveMemoryTopic,
) -> CommandResult<MemoryTopic> {
    let now = svc.now();
    svc.on_vault(move |vault| {
        let mut topic = args.topic;
        let stored = vault.memory_topics()?.into_iter().find(|t| t.id == topic.id);
        if let Some(old) = &stored {
            if old.summary.trim() != topic.summary.trim() {
                topic.pinned = true;
            }
            topic.created_at = old.created_at;
        } else if !topic.summary.trim().is_empty() {
            topic.pinned = true;
        }
        topic.updated_at = now;
        vault.save_memory_topic(&topic)?;
        Ok(topic)
    })
    .await
}

/// Remove a topic, moving what was filed under it (and its subtopics) to
/// `into`, or to its parent.
async fn delete_memory_topic(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: DeleteMemoryTopic,
) -> CommandResult<()> {
    let events = svc.events();
    let moved = svc.on_vault(move |vault| vault.delete_memory_topic(args.id, args.into)).await?;
    if !moved.is_empty() {
        events.changed(crate::events::Change {
            kind: Kind::Memory,
            op: Op::Updated,
            id: None,
            ids: moved.iter().map(|m| m.id.to_string()).collect(),
            origin: None,
        });
    }
    Ok(())
}

/// File one memory under a topic, or unfile it.
async fn file_memory(svc: Arc<Service>, _ctx: Ctx, args: FileMemory) -> CommandResult<Memory> {
    svc.on_vault(move |vault| {
        vault
            .file_memories(&[args.id], args.topic_id, None)?
            .into_iter()
            .next()
            .ok_or_else(|| jatayu_core::Error::not_found("memory", args.id))
    })
    .await
}

/// What the assistant changed on its own, newest first.
async fn list_changes(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ListChanges,
) -> CommandResult<Vec<AppliedChange>> {
    svc.on_vault(move |vault| vault.changes(&args.query)).await
}

/// Put back what one change did. All or nothing: refused, naming the
/// record, when anything it touched has changed since.
///
/// The command's own row announces the change record; the records it put
/// back are announced here, family by family, so an open task list or
/// Memory view redraws without knowing undo exists.
async fn undo_change(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ChangeRef,
) -> CommandResult<AppliedChange> {
    let events = svc.events();
    let change = svc.on_vault(move |vault| vault.undo_change(args.id)).await?;
    let mut touched: Vec<(Kind, String)> = Vec::new();
    for before in &change.before {
        touched.push(kind_of(&before.record()));
    }
    for created in &change.created {
        touched.push(kind_of(created));
    }
    let mut kinds: Vec<Kind> = touched.iter().map(|(k, _)| *k).collect();
    kinds.sort_by_key(|k| format!("{k:?}"));
    kinds.dedup();
    for kind in kinds {
        let ids: Vec<String> =
            touched.iter().filter(|(k, _)| *k == kind).map(|(_, id)| id.clone()).collect();
        events.changed(crate::events::Change {
            kind,
            op: Op::Updated,
            id: None,
            ids,
            origin: None,
        });
    }
    Ok(change)
}

fn kind_of(record: &RecordRef) -> (Kind, String) {
    match record {
        RecordRef::Memory(id) => (Kind::Memory, id.to_string()),
        RecordRef::MemoryTopic(id) => (Kind::MemoryTopic, id.to_string()),
        RecordRef::Task(id) => (Kind::Task, id.to_string()),
        RecordRef::Block(id) => (Kind::Block, id.to_string()),
        RecordRef::Note(id) => (Kind::Note, id.to_string()),
        RecordRef::Goal(id) => (Kind::Goal, id.to_string()),
    }
}

async fn list_skills(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Vec<Skill>> {
    svc.on_vault(move |vault| vault.skills()).await
}

/// A blank skill with an id, switched on. The core allocates it, the same
/// reason `new_memory` and `new_routine` do: an id a client minted itself
/// would be a second place one could be generated from, and the only one
/// not guaranteed to be a UUIDv7.
async fn new_skill(_svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Skill> {
    Ok(Skill::new(String::new()))
}

/// Save a skill, stamping `updated_at` here rather than trusting whatever
/// the editor last had in the field -- the same reason `save_routine`
/// stamps its own clock rather than the client's.
async fn save_skill(svc: Arc<Service>, _ctx: Ctx, args: SaveSkill) -> CommandResult<Skill> {
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || {
        let mut skill = args.skill;
        skill.updated_at = now;
        vault.save_skill(&skill)?;
        Ok(skill)
    })
    .await
}

async fn delete_skill(svc: Arc<Service>, _ctx: Ctx, args: SkillRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_skill(args.id)).await
}

/// The ready-made skills that ship with the app, each marked with whether
/// the person has it already and whether theirs has changed since.
async fn skill_library(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<LibrarySkillEntry>> {
    svc.on_vault(move |vault| {
        let skills = vault.skills()?;
        Ok(skill_library::library()
            .iter()
            .map(|shipped| {
                let added = shipped.added(&skills);
                LibrarySkillEntry {
                    slug: shipped.slug.to_string(),
                    name: shipped.name.clone(),
                    description: shipped.description.clone(),
                    instructions: shipped.instructions.clone(),
                    added: added.map(|s| s.id),
                    unchanged: added.is_some_and(|s| shipped.unchanged(s)),
                    name_taken: added.is_none() && shipped.name_taken_by(&skills).is_some(),
                }
            })
            .collect())
    })
    .await
}

/// Serialises [`add_library_skill`]'s look-then-save, so two quick clicks
/// cannot both find nothing and add two copies.
static ADDING_LIBRARY_SKILL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Add a ready-made skill to the person's own. When they already have the
/// copy added from it, its text is put back to the shipped one -- keeping
/// its id and whether it is switched on -- which is how Settings offers
/// "use the original" for one they changed. A skill they wrote themselves
/// under the same name is never written over: that is a conflict.
async fn add_library_skill(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: LibrarySkillRef,
) -> CommandResult<Skill> {
    let shipped = skill_library::find(&args.slug).ok_or_else(|| {
        CommandError::new(codes::NOT_FOUND, format!("no ready-made skill called {}", args.slug))
    })?;
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || {
        let _one_at_a_time =
            ADDING_LIBRARY_SKILL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let skills = vault.skills()?;
        let mut skill = match shipped.added(&skills) {
            Some(existing) => existing.clone(),
            None => shipped.to_skill(),
        };
        if let Some(theirs) = shipped.name_taken_by(&skills).filter(|s| s.id != skill.id) {
            return Err(CommandError::new(
                codes::CONFLICT,
                format!(
                    "you already have a skill called \"{}\"; rename it to add this one",
                    theirs.name
                ),
            ));
        }
        shipped.apply_to(&mut skill);
        skill.updated_at = now;
        vault.save_skill(&skill)?;
        Ok(skill)
    })
    .await
}

/// Placeholder for the one command that does not answer with a value.
///
/// In the catalogue so that a client generator, the introspection endpoint and
/// the surface snapshot all see the whole surface. Never reached: dispatch
/// refuses a streaming command before it gets here.
async fn send_message(_svc: Arc<Service>, _ctx: Ctx, _args: SendMessage) -> CommandResult<()> {
    Err(CommandError::new(codes::UNKNOWN_COMMAND, "send_message answers with a stream"))
}

/// Make a picture already in the vault into one for the assistant, and
/// return it as the attachment `send_message` takes.
///
/// For a picture chosen, pasted or dropped into the composer. It arrives
/// through `put_blob` like any attachment, because that is the one path
/// bytes take into the vault, and is then made the size a model is shown --
/// see [`crate::pictures`]. Done when the picture is attached rather than
/// when the message is sent, so one that cannot be read is said while the
/// person is still choosing what to send.
///
/// The original is not deleted here, for the reason `shrink_cover` gives:
/// nothing refers to it once the message is sent, and garbage collection
/// takes it on the usual grace period. It may be in a journal entry too.
async fn prepare_picture(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: PreparePicture,
) -> CommandResult<Attachment> {
    let vault = svc.require()?;
    let bytes = {
        let vault = vault.clone();
        blocking(move || Ok(vault.blob(args.blob)?)).await?
    };
    crate::pictures::store(&vault, bytes, args.filename).await
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "agent_settings", scope: Agent, effect: Read,
        args: Nothing, returns: "AgentSettings", signature: &[],
        run: agent_settings,
    },
    command! {
        name: "save_agent_settings", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SaveSettings, returns: "AgentSettings",
        signature: &[("settings", "AgentSettings", true)],
        run: save_agent_settings,
    },
    command! {
        name: "trust_site", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SiteArg, returns: "AgentSettings",
        signature: &[("site", "string", true)],
        run: trust_site,
    },
    command! {
        name: "untrust_site", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SiteArg, returns: "AgentSettings",
        signature: &[("site", "string", true)],
        run: untrust_site,
    },
    command! {
        name: "set_pronunciation", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: PronunciationArg, returns: "AgentSettings",
        signature: &[("word", "string", true), ("say", "string", true)],
        run: set_pronunciation,
    },
    command! {
        name: "remove_pronunciation", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: WordArg, returns: "AgentSettings",
        signature: &[("word", "string", true)],
        run: remove_pronunciation,
    },
    command! {
        name: "list_conversations", scope: Agent, effect: Read,
        args: Conversations, returns: "ConversationSummary[]",
        signature: &[("limit", "number | null", false), ("includeRuns", "boolean", false)],
        run: list_conversations,
    },
    command! {
        name: "new_conversation", scope: Agent, effect: Read,
        args: Nothing, returns: "Conversation", signature: &[],
        run: new_conversation,
    },
    command! {
        name: "conversation_messages", scope: Agent, effect: Read,
        args: ConversationRef, returns: "AgentMessage[]",
        signature: &[("id", "ConversationId", true)],
        run: conversation_messages,
    },
    command! {
        name: "delete_conversation", scope: Agent, effect: Destructive,
        change: Conversation / Deleted,
        id: |a: &ConversationRef| Some(a.id.to_string()),
        args: ConversationRef, returns: "void",
        signature: &[("id", "ConversationId", true)],
        run: delete_conversation,
    },
    command! {
        name: "send_message", scope: Agent, effect: Write,
        change: Conversation / Updated,
        streams: true,
        args: SendMessage, returns: "void",
        signature: &[
            ("conversationId", "ConversationId", true),
            ("prompt", "string", true),
            ("onScreen", "OnScreen | null", false),
            ("attachments", "Attachment[]", false),
            ("files", "FileId[]", false),
            ("page", "PageContext | null", false),
            ("readOnly", "boolean", false),
        ],
        run: send_message,
    },
    command! {
        name: "prepare_picture", scope: Agent, effect: Write,
        args: PreparePicture, returns: "Attachment",
        signature: &[("blob", "string", true), ("filename", "string", false)],
        run: prepare_picture,
    },
    command! {
        name: "confirm_tool_call", scope: Agent, effect: Write,
        args: Confirm, returns: "boolean",
        signature: &[
            ("callId", "string", true),
            ("approved", "boolean", true),
            ("later", "boolean", false),
            ("always", "boolean", false),
        ],
        run: confirm_tool_call,
    },
    command! {
        name: "cancel_turn", scope: Agent, effect: Write,
        args: CancelTurn, returns: "boolean",
        signature: &[("conversationId", "ConversationId", true)],
        run: cancel_turn,
    },
    command! {
        name: "list_memories", scope: Agent, effect: Read,
        args: Nothing, returns: "Memory[]", signature: &[],
        run: list_memories,
    },
    command! {
        name: "new_memory", scope: Agent, effect: Read,
        args: Nothing, returns: "Memory", signature: &[],
        run: new_memory,
    },
    command! {
        name: "save_memory", scope: Agent, effect: Write,
        change: Memory / Updated,
        id: |a: &SaveMemory| Some(a.memory.id.to_string()),
        args: SaveMemory, returns: "Memory[]",
        signature: &[("memory", "Memory", true)],
        run: save_memory,
    },
    command! {
        name: "set_memory_origin", scope: Agent, effect: Write,
        change: Memory / Updated,
        id: |a: &MemoryOriginArgs| Some(a.id.to_string()),
        args: MemoryOriginArgs, returns: "Memory",
        signature: &[("id", "MemoryId", true), ("origin", "MemoryOrigin", true)],
        run: set_memory_origin,
    },
    command! {
        name: "delete_memory", scope: Agent, effect: Destructive,
        change: Memory / Deleted,
        id: |a: &MemoryRef| Some(a.id.to_string()),
        args: MemoryRef, returns: "void",
        signature: &[("id", "MemoryId", true)],
        run: delete_memory,
    },
    command! {
        name: "list_memory_topics", scope: Agent, effect: Read,
        args: Nothing, returns: "MemoryTopic[]", signature: &[],
        run: list_memory_topics,
    },
    command! {
        name: "new_memory_topic", scope: Agent, effect: Read,
        args: Nothing, returns: "MemoryTopic", signature: &[],
        run: new_memory_topic,
    },
    command! {
        name: "save_memory_topic", scope: Agent, effect: Write,
        change: MemoryTopic / Updated,
        id: |a: &SaveMemoryTopic| Some(a.topic.id.to_string()),
        args: SaveMemoryTopic, returns: "MemoryTopic",
        signature: &[("topic", "MemoryTopic", true)],
        run: save_memory_topic,
    },
    command! {
        name: "delete_memory_topic", scope: Agent, effect: Destructive,
        change: MemoryTopic / Deleted,
        id: |a: &DeleteMemoryTopic| Some(a.id.to_string()),
        args: DeleteMemoryTopic, returns: "void",
        signature: &[("id", "MemoryTopicId", true), ("into", "MemoryTopicId | null", false)],
        run: delete_memory_topic,
    },
    command! {
        name: "file_memory", scope: Agent, effect: Write,
        change: Memory / Updated,
        id: |a: &FileMemory| Some(a.id.to_string()),
        args: FileMemory, returns: "Memory",
        signature: &[("id", "MemoryId", true), ("topicId", "MemoryTopicId | null", false)],
        run: file_memory,
    },
    command! {
        name: "list_changes", scope: Agent, effect: Read,
        args: ListChanges, returns: "AssistantChange[]",
        signature: &[("query", "ChangeQuery", false)],
        run: list_changes,
    },
    command! {
        name: "undo_change", scope: Agent, effect: Write,
        change: Change / Updated,
        id: |a: &ChangeRef| Some(a.id.to_string()),
        args: ChangeRef, returns: "AssistantChange",
        signature: &[("id", "ChangeId", true)],
        run: undo_change,
    },
    command! {
        name: "list_skills", scope: Agent, effect: Read,
        args: Nothing, returns: "Skill[]", signature: &[],
        run: list_skills,
    },
    command! {
        name: "new_skill", scope: Agent, effect: Read,
        args: Nothing, returns: "Skill", signature: &[],
        run: new_skill,
    },
    command! {
        name: "save_skill", scope: Agent, effect: Write,
        change: Skill / Updated,
        id: |a: &SaveSkill| Some(a.skill.id.to_string()),
        args: SaveSkill, returns: "Skill",
        signature: &[("skill", "Skill", true)],
        run: save_skill,
    },
    command! {
        name: "delete_skill", scope: Agent, effect: Destructive,
        change: Skill / Deleted,
        id: |a: &SkillRef| Some(a.id.to_string()),
        args: SkillRef, returns: "void",
        signature: &[("id", "SkillId", true)],
        run: delete_skill,
    },
    command! {
        name: "skill_library", scope: Agent, effect: Read,
        args: Nothing, returns: "LibrarySkillEntry[]", signature: &[],
        run: skill_library,
    },
    command! {
        name: "add_library_skill", scope: Agent, effect: Write,
        change: Skill / Updated,
        args: LibrarySkillRef, returns: "Skill",
        signature: &[("slug", "string", true)],
        run: add_library_skill,
    },
];

#[cfg(test)]
mod tests {
    use super::provenance_for_save;
    use jatayu_core::id::MemoryTopicId;
    use jatayu_core::{Memory, MemoryOrigin};

    #[test]
    fn a_hand_save_never_changes_who_stands_behind_a_memory() {
        let day = jiff::civil::date(2026, 9, 15);
        let incoming = |origin| Memory { origin, ..Memory::new("Runs on Tuesdays") };

        // New: always told, whatever it claims.
        for claimed in [
            MemoryOrigin::Told,
            MemoryOrigin::Inferred,
            MemoryOrigin::Confirmed,
            MemoryOrigin::Rejected,
        ] {
            assert_eq!(provenance_for_save(None, &incoming(claimed)), (MemoryOrigin::Told, None));
        }

        // Stored and rejected: stays rejected, even when sent as told.
        let rejected = Memory { origin: MemoryOrigin::Rejected, ..Memory::new("Runs on Tuesdays") };
        assert_eq!(
            provenance_for_save(Some(&rejected), &incoming(MemoryOrigin::Told)),
            (MemoryOrigin::Rejected, None)
        );

        // Stored and told: cannot be relabelled as inferred.
        let told = Memory::new("Runs on Tuesdays");
        assert_eq!(
            provenance_for_save(Some(&told), &incoming(MemoryOrigin::Inferred)),
            (MemoryOrigin::Told, None)
        );

        // Stored and inferred: unchanged text keeps it inferred, with its date.
        let inferred = Memory::inferred("Runs on Tuesdays", day);
        assert_eq!(
            provenance_for_save(Some(&inferred), &incoming(MemoryOrigin::Told)),
            (MemoryOrigin::Inferred, Some(day))
        );
        // ...and rewritten text confirms it.
        let rewritten =
            Memory { text: "Runs on Tuesday mornings".into(), ..incoming(MemoryOrigin::Told) };
        assert_eq!(
            provenance_for_save(Some(&inferred), &rewritten),
            (MemoryOrigin::Confirmed, Some(day))
        );
        // Changing what a judgment rests on, or predicts, is theirs too;
        // filing it elsewhere is not.
        let with_evidence =
            Memory { evidence: vec!["Said so on 9 Dec".into()], ..incoming(MemoryOrigin::Told) };
        assert_eq!(
            provenance_for_save(Some(&inferred), &with_evidence),
            (MemoryOrigin::Confirmed, Some(day))
        );
        let with_prediction = Memory {
            prediction: Some("will run on Tuesday".into()),
            ..incoming(MemoryOrigin::Told)
        };
        assert_eq!(
            provenance_for_save(Some(&inferred), &with_prediction),
            (MemoryOrigin::Confirmed, Some(day))
        );
        let refiled =
            Memory { topic_id: Some(MemoryTopicId::new()), ..incoming(MemoryOrigin::Told) };
        assert_eq!(
            provenance_for_save(Some(&inferred), &refiled),
            (MemoryOrigin::Inferred, Some(day))
        );
    }
}
