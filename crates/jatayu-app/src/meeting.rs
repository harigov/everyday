//! The three commands the interface calls to record a meeting, and the
//! hooks later wiring uses to start or watch one without a press.
//!
//! Everything about *how* a call is heard is `capture.rs`; this is the
//! Tauri-facing glue around it, in the shape `commands.rs` uses for
//! everything else: a small function per verb, `State<'_, AppState>` for
//! what this process holds, and `crate::remote::Session::call` for the one
//! service command (`begin_recording`) this module makes directly. Every
//! chunk after that goes through `capture::RecordingSink`, over the same
//! `Session`, so a recording made against a remote vault sends its audio
//! exactly the way this module sends `begin_recording` itself.

use std::sync::{Arc, Mutex};

use base64::Engine;
use jatayu_core::id::{EventId, RecordingId, TemplateId};
use jatayu_core::meeting::Recording;
use jatayu_service::Ctx;
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::events::EventSink;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, State};

use crate::capture::{
    self, CaptureHandle, CaptureSlot, CaptureStatus, RecordingHandle, RecordingSink,
};
use crate::remote::Session;
use crate::state::{AppState, SessionHandle};
use crate::tray::Tray;

/// Begin recording, on the service and then the microphone. `eventId` ties
/// the recording to a calendar event (auto-stop watches its end);
/// `templateId` picks a note shape, defaulting the way
/// `MeetingSettings::template` does. Refuses if a recording is already
/// running, or starting -- one microphone, one call at a time.
///
/// The refusal itself happens inside [`begin_headless`], which reserves the
/// slot with [`CaptureSlot::Starting`] *before* the `begin_recording` await
/// -- see that function's own doc for why a check made here instead, with
/// nothing reserved until the await returns, would let two starts pressed
/// together both pass it.
///
/// `continues` names an earlier recording of the same meeting that this one
/// carries on -- the person left the call and is back -- so the two end up as
/// one note.
///
/// The record is written as the window that asked -- see
/// `windows::ctx_for` -- so a recording started in a window of one app reaches
/// the main window's list, and is not reloaded by the window that started it.
#[tauri::command]
pub async fn meeting_start(
    app: AppHandle,
    webview: tauri::Webview,
    event_id: Option<EventId>,
    title: Option<String>,
    template_id: Option<TemplateId>,
    continues: Option<RecordingId>,
) -> CommandResult<Recording> {
    let ctx = crate::windows::ctx_for(webview.label());
    begin(app, ctx, event_id, title, template_id, false, continues.into()).await
}

/// What a recording begun now does with an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Carry {
    /// As the service reckons it: a recording of a calendar meeting carries
    /// on one of the same meeting that ended moments ago.
    #[default]
    Auto,
    /// Carries on this one: the person left the call and is back, or stopped
    /// by mistake and resumed.
    On(RecordingId),
    /// A new note in place of this one, carrying nothing on and not of its
    /// meeting (`Recording::apart_from`): the person said this is another
    /// meeting.
    Apart(RecordingId),
    /// Took over from this one's call, and may or may not be the same
    /// conversation (`Recording::follows`): nothing is carried on now, and
    /// the pipeline decides once the words are in.
    After(RecordingId),
}

impl Carry {
    fn continues(self) -> Option<RecordingId> {
        match self {
            Carry::On(id) => Some(id),
            _ => None,
        }
    }

    fn apart_from(self) -> Option<RecordingId> {
        match self {
            Carry::Apart(id) => Some(id),
            _ => None,
        }
    }

    fn follows(self) -> Option<RecordingId> {
        match self {
            Carry::After(id) => Some(id),
            _ => None,
        }
    }
}

impl From<Option<RecordingId>> for Carry {
    fn from(continues: Option<RecordingId>) -> Self {
        continues.map_or(Carry::Auto, Carry::On)
    }
}

