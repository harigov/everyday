//! A meeting being recorded, on the panel: how long, how loud, a box for your
//! own notes, and questions about what has been said so far.
//!
//! # What the card is for
//!
//! Somebody taking notes of a call is looking at the call. The card in the
//! corner says that the recording is running and for how long (a clock the
//! page counts itself), shows the microphone's level, and has one box with two
//! uses: a line to write down -- "Budget is $40k", the thing they want in the
//! notes whatever the transcript makes of it -- and a question about the
//! meeting so far ("what did Petra say the date was?"), answered from what has
//! been transcribed. The last few lines written and the last two questions are
//! on the card, so a person can see their note went in and read the answer.
//! "Stop and write notes" stops it as the tray does. Mute silences this
//! computer's microphone, which is what the meeting hears, and leaves the
//! call's own audio -- the loopback -- recording. A mute this card turned on
//! is turned off again when the recording ends, so the microphone is not
//! left silent for whatever comes next.
//!
//! The card is kept small while nobody types in it -- it sits over the call
//! for the whole of it: the title, the meter and the clock in its head, and
//! along its foot "Note" and "Ask" beside Mute and the stop button. The box opens
//! only when one of those is pressed (`Input::tucked`), and the notes and
//! answers that follow are what make it taller. Its close button puts the
//! card away and leaves the recording running; the tray still stops it.
//!
//! # Another meeting, and a stop by mistake
//!
//! The shell guesses which meeting a call is, and guesses wrong when
//! somebody leaves one meeting early and joins the next: the call looks like
//! a rejoin, and is carried on into the first meeting's note. So the card
//! says when it carries on an earlier note, with "Separate note", which makes
//! the recording a note of its own while it goes on
//! (`offers::separate`); and any other recording has "New note", which
//! stops it and begins another at once (`offers::new_note`). A recording
//! stopped by hand leaves a card behind for two minutes, "Notes stopped",
//! whose Resume carries the same note on.
//!
//! # Where things are kept
//!
//! Notes are the service's (`add_recording_note`, kept on the recording and
//! carried into the note it becomes); this module keeps only what the card is
//! drawn from ([`Live`]), in a static rather than Tauri state since nothing but
//! this module reads it. A note is drawn the moment it is written and the
//! service is told after, so a slow remote vault does not make the box feel
//! stuck; if the service refuses it, it comes off the card and the box says
//! why (the page puts the text back). A question waits for its answer, with
//! the box busy and an empty assistant turn showing that it is coming.
//!
//! # Hooks
//!
//! [`on_started`] from `meeting::begin_headless_as` once a recording is
//! running, [`on_status`] from the capture thread's status (four times a
//! second: the level goes to the meter on its own, and the card is drawn again
//! only when something on it changes), [`on_stopped`] from `meeting::stop`,
//! [`on_ended`] from the capture thread's own end, and [`on_locked`] from the
//! offers hub when the vault locks. The card is shown only while Settings →
//! Panel's recording card switch is on.

use std::sync::{Mutex, MutexGuard};

use jatayu_core::id::RecordingId;
use jatayu_core::meeting::{Recording, RecordingNote, minute_mark};
use jatayu_service::Ctx;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager};

use crate::meeting::Carry;
use crate::offers::StopCause;
use crate::panel::{
    Action, Block, Expiry, Input, InputMode, Item, Kind, Mode, Owner, Panel, Section, Speaker,
    Tone, Turn,
};
use crate::state::AppState;

/// How many of the person's notes the card shows: the latest.
const SHOWN_NOTES: usize = 3;
/// How many questions, with their answers, the card shows: the latest.
const SHOWN_EXCHANGES: usize = 2;

/// The card's id for recording `id`.
fn card_id(id: RecordingId) -> String {
    format!("recording:{id}")
}

/// The recording a card id names.
fn recording_of(card: &str) -> Option<RecordingId> {
    card.strip_prefix("recording:")?.parse().ok()
}

/// The id of the card left behind when recording `id` was stopped by hand.
fn stopped_id(id: RecordingId) -> String {
    format!("stopped:{id}")
}

/// The recording a stopped card's id names.
fn stopped_of(card: &str) -> Option<RecordingId> {
    card.strip_prefix("stopped:")?.parse().ok()
}

/// How long the card a stop by hand leaves behind stays up, for Resume. The
/// service carries a note on for twice [`jatayu_core::meeting::REJOIN_WINDOW_MS`];
/// this is the moment a mistaken press is noticed in.
const RESUME_MS: u64 = 120_000;

/// What the hub tells this module when a stopped card's time is up.
const EXPIRE: &str = "expire";

/// What the card is drawn from: the recording, and what the person did on the
/// card. Nothing here that the card does not show.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Live {
    recording_id: RecordingId,
    title: String,
    /// When the recording started, Unix milliseconds: the clock's zero, and
    /// what a note's minute is counted from until the service says.
    started_ms: i64,
    /// System audio could not be opened: only the microphone is recorded.
    mic_only: bool,
    notes: Vec<Jotted>,
    exchanges: Vec<Exchange>,
    /// What went wrong with the last thing sent from the box.
    error: Option<String>,
    /// "Stop" was pressed and the recording is being stopped.
    stopping: bool,
    /// The person closed the card: it stays down until this recording ends,
    /// though the recording goes on and what the card holds is still kept.
    hidden: bool,
    /// It carries on an earlier recording's note: a rejoin, or a resume.
    continues: bool,
    /// It took over from an earlier recording's call and may or may not be
    /// the same conversation (`Recording::follows`): not yet carried on
    /// anywhere, but "Separate note" is offered in case the pipeline joins
    /// it to the earlier note and the person knows better.
    follows: bool,
    /// What went wrong with "Separate note", said on the card.
    trouble: Option<String>,
    /// "Separate note" was pressed and the service has not answered.
    separating: bool,
    /// The microphone is muted, so the meeting cannot hear the person.
    muted: bool,
    /// This card muted the microphone, and has to unmute it when the
    /// recording ends. A microphone that was already muted is left alone.
    held_mute: bool,
    /// A press on Mute has settled, so a late reading of the microphone
    /// does not overwrite it.
    mute_set: bool,
    /// Why Mute could not be done, said on the card.
    mute_error: Option<String>,
    /// Numbers the notes and questions sent, so an answer finds its own.
    next: u64,
}

