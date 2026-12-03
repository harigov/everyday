//! Meeting notes: settings, the recording history, transcripts and
//! voiceprints, and recording itself: `begin`/`append`/`finish`/`discard`/
//! `retry`, `dismiss_meeting_offer` and `meeting_now`, each a thin wire wrapper over
//! `jatayu_service::meeting::spool` and `jatayu_service::meeting::watch`,
//! which hold the actual behaviour; and, while a call is recorded, the
//! person's own notes and questions about it (`add_recording_note`,
//! `ask_recording`), over `jatayu_service::meeting::live`. `jatayu_core::meeting` decides what a
//! call needs to be one; `jatayu_core::vault::Vault` holds it; this is the
//! surface a client -- the interface, the shell's capture code, the
//! assistant -- reaches both through.
//!
//! What is *not* here: `test_transcriber`, `preview_meeting_template`,
//! `rewrite_meeting_note`, `name_speaker` and `enrol_voice` live in
//! `domains::transcripts` instead, kept apart while both files were being
//! written at once -- see that module's own doc, and
//! `docs/plans/meeting-notes.md`.
//!
//! Nor is how speech becomes text. That is the platform's speech model,
//! chosen on its card in Settings → Models and saved by `domains::models`
//! (see `jatayu_core::speech`); meeting notes read it, through
//! [`Vault::speech_and_keyed`] to say whether they could run and
//! [`Vault::speech_access`] to build a transcriber, and keep only what is
//! about meetings.
//!
//! # Installation state, kept as booleans
//!
//! [`usable`] decides whether the switch may be turned on from plain
//! booleans -- whether a local recogniser and the speech kit are installed
//! -- rather than calling [`crate::local::files::installed`] or
//! [`crate::local::files::speech_kit_installed`] itself, so the decision
//! stays unit tested without a real vault or a real download. [`view`] is
//! the one place, reached only once a speech model is actually chosen, that
//! calls the real thing.

use super::Nothing;
use crate::command;
use crate::ctx::{Ctx, Scope};
use crate::error::{CommandError, CommandResult, codes};
use crate::meeting::{live, spool, watch};
use crate::service::{Service, blocking};
use base64::Engine;
use jatayu_core::id::EventId;
use jatayu_core::llm::ModelSlot;
use jatayu_core::meeting::{
    MeetingSettings, Recording, RecordingNote, Stage, Track, TranscriberConfig, Transcript,
    Voiceprint,
};
use jatayu_core::speech::SpeechConfig;
use jatayu_core::store::meetings::RecordingQuery;
use jatayu_core::{Error, NoteId, RecordingId, TemplateId, Vault, VoiceprintId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// ---- wire shapes ----------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveMeetingSettings {
    pub settings: MeetingSettings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTranscriberKey {
    pub key: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ListRecordings {
    #[serde(default)]
    pub query: RecordingQuery,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingRef {
    pub id: RecordingId,
}

/// A line the person wrote down on the panel's recording card.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRecordingNote {
    pub id: RecordingId,
    pub text: String,
}

/// A question about the meeting being recorded, from the same card.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AskRecording {
    pub id: RecordingId,
    pub question: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeginRecording {
    #[serde(default)]
    pub event_id: Option<EventId>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub template_id: Option<TemplateId>,
    #[serde(default)]
    pub automatic: bool,
    /// The earlier recording of the same meeting this one carries on: the
    /// person left the call and came back. Its meeting and title are this
    /// one's too, and the notes are written into its note. Checked by the
    /// service, which also works this out by itself for a recording begun
    /// for the same calendar meeting as one that ended moments ago.
    #[serde(default)]
    pub continues: Option<RecordingId>,
    /// The earlier recording this one is *not* part of: the person asked for
    /// a new note in place of carrying it on. Nothing is carried on, by
    /// `continues` or by the service's own reckoning, and that recording's
    /// meeting is not this one's. Wins over `continues`.
    #[serde(default)]
    pub apart_from: Option<RecordingId>,
    /// The recording whose call this one's took over from, when the shell
    /// could not tell whether it is the same conversation (see
    /// `Recording::follows`): nothing is carried on now, and the pipeline
    /// decides once this one's words are in. Ignored with `continues` or
    /// `apart_from`, which are the person's own say.
    #[serde(default)]
    pub follows: Option<RecordingId>,
    /// The call application the recording begins with, as the platform
    /// named it (`Recording::app`).
    #[serde(default)]
    pub app: Option<String>,
}

/// What `meeting_now` is told: the call application that has just taken
/// the microphone, when the platform named one, so a meeting whose join
/// link is on another service is not the one chosen.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingNowArgs {
    #[serde(default)]
    pub app: Option<String>,
}

/// What `separate_recording` is told: the recording being made, which is to
/// stop carrying on an earlier one, and what to call it now.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeparateRecording {
    pub id: RecordingId,
    /// Its own title from now on; a generic one when absent.
    #[serde(default)]
    pub title: Option<String>,
}