/// Same as [`meeting_start`], but for a call detected on a calendar the
/// person has set to "Always" -- see `docs/plans/meeting-notes.md`'s
/// "'Always' mode". Not a command: nothing in the interface asks for this
/// by name; [`crate::offers`] calls it directly when an offer says
/// `automatic`. Failures are logged rather than surfaced, the
/// way a routine's are: there is no dialog to put them in, and a call that
/// could not be recorded automatically is still a call the person can
/// record by hand from the notes app.
///
/// The `state_already_recording` peek below is only ever a cheap early
/// exit -- skip spawning a task, and the `begin_recording` round trip it
/// would make, when the slot is obviously taken already. It is not what
/// keeps two starts from racing; [`begin_headless`]'s own reservation is.
pub fn start_automatic(app: AppHandle, event_id: EventId) {
    tauri::async_runtime::spawn(async move {
        if state_already_recording(&app) {
            return;
        }
        if let Err(e) =
            begin(app, Ctx::local(), Some(event_id), None, None, true, Carry::Auto).await
        {
            tracing::warn!(error = %e, "automatic recording could not start");
        }
    });
}

/// Whether a recording is running, or starting -- the slot is taken.
pub(crate) fn state_already_recording(app: &AppHandle) -> bool {
    app.state::<AppState>().capture().lock().unwrap().is_some()
}

/// `ctx` is who the record is written as: the window that pressed Start, or
/// the process itself for a start nobody pressed.
pub(crate) async fn begin(
    app: AppHandle,
    ctx: Ctx,
    event_id: Option<EventId>,
    title: Option<String>,
    template_id: Option<TemplateId>,
    automatic: bool,
    carry: Carry,
) -> CommandResult<Recording> {
    // One microphone, one listener: `begin_headless_as` refuses while the
    // assistant is being talked to or something is being dictated.
    let state = app.state::<AppState>();
    let recording = begin_headless_as(
        ctx,
        state.session(),
        state.sink(),
        state.capture(),
        event_id,
        title,
        template_id,
        automatic,
        carry,
        Some(app.clone()),
    )
    .await?;
    // Anything being read aloud would be recorded with the meeting, from the
    // speakers and from the system's audio both.
    crate::listen::stop_listening(&state);
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.set_recording(&app, Some(&recording.title));
    }
    // After the tray: this settles the offers that are now moot, and that
    // rebuilds the tray again without their "Take notes" item.
    crate::offers::on_recording_started(&app, &recording, event_id);
    Ok(recording)
}