/// A note written on the card: drawn at once, and replaced by the service's
/// copy when that comes.
#[derive(Debug, Clone, PartialEq)]
struct Jotted {
    seq: u64,
    note: RecordingNote,
}

/// A question asked on the card, and its answer once there is one.
#[derive(Debug, Clone, PartialEq)]
struct Exchange {
    seq: u64,
    question: String,
    answer: Option<String>,
}

impl Live {
    fn new(recording_id: RecordingId, title: String, started_ms: i64) -> Live {
        Live {
            recording_id,
            title,
            started_ms,
            mic_only: false,
            notes: Vec::new(),
            exchanges: Vec::new(),
            error: None,
            stopping: false,
            hidden: false,
            continues: false,
            follows: false,
            trouble: None,
            separating: false,
            muted: false,
            held_mute: false,
            mute_set: false,
            mute_error: None,
            next: 0,
        }
    }

    fn seq(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// A question is waiting for its answer.
    fn asking(&self) -> bool {
        self.exchanges.iter().any(|e| e.answer.is_none())
    }

    /// Write `text` down at `now_ms`, on the card. The number to settle it by
    /// once the service has it; `None` for a note with no words, which is not
    /// sent at all.
    fn jot(&mut self, text: &str, now_ms: i64) -> Option<u64> {
        let text = one_line(text);
        if text.is_empty() {
            return None;
        }
        let seq = self.seq();
        let at_ms = u64::try_from(now_ms - self.started_ms).unwrap_or(0);
        self.notes.push(Jotted { seq, note: RecordingNote { at_ms, text } });
        self.error = None;
        Some(seq)
    }

    /// The service kept note `seq` as `note`: its minute and text are what
    /// the note will say, so they are what the card says.
    fn kept(&mut self, seq: u64, note: RecordingNote) {
        if let Some(jotted) = self.notes.iter_mut().find(|j| j.seq == seq) {
            jotted.note = note;
        }
    }

    /// The service refused note `seq`: it comes off the card, and the box
    /// says why.
    fn lost(&mut self, seq: u64, why: String) {
        self.notes.retain(|j| j.seq != seq);
        self.error = Some(why);
    }

    /// Ask `question`. The number its answer is settled by; `None` for a
    /// question with no words, or while another is still being answered --
    /// which the box says.
    fn ask(&mut self, question: &str) -> Option<u64> {
        let question = one_line(question);
        if question.is_empty() {
            return None;
        }
        if self.asking() {
            self.error = Some("Still answering the last question.".to_string());
            return None;
        }
        let seq = self.seq();
        self.exchanges.push(Exchange { seq, question, answer: None });
        self.error = None;
        Some(seq)
    }

    fn answered(&mut self, seq: u64, answer: String) {
        if let Some(exchange) = self.exchanges.iter_mut().find(|e| e.seq == seq) {
            exchange.answer = Some(answer);
        }
    }

    /// Question `seq` could not be answered: it comes off the card, and the
    /// box says why (the page puts the question back to try again).
    fn unanswered(&mut self, seq: u64, why: String) {
        self.exchanges.retain(|e| e.seq != seq);
        self.error = Some(why);
    }

    /// The vault locked: what the person wrote and what they were told are the
    /// meeting's words, and go with the key. The recording itself, its clock
    /// and its stop button stay.
    fn forget(&mut self) {
        self.notes.clear();
        self.exchanges.clear();
        self.error = None;
    }
}

/// The card for `live`, as the panel draws it: how long it has been recording
/// (the page draws the clock in the head, beside the meter), the latest notes
/// with their minutes, the latest questions and answers, the box -- "Note" or
/// "Ask", tucked away until one is pressed -- and the button that stops it.
/// The meter, the clock and the kicker say it is recording; only a recording
/// that has lost the system's sound says more, as an activity: it will not
/// have what the others said.
pub(crate) fn card(live: &Live) -> Panel {
    let mut panel = Panel::new(
        card_id(live.recording_id),
        Owner::Recording,
        Kind::Meeting,
        "Taking notes",
        live.title.clone(),
    );
    panel.tone = Tone::Listening;
    panel.meter = true;
    panel.busy = live.stopping || live.separating;
    panel.body = live.mute_error.clone().or_else(|| live.trouble.clone()).or_else(|| {
        live.continues.then(|| "Added to the notes taken earlier in this meeting".to_string())
    });
    if live.muted {
        panel.blocks.push(Block::Activity {
            mode: Mode::Muted,
            label: Some("Muted in the meeting".to_string()),
            tool: None,
        });
    }
    if live.mic_only {
        panel.blocks.push(Block::Activity {
            mode: Mode::Recording,
            label: Some("Recording your microphone only".to_string()),
            tool: None,
        });
    }
    panel.blocks.push(Block::Clock { since_ms: live.started_ms, label: None });

    let shown_notes = &live.notes[live.notes.len().saturating_sub(SHOWN_NOTES)..];
    if !shown_notes.is_empty() {
        panel.blocks.push(Block::List(Section {
            heading: "Your notes".to_string(),
            items: shown_notes
                .iter()
                .map(|j| Item {
                    text: j.note.text.clone(),
                    detail: Some(minute_mark(j.note.at_ms)),
                    check: None,
                })
                .collect(),
            folded: false,
        }));
    }

    let shown_asks = &live.exchanges[live.exchanges.len().saturating_sub(SHOWN_EXCHANGES)..];
    if !shown_asks.is_empty() {
        let mut turns = Vec::new();
        for exchange in shown_asks {
            turns.push(Turn {
                who: Speaker::You,
                name: None,
                text: exchange.question.clone(),
                pending: false,
            });
            turns.push(Turn {
                who: Speaker::Assistant,
                name: None,
                text: exchange.answer.clone().unwrap_or_default(),
                pending: exchange.answer.is_none(),
            });
        }
        panel.blocks.push(Block::Conversation { turns });
    }

    let mode = |id: &str, label: &str, placeholder: &str, submit: &str| InputMode {
        id: id.to_string(),
        label: label.to_string(),
        placeholder: placeholder.to_string(),
        submit: submit.to_string(),
    };
    panel.blocks.push(Block::Input(Input {
        id: "note".to_string(),
        placeholder: "Add a note\u{2026}".to_string(),
        submit: "Add".to_string(),
        multiline: false,
        suggestions: Vec::new(),
        modes: vec![
            mode("note", "Note", "Add a note\u{2026}", "Add"),
            mode("ask", "Ask", "Ask about the meeting so far\u{2026}", "Ask"),
        ],
        tucked: true,
        busy: live.asking(),
        error: live.error.clone(),
    }));
    panel.actions.push(Action::new("stop", "Stop").primary().icon("stop"));
    panel.actions.push(if live.muted {
        Action::new("mute", "Unmute").icon("mic")
    } else {
        Action::new("mute", "Mute").icon("micOff")
    });
    // Not while it is being stopped -- the stop answers for both -- nor while
    // it is being kept apart, which is pressed once.
    if !live.stopping && !live.separating {
        panel.actions.push(if live.continues || live.follows {
            Action::new("separate", "Separate note")
        } else {
            Action::new("renew", "New note")
        });
    }
    panel
}

/// A recording stopped by hand, offered back for a while ([`RESUME_MS`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stopped {
    recording_id: RecordingId,
    title: String,
    /// Resume was pressed and the recording is being begun again.
    resuming: bool,
    /// Why the last Resume did not work.
    trouble: Option<String>,
}