/// `meeting_now`'s answer: what the desktop shell needs to decide whether,
/// and how, to offer to take notes when another application has just taken
/// the microphone. See `jatayu-app`'s `offers`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingNow {
    /// Offers are wanted at all: `offer` is not `Off`. An offer made before
    /// meeting notes are set up is a prompt to set them up -- see `ready`.
    pub offers: bool,
    /// `MeetingSettings::mic_offer`.
    pub mic_offer: bool,
    /// A recording could start now. `false` makes any offer a prompt to set
    /// meeting notes up.
    pub ready: bool,
    /// The corner card and the countdown, when offers ask first and the
    /// setting is on. Absent from an older service, which is off.
    #[serde(default)]
    pub auto_record: bool,
    /// The calendar meeting going on now, if there is one worth tying a
    /// recording to -- an offer for it, in exactly the shape the watcher
    /// raises, so the shell treats both alike.
    pub event: Option<crate::events::MeetingOffer>,
    /// A recording of this same meeting that ended moments ago (within
    /// `REJOIN_WINDOW_MS`), which a recording begun now would carry on:
    /// the person left the call and is back. Absent when there is none, and
    /// from an older service.
    #[serde(default)]
    pub resume: Option<ResumeHint>,
}

/// The recording a call starting now would carry on -- see
/// [`MeetingNow::resume`].
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeHint {
    pub recording_id: RecordingId,
    /// Its title, for the shell's "Continuing notes for ..." line.
    pub title: String,
    /// When it ended.
    pub ended_at: jiff::Timestamp,
}

/// One spooled chunk, over the wire. `pcm` is little-endian `i16` samples,
/// base64-encoded -- `jatayu-app`'s `capture::RecordingSink::send_once` is
/// the one place that builds one of these, and it is the shape this struct
/// exists to mirror exactly.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendRecordingChunk {
    pub id: RecordingId,
    pub track: Track,
    pub seq: u32,
    pub start_ms: u64,
    pub pcm: String,
}

/// `calendarId` and `uid`, not an `eventId` -- see `MeetingOffer`'s own doc
/// (`crate::events`) for why: an `EventId` is a feed event's own id, not
/// stable across a resync, and the offer this dismisses already carries the
/// pair that is. `series` is the offer's own `MeetingOffer::series`,
/// forwarded untouched -- see that field's own doc for why `uid` alone is
/// not enough to key "never for this meeting" on for a recurring Google or
/// Graph event.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DismissMeetingOffer {
    pub calendar_id: jatayu_core::CalendarId,
    pub uid: String,
    #[serde(default)]
    pub series: Option<String>,
    pub never: bool,
}