/// The window-free core of [`begin`]: on the service and then the
/// microphone, exactly the same two steps and the same order, but taking
/// everything `begin` would otherwise read off an `AppHandle`'s `AppState`
/// as plain arguments instead -- a `SessionHandle` rather than a window to
/// fetch one from, `capture_slot` rather than `AppState::capture()`, and
/// `app` only for [`capture::start`]'s own optional status emission (see
/// its doc), never for a tray update, which is `begin`'s alone to do once
/// this returns `Ok`.
///
/// This is what makes an E2E harness with no Tauri window able to start a
/// recording through the identical path `meeting_start` and
/// `start_automatic` do: both ultimately call this, `begin` for the
/// former and, by way of `begin` itself, for the latter too.
///
/// # The slot is reserved before the first await, not after
///
/// The "already recording" refusal and the write that actually claims the
/// slot used to be two different moments: `meeting_start` checked
/// `capture_slot.lock().unwrap().is_some()` before calling this function at
/// all, and nothing wrote to the slot until [`capture::start`] returned --
/// on the far side of the `begin_recording` await below, a real network (or
/// at least IPC) round trip. Two starts pressed together (a person
/// double-clicking "Take notes", or a press racing an "Always" calendar's
/// own automatic start) could both read the slot as empty before either had
/// written to it, both go on to call `begin_recording` and open the
/// microphone, and whichever finished last would overwrite the slot, silently
/// dropping the first `CaptureHandle` -- and, before that handle grew a
/// `Drop` impl of its own (see `capture.rs`), leaking its capture thread
/// forever, still recording to a row nothing would ever call `finish` on.
///
/// The fix is to reserve the slot -- write [`CaptureSlot::Starting`] into
/// it -- *before* the `begin_recording` await, atomically with the
/// "already recording" check, both under the same lock acquisition below.
/// A second start racing this one now sees `Starting` rather than an empty
/// slot and is refused immediately, not after its own round trip. Every
/// path out of this function after that reservation -- success, a failed
/// `begin_recording`, a failed `capture::start` -- clears or replaces it in
/// [`finish_reservation`], so a refusal is never permanent.
///
/// # A slot can also go stale on its own
///
/// A recording does not only ever end because somebody presses "Stop": an
/// auto-stop past the event's end, a microphone that dies and cannot be
/// reopened, or a sink erroring out all end the capture thread from inside
/// itself. Production clears the slot for that case too -- see
/// `capture.rs`'s `clear_stale_slot`, run from the capture thread's own
/// exit once `app` is `Some` -- but that push has nowhere to land for a
/// window-free caller, and even with a window there is a gap between the
/// thread exiting and that cleanup running. [`reclaim_if_ended`] below is
/// the backstop that makes this check self-healing regardless: a slot
/// found holding a [`CaptureHandle`] whose thread has already finished is
/// reclaimed on the spot, exactly as if it had been empty all along.
#[allow(clippy::too_many_arguments)]
pub async fn begin_headless(
    session: SessionHandle,
    events: Option<Arc<dyn EventSink>>,
    capture_slot: &Mutex<Option<CaptureSlot>>,
    event_id: Option<EventId>,
    title: Option<String>,
    template_id: Option<TemplateId>,
    automatic: bool,
    continues: Option<RecordingId>,
    app: Option<AppHandle>,
) -> CommandResult<Recording> {
    let ctx = Ctx::local();
    begin_headless_as(
        ctx,
        session,
        events,
        capture_slot,
        event_id,
        title,
        template_id,
        automatic,
        continues.into(),
        app,
    )
    .await
}

/// [`begin_headless`], with the record written as `ctx` -- see [`begin`].
#[allow(clippy::too_many_arguments)]
pub(crate) async fn begin_headless_as(
    ctx: Ctx,
    session: SessionHandle,
    events: Option<Arc<dyn EventSink>>,
    capture_slot: &Mutex<Option<CaptureSlot>>,
    event_id: Option<EventId>,
    title: Option<String>,
    template_id: Option<TemplateId>,
    automatic: bool,
    carry: Carry,
    app: Option<AppHandle>,
) -> CommandResult<Recording> {
    {
        let mut slot = capture_slot.lock().unwrap();
        reclaim_if_ended(&mut slot);
        if slot.is_some() {
            return Err(CommandError::new("already_running", "a recording is already in progress"));
        }
        // One microphone, one listener: see `crate::voice`. Checked under the
        // capture lock, in the order `voice` and `dictation` take theirs
        // (capture, voice, dictation), so a conversation or a dictation that
        // starts at the same moment either sees this recording or is seen.
        if let Some(app) = app.as_ref() {
            let state = app.state::<AppState>();
            if state.voice().lock().unwrap().is_some() {
                return Err(CommandError::new(
                    "conflict",
                    "Stop talking to the assistant before recording a meeting.",
                ));
            }
            if state.dictation().lock().unwrap().is_some() {
                return Err(CommandError::new(
                    "conflict",
                    "Finish dictating before recording a meeting.",
                ));
            }
        }
        *slot = Some(CaptureSlot::Starting);
    }

    let result = try_begin(
        ctx,
        session,
        events,
        event_id,
        title,
        template_id,
        automatic,
        carry,
        app.clone(),
    )
    .await;
    let result = finish_reservation(capture_slot, result);
    // The recording card on the panel, wherever there is a panel to put it
    // on: every start that has a window comes through here, a press, the
    // countdown and "Always" alike.
    if let (Ok(recording), Some(app)) = (&result, app.as_ref()) {
        crate::recordcard::on_started(app, recording);
    }
    result
}