/// The card a stop by hand leaves behind: whose notes, that they are being
/// written, and Resume, which carries the same note on.
pub(crate) fn stopped_card(stopped: &Stopped) -> Panel {
    let mut panel = Panel::new(
        stopped_id(stopped.recording_id),
        Owner::Recording,
        Kind::Meeting,
        "Notes stopped",
        stopped.title.clone(),
    );
    panel.body = Some(
        stopped
            .trouble
            .clone()
            .unwrap_or_else(|| "Stopped by mistake? Resume carries on the same note.".to_string()),
    );
    panel.busy = stopped.resuming;
    if !stopped.resuming {
        panel.actions = vec![Action::new("resume", "Resume").primary().icon("mic")];
        panel.expires = Some(Expiry {
            after_ms: RESUME_MS,
            action: EXPIRE.into(),
            remaining_ms: 0,
            held: false,
        });
    }
    panel
}

// ---- what is up ---------------------------------------------------------------

/// The card being drawn, and the last recording that stopped -- so a status
/// tick from a capture thread that has not quite finished cannot put back a
/// card that was just taken down.
struct Book {
    live: Option<Live>,
    ended: Option<RecordingId>,
    /// A recording stopped by hand, and its title, until its capture has
    /// finished and it can be resumed ([`on_finished`]).
    resumable: Option<(RecordingId, String)>,
    /// The card a stop by hand left behind, while it is up.
    stopped: Option<Stopped>,
}

static BOOK: Mutex<Book> =
    Mutex::new(Book { live: None, ended: None, resumable: None, stopped: None });

fn book() -> MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Let `f` change the card for recording `id`, and draw it again. `None` if
/// that recording's card is not up. The panel is told under the lock -- it
/// never waits -- so a card taken down at the same moment cannot be put back
/// by a change that read it first.
fn edit<R>(app: &AppHandle, id: RecordingId, f: impl FnOnce(&mut Live) -> R) -> Option<R> {
    let mut book = book();
    let live = book.live.as_mut().filter(|l| l.recording_id == id)?;
    let out = f(live);
    draw(app, live);
    Some(out)
}

/// Draw the card for `live`, unless the person closed it.
fn draw(app: &AppHandle, live: &Live) {
    if !live.hidden {
        crate::panel::show(app, card(live));
    }
}

/// Take the stopped card down, if one is up.
fn take_stopped_down(app: &AppHandle, book: &mut Book) {
    if let Some(stopped) = book.stopped.take() {
        crate::panel::dismiss(app, &stopped_id(stopped.recording_id));
    }
}

/// Take the card down, if it is up, remembering which recording it was.
fn take_down(app: &AppHandle, book: &mut Book) {
    if let Some(live) = book.live.take() {
        if live.held_mute {
            restore_microphone();
        }
        book.ended = Some(live.recording_id);
        crate::panel::dismiss(app, &card_id(live.recording_id));
    }
}

/// The microphone this card muted, open again. The recording is over, and a
/// mute left on would silence every other call and recording on this computer.
fn restore_microphone() {
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::desk::off_thread(|| crate::desk::set_microphone_muted(false)).await {
            tracing::warn!(error = %e, "the microphone stayed muted after the notes");
        }
    });
}

/// Read whether the microphone is muted, once, so the button starts out true.
/// A press that lands first is kept: `mute_set`.
fn watch_mute(app: &AppHandle, id: RecordingId) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(muted) = crate::desk::off_thread(crate::desk::microphone_muted).await else {
            return;
        };
        edit(&app, id, |live| hear_mute(live, muted));
    });
}