/// A meeting's brief by the key it shares with its offer.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingBriefRef {
    pub calendar_id: jatayu_core::CalendarId,
    pub uid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareMeetingBrief {
    pub event_id: EventId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetTranscript {
    pub note_id: NoteId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintRef {
    pub id: VoiceprintId,
}

/// A voice, without its vectors -- what a settings pane draws a list from.
/// Mirrors the TS `VoiceprintInfo`.
///
/// `Deserialize` too, not only `Serialize`: `jatayu-app`'s `voice_enrol`
/// command gets one of these back from the service command `enrol_voice`
/// over the same JSON `Session::call` every other command answers through,
/// and has to read it back out of the `Value` to hand it on to the
/// interface typed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintInfo {
    pub id: VoiceprintId,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    pub is_owner: bool,
    pub model: String,
    pub samples: u32,
    /// A sample of the voice is kept with it, which taking other voices out
    /// of the microphone needs. See `Voiceprint::voice_sample`.
    #[serde(default)]
    pub has_sample: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl From<Voiceprint> for VoiceprintInfo {
    fn from(v: Voiceprint) -> Self {
        Self {
            id: v.id,
            name: v.name,
            email: v.email,
            is_owner: v.is_owner,
            model: v.model,
            samples: v.samples,
            has_sample: v.voice_sample.is_some(),
            created_at: v.created_at,
            updated_at: v.updated_at,
        }
    }
}

/// What `meeting_settings` answers: the settings, and what they add up to.
/// Mirrors the TS `MeetingSettingsView`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingSettingsView {
    pub settings: MeetingSettings,
    /// The platform's speech model, which meeting notes transcribe through
    /// -- sent so the pane can say which it is in a line, and point at
    /// Settings → Models, where it is chosen. `None` when none is.
    pub speech: Option<SpeechConfig>,
    /// A key is stored for where the speech model points. The key itself
    /// never leaves the vault.
    pub has_key: bool,
    /// The speech model is chosen and can run; the switch may be turned on.
    pub usable: bool,
    /// Why not, in words, when `usable` is false.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Audio leaves this machine with the chosen speech model.
    pub remote: bool,
    /// Local speech is compiled into this build.
    pub local_speech: bool,
}

// ---- the pure decision ----------------------------------------------------

/// Where every "fix it" below sends somebody: the speech model is chosen,
/// keyed and downloaded on its own card, not in meeting notes.
const FIX_IN_MODELS: &str = "in Settings → Models";

/// Is this speech model set up well enough for meeting notes to switch on?
/// See the module docs for why the installation checks arrive as booleans
/// rather than being made here.
///
/// Conservative on purpose: every branch that cannot say yes says no with a
/// reason, rather than falling through to a default that might be "usable".
/// Every reason names where it is fixed, since that is no longer the pane
/// that shows it.
fn usable(
    transcriber: &TranscriberConfig,
    has_key: bool,
    local_recogniser_installed: bool,
    speech_kit_installed: bool,
) -> Result<(), String> {
    // What a save of the models refuses, checked again: a choice carried
    // over from meeting notes was written without today's rules.
    if let Err(e) = transcriber.validate() {
        let why = match e {
            Error::Invalid(why) => why,
            other => other.to_string(),
        };
        return Err(format!("the speech model cannot be used: {why}; fix it {FIX_IN_MODELS}"));
    }
    let no_kit = || {
        format!(
            "the speech kit has not been downloaded yet -- download it {FIX_IN_MODELS}; it is \
             needed to detect speech before any audio is sent"
        )
    };
    match transcriber {
        TranscriberConfig::Local { model } => {
            if !cfg!(feature = "speech") {
                return Err(format!(
                    "this build does not include local speech -- choose another speech model \
                     {FIX_IN_MODELS}"
                ));
            }
            if !local_recogniser_installed {
                return Err(format!(
                    "{} has not been downloaded yet -- download it {FIX_IN_MODELS}",
                    model.as_str()
                ));
            }
            if !speech_kit_installed {
                return Err(format!(
                    "the speech kit has not been downloaded yet -- download it {FIX_IN_MODELS}"
                ));
            }
            Ok(())
        }
        TranscriberConfig::OpenAi { .. } => {
            if !has_key {
                return Err(format!("add an OpenAI key for the speech model {FIX_IN_MODELS}"));
            }
            if !speech_kit_installed {
                return Err(no_kit());
            }
            Ok(())
        }
        TranscriberConfig::Google { .. } => {
            if !has_key {
                return Err(format!("add a Google API key for the speech model {FIX_IN_MODELS}"));
            }
            if !speech_kit_installed {
                return Err(no_kit());
            }
            Ok(())
        }
        TranscriberConfig::Compatible { .. } => {
            if transcriber.needs_key() && !has_key {
                return Err(format!("add a key for the speech model's server {FIX_IN_MODELS}"));
            }
            if transcriber.is_remote() && !speech_kit_installed {
                return Err(no_kit());
            }
            Ok(())
        }
    }
}

/// What [`usable`] needs from `local::files` for one speech model -- the one
/// place this module calls into the speech agent's stubs. Only reached once
/// a speech model is actually chosen, so the common "not set up yet" case
/// never touches them.
fn installation_state(transcriber: &TranscriberConfig) -> (bool, bool) {
    match transcriber {
        TranscriberConfig::Local { model } => {
            (crate::local::files::installed(*model), crate::local::files::speech_kit_installed())
        }
        _ => (false, crate::local::files::speech_kit_installed()),
    }
}

/// Build the view a settings pane draws: the settings themselves, plus
/// everything derived from them, from the speech model and from the vault.
///
/// `pub(crate)` rather than private: `jatayu_service::meeting::spool::begin`
/// reuses this exact check to refuse starting a recording the same way
/// `save_meeting_settings` refuses turning the switch on -- see that
/// module's own docs on why it does not reimplement [`usable`] by hand.
pub(crate) fn view(
    vault: &Vault,
    settings: MeetingSettings,
) -> jatayu_core::Result<MeetingSettingsView> {
    let (speech, has_key) = vault.speech_and_keyed()?;

    let (usable, problem) = match &speech {
        None => (
            false,
            Some(format!("choose a speech model {FIX_IN_MODELS} before turning meeting notes on")),
        ),
        Some(s) => {
            let (local_installed, speech_kit) = installation_state(&s.transcriber);
            match self::usable(&s.transcriber, has_key, local_installed, speech_kit) {
                Ok(()) => (true, None),
                Err(reason) => (false, Some(reason)),
            }
        }
    };
    let remote = speech.as_ref().is_some_and(SpeechConfig::is_remote);

    Ok(MeetingSettingsView {
        settings,
        speech,
        has_key,
        usable,
        problem,
        remote,
        local_speech: cfg!(feature = "speech"),
    })
}

// ---- commands ---------------------------------------------------------

async fn meeting_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<MeetingSettingsView> {
    let vault = svc.require()?;
    blocking(move || Ok(view(&vault, vault.meeting_settings()?)?)).await
}

async fn save_meeting_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SaveMeetingSettings,
) -> CommandResult<MeetingSettingsView> {
    let vault = svc.require()?;
    blocking(move || {
        let mut settings = args.settings;
        settings.vocabulary = jatayu_core::meeting::vocab::clean_terms(&settings.vocabulary);

        // Refused when the save would turn meeting notes on with nothing to
        // transcribe through. Anything else -- the offer mode, the
        // calendars, the microphone switch, a template -- is saved even
        // while the speech model is broken (a key removed, a model deleted),
        // or "Don't ask when the mic turns on" would be refused for the
        // very reason its offer was showing a set-up prompt. Changing the
        // speech model itself is a save of the models, which this cannot
        // see: meeting notes left on over a broken one say so in this view,
        // and a recording refuses to begin until it is fixed.
        let saved = vault.meeting_settings()?;
        if settings.enabled && !saved.enabled {
            let checked = view(&vault, settings.clone())?;
            if !checked.usable {
                let why =
                    checked.problem.unwrap_or_else(|| "the speech model is not usable".into());
                return Err(Error::Invalid(format!("cannot turn meeting notes on: {why}")).into());
            }
        }
        // Else: a disabled feature is always a valid thing to save, whatever
        // state the speech model is in.

        vault.save_meeting_settings(&settings)?;
        // Read back rather than echoing what was sent: `has_key` and the
        // rest of the view are derived from the vault, not from the
        // argument, so a stale flag on the way in cannot leak back out.
        settings = vault.meeting_settings()?;
        Ok(view(&vault, settings)?)
    })
    .await
}