/// Everything [`begin_headless`] does *after* reserving the slot: the
/// `begin_recording` call, then [`capture::start`]. Split out so the
/// reservation and its release -- [`finish_reservation`] -- are the only
/// things touching `capture_slot` directly, and every early return in here
/// (a failed service call, a failed `capture::start`) is just an ordinary
/// `?`/`Err` rather than something that also has to remember to clear a
/// lock.
#[allow(clippy::too_many_arguments)]
async fn try_begin(
    ctx: Ctx,
    session: SessionHandle,
    events: Option<Arc<dyn EventSink>>,
    event_id: Option<EventId>,
    title: Option<String>,
    template_id: Option<TemplateId>,
    automatic: bool,
    carry: Carry,
    app: Option<AppHandle>,
) -> CommandResult<(Recording, CaptureHandle)> {
    let call_session = session.as_session();

    let value = call_session
        .call(
            ctx,
            "begin_recording",
            json!({
                "eventId": event_id,
                "title": title,
                "templateId": template_id,
                "automatic": automatic,
                "continues": carry.continues(),
                "apartFrom": carry.apart_from(),
                "follows": carry.follows(),
                // Whose call this is taken on, so the service can tell a
                // Slack huddle from the Zoom meeting beside it.
                "app": app.as_ref().and_then(crate::offers::call_app_now),
            }),
        )
        .await?;
    let recording: Recording = serde_json::from_value(value).map_err(|e| {
        CommandError::new("invalid", format!("begin_recording answered oddly: {e}"))
    })?;

    let auto_stop_quiet =
        if read_auto_stop(&call_session).await { Some(capture::AUTO_STOP_QUIET) } else { None };
    let sink_session = session.as_session();
    let call: Box<capture::CommandCaller> = Box::new(move |name, args| {
        tauri::async_runtime::block_on(sink_session.call(Ctx::local(), name, args))
    });
    let sink = Box::new(RecordingSink::new(recording.id, call));

    let handle = RecordingHandle {
        id: recording.id,
        title: recording.title.clone(),
        automatic,
        template_id: Some(recording.template_id),
        event_end: recording.event.as_ref().map(|e| e.end),
    };

    match capture::start(handle, sink, events, app, auto_stop_quiet) {
        Ok(capture_handle) => Ok((recording, capture_handle)),
        Err(e) => {
            // The record exists on the service but the microphone never
            // opened -- a machine with no input device at all, the one
            // failure worth checking for before spawning anything. Leaving
            // a `Recording` stuck at `Stage::Recording` with no audio ever
            // coming would be a row recovery has to find and explain;
            // discarding it here means the error the person sees is the
            // only trace it left.
            let _ = call_session
                .call(Ctx::local(), "discard_recording", json!({ "id": recording.id }))
                .await;
            Err(e.into())
        }
    }
}

/// If `slot` holds a [`CaptureSlot::Recording`] whose capture thread has
/// already ended on its own (see `capture.rs`'s
/// `CaptureHandle::ended_on_its_own`), take it out and reap its thread --
/// leaving `slot` empty, as if nothing had ever been recording. A slot that
/// is `Starting`, empty already, or genuinely still recording is left
/// untouched. See [`begin_headless`]'s own doc, "A slot can also go stale
/// on its own", for why this check exists at all.
pub(crate) fn reclaim_if_ended(slot: &mut Option<CaptureSlot>) {
    if matches!(slot, Some(CaptureSlot::Recording(h)) if h.ended_on_its_own())
        && let Some(CaptureSlot::Recording(handle)) = slot.take()
    {
        handle.reclaim();
    }
}

/// Release [`begin_headless`]'s reservation: on success, replace
/// `Starting` with the real [`CaptureSlot::Recording`]; on failure, clear
/// the slot back to empty so the refusal a racing start saw was only ever
/// "someone else is starting right now", never permanent.
fn finish_reservation(
    capture_slot: &Mutex<Option<CaptureSlot>>,
    result: CommandResult<(Recording, CaptureHandle)>,
) -> CommandResult<Recording> {
    match result {
        Ok((recording, capture_handle)) => {
            *capture_slot.lock().unwrap() = Some(CaptureSlot::Recording(capture_handle));
            Ok(recording)
        }
        Err(e) => {
            *capture_slot.lock().unwrap() = None;
            Err(e)
        }
    }
}