/// A recording began (`meeting::begin_headless_as`).
pub fn on_started(app: &AppHandle, recording: &Recording) {
    if !crate::panel::settings::get().recording_card {
        return;
    }
    let mut book = book();
    // A recording is under way again: what was stopped is not to be resumed
    // into the middle of it.
    take_stopped_down(app, &mut book);
    book.resumable = None;
    // Its capture has ended already -- the microphone would not open -- in
    // the moment between the start and this: there is nothing to show.
    if book.ended == Some(recording.id) {
        return;
    }
    let started_ms = recording.started_at.as_millisecond();
    let ours = book.live.as_ref().is_some_and(|l| l.recording_id == recording.id);
    if ours {
        // The capture's first status got here first and put a card up from
        // what it knew: the service's title and clock are the true ones.
        if let Some(live) = book.live.as_mut() {
            live.title = recording.title.clone();
            live.started_ms = started_ms;
            live.continues = recording.continues.is_some();
            live.follows = recording.follows.is_some();
        }
    } else {
        take_down(app, &mut book);
        let mut live = Live::new(recording.id, recording.title.clone(), started_ms);
        live.continues = recording.continues.is_some();
        live.follows = recording.follows.is_some();
        book.live = Some(live);
        watch_mute(app, recording.id);
    }
    if let Some(live) = &book.live {
        draw(app, live);
    }
}

/// The capture's status, four times a second (`capture`'s STATUS_EVENT
/// payload): the level for the meter, and whether it is still going.
///
/// The level goes to the meter on its own ([`crate::panel::level`]); the card
/// is drawn again only when something it shows has changed -- system audio
/// lost or found. A status for a recording with no card up puts one up (the
/// switch was turned on part way through), unless that recording has just
/// stopped; with the switch off, a card that is up comes down.
pub fn on_status(app: &AppHandle, status: &crate::capture::CaptureStatus) {
    let id = status.recording_id;
    let wanted = crate::panel::settings::get().recording_card;
    let mic_only = status.system_unavailable.is_some();
    {
        let mut book = book();
        let ours = book.live.as_ref().is_some_and(|l| l.recording_id == id);
        if !wanted {
            if ours {
                take_down(app, &mut book);
            }
            return;
        }
        if ours {
            if let Some(live) = book.live.as_mut().filter(|l| l.mic_only != mic_only) {
                live.mic_only = mic_only;
                draw(app, live);
            }
        } else if book.ended != Some(id) {
            take_down(app, &mut book);
            let elapsed = i64::try_from(status.elapsed_ms).unwrap_or(0);
            let started_ms = jiff::Timestamp::now().as_millisecond() - elapsed;
            let mut live = Live::new(id, status.title.clone(), started_ms);
            live.mic_only = mic_only;
            crate::panel::show(app, card(&live));
            book.live = Some(live);
            watch_mute(app, id);
        } else {
            return;
        }
    }
    crate::panel::level(app, &card_id(id), status.mic_level);
}

/// The recording stopped (`meeting::stop`): `cause` is why, or `None` when it
/// was thrown away. One stopped by hand leaves a card behind to resume it
/// from ([`stopped_card`]), once its capture has finished ([`on_finished`]):
/// a press on Stop in the middle of a meeting is a press that can be a
/// mistake.
pub fn on_stopped(app: &AppHandle, cause: Option<StopCause>) {
    let mut book = book();
    let was = book.live.as_ref().map(|l| (l.recording_id, l.title.clone()));
    take_down(app, &mut book);
    take_stopped_down(app, &mut book);
    book.resumable = was.filter(|_| cause == Some(StopCause::Manual));
}

/// The capture of recording `id`, stopped, has finished: a stop by hand now
/// leaves its card behind, to resume from.
pub async fn on_finished(app: &AppHandle, id: RecordingId) {
    let Some((_, title)) = book().resumable.take_if(|(r, _)| *r == id) else {
        return;
    };
    offer_resume(app, id, title).await;
}

/// Put up the card to resume recording `id` from, called `title`, if the
/// service has it as finished -- which carrying it on needs, or the recording
/// begun to resume it would quietly be a note of its own -- and nothing else
/// is being recorded: after a stop by hand, and when a new note could not
/// begin after the one before it was stopped.
pub async fn offer_resume(app: &AppHandle, id: RecordingId, title: String) {
    if !crate::panel::settings::get().recording_card || !resumable(app, id).await {
        return;
    }
    let mut book = book();
    // Something else is being recorded already: nothing to resume into.
    if book.live.is_some() || crate::meeting::state_already_recording(app) {
        return;
    }
    take_stopped_down(app, &mut book);
    let stopped = Stopped { recording_id: id, title, resuming: false, trouble: None };
    crate::panel::show(app, stopped_card(&stopped));
    book.stopped = Some(stopped);
}

/// Whether the service has recording `id` as no longer being made, with the
/// time it ended: what it needs to carry it on.
async fn resumable(app: &AppHandle, id: RecordingId) -> bool {
    let session = app.state::<AppState>().session().as_session();
    match session.call(as_panel(), "get_recording", json!({ "id": id })).await {
        Ok(value) => serde_json::from_value::<Recording>(value).is_ok_and(|r| {
            !matches!(r.stage, jatayu_core::meeting::Stage::Recording) && r.ended_at.is_some()
        }),
        Err(e) => {
            tracing::debug!(error = %e, "a stopped recording could not be read to offer it back");
            false
        }
    }
}

/// The capture thread for recording `id` ended, however it ended: its card
/// comes down if it is still up, and a late status for it puts nothing back.
/// A card for a newer recording is left alone.
pub fn on_ended(app: &AppHandle, id: RecordingId) {
    let mut book = book();
    if book.live.as_ref().is_some_and(|l| l.recording_id == id) {
        take_down(app, &mut book);
    } else {
        book.ended = Some(id);
    }
}