/// Deprecated: the speech model's key is set on its card in Settings →
/// Models, by `set_model_key` with `tier: "speech"`. Kept so a client built
/// before the move goes on working: a key is filed where that would file it
/// -- under the speech model's endpoint -- and no key forgets the one there.
///
/// Asks for the assistant's scope as well as meetings', which the command
/// table cannot say: that endpoint's key is shared with every model at the
/// same address -- an OpenAI key is the assistant's too -- and replacing it
/// is what `set_model_key` needs `Agent` for.
async fn set_transcriber_key(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SetTranscriberKey,
) -> CommandResult<MeetingSettingsView> {
    ctx.require(Scope::Agent)?;
    let vault = svc.require()?;
    blocking(move || {
        match args.key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
            Some(key) => vault.set_model_key(ModelSlot::Speech, key)?,
            None => vault.clear_model_key(ModelSlot::Speech)?,
        }
        Ok(view(&vault, vault.meeting_settings()?)?)
    })
    .await
}

async fn list_recordings(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ListRecordings,
) -> CommandResult<Vec<Recording>> {
    svc.on_vault(move |vault| vault.recordings(&args.query)).await
}

async fn get_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: RecordingRef,
) -> CommandResult<Recording> {
    svc.on_vault(move |vault| vault.recording(args.id)).await
}

/// The one recording actually running, if there is one -- what the pill in
/// the corner is drawn from on a window that was not the one recording.
async fn active_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Option<Recording>> {
    svc.on_vault(move |vault| {
        let query = RecordingQuery {
            stages: vec![Stage::Recording.as_str().to_string()],
            limit: Some(1),
            ..Default::default()
        };
        Ok(vault.recordings(&query)?.into_iter().next())
    })
    .await
}

/// Delete one history row. Only once the pipeline is done with it: still
/// recording, transcribing, identifying or summarising is not this
/// command's to interrupt -- `jatayu_service::meeting::pipeline` owns
/// that, through `discard`.
async fn delete_recording(svc: Arc<Service>, _ctx: Ctx, args: RecordingRef) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        let recording = vault.recording(args.id)?;
        if !matches!(recording.stage, Stage::Done | Stage::Failed { .. }) {
            return Err(Error::Invalid(
                "only a finished or failed recording can be deleted from the history".into(),
            )
            .into());
        }
        Ok(vault.delete_recording(args.id)?)
    })
    .await
}

async fn get_transcript(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: GetTranscript,
) -> CommandResult<Option<Transcript>> {
    svc.on_vault(move |vault| vault.transcript_for_note(args.note_id)).await
}

async fn list_voiceprints(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<VoiceprintInfo>> {
    svc.on_vault(move |vault| {
        Ok(vault.voiceprints()?.into_iter().map(VoiceprintInfo::from).collect())
    })
    .await
}

async fn delete_voiceprint(svc: Arc<Service>, _ctx: Ctx, args: VoiceprintRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_voiceprint(args.id)).await
}

async fn delete_all_voiceprints(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_all_voiceprints()).await
}

// ---- recording: begin / append / finish / discard / retry ----------------
//
// Thin wire wrappers over `jatayu_service::meeting::spool`, which holds
// the actual behaviour -- refusals, the spool cap, idempotency, recovery.
// `blocking` rather than `svc.on_vault`, because every one of these needs
// `svc` itself (to reach the pipeline seam and the session's append-time
// tracking), not only the vault `on_vault`'s closure is handed.

async fn begin_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: BeginRecording,
) -> CommandResult<Recording> {
    blocking(move || {
        spool::begin(
            &svc,
            spool::BeginArgs {
                event_id: args.event_id,
                title: args.title,
                template_id: args.template_id,
                automatic: args.automatic,
                continues: args.continues,
                apart_from: args.apart_from,
                follows: args.follows,
                app: args.app,
            },
        )
    })
    .await
}

/// The recording being made carries on an earlier one and should not: the
/// person left one meeting and joined the next, which the shell took for a
/// rejoin. It becomes a note of its own -- see [`spool::separate`].
async fn separate_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SeparateRecording,
) -> CommandResult<Recording> {
    blocking(move || spool::separate(&svc, args.id, args.title)).await
}

/// Largest `pcm` may be, base64-encoded, before this even tries to decode
/// it: enough for [`spool::MAX_CHUNK_SAMPLES`] 16-bit samples, standard
/// base64 (four output characters per three input bytes, rounded up to the
/// next multiple of four for padding). Checked on the string's own length
/// first -- decoding a chunk this deliberately oversized would already have
/// spent real CPU and an allocation on bytes `spool::append`'s own,
/// already-decoded sample-count check was always going to refuse; there is
/// no reason a client (malicious, or merely carrying a bug of its own) gets
/// that for free.
fn max_chunk_pcm_base64_len() -> usize {
    let max_bytes = spool::MAX_CHUNK_SAMPLES * 2;
    max_bytes.div_ceil(3) * 4
}