/// `MeetingSettings::auto_stop`, by way of a service command the shell does
/// not otherwise know about. Defaults to on -- [`jatayu_core::meeting::MeetingSettings::default`]'s
/// own default -- if the command fails or does not exist yet; the shell
/// only reads this once, at the start of a recording, so an outage here
/// costs one recording's auto-stop rather than turning the setting off
/// silently for good.
pub(crate) async fn read_auto_stop(session: &Session) -> bool {
    match session.call(Ctx::local(), "meeting_settings", json!({})).await {
        Ok(value) => value
            .get("settings")
            .and_then(|s| s.get("autoStop"))
            .and_then(Value::as_bool)
            .unwrap_or(true),
        Err(_) => true,
    }
}

/// Stop recording. `discard` throws the audio and the record away instead
/// of finishing the note pipeline -- the notes app's "discard this
/// recording" action, not the ordinary "stop and write the note" one.
#[tauri::command]
pub async fn meeting_stop(app: AppHandle, discard: bool) -> CommandResult<()> {
    stop(&app, discard).await
}

/// The tray's "Stop recording" item. Not a command -- see `tray.rs`'s
/// `on_menu_event`, which calls this directly the way it does `QUIT_ID` --
/// but the same stop underneath, always without discarding: a tray click is
/// "I'm done", never "throw this away".
pub fn stop_from_tray(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = stop(&app, false).await {
            tracing::warn!(error = %e, "could not stop recording from the tray");
        }
    });
}

pub(crate) async fn stop(app: &AppHandle, discard: bool) -> CommandResult<()> {
    stop_because(app, discard, crate::offers::StopCause::Manual).await
}

/// [`stop`], saying why, so [`crate::offers`] can tell a call that ended (a
/// rejoin carries on its note without asking) from a person's own stop (a
/// rejoin asks).
pub(crate) async fn stop_because(
    app: &AppHandle,
    discard: bool,
    cause: crate::offers::StopCause,
) -> CommandResult<()> {
    let state = app.state::<AppState>();
    // A slot still `CaptureSlot::Starting` (a start's `begin_recording`
    // round trip has not returned yet) has no `CaptureHandle` to stop --
    // leave the reservation alone rather than clearing it, so the start
    // still in flight lands normally instead of racing a fresh start in
    // underneath it. This window is one IPC round trip long; a stop
    // pressed inside it is rare enough that "the start finishes, then this
    // stop is simply a no-op" costs nothing a person would notice.
    let handle = {
        let mut slot = state.capture().lock().unwrap();
        if matches!(*slot, Some(CaptureSlot::Recording(_))) { slot.take() } else { None }
    }
    .and_then(|slot| match slot {
        CaptureSlot::Recording(handle) => Some(handle),
        CaptureSlot::Starting => None,
    });
    let Some(handle) = handle else { return Ok(()) };
    crate::offers::on_recording_stopped(
        app,
        if discard { crate::offers::StopCause::Manual } else { cause },
    );
    crate::recordcard::on_stopped(app, (!discard).then_some(cause));
    if let Some(tray) = app.try_state::<Tray>() {
        let _ = tray.set_recording(app, None);
    }
    // Joins the capture thread, which runs the sink's `finish`/`discard` to
    // completion -- disk and, for a remote vault, network, so this belongs
    // off the async runtime the way every other command that touches the
    // vault does.
    let recording_id = handle.recording_id;
    jatayu_service::service::blocking(move || {
        handle.stop(discard);
        Ok(())
    })
    .await?;
    // Only now can it be carried on: until its capture has finished, a
    // recording begun to resume it would find it still being made.
    if !discard {
        crate::recordcard::on_finished(app, recording_id).await;
    }
    Ok(())
}

/// What the notes app polls, and what `meeting-status` repeats every
/// quarter second while a recording runs. `None` means nothing is being
/// recorded right now.
#[tauri::command]
pub async fn meeting_status(state: State<'_, AppState>) -> CommandResult<Option<CaptureStatus>> {
    Ok(state
        .capture()
        .lock()
        .unwrap()
        .as_ref()
        .and_then(CaptureSlot::handle)
        .and_then(|h| h.status()))
}