/// The vault locked: the notes and answers on the card go with the key. See
/// [`Live::forget`].
pub fn on_locked(app: &AppHandle) {
    let mut book = book();
    // Its title is the meeting's.
    take_stopped_down(app, &mut book);
    book.resumable = None;
    if let Some(live) = book.live.as_mut() {
        live.forget();
        draw(app, live);
    }
}

// ---- presses ---------------------------------------------------------------------

/// A press or a submit on the recording card: `note` or `ask` with the text
/// typed, `stop`, or the card closed ([`crate::panel::DISMISS`]), which puts
/// it away and leaves the recording running.
pub fn on_panel_action(app: &AppHandle, id: &str, action: &str, text: Option<String>) {
    if let Some(recording) = stopped_of(id) {
        on_stopped_action(app, recording, action);
        return;
    }
    let Some(recording) = recording_of(id) else {
        tracing::debug!(id, "a press on a recording card with no recording in its id");
        return;
    };
    match action {
        "note" => note(app, recording, text.unwrap_or_default()),
        "ask" => ask(app, recording, text.unwrap_or_default()),
        "stop" => {
            // A card that outlived its recording stops nothing: the capture
            // in the slot now may be another recording's.
            if capture_of(app, recording) == Capture::Gone {
                let mut book = book();
                if book.live.as_ref().is_some_and(|l| l.recording_id == recording) {
                    take_down(app, &mut book);
                } else {
                    crate::panel::dismiss(app, id);
                }
                return;
            }
            edit(app, recording, |live| live.stopping = true);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = crate::meeting::stop(&app, false).await {
                    tracing::warn!(error = %e, "could not stop the recording from the panel");
                }
                after_stop(&app, recording);
            });
        }
        crate::panel::DISMISS => hide(app, recording),
        "renew" => {
            edit(app, recording, |live| live.stopping = true);
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                crate::offers::new_note(&app, recording).await;
                after_stop(&app, recording);
            });
        }
        "separate" => separate(app, recording),
        "mute" => toggle_mute(app, recording),
        _ => tracing::debug!(id, action, "a press on a recording card that means nothing"),
    }
}

/// A press settled. `want` is the mute the button asked for, `changed` whether
/// the microphone was not already there. Only a mute this card turned on is
/// put back when the recording ends; one that was already on belongs to
/// whoever turned it on.
fn settle_mute(live: &mut Live, want: bool, changed: bool) {
    live.mute_set = true;
    live.mute_error = None;
    if want && changed {
        live.held_mute = true;
    }
    if !want {
        live.held_mute = false;
    }
    live.muted = want;
}

/// What the microphone was, read once as the card came up. A press that
/// landed first is kept.
fn hear_mute(live: &mut Live, muted: bool) {
    if !live.mute_set {
        live.muted = muted;
    }
}

/// Mute or unmute the microphone the meeting hears. The button says which,
/// and a microphone this card muted is remembered so the recording's end can
/// turn it back on.
fn toggle_mute(app: &AppHandle, recording: RecordingId) {
    let want = book().live.as_ref().filter(|l| l.recording_id == recording).map(|l| !l.muted);
    let Some(want) = want else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let changed = crate::desk::off_thread(move || {
            let before = crate::desk::microphone_muted()?;
            if before != want {
                crate::desk::set_microphone_muted(want)?;
            }
            Ok::<bool, String>(before != want)
        })
        .await;
        match changed {
            Ok(changed) => edit(&app, recording, |live| settle_mute(live, want, changed)),
            Err(why) => edit(&app, recording, |live| {
                live.mute_set = true;
                live.mute_error = Some(why);
            }),
        }
    });
}

/// "Separate note": the recording stops carrying on the earlier note, and its
/// card says so -- its own title, and no "added to the notes" any more.
fn separate(app: &AppHandle, recording: RecordingId) {
    let go = edit(app, recording, |live| {
        if live.separating || !(live.continues || live.follows) {
            return false;
        }
        live.separating = true;
        live.trouble = None;
        true
    });
    if go != Some(true) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        match crate::offers::separate(&app, recording).await {
            Ok(separated) => {
                edit(&app, recording, |live| {
                    live.title = separated.title.clone();
                    live.continues = false;
                    live.follows = false;
                    live.separating = false;
                    live.trouble = None;
                });
            }
            Err(e) => {
                edit(&app, recording, |live| {
                    live.separating = false;
                    live.trouble = Some(sentence(&e.message));
                });
            }
        }
    });
}

/// A press on the card a stop by hand left behind: Resume, or the card going.
fn on_stopped_action(app: &AppHandle, recording: RecordingId, action: &str) {
    match action {
        "resume" => resume(app, recording),
        EXPIRE | crate::panel::DISMISS => {
            let mut book = book();
            if book.stopped.as_ref().is_some_and(|s| s.recording_id == recording) {
                take_stopped_down(app, &mut book);
            } else {
                crate::panel::dismiss(app, &stopped_id(recording));
            }
        }
        _ => tracing::debug!(action, "a press on a stopped recording's card that means nothing"),
    }
}

/// Begin recording again, carrying on the note of `recording`, stopped by
/// hand. Its card goes once the recording is up (`on_started`); one that
/// cannot begin says why, and can be pressed again.
fn resume(app: &AppHandle, recording: RecordingId) {
    {
        let mut book = book();
        let Some(stopped) =
            book.stopped.as_mut().filter(|s| s.recording_id == recording && !s.resuming)
        else {
            return;
        };
        stopped.resuming = true;
        stopped.trouble = None;
        crate::panel::show(app, stopped_card(stopped));
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let began = crate::meeting::begin(
            app.clone(),
            Ctx::local(),
            None,
            None,
            None,
            false,
            Carry::On(recording),
        )
        .await;
        if let Err(e) = began {
            let mut book = book();
            if let Some(stopped) = book.stopped.as_mut().filter(|s| s.recording_id == recording) {
                stopped.resuming = false;
                stopped.trouble = Some(sentence(&e.message));
                crate::panel::show(&app, stopped_card(stopped));
            }
        }
    });
}