/// `pcm` is decoded here, off the async runtime -- a 30 s chunk is up to
/// about 960 KB raw, 1.3 MB as the base64 this arrived over, comfortably
/// under both the server's `MAX_JSON_BYTES` (32 MB, `jatayu-server`'s
/// `routes.rs`) and the in-process path, which has no limit at all.
async fn append_recording_chunk(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: AppendRecordingChunk,
) -> CommandResult<()> {
    blocking(move || {
        if args.pcm.len() > max_chunk_pcm_base64_len() {
            return Err(CommandError::new(
                codes::TOO_LARGE,
                format!(
                    "a chunk cannot hold more than {} samples ({}s at {}Hz)",
                    spool::MAX_CHUNK_SAMPLES,
                    jatayu_core::meeting::CHUNK_SECONDS,
                    jatayu_core::meeting::SAMPLE_RATE,
                ),
            ));
        }
        let bytes = base64::engine::general_purpose::STANDARD.decode(&args.pcm).map_err(|e| {
            CommandError::new(codes::INVALID, format!("pcm was not valid base64: {e}"))
        })?;
        if bytes.len() % 2 != 0 {
            return Err(CommandError::new(codes::INVALID, "pcm must be an even number of bytes"));
        }
        let samples: Vec<i16> =
            bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        spool::append(&svc, args.id, args.track, args.seq, args.start_ms, &samples)
    })
    .await
}

async fn finish_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: RecordingRef,
) -> CommandResult<Recording> {
    blocking(move || spool::finish(&svc, args.id)).await
}

async fn discard_recording(svc: Arc<Service>, _ctx: Ctx, args: RecordingRef) -> CommandResult<()> {
    blocking(move || spool::discard(&svc, args.id)).await
}

async fn retry_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: RecordingRef,
) -> CommandResult<Recording> {
    blocking(move || spool::retry(&svc, args.id)).await
}

/// Add a line the person wrote down to the recording running now -- see
/// `live::add_note`. Refused once the call has stopped being recorded.
async fn add_recording_note(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: AddRecordingNote,
) -> CommandResult<RecordingNote> {
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || live::add_note(&vault, args.id, &args.text, now)).await
}

/// Answer a question about the meeting being recorded, from what has been
/// transcribed of it so far and the person's notes -- see `live::ask`. A
/// read: it asks the assistant's model and changes nothing.
async fn ask_recording(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: AskRecording,
) -> CommandResult<live::RecordingAnswer> {
    live::ask(&svc, args.id, &args.question).await
}

async fn dismiss_meeting_offer(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: DismissMeetingOffer,
) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        watch::dismiss(
            &svc,
            &vault,
            args.calendar_id,
            &args.uid,
            args.series.as_deref(),
            args.never,
        )
    })
    .await
}

/// The desktop shell's microphone watcher asking "what meeting is on now,
/// and may I offer?" -- see [`MeetingNow`] and `watch::now`. A read: it marks
/// nothing offered, because the shell de-duplicates its own offers and the
/// watcher's minute tick must still be free to raise one for the same event.
async fn meeting_now(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MeetingNowArgs,
) -> CommandResult<MeetingNow> {
    let vault = svc.require()?;
    blocking(move || Ok(watch::now(&svc, &vault, args.app.as_deref())?)).await
}

/// The brief prepared this session for a meeting, if there is one -- see
/// `crate::meeting::brief`. Never prepares one: the shell asks this for the
/// card it is about to show, and must not wait on a model to show it. For a
/// repeating meeting, whose occurrences share the key, the one on now or
/// coming next.
///
/// Under the assistant's scope rather than Meetings': a brief is drawn from
/// the person's mail, notes, contacts and tasks, which a token that was given
/// the meeting notes was not given.
async fn meeting_brief(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MeetingBriefRef,
) -> CommandResult<Option<jatayu_core::meeting::brief::MeetingBrief>> {
    let _ = svc.require()?;
    let key = jatayu_core::meeting::brief::key_for(args.calendar_id, &args.uid);
    // Its talking points are read from the tasks as they are now, which is
    // the vault, so on the blocking pool.
    blocking(move || Ok(crate::meeting::brief::cached(&svc, &key))).await
}