/// Record the microphone for `seconds` and turn it into a voiceprint.
///
/// Native, like the three commands above: the webview has no microphone
/// permission. `capture::record_mic_only` is the mic-only half of the same
/// capture engine `meeting_start` uses -- no system track, so whoever else
/// is on a call at the time is not folded into the sample -- and this
/// command is the whole of the glue between that and `enrol_voice`, the
/// service command the pipeline agent's work adds. If that command does not
/// exist yet in this build, its rejection is returned exactly as the
/// service raised it; `meetings.svelte.ts`'s `enrolVoice` already turns
/// *any* failure of this Tauri command into one plain sentence for the
/// person, so there is nothing this needs to do to soften it.
#[tauri::command]
pub async fn voice_enrol(
    app: AppHandle,
    state: State<'_, AppState>,
    seconds: u32,
) -> CommandResult<jatayu_service::domains::meetings::VoiceprintInfo> {
    let session = state.session().as_session();
    let pcm = jatayu_service::service::blocking(move || {
        capture::record_mic_only(seconds).map_err(CommandError::from)
    })
    .await?;

    let mut bytes = Vec::with_capacity(pcm.len() * 2);
    for s in pcm {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    let pcm_b64 = base64::engine::general_purpose::STANDARD.encode(bytes);

    let value = session.call(Ctx::local(), "enrol_voice", json!({ "pcm": pcm_b64 })).await?;
    // The wake word's microphone checks against the voice, and isolates it,
    // as it was when it opened: open it again with the new recording.
    crate::wake::relisten(&app);
    serde_json::from_value(value)
        .map_err(|e| CommandError::new("invalid", format!("enrol_voice answered oddly: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::RecordingId;

    // ---- the reservation race -------------------------------------------

    /// A local service and vault, meeting notes left off -- the same
    /// pattern `jatayu-service`'s own `spool.rs` tests use, and for the
    /// same reason (see that module's own `env` doc): `begin_recording`
    /// against this vault refuses for a plain, predictable reason ("turned
    /// off") without needing a real transcriber on disk. That refusal is
    /// not what this test is about; it only needs `begin_recording` to be a
    /// real service call worth racing two starts against.
    fn local_session() -> (SessionHandle, tempfile::TempDir) {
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
        let service = Arc::new(jatayu_service::Service::new());
        service.set(vault);
        (SessionHandle::Local(service), dir)
    }

    /// The regression this whole finding is about: two starts pressed
    /// together must not both pass the "already recording" check. Before
    /// `begin_headless` reserved its slot ahead of the `begin_recording`
    /// await, both of these could observe an empty `capture_slot` and both
    /// go on to call `begin_recording` -- see this function's own doc.
    /// `tokio::join!` polls both futures on the same task, so each runs its
    /// synchronous prefix (the reservation) before either can be pre-empted
    /// by real parallelism; that is enough to prove the property, because
    /// the guarantee comes from the `Mutex` never being released between
    /// the check and the write, not from timing.
    #[tokio::test]
    async fn two_starts_pressed_together_only_let_one_through() {
        let (session, _dir) = local_session();
        let capture: Mutex<Option<CaptureSlot>> = Mutex::new(None);

        let (a, b) = tokio::join!(
            begin_headless(session.clone(), None, &capture, None, None, None, false, None, None),
            begin_headless(session.clone(), None, &capture, None, None, None, false, None, None),
        );

        let codes: Vec<String> =
            [&a, &b].into_iter().map(|r| r.as_ref().unwrap_err().code.clone()).collect();
        assert_eq!(
            codes.iter().filter(|c| c.as_str() == "already_running").count(),
            1,
            "exactly one of two simultaneous starts must be refused as already running; got {codes:?}"
        );
        // The one that was not refused for racing still refuses -- this
        // vault has meeting notes turned off -- but for a different
        // reason, proving it genuinely reached `begin_recording` rather
        // than being refused twice for the same thing.
        assert!(
            codes.iter().any(|c| c.as_str() != "already_running"),
            "the start that reserved the slot should fail for the vault's own reason, not \
             the race guard; got {codes:?}"
        );

        // Nothing is left reserved: both branches clear the slot on
        // failure (`finish_reservation`), so a third start is never
        // blocked by this race's own bookkeeping.
        assert!(capture.lock().unwrap().is_none());
    }

    // ---- a capture that ends on its own -----------------------------------

    /// A finished thread wrapped as a `CaptureHandle`, standing in for a
    /// capture that ended on its own -- auto-stop past the event's end, a
    /// dead microphone, a sink error -- rather than through an explicit
    /// `meeting_stop`. `capture::CaptureHandle::test_from_thread` is the
    /// test hook this needs: building a real `CaptureHandle` any other way
    /// means opening a real audio device, which a capture thread ending on
    /// its own has nothing to do with.
    fn ended_capture_handle(recording_id: RecordingId) -> CaptureHandle {
        let join = std::thread::spawn(|| {});
        // `spawn` only guarantees the thread will run eventually, not that
        // it already has by the time this returns; wait for it to actually
        // finish so `ended_on_its_own` is true the moment the slot is next
        // locked, the way a real capture thread's exit already would be.
        while !join.is_finished() {
            std::thread::yield_now();
        }
        CaptureHandle::test_from_thread(recording_id, join)
    }

    /// The regression this finding is about: a recording that stopped
    /// itself -- the capture thread already gone -- must not leave the slot
    /// looking like a recording still in progress. Before `begin_headless`
    /// checked `ended_on_its_own`, a slot in this state refused every later
    /// start as "already in progress" forever, since nothing but a press of
    /// "Stop" (which this recording never got, because it stopped itself)
    /// ever cleared it.
    #[tokio::test]
    async fn a_slot_whose_capture_thread_already_ended_is_treated_as_free() {
        let (session, _dir) = local_session();
        let recording_id = RecordingId::new();
        let capture: Mutex<Option<CaptureSlot>> =
            Mutex::new(Some(CaptureSlot::Recording(ended_capture_handle(recording_id))));

        let result =
            begin_headless(session, None, &capture, None, None, None, false, None, None).await;

        // Refused, but for the vault's own reason (meeting notes turned
        // off) -- proving `begin_headless` reclaimed the stale slot and
        // genuinely went on to call `begin_recording`, rather than bouncing
        // off a slot that still looked occupied.
        let err = result.unwrap_err();
        assert_ne!(
            err.code, "already_running",
            "a slot whose capture thread already finished must not block a fresh start; got \
             {err:?}"
        );
    }

    /// The other half of the same fix: once reclaimed, the slot is truly
    /// empty rather than left holding the finished handle for a caller
    /// that only checked `is_some()` to still trip over.
    #[test]
    fn reclaiming_a_stale_slot_leaves_it_empty() {
        let mut slot = Some(CaptureSlot::Recording(ended_capture_handle(RecordingId::new())));
        reclaim_if_ended(&mut slot);
        assert!(slot.is_none());
    }

    /// A slot that is genuinely still recording -- its thread has not
    /// finished -- must be left alone: `reclaim_if_ended` is a backstop for
    /// staleness, not a way to interrupt a live capture.
    #[test]
    fn a_still_running_capture_is_not_reclaimed() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let join = std::thread::spawn(move || {
            // Blocks until the test drops `tx`, standing in for a capture
            // thread that has not exited yet.
            let _ = rx.recv();
        });
        let mut slot =
            Some(CaptureSlot::Recording(CaptureHandle::test_from_thread(RecordingId::new(), join)));
        reclaim_if_ended(&mut slot);
        assert!(slot.is_some(), "a still-running capture must not be reclaimed");

        // Let the parked thread finish so the test does not leak it.
        drop(tx);
        if let Some(CaptureSlot::Recording(handle)) = slot.take() {
            handle.reclaim();
        }
    }
}