/// What the capture slot holds, as far as the card for one recording goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// That recording, or one still starting, which may be it.
    Running,
    /// Nothing, or another recording: the card outlived its own.
    Gone,
}

fn capture_of(app: &AppHandle, recording: RecordingId) -> Capture {
    let state = app.state::<AppState>();
    let slot = state.capture().lock().unwrap_or_else(|e| e.into_inner());
    match &*slot {
        Some(crate::capture::CaptureSlot::Starting) => Capture::Running,
        Some(crate::capture::CaptureSlot::Recording(handle))
            if handle.recording_id == recording =>
        {
            Capture::Running
        }
        _ => Capture::Gone,
    }
}

/// A stop pressed on the card for `recording` has run. The card went with
/// the recording ([`on_stopped`]); one still up means there was nothing to
/// stop. With no capture at all, or another recording's, it outlived its own
/// and goes now -- left up, busy, it would wait for good on a stop that will
/// never come. A capture still starting, or this one after all, gets its stop
/// button back, to be pressed again.
fn after_stop(app: &AppHandle, recording: RecordingId) {
    let running = capture_of(app, recording) == Capture::Running;
    let mut book = book();
    if !book.live.as_ref().is_some_and(|l| l.recording_id == recording) {
        return;
    }
    if running {
        if let Some(live) = book.live.as_mut() {
            live.stopping = false;
            draw(app, live);
        }
    } else {
        take_down(app, &mut book);
    }
}

/// The card for `recording` closed: down, and kept down while the recording
/// goes on.
fn hide(app: &AppHandle, recording: RecordingId) {
    let mut book = book();
    if let Some(live) = book.live.as_mut().filter(|l| l.recording_id == recording) {
        live.hidden = true;
    }
    crate::panel::dismiss(app, &card_id(recording));
}

/// The service, as the panel's window: what it changes is reloaded by the
/// main window, which did not make the change.
fn as_panel() -> Ctx {
    Ctx::window(crate::panel::window::LABEL)
}

/// Write a note down: on the card now, then to the service.
fn note(app: &AppHandle, recording: RecordingId, text: String) {
    let now_ms = jiff::Timestamp::now().as_millisecond();
    let Some(Some(seq)) = edit(app, recording, |live| live.jot(&text, now_ms)) else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let session = app.state::<AppState>().session().as_session();
        let args = json!({ "id": recording, "text": text });
        match session.call(as_panel(), "add_recording_note", args).await {
            Ok(value) => match serde_json::from_value::<RecordingNote>(value) {
                Ok(note) => {
                    edit(&app, recording, |live| live.kept(seq, note));
                }
                // Kept, by the service's word; only its echo is odd. The card
                // keeps what it drew.
                Err(e) => tracing::debug!(error = %e, "add_recording_note answered oddly"),
            },
            Err(e) => {
                edit(&app, recording, |live| live.lost(seq, sentence(&e.message)));
            }
        }
    });
}

/// Ask about the meeting so far: the question on the card now, its answer
/// when the service has one.
fn ask(app: &AppHandle, recording: RecordingId, question: String) {
    let Some(Some(seq)) = edit(app, recording, |live| live.ask(&question)) else { return };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let session = app.state::<AppState>().session().as_session();
        let args = json!({ "id": recording, "question": question });
        let answer = session.call(as_panel(), "ask_recording", args).await.and_then(|value| {
            answer_of(&value).ok_or_else(|| {
                jatayu_service::error::CommandError::new("invalid", "the answer came back oddly")
            })
        });
        match answer {
            Ok(answer) => edit(&app, recording, |live| live.answered(seq, answer)),
            Err(e) => edit(&app, recording, |live| live.unanswered(seq, sentence(&e.message))),
        };
    });
}

/// The answer in `ask_recording`'s reply, if it has one with words in it.
fn answer_of(value: &Value) -> Option<String> {
    let answer = value.get("answer")?.as_str()?.trim();
    (!answer.is_empty()).then(|| answer.to_string())
}

// ---- text -------------------------------------------------------------------------