/// Prepare a meeting's brief now: an event opened in the calendar, or the
/// assistant asked what a meeting is about. Reads everything a brief is
/// drawn from and asks a model and the web, so it is under the assistant's
/// scope, as [`meeting_brief`] is, and not Meetings'.
async fn prepare_meeting_brief(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: PrepareMeetingBrief,
) -> CommandResult<jatayu_core::meeting::brief::MeetingBrief> {
    crate::meeting::brief::prepare(&svc, args.event_id).await
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "meeting_settings", scope: Meetings, effect: Read,
        args: Nothing, returns: "MeetingSettingsView", signature: &[],
        run: meeting_settings,
    },
    command! {
        name: "save_meeting_settings", scope: Meetings, effect: Write,
        change: Settings / Updated,
        args: SaveMeetingSettings, returns: "MeetingSettingsView",
        signature: &[("settings", "MeetingSettings", true)],
        run: save_meeting_settings,
    },
    command! {
        // Deprecated, for clients from before the speech model: see the
        // function. `set_model_key` with `tier: "speech"` is the real door.
        name: "set_transcriber_key", scope: Meetings, effect: Write,
        change: Settings / Updated,
        args: SetTranscriberKey, returns: "MeetingSettingsView",
        // `Option<String>` accepts the key being left out of the object
        // entirely, not only `null` -- serde does not require an `Option`
        // field's key to be present -- so `required` here has to say `false`
        // to match what `SetTranscriberKey` actually accepts, the same
        // check `tests/surface.rs` runs against every command's struct.
        signature: &[("key", "string | null", false)],
        run: set_transcriber_key,
    },
    command! {
        name: "list_recordings", scope: Meetings, effect: Read,
        args: ListRecordings, returns: "Recording[]",
        signature: &[("query", "RecordingQuery", false)],
        run: list_recordings,
    },
    command! {
        name: "get_recording", scope: Meetings, effect: Read,
        args: RecordingRef, returns: "Recording",
        signature: &[("id", "RecordingId", true)],
        run: get_recording,
    },
    command! {
        name: "active_recording", scope: Meetings, effect: Read,
        args: Nothing, returns: "Recording | null", signature: &[],
        run: active_recording,
    },
    command! {
        name: "delete_recording", scope: Meetings, effect: Destructive,
        change: Recording / Deleted,
        id: |a: &RecordingRef| Some(a.id.to_string()),
        args: RecordingRef, returns: "void",
        signature: &[("id", "RecordingId", true)],
        run: delete_recording,
    },
    command! {
        name: "begin_recording", scope: Meetings, effect: Write,
        // No `id:`: the id is minted inside `spool::begin`, not carried in
        // the arguments -- see `command.rs`'s own doc on why `id`/`ids` can
        // only ever read what a save or a delete's *arguments* already
        // name. `subscribe_calendar` and the rest of this table's own
        // `Created` commands are the same shape.
        change: Recording / Created,
        args: BeginRecording, returns: "Recording",
        signature: &[
            ("eventId", "EventId | null", false),
            ("title", "string | null", false),
            ("templateId", "TemplateId | null", false),
            ("automatic", "boolean", false),
            ("continues", "RecordingId | null", false),
            ("apartFrom", "RecordingId | null", false),
            ("follows", "RecordingId | null", false),
            ("app", "string | null", false),
        ],
        run: begin_recording,
    },
    command! {
        name: "separate_recording", scope: Meetings, effect: Write,
        change: Recording / Updated,
        id: |a: &SeparateRecording| Some(a.id.to_string()),
        args: SeparateRecording, returns: "Recording",
        signature: &[("id", "RecordingId", true), ("title", "string | null", false)],
        run: separate_recording,
    },
    command! {
        name: "append_recording_chunk", scope: Meetings, effect: Write,
        // No `change:`: a chunk landing is not something any list reloads
        // for -- `meetings.svelte.ts` polls the recordings list on its own
        // timer while a call is live, per that module's own doc on why
        // recordings are not yet in `ChangeKind`.
        args: AppendRecordingChunk, returns: "void",
        signature: &[
            ("id", "RecordingId", true),
            ("track", "Track", true),
            ("seq", "number", true),
            ("startMs", "number", true),
            ("pcm", "string", true),
        ],
        run: append_recording_chunk,
    },
    command! {
        name: "finish_recording", scope: Meetings, effect: Write,
        change: Recording / Updated,
        id: |a: &RecordingRef| Some(a.id.to_string()),
        args: RecordingRef, returns: "Recording",
        signature: &[("id", "RecordingId", true)],
        run: finish_recording,
    },
    command! {
        name: "discard_recording", scope: Meetings, effect: Destructive,
        change: Recording / Deleted,
        id: |a: &RecordingRef| Some(a.id.to_string()),
        args: RecordingRef, returns: "void",
        signature: &[("id", "RecordingId", true)],
        run: discard_recording,
    },
    command! {
        name: "retry_recording", scope: Meetings, effect: Write,
        change: Recording / Updated,
        id: |a: &RecordingRef| Some(a.id.to_string()),
        args: RecordingRef, returns: "Recording",
        signature: &[("id", "RecordingId", true)],
        run: retry_recording,
    },
    command! {
        name: "add_recording_note", scope: Meetings, effect: Write,
        change: Recording / Updated,
        id: |a: &AddRecordingNote| Some(a.id.to_string()),
        args: AddRecordingNote, returns: "RecordingNote",
        signature: &[("id", "RecordingId", true), ("text", "string", true)],
        run: add_recording_note,
    },
    command! {
        name: "ask_recording", scope: Meetings, effect: Read,
        args: AskRecording, returns: "RecordingAnswer",
        signature: &[("id", "RecordingId", true), ("question", "string", true)],
        run: ask_recording,
    },
    command! {
        name: "dismiss_meeting_offer", scope: Meetings, effect: Write,
        args: DismissMeetingOffer, returns: "void",
        signature: &[
            ("calendarId", "CalendarId", true),
            ("uid", "string", true),
            ("series", "string | null", false),
            ("never", "boolean", true),
        ],
        run: dismiss_meeting_offer,
    },
    command! {
        name: "meeting_now", scope: Meetings, effect: Read,
        args: MeetingNowArgs, returns: "MeetingNow",
        signature: &[("app", "string | null", false)],
        run: meeting_now,
    },
    command! {
        name: "meeting_brief", scope: Agent, effect: Read,
        args: MeetingBriefRef, returns: "MeetingBrief | null",
        signature: &[("calendarId", "CalendarId", true), ("uid", "string", true)],
        run: meeting_brief,
    },
    command! {
        name: "prepare_meeting_brief", scope: Agent, effect: Read,
        args: PrepareMeetingBrief, returns: "MeetingBrief",
        signature: &[("eventId", "EventId", true)],
        run: prepare_meeting_brief,
    },
    command! {
        name: "get_transcript", scope: Meetings, effect: Read,
        args: GetTranscript, returns: "Transcript | null",
        signature: &[("noteId", "NoteId", true)],
        run: get_transcript,
    },
    command! {
        name: "list_voiceprints", scope: Meetings, effect: Read,
        args: Nothing, returns: "VoiceprintInfo[]", signature: &[],
        run: list_voiceprints,
    },
    command! {
        name: "delete_voiceprint", scope: Meetings, effect: Destructive,
        change: Voiceprint / Deleted,
        id: |a: &VoiceprintRef| Some(a.id.to_string()),
        args: VoiceprintRef, returns: "void",
        signature: &[("id", "VoiceprintId", true)],
        run: delete_voiceprint,
    },
    command! {
        name: "delete_all_voiceprints", scope: Meetings, effect: Destructive,
        change: Voiceprint / Deleted,
        args: Nothing, returns: "void", signature: &[],
        run: delete_all_voiceprints,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::meeting::LocalModel;

    fn openai(model: &str) -> TranscriberConfig {
        TranscriberConfig::OpenAi { model: model.into() }
    }

    // ---- append_recording_chunk's pre-decode size cap ---------------------

    #[test]
    fn max_chunk_pcm_base64_len_matches_the_real_encoder() {
        let max_bytes = spool::MAX_CHUNK_SAMPLES * 2;
        let buf = vec![0u8; max_bytes];
        let encoded = base64::engine::general_purpose::STANDARD.encode(&buf);
        assert_eq!(encoded.len(), max_chunk_pcm_base64_len());
    }

    /// Without the cap this guards, a `pcm` string many times larger than
    /// any real chunk would still be handed to `base64`'s decoder -- an
    /// allocation and a decode `spool::append`'s own (already-decoded)
    /// sample check was always going to throw away -- before this command
    /// ever refuses it. Asserting `codes::TOO_LARGE` (not `codes::INVALID`,
    /// which is what a merely malformed string gets) also pins the specific
    /// error a remote client is meant to branch on.
    #[tokio::test]
    async fn append_recording_chunk_rejects_an_oversized_pcm_before_decoding_it() {
        let svc = Arc::new(Service::new());
        let pcm = "A".repeat(max_chunk_pcm_base64_len() + 4);
        let args = AppendRecordingChunk {
            id: RecordingId::new(),
            track: Track::Mic,
            seq: 0,
            start_ms: 0,
            pcm,
        };

        let err = append_recording_chunk(svc, Ctx::local(), args).await.unwrap_err();

        assert_eq!(err.code, codes::TOO_LARGE);
    }

    fn service() -> (Arc<Service>, tempfile::TempDir, Arc<Vault>) {
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig {
                password: Some("correct horse battery staple".into()),
                kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
                ..Default::default()
            },
        )
        .unwrap();
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        (svc, dir, vault)
    }

    /// The platform's speech model set to `transcriber`, as its card saves it.
    fn choose_speech(vault: &Vault, transcriber: TranscriberConfig) {
        let mut models = vault.model_settings().unwrap();
        models.speech = Some(SpeechConfig::new(transcriber));
        vault.save_model_settings(&models).unwrap();
    }

    /// Meeting notes on, over an OpenAI speech model with no key -- the
    /// state a removed key leaves behind -- saved straight into the vault,
    /// past the command's own check.
    fn on_but_broken() -> (Arc<Service>, tempfile::TempDir, MeetingSettings) {
        let (svc, dir, vault) = service();
        choose_speech(&vault, openai("gpt-4o-transcribe"));
        let settings = MeetingSettings { enabled: true, ..Default::default() };
        vault.save_meeting_settings(&settings).unwrap();
        (svc, dir, settings)
    }

    /// "Don't ask when the mic turns on" saves the whole settings back with
    /// one switch changed, and is offered exactly when the speech model is
    /// broken. Refusing every save while it is broken refused that too.
    #[tokio::test]
    async fn a_save_that_leaves_the_switch_alone_goes_through_while_speech_is_broken() {
        let (svc, _dir, settings) = on_but_broken();
        let quieter = MeetingSettings { mic_offer: false, ..settings.clone() };
        let saved = save_meeting_settings(
            svc.clone(),
            Ctx::local(),
            SaveMeetingSettings { settings: quieter },
        )
        .await
        .unwrap();
        assert!(!saved.settings.mic_offer);
        assert!(!saved.usable);
        assert!(saved.problem.as_deref().unwrap_or_default().contains("Settings → Models"));

        // Turning them on from off, over the same broken model, is refused
        // -- and says where it is fixed, which is no longer this pane.
        let off = MeetingSettings { enabled: false, ..settings.clone() };
        svc.require().unwrap().save_meeting_settings(&off).unwrap();
        let err = save_meeting_settings(svc, Ctx::local(), SaveMeetingSettings { settings })
            .await
            .unwrap_err();
        assert!(err.message.contains("cannot turn meeting notes on"), "{}", err.message);
        assert!(err.message.contains("Settings → Models"), "{}", err.message);
    }

    #[tokio::test]
    async fn with_no_speech_model_meeting_notes_cannot_be_turned_on() {
        let (svc, _dir, _vault) = service();
        let on = MeetingSettings { enabled: true, ..Default::default() };
        let err = save_meeting_settings(svc, Ctx::local(), SaveMeetingSettings { settings: on })
            .await
            .unwrap_err();
        assert!(err.message.contains("choose a speech model"), "{}", err.message);
    }

    /// What `use_assistant_key` did by hand, with nothing to switch: OpenAI
    /// speech and an OpenAI language model are at one endpoint, so a key
    /// stored on the Medium card is the speech model's too.
    #[test]
    fn an_openai_key_set_for_a_language_model_serves_speech_too() {
        let (_svc, _dir, vault) = service();
        choose_speech(&vault, openai("gpt-4o-transcribe"));
        assert!(!view(&vault, vault.meeting_settings().unwrap()).unwrap().has_key);

        vault.set_model_key(jatayu_core::llm::ModelTier::Medium, "sk-openai").unwrap();
        let shown = view(&vault, vault.meeting_settings().unwrap()).unwrap();
        assert!(shown.has_key);
        assert!(shown.remote);
        assert_eq!(shown.speech.unwrap().transcriber, openai("gpt-4o-transcribe"));
        assert_eq!(vault.speech_access().unwrap().key.as_deref(), Some("sk-openai"));
    }

    /// The deprecated command files its key where the speech model's card
    /// would, asks for the assistant's scope to do it, and has nowhere to
    /// put one before a speech model is chosen.
    #[tokio::test]
    async fn set_transcriber_key_files_the_key_under_the_speech_models_endpoint() {
        let (svc, _dir, vault) = service();
        let key = |k: Option<&str>| SetTranscriberKey { key: k.map(str::to_string) };

        let err = set_transcriber_key(svc.clone(), Ctx::local(), key(Some("sk-x"))).await;
        assert!(err.is_err(), "no speech model, so no endpoint to file it under");

        choose_speech(&vault, TranscriberConfig::Google { model: "gemini-2.5-flash".into() });
        let meetings_only = Ctx { scopes: vec![Scope::Meetings], ..Ctx::local() };
        let err =
            set_transcriber_key(svc.clone(), meetings_only, key(Some("g-key"))).await.unwrap_err();
        assert_eq!(err.code, codes::FORBIDDEN);

        let shown =
            set_transcriber_key(svc.clone(), Ctx::local(), key(Some(" g-key "))).await.unwrap();
        assert!(shown.has_key);
        assert_eq!(vault.speech_access().unwrap().key.as_deref(), Some("g-key"));
        assert!(
            vault
                .model_settings_and_keyed()
                .unwrap()
                .1
                .contains(&jatayu_core::speech::GOOGLE_ENDPOINT.to_string())
        );

        let shown = set_transcriber_key(svc, Ctx::local(), key(None)).await.unwrap();
        assert!(!shown.has_key);
        assert!(vault.speech_access().is_err(), "Google needs its key");
    }

    #[test]
    fn a_speech_model_is_not_usable_until_it_has_a_key() {
        let t = openai("gpt-4o-transcribe-diarize");
        let err = usable(&t, false, false, true).unwrap_err();
        assert!(err.contains("key") && err.contains("Settings → Models"), "{err}");
        assert!(usable(&t, true, false, true).is_ok());
    }

    #[test]
    fn a_remote_backend_also_needs_the_speech_kit() {
        let t = openai("gpt-4o-transcribe-diarize");
        let err = usable(&t, true, false, false).unwrap_err();
        assert!(err.contains("speech kit"), "{err}");
        assert!(usable(&t, true, false, true).is_ok());
    }

    #[test]
    fn local_needs_the_recogniser_and_the_speech_kit_and_the_feature() {
        let t = TranscriberConfig::Local { model: LocalModel::ParakeetV3 };
        assert!(usable(&t, false, false, false).is_err());
        assert!(usable(&t, false, true, false).is_err(), "still no speech kit");
        // Whether this is `Ok` from here depends on whether the `speech`
        // feature is compiled in -- see `usable`'s own `cfg!` check -- so
        // the strongest claim a feature-independent test can make is that
        // the two installation checks above are each necessary.
    }

    #[test]
    fn a_compatible_server_needs_a_url_and_a_model_before_anything_else() {
        let t =
            TranscriberConfig::Compatible { base_url: String::new(), model: "whisper-1".into() };
        assert!(usable(&t, true, false, true).is_err());
        let t = TranscriberConfig::Compatible {
            base_url: "http://localhost:8080".into(),
            model: String::new(),
        };
        assert!(usable(&t, true, false, true).is_err());
    }

    /// A choice carried over from meeting notes was written without the
    /// models' rules, and one of them -- no key over plain http to another
    /// machine -- is new to speech. It says so rather than sending the key.
    #[test]
    fn a_carried_choice_the_models_would_refuse_says_why() {
        let t = TranscriberConfig::Compatible {
            base_url: "http://transcribe.example.com".into(),
            model: "whisper-1".into(),
        };
        let err = usable(&t, true, false, true).unwrap_err();
        assert!(err.contains("unencrypted") && err.contains("Settings → Models"), "{err}");
    }

    #[test]
    fn a_loopback_compatible_server_needs_no_key_and_no_speech_kit() {
        let t = TranscriberConfig::Compatible {
            base_url: "http://127.0.0.1:8080".into(),
            model: "whisper-1".into(),
        };
        assert!(usable(&t, false, false, false).is_ok());
    }

    #[test]
    fn a_non_loopback_compatible_server_needs_both() {
        let t = TranscriberConfig::Compatible {
            base_url: "https://transcribe.example.com".into(),
            model: "whisper-1".into(),
        };
        assert!(usable(&t, false, false, true).is_err(), "no key");
        assert!(usable(&t, true, false, false).is_err(), "no speech kit");
        assert!(usable(&t, true, false, true).is_ok());
    }

    #[test]
    fn google_needs_only_its_own_key_and_the_speech_kit() {
        let t = TranscriberConfig::Google { model: "gemini-2.5-flash".into() };
        assert!(usable(&t, false, false, true).is_err());
        assert!(usable(&t, true, false, false).is_err());
        assert!(usable(&t, true, false, true).is_ok());
    }
}