/// `text` as one line, its white space made single spaces.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A service's message as the box shows it: a sentence, capitalised and
/// stopped.
fn sentence(message: &str) -> String {
    let message = message.trim();
    let mut out: String = match message.chars().next() {
        Some(first) => first.to_uppercase().chain(message.chars().skip(1)).collect(),
        None => return "That did not work.".to_string(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live() -> Live {
        Live::new(RecordingId::new(), "Design sync".into(), 1_000_000)
    }

    fn input(panel: &Panel) -> &Input {
        panel
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Input(input) => Some(input),
                _ => None,
            })
            .expect("a box")
    }

    fn notes(panel: &Panel) -> Vec<(&str, Option<&str>)> {
        panel
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::List(s) if s.heading == "Your notes" => Some(s),
                _ => None,
            })
            .map(|s| s.items.iter().map(|i| (i.text.as_str(), i.detail.as_deref())).collect())
            .unwrap_or_default()
    }

    fn turns(panel: &Panel) -> Vec<(Speaker, &str, bool)> {
        panel
            .blocks
            .iter()
            .find_map(|b| match b {
                Block::Conversation { turns } => Some(turns),
                _ => None,
            })
            .map(|t| t.iter().map(|t| (t.who, t.text.as_str(), t.pending)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_fresh_card_says_how_long_with_a_tucked_box_and_a_stop() {
        let live = live();
        let panel = card(&live);
        assert_eq!(panel.id, format!("recording:{}", live.recording_id));
        assert_eq!(recording_of(&panel.id), Some(live.recording_id));
        assert_eq!(panel.owner, Owner::Recording);
        assert_eq!((panel.kind, panel.tone), (Kind::Meeting, Tone::Listening));
        assert_eq!(panel.title, "Design sync");
        assert!(panel.meter && !panel.busy);
        assert_eq!(panel.blocks[0], Block::Clock { since_ms: 1_000_000, label: None });
        assert_eq!(panel.blocks.len(), 2, "no notes or questions yet: {:?}", panel.blocks);
        let boxed = input(&panel);
        let modes: Vec<_> = boxed
            .modes
            .iter()
            .map(|m| (m.id.as_str(), m.label.as_str(), m.submit.as_str()))
            .collect();
        assert_eq!(modes, [("note", "Note", "Add"), ("ask", "Ask", "Ask")]);
        assert_eq!(boxed.modes[1].placeholder, "Ask about the meeting so far\u{2026}");
        assert!(!boxed.multiline && !boxed.busy && boxed.error.is_none());
        assert!(boxed.tucked, "kept out of the way until Note or Ask is pressed");
        let stop = &panel.actions[0];
        assert_eq!((stop.id.as_str(), stop.label.as_str()), ("stop", "Stop"));
        assert!(stop.primary);
        assert_eq!(stop.icon.as_deref(), Some("stop"));
        let mute = &panel.actions[1];
        assert_eq!((mute.id.as_str(), mute.label.as_str()), ("mute", "Mute"));
        assert_eq!(mute.icon.as_deref(), Some("micOff"));
        assert!(!mute.primary);
        let renew = &panel.actions[2];
        assert_eq!((renew.id.as_str(), renew.label.as_str()), ("renew", "New note"));
        assert!(!renew.primary && panel.body.is_none());
    }

    #[test]
    fn muting_says_so_and_the_button_turns_around() {
        let mut live = live();
        live.muted = true;
        let panel = card(&live);
        let mute = panel.actions.iter().find(|a| a.id == "mute").expect("a mute button");
        assert_eq!((mute.label.as_str(), mute.icon.as_deref()), ("Unmute", Some("mic")));
        assert!(panel.blocks.iter().any(|b| matches!(
            b,
            Block::Activity { mode: Mode::Muted, label: Some(text), .. } if text == "Muted in the meeting"
        )));
        live.mute_error = Some("There's no microphone on this computer to mute.".into());
        assert_eq!(
            card(&live).body.as_deref(),
            Some("There's no microphone on this computer to mute.")
        );
    }

    #[test]
    fn a_mute_this_card_turned_on_is_the_one_it_puts_back() {
        let mut already = live();
        hear_mute(&mut already, true);
        assert!(already.muted && !already.held_mute, "already muted: not ours to undo");

        let mut pressed = live();
        settle_mute(&mut pressed, true, false);
        assert!(
            pressed.muted && !pressed.held_mute,
            "pressing mute on one already muted changes nothing"
        );

        let mut ours = live();
        settle_mute(&mut ours, true, true);
        assert!(ours.muted && ours.held_mute, "we turned it on");
        hear_mute(&mut ours, false);
        assert!(ours.muted, "a late reading does not undo the press");
        settle_mute(&mut ours, false, true);
        assert!(
            !ours.muted && !ours.held_mute,
            "we turned it off, so the recording's end leaves it"
        );
    }

    #[test]
    fn a_recording_that_carries_on_an_earlier_note_says_so_and_can_be_kept_apart() {
        let mut live = live();
        live.continues = true;
        let panel = card(&live);
        assert_eq!(panel.body.as_deref(), Some("Added to the notes taken earlier in this meeting"));
        let ids: Vec<&str> = panel.actions.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["stop", "mute", "separate"]);
        // What went wrong keeping it apart is said in its place.
        live.trouble = Some("The recording has stopped.".into());
        assert_eq!(card(&live).body.as_deref(), Some("The recording has stopped."));
        // While it stops, Stop answers for New note and Separate note. Mute
        // stays: the meeting is still on until the stop finishes.
        live.stopping = true;
        let ids: Vec<String> = card(&live).actions.iter().map(|a| a.id.clone()).collect();
        assert_eq!(ids, ["stop", "mute"]);
    }

    #[test]
    fn a_stop_by_hand_leaves_a_card_to_resume_from_for_a_while() {
        let id = RecordingId::new();
        let mut stopped = Stopped {
            recording_id: id,
            title: "Design sync".into(),
            resuming: false,
            trouble: None,
        };
        let panel = stopped_card(&stopped);
        assert_eq!(panel.id, format!("stopped:{id}"));
        assert_eq!(stopped_of(&panel.id), Some(id));
        assert_eq!(recording_of(&panel.id), None, "not the live card's id");
        assert_eq!((panel.kicker.as_str(), panel.title.as_str()), ("Notes stopped", "Design sync"));
        assert_eq!(panel.actions[0].id, "resume");
        assert!(panel.actions[0].primary);
        let expiry = panel.expires.expect("it goes by itself");
        assert_eq!((expiry.after_ms, expiry.action.as_str()), (RESUME_MS, EXPIRE));

        // Resuming: busy, nothing to press twice, and it does not go.
        stopped.resuming = true;
        let busy = stopped_card(&stopped);
        assert!(busy.busy && busy.actions.is_empty() && busy.expires.is_none());

        // It did not work: why, and Resume again.
        stopped.resuming = false;
        stopped.trouble = Some("A recording is already in progress.".into());
        let failed = stopped_card(&stopped);
        assert_eq!(failed.body.as_deref(), Some("A recording is already in progress."));
        assert_eq!(failed.actions[0].id, "resume");
    }

    #[test]
    fn microphone_only_is_said_on_the_activity() {
        let mut live = live();
        live.mic_only = true;
        let panel = card(&live);
        let Block::Activity { mode, label, .. } = &panel.blocks[0] else {
            panic!("not an activity: {:?}", panel.blocks[0]);
        };
        assert_eq!(*mode, Mode::Recording);
        assert_eq!(label.as_deref(), Some("Recording your microphone only"));
    }

    #[test]
    fn a_note_is_on_the_card_at_once_with_its_minute_and_only_the_last_three_show() {
        let mut live = live();
        assert_eq!(live.jot("   ", 1_060_000), None, "no words, nothing sent");
        let first = live.jot("Ask Petra\nabout hiring", 1_000_000 + 12 * 60_000 + 5_000).unwrap();
        assert_eq!(notes(&card(&live)), [("Ask Petra about hiring", Some("12 min"))]);
        for n in 0..3 {
            live.jot(&format!("note {n}"), 1_000_000 + (20 + n) * 60_000);
        }
        let panel = card(&live);
        let shown = notes(&panel);
        assert_eq!(shown.len(), SHOWN_NOTES);
        assert_eq!(shown[0], ("note 0", Some("20 min")), "the latest, oldest first");
        assert_eq!(live.notes.len(), 4, "all are kept");
        assert_ne!(first, live.next, "each has its own number");
    }

    #[test]
    fn the_services_copy_of_a_note_replaces_the_cards_and_a_refusal_takes_it_off() {
        let mut live = live();
        let seq = live.jot("Budget is $40k", 1_000_000 + 59_000).unwrap();
        live.kept(seq, RecordingNote { at_ms: 61_000, text: "Budget is $40k".into() });
        let panel = card(&live);
        let shown = notes(&panel);
        assert_eq!(shown, [("Budget is $40k", Some("1 min"))], "the service's minute");

        let lost = live.jot("too late", 1_000_000 + 120_000).unwrap();
        live.lost(lost, "The recording has stopped.".into());
        let panel = card(&live);
        assert_eq!(notes(&panel).len(), 1);
        assert_eq!(input(&panel).error.as_deref(), Some("The recording has stopped."));
        live.jot("again", 1_000_000 + 130_000);
        assert_eq!(input(&card(&live)).error, None, "a new note clears the last trouble");
    }

    #[test]
    fn a_question_waits_for_its_answer_with_the_box_busy() {
        let mut live = live();
        let seq = live.ask("What did Petra say the date was?").unwrap();
        let panel = card(&live);
        assert!(input(&panel).busy);
        assert_eq!(
            turns(&panel),
            [
                (Speaker::You, "What did Petra say the date was?", false),
                (Speaker::Assistant, "", true),
            ]
        );
        assert_eq!(live.ask("And the budget?"), None, "one at a time");
        assert!(input(&card(&live)).error.is_some());

        live.answered(seq, "Friday the 28th.".into());
        let panel = card(&live);
        assert!(!input(&panel).busy);
        assert_eq!(turns(&panel)[1], (Speaker::Assistant, "Friday the 28th.", false));
    }

    #[test]
    fn only_the_last_two_questions_show_and_a_failed_one_comes_off() {
        let mut live = live();
        for n in 0..3 {
            let seq = live.ask(&format!("question {n}")).unwrap();
            live.answered(seq, format!("answer {n}"));
        }
        let panel = card(&live);
        let said: Vec<_> = turns(&panel).into_iter().map(|(_, text, _)| text).collect();
        assert_eq!(said, ["question 1", "answer 1", "question 2", "answer 2"]);

        let seq = live.ask("question 3").unwrap();
        live.unanswered(seq, "The assistant is switched off.".into());
        let panel = card(&live);
        assert_eq!(turns(&panel).len(), 4, "the question is put back in the box, not left here");
        assert_eq!(input(&panel).error.as_deref(), Some("The assistant is switched off."));
        assert!(!input(&panel).busy);
        assert_eq!(live.ask("  "), None, "no words, nothing asked");
    }

    #[test]
    fn locking_forgets_what_was_written_and_said_but_not_the_recording() {
        let mut live = live();
        live.jot("Budget is $40k", 1_060_000);
        let seq = live.ask("When?").unwrap();
        live.answered(seq, "Friday.".into());
        live.forget();
        let panel = card(&live);
        assert!(notes(&panel).is_empty() && turns(&panel).is_empty());
        assert!(panel.blocks.iter().any(|b| matches!(b, Block::Clock { .. })));
        assert_eq!(panel.actions[0].id, "stop");
    }

    #[test]
    fn stopping_shows_the_card_busy() {
        let mut live = live();
        live.stopping = true;
        assert!(card(&live).busy);
    }

    #[test]
    fn a_card_goes_out_in_the_shape_the_page_reads() {
        let mut live = live();
        live.jot("Budget", 1_060_000);
        let json = serde_json::to_value(card(&live)).unwrap();
        assert_eq!(json["owner"], "recording");
        assert_eq!(json["tone"], "listening");
        assert_eq!(json["blocks"][0]["type"], "clock");
        assert_eq!(json["blocks"][0]["sinceMs"], 1_000_000);
        assert_eq!(json["blocks"][1]["type"], "list");
        assert_eq!(json["blocks"][2]["type"], "input");
        assert_eq!(json["blocks"][2]["modes"][1]["id"], "ask");
        assert_eq!(json["blocks"][2]["tucked"], true);
    }

    #[test]
    fn answers_and_messages_read_as_the_card_shows_them() {
        let reply = json!({ "answer": " Friday. ", "heard": true });
        assert_eq!(answer_of(&reply).as_deref(), Some("Friday."));
        assert_eq!(answer_of(&json!({ "answer": "  " })), None);
        assert_eq!(answer_of(&json!({ "heard": false })), None);
        assert_eq!(sentence("the recording has stopped"), "The recording has stopped.");
        assert_eq!(sentence("Done!"), "Done!");
        assert_eq!(sentence(""), "That did not work.");
        assert_eq!(recording_of("event:1:abc"), None);
        assert_eq!(recording_of("recording:not-an-id"), None);
    }
}
