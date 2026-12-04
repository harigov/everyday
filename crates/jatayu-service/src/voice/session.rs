//! One conversation being talked.
//!
//! A single Tokio task owns all the state, and every loop of it is "wake,
//! handle, tell the interface what changed". Anything that can take time runs
//! elsewhere: listening and transcription are a
//! [`LiveTranscription`](crate::speech::live), whose events the loop reads,
//! synthesis is a [`Narrator`], and the assistant's turn is a task of its own,
//! reporting back on an internal channel. This module is a user of
//! [`crate::speech`], not part of it: what is particular to a conversation --
//! when to pause, what counts as an echo, what a spoken yes means -- lives here.
//! Nothing the loop awaits can keep it from hearing [`VoiceInput::Stop`] --
//! except two short things on purpose, rewriting a stored reply
//! ([`Session::cut_reply`]) and, while stopping, waiting for the cancelled turn
//! to put its last words down. Both are bounded by a timeout.
//!
//! The specification is `docs/plans/voice.md`, "The session"; the comments
//! here say why, not what, and number the items they implement.
//!
//! # What the person heard
//!
//! Interrupting the assistant has to leave its stored reply saying what was
//! actually heard, or the model goes on believing it said things the person
//! never got to. So every sentence is tracked from the moment it is cut out of
//! the stream to the moment the transport reports it played (the [`Narrator`]
//! hands back what played, tagged with its [`Kind`]), and only the playing of
//! one counts. Anything the session says itself -- a tool phrase, a
//! confirmation question, an apology -- is spoken but is not the reply and is
//! left out of what is kept, though it does go into the rolling record of
//! everything said that the echo check reads.
//!
//! # Updates from background work
//!
//! A watch or a project has news, and the person is in a voice session that
//! may have been open for hours. [`VoiceInput::Update`] hands it over, and the
//! session queues it ([`Session::updates`]) rather than saying it: it is said
//! only at a gap ([`Session::at_a_gap`]) -- nobody talking or being
//! understood, no turn running, nothing waiting on them, nothing being read
//! or played -- and then a beat after the last thing played, so that the
//! person who answers a reply a moment after it ends is not talked over.
//! Everything waiting is said together, as the session's own speech, led by
//! "An update:" (past a few, the rest are counted: "And 2 more."). Muting does
//! not hold it: the session's own speech goes on while muted. If they talk
//! over it, it is cut like any speech and not said again: it is in the thread
//! and in the chat.
//!
//! # What is not a turn
//!
//! Not everything heard begins one. The words are looked at first
//! ([`Session::on_words`]): nothing but fillers is nothing; a word or two of
//! what was said a moment ago, or a murmur over a reply that is playing, is
//! the room and the listener, and the reply goes on; a plain goodbye ("that's
//! all", "I don't have anything else") ends the conversation without asking a
//! model ([`Session::close_by_voice`]); and once a conversation is ending,
//! thanks and goodbyes said back to it do not take the ending back. Only real
//! words do.
//!
//! # Dictation
//!
//! A turn whose outcome says so ([`TurnOutcome::dictate`]) hands the
//! microphone over: for as long as it lasts, no turn begins, and each thing
//! said is typed where the person was typing, one stretch after another and
//! in order ([`Dictation`]), until they say they are done. The session says
//! what it is doing to the interface ([`VoiceEvent::Dictation`],
//! [`VoiceEvent::Typed`]) and nothing to the person, until it ends.

use super::confirm::{self, SpokenAnswer};
use super::phrases::{self as text, Errand, Phrasebook};
use super::rehearse::Rehearsed;
use super::{
    TurnOutcome, VoiceAssistant, VoiceEvent, VoiceInput, VoiceLink, VoiceOutput, VoiceParts,
    VoiceState,
};
use crate::agent::{AgentEvent, ConfirmAnswer, Sink};
use crate::error::{CommandError, CommandResult, codes};
use crate::listen::ReadAloud;
use crate::speech::detect::DetectorMode;
use crate::speech::listen::{Piece, PieceStream};
use crate::speech::live::{LiveControl, LiveEvent, LiveTranscription};
use crate::speech::narrate::{Narrated, Narrator, Sentence, Synthesised};
use crate::speech::script::{self, Shown};
use crate::speech::text::{SentenceSplitter, sentences};
use futures::StreamExt;
use jatayu_core::agent::onscreen::OnScreen;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::time::Instant;

/// How many clips -- a sentence, or several said together -- may be
/// synthesised or queued with the transport at once. One is playing and one
/// is ready behind it, so there is never a gap, and a long reply is not all
/// synthesised before the person has had the chance to say stop.
const MAX_AHEAD: usize = 2;

/// How much later than its first sentence alone would have the start of a
/// reply, or of something read aloud, may be said, to take its second
/// sentence with it: a voice handed two at once carries the first on into the
/// second rather than starting each afresh ([`Narrator::waiting`]). Waiting
/// for the second sentence to be written and the time to make it both count,
/// so a slow voice takes none of it, and the end of the reply, a tool call or
/// a second sentence that would not fit ends the wait at once.
const FIRST_WAIT: Duration = Duration::from_millis(500);

/// How far back what was said counts as something that might be coming back
/// through the microphone.
const ECHO_WINDOW: Duration = Duration::from_secs(30);

/// How long rewriting a stored reply may take before the session carries on
/// without it.
const CUT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long stopping waits for a cancelled turn to finish writing down what it
/// had said, so the reply is not rewritten underneath it.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// How long after a spoken question has played before what is heard can be
/// its answer. "Played" means handed to the device, so the end of the question
/// may still be in the air, and a question can end in a word chosen by whatever
/// the model has read.
const ANSWER_GRACE: Duration = Duration::from_millis(400);

/// How long after the last thing played what is heard may still be it. Played
/// means handed to the device, so the end of a sentence can still be in the
/// room, and on its way back through the microphone, after that.
const ECHO_TAIL: Duration = Duration::from_millis(1500);

/// Said when a turn fails.
const SORRY: &str = "Sorry, that didn't work.";

/// Said when what was dictated could not be typed. What went wrong is
/// reported, in the assistant's own words, as a [`VoiceEvent::Trouble`].
const SORRY_TYPING: &str = "Sorry, I couldn't type that.";

/// How far back what was said counts for a fragment of one or two words
/// ([`text::is_echo_fragment`]). The echo check proper looks back
/// [`ECHO_WINDOW`], and is satisfied only by three words; a word or two is
/// likely to be somewhere in half a minute of speech, and is the assistant's
/// only when it was said a moment ago. A sentence is put down here when its
/// audio is ready, not when it has played, and a long one can play for six or
/// seven seconds after that -- so eight, which the rule's other conditions
/// (begun while something played, no stop word, no word that answers) keep
/// from catching the person.
const FRAGMENT_WINDOW: Duration = Duration::from_secs(8);

/// How many sentences of something being read aloud are known beyond what
/// has played before no more of its text is asked for. Its text is a model's
/// writing as it is read, so somebody who stops after a minute has not paid
/// for the rest of the article -- the reason the Listen player has its own.
const READ_AHEAD: usize = 4;

/// Said when what was being read aloud could not be read to the end.
const COULD_NOT_FINISH: &str = "Sorry, I couldn't read the rest of it.";

/// Said when what was to be read aloud could not be read at all, and why is
/// not a sentence meant for a person.
const COULD_NOT_READ: &str = "Sorry, I couldn't read that.";

/// How long after a goodbye has played before the session ends on it.
/// "Played" means handed to the device, or on a call sent, so the last word
/// can still be in the speaker's buffer or the phone's, and ending at once --
/// closing the device, hanging up -- cut it off.
const GOODBYE_TAIL: Duration = Duration::from_millis(1500);

/// How many waiting updates are read out in full when they are said together.
/// A session left open while a watch reports every few minutes, or a long
/// turn that background work finished several times over, would otherwise read
/// out a page of news in one go. The rest are not dropped without a word: the
/// session says how many more there are ("And 3 more."), and each of them is
/// in the thread and in the chat.
const MAX_SAID_TOGETHER: usize = 5;

/// How long a turn may go with nothing to say before a few words are said
/// for it ("Hmm, let me think."). Counted from when the turn began, which is
/// after the person's silence was taken for the end of what they said and
/// their words were understood -- they have been waiting a second and a half
/// by then -- so a model that answers within it says nothing first, and one
/// that takes longer does not leave them with silence and then the working
/// sound, which waits for this.
const FILLER_AFTER: Duration = Duration::from_millis(1200);

/// How long after the last thing played another phrase may be said in the
/// same turn, for its next tool. In between the working sound has the floor:
/// a phrase for every one of five quick calls would be chatter.
const AGAIN_AFTER: Duration = Duration::from_secs(5);

/// The most phrases one turn says, however long it works: past these, the
/// working sound alone.
const MAX_PHRASES: u8 = 3;

/// When a session says something of its own while the assistant works, and
/// how long a reply's first words may wait for more: the constants above,
/// except in tests, most of which want none of it.
#[derive(Debug, Clone, Copy)]
struct Pacing {
    /// [`FILLER_AFTER`]. `None` says nothing before there is something to
    /// say, plays the working sound from the start, and rehearses nothing.
    filler_after: Option<Duration>,
    /// [`AGAIN_AFTER`].
    again_after: Duration,
    /// [`FIRST_WAIT`].
    first_wait: Duration,
}

impl Default for Pacing {
    fn default() -> Self {
        Self { filler_after: Some(FILLER_AFTER), again_after: AGAIN_AFTER, first_wait: FIRST_WAIT }
    }
}

/// Start a session on the current Tokio runtime.
///
/// Everything it needs is already built: loading models is
/// [`Service::voice_open`](crate::service::Service)'s job, so a session starts
/// listening at once.
pub fn spawn(parts: VoiceParts) -> VoiceLink {
    spawn_with(parts, Pacing::default())
}

fn spawn_with(parts: VoiceParts, pacing: Pacing) -> VoiceLink {
    let (input, input_rx) = unbounded_channel();
    let (out, output) = unbounded_channel();
    let (tx, internal) = unbounded_channel();
    let LiveTranscription { control, events } = parts.live;
    // Each finished synthesis comes back through the loop, so the narrator is
    // only ever touched from it.
    let finished = tx.clone();
    let voice = Rehearsed::new(parts.synthesiser);
    // The reply's sentences are said together, and so are those of something
    // read aloud; a phrase of the session's own or a question never is: a
    // phrase was rehearsed alone, and a question is waited on by its id.
    let narrator = Narrator::new(
        voice.clone(),
        MAX_AHEAD,
        Arc::new(move |done| {
            let _ = finished.send(Internal::Synthesised(done));
        }),
    )
    .joining(|a, b| a == b && matches!(a, Kind::Reply | Kind::Reading))
    .waiting(pacing.first_wait);
    let mut phrasebook = Phrasebook::default();
    // What a slow turn begins with, ready before the first one.
    let to_rehearse = match pacing.filler_after {
        Some(_) => vec![phrasebook.peek(Errand::Thinking)],
        None => Vec::new(),
    };
    let session = Session {
        assistant: parts.assistant,
        needs_a_click: parts.needs_a_click,
        narrator,
        out,
        tx,
        internal,
        control,
        state: VoiceState::Starting,
        muted: false,
        stopping: false,
        screen: None,
        mode: DetectorMode::Open,
        speaking: false,
        talking: None,
        utterances: HashMap::new(),
        understanding: 0,
        paused: false,
        said: VecDeque::new(),
        last_played: None,
        next_turn: 1,
        turn: None,
        shown: HashMap::new(),
        pending_prompt: None,
        confirm: None,
        ending: false,
        goodbye_at: None,
        updates: VecDeque::new(),
        update_at: None,
        working: false,
        reading: None,
        to_read: VecDeque::new(),
        next_reading: 1,
        dictation: None,
        next_dictation: 1,
        voice,
        phrasebook,
        to_rehearse,
        pacing,
    };
    tokio::spawn(run(session, input_rx, events));
    VoiceLink { input, output }
}

/// What the tasks the session starts report back.
enum Internal {
    /// One sentence, synthesised, to be handed back to the narrator.
    Synthesised(Synthesised),
    /// Something from a turn, through its [`Sink`].
    Agent { turn: u64, event: AgentEvent },
    /// A turn is over. Always the last thing it sends.
    TurnDone { turn: u64, result: CommandResult<TurnOutcome> },
    /// The text of what a turn asked to have read aloud, ready to be read --
    /// or why it cannot be.
    ReadingOpened { reading: u64, result: CommandResult<PieceStream> },
    /// The next piece of that text, as asked for; `None` when there is no
    /// more.
    ReadingPiece { reading: u64, piece: Option<CommandResult<Piece>> },
    /// A stretch of a dictation has been typed, or could not be.
    Typed { dictation: u64, text: String, result: Result<(), String> },
}

/// What was true when somebody began talking, which is when it has to be
/// decided: by the time the words are known, everything has moved on.
#[derive(Debug, Clone, Copy, Default)]
struct Utterance {
    /// Which spoken question had finished playing before they started, so that
    /// what they say may be its answer, and only its. One that began earlier
    /// might be the question coming back through the speakers, or somebody
    /// talking over it, and a later question was never put to them.
    answers: Option<u64>,
    /// Something was audible when they started, so it may be an echo.
    over_audio: bool,
    /// Something of the session's own was actually being played when they
    /// started -- not merely the end of it still in the air -- so a murmur
    /// from them is a listener's, and not the start of something to say.
    over_playing: bool,
}

/// What somebody said that begins a turn.
#[derive(Debug, Clone)]
struct Said {
    text: String,
    /// Nothing of the session's own was audible when they began: these are
    /// their words, not an echo the check missed, and may approve what they
    /// ask for (see [`VoiceAssistant::turn`]).
    clear: bool,
    /// How sure the recogniser was of `text`, when it says
    /// ([`LiveEvent::Transcribed`]): handed to the turn as
    /// [`spoken_confidence`]. Approves and refuses nothing here. `None` for
    /// words heard before the session opened, which come with no figure.
    confidence: Option<f32>,
}

thread_local! {
    /// What [`spoken_confidence`] says: set only around a session's call to
    /// [`VoiceAssistant::turn`], on the thread making it.
    static STARTING_CONFIDENCE: Cell<Option<f32>> = const { Cell::new(None) };
}

/// How sure the recogniser was of the words a session is starting a turn on,
/// for the assistant to put on that turn (`Turn::spoken_confidence`, which
/// the heard-right check reads before the person's words are passed on to a
/// helper without a yes -- see `crate::notices::relay`).
///
/// It says so only for the length of the session's call to
/// [`VoiceAssistant::turn`], on that thread, so it must be read in that call
/// and not in the future the call returns; `None` at any other time and on
/// any other thread, which reads as not known. It travels beside the call
/// rather than in it because `turn`'s arguments carry no figure, and every
/// assistant and fake would otherwise have to change for something only the
/// real one reads.
pub(crate) fn spoken_confidence() -> Option<f32> {
    STARTING_CONFIDENCE.get()
}

/// Run `start` -- one call to [`VoiceAssistant::turn`] -- with
/// [`spoken_confidence`] saying `confidence`, then put back what it said
/// before, panic or not.
fn with_spoken_confidence<R>(confidence: Option<f32>, start: impl FnOnce() -> R) -> R {
    struct Restore(Option<f32>);
    impl Drop for Restore {
        fn drop(&mut self) {
            STARTING_CONFIDENCE.set(self.0);
        }
    }
    let _restore = Restore(STARTING_CONFIDENCE.replace(confidence));
    start()
}

/// What a sentence is, which decides whether it is part of the reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The model's own words.
    Reply,
    /// The session's: a tool phrase, an apology, a request for a click.
    Own,
    /// A confirmation question, asked aloud.
    Question,
    /// Something being read aloud in full (`read_aloud`): said after the
    /// reply, and not part of it.
    Reading,
}

/// What a turn has done, as far as speech is concerned.
struct TurnState {
    id: u64,
    /// The assistant's stored reply, from [`AgentEvent::Started`].
    message_id: Option<String>,
    splitter: SentenceSplitter,
    /// The splitter has been told the reply is over, so its tail is a
    /// sentence like any other.
    flushed: bool,
    /// The turn's own last word has come back: nothing more will happen.
    done: bool,
    /// Somebody talked over it or stopped it, and its events no longer speak.
    cancelling: bool,
    /// The cancel reached a running turn. A turn only just begun has not
    /// registered yet, and is asked again when it has.
    cancel_landed: bool,
    /// It failed, and the person has been told.
    failed: bool,
    /// When it began.
    began: Instant,
    /// Something of it has been queued to be said: a phrase, a sentence of
    /// the reply, a question.
    spoken: bool,
    /// The moment for a few words, had nothing been said by then, has come
    /// ([`Session::filler_at`]).
    waited: bool,
    /// Phrases said for it, at most [`MAX_PHRASES`].
    phrases: u8,
    /// Sentences of the reply handed to the transport, and how many of them
    /// have played.
    reply_total: usize,
    reply_played: usize,
    /// What of the reply has played, in order.
    heard: Vec<String>,
    /// The stored reply has been put right, or there was nothing to put
    /// right.
    cut: bool,
    /// Every sentence of the reply has played, and the interface was told.
    heard_whole: bool,
}

impl TurnState {
    fn new(id: u64) -> Self {
        Self {
            id,
            message_id: None,
            splitter: SentenceSplitter::new(),
            flushed: false,
            done: false,
            cancelling: false,
            cancel_landed: false,
            failed: false,
            began: Instant::now(),
            spoken: false,
            waited: false,
            phrases: 0,
            reply_total: 0,
            reply_played: 0,
            heard: Vec::new(),
            cut: false,
            heard_whole: false,
        }
    }

    /// Whether some of the reply was not heard. A tail the splitter was still
    /// holding when the turn was stopped is part of it, so it is asked for
    /// here, once.
    fn unheard(&mut self) -> bool {
        if !self.flushed {
            self.flushed = true;
            if let Some(tail) = self.splitter.finish()
                && !tail.trim().is_empty()
            {
                self.reply_total += 1;
            }
        }
        self.reply_total > self.reply_played
    }
}

/// Something a turn asked to have read aloud, being read.
///
/// Its text comes from a task of its own, one piece each time the session
/// asks ([`Session::read_on`]), and the session asks only while fewer than
/// [`READ_AHEAD`] of its sentences are waiting to be played. Dropped, the
/// task goes with it.
struct Reading {
    id: u64,
    /// Lets the task reading the text take one more piece. `None` until the
    /// text is open.
    more: Option<Arc<Semaphore>>,
    /// A piece has been asked for and has not come.
    asked: bool,
    splitter: SentenceSplitter,
    /// The part of the text the splitter is in: a sentence ends where a part
    /// does.
    part: u32,
    /// Its sentences handed to the narrator and not yet played.
    queued: usize,
    /// No more of the text is coming.
    ended: bool,
    /// Some of it has been handed over to be said.
    read_any: bool,
    task: Option<tokio::task::AbortHandle>,
}

impl Reading {
    fn new(id: u64) -> Self {
        Self {
            id,
            more: None,
            asked: false,
            splitter: SentenceSplitter::new(),
            part: 0,
            queued: 0,
            ended: false,
            read_any: false,
            task: None,
        }
    }

    /// All of it has been read.
    fn finished(&self) -> bool {
        self.ended && self.queued == 0
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

/// A confirmation the turn is waiting on.
struct Confirm {
    call_id: String,
    kind: String,
    subject: String,
    /// May be answered by voice, and has not yet fallen back to the click.
    voice: bool,
    /// The question has been played, so the next thing said may be the
    /// answer.
    asked: bool,
    /// The question being asked now, so its playing is recognised.
    question: Option<u64>,
    /// When it finished playing.
    played_at: Option<Instant>,
    /// How many times what was said was no answer.
    unclear: u8,
}

/// A dictation under way: what is said is typed, a stretch at a time.
///
/// Each utterance is made into the text to type when it is heard
/// ([`text::dictated`]), which is when it is known whether the one before it
/// ended a line, and is then typed strictly after the one before it, one at a
/// time -- a second typed before the first had landed would arrive in front of
/// it. What is waiting is typed even once the person has said they are done:
/// it was said before.
struct Dictation {
    id: u64,
    /// What is still to be typed, in order.
    queue: VecDeque<String>,
    /// A stretch is being typed now.
    typing: bool,
    /// What was last said, and so what comes next, carries on from it on the
    /// same line: it did not end in a line break. False before anything is
    /// said, when the cursor is taken to be at the start of a line.
    continues_line: bool,
    /// The person has said it is over -- or the conversation is -- and what
    /// happens once all that was said has been typed. While this is set
    /// nothing more is dictated: what is heard is heard as it is anywhere.
    then: Option<AfterDictation>,
}

/// What follows the last of a dictation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AfterDictation {
    /// They said so: say that it is done.
    Say,
    /// They said goodbye in the middle of it: it ends without a word of its
    /// own, and the conversation ends too.
    Close,
}

/// Why the loop woke.
enum Wake {
    Input(Option<VoiceInput>),
    Internal(Option<Internal>),
    Live(Option<LiveEvent>),
    OutputGone,
    /// [`Session::goodbye_at`] came.
    Goodbye,
    /// [`Session::update_at`] came.
    Update,
    /// [`Session::filler_at`] came.
    Filler,
    /// The narrator's first clip has waited long enough for a second sentence.
    Narrate,
}

struct Session {
    assistant: Arc<dyn VoiceAssistant>,
    /// What is said when only a click can answer: see [`VoiceParts`].
    needs_a_click: &'static str,
    /// Turns sentences into audio in order, a limited way ahead of playback,
    /// and remembers which of them the transport has yet to play. A sentence's
    /// [`Kind`] is the tag it carries.
    narrator: Narrator<Kind>,
    out: UnboundedSender<VoiceOutput>,
    /// What the tasks it starts report on.
    tx: UnboundedSender<Internal>,
    internal: UnboundedReceiver<Internal>,
    /// Feeds the detector and sets how much it takes. The detector's thread
    /// ends when this and its clones are dropped.
    control: LiveControl,

    state: VoiceState,
    muted: bool,
    /// The end has begun, and nothing new may start.
    stopping: bool,
    screen: Option<OnScreen>,
    mode: DetectorMode,

    /// Somebody is talking: between `Started` and `Ended`.
    speaking: bool,
    /// Who, while they are.
    talking: Option<u64>,
    /// What was true when each utterance began, until its words arrive. An
    /// utterance that is not here when its words do was dropped on purpose
    /// (it was said while muted) and is not listened to.
    utterances: HashMap<u64, Utterance>,
    /// Utterances being transcribed.
    understanding: usize,
    /// Playback is held because they may be talking over it.
    paused: bool,

    /// Everything said lately, for the echo check.
    said: VecDeque<(Instant, String)>,
    /// When something last finished playing.
    last_played: Option<Instant>,

    next_turn: u64,
    turn: Option<TurnState>,
    /// The reply on screen, as it streams: what the model writes, without
    /// the marks that say how a word is said (see [`script`]). One per turn
    /// by id, since the screen is sent every turn's events, a late one from
    /// a turn that is no longer the session's included; let go when the turn
    /// finishes or fails.
    shown: HashMap<u64, Shown>,
    /// What was said over the reply while its turn was ending: the one
    /// prompt held for when it has. Later words replace it.
    pending_prompt: Option<Said>,
    confirm: Option<Confirm>,
    /// The last turn ended the conversation ([`super::END_TOOL`]): the session
    /// ends once its goodbye has been heard, unless the person says something
    /// first, which begins a turn and takes it back.
    ending: bool,
    /// When the goodbye will have been heard and the session ends: set once
    /// it has played, and taken back if anything happens in the meantime.
    goodbye_at: Option<Instant>,
    /// Updates from background work, waiting for a gap in which to be said,
    /// oldest first. See the module docs.
    updates: VecDeque<String>,
    /// When the gap they are waiting for will have had its beat of silence:
    /// the first moment they may be said, set while that is all that holds
    /// them back, and taken back if anything happens in the meantime.
    update_at: Option<Instant>,
    /// The transport has been asked to play the sound of working.
    working: bool,
    /// What a turn asked to have read aloud, while it is being read.
    reading: Option<Reading>,
    /// What else the turn asked to have read, after it, in order.
    to_read: VecDeque<ReadAloud>,
    next_reading: u64,
    /// What is said is being typed. See [`Dictation`].
    dictation: Option<Dictation>,
    next_dictation: u64,
    /// The voice the narrator speaks with, which keeps the phrases rehearsed
    /// for it -- see [`super::rehearse`].
    voice: Arc<Rehearsed>,
    /// Deals the few words said while the assistant works.
    phrasebook: Phrasebook,
    /// Phrases to rehearse once the session is only listening, when making
    /// them takes nothing from a reply.
    to_rehearse: Vec<&'static str>,
    pacing: Pacing,
}

async fn run(
    mut s: Session,
    mut input: UnboundedReceiver<VoiceInput>,
    mut live: UnboundedReceiver<LiveEvent>,
) {
    // Kept apart from `s` so that the branch waiting on it borrows nothing
    // the handlers need.
    let gone = s.out.clone();
    s.sync();
    let error = loop {
        let goodbye_at = s.goodbye_at;
        let update_at = s.update_at;
        let filler_at = s.filler_at();
        let narrate_at = s.narrator.wake_at();
        let wake = tokio::select! {
            // Stop is read before anything else, and what was heard last: it
            // is of no use until what is already known is settled.
            biased;
            message = input.recv() => Wake::Input(message),
            message = s.internal.recv() => Wake::Internal(message),
            event = live.recv() => Wake::Live(event),
            () = gone.closed() => Wake::OutputGone,
            () = wait_until(goodbye_at) => Wake::Goodbye,
            () = wait_until(update_at) => Wake::Update,
            () = wait_until(filler_at) => Wake::Filler,
            () = wait_until(narrate_at) => Wake::Narrate,
        };
        match wake {
            // 9. A closed input is a Stop, and so is a transport that has
            // stopped listening to us.
            Wake::Input(None | Some(VoiceInput::Stop))
            | Wake::OutputGone
            | Wake::Internal(None) => {
                break None;
            }
            Wake::Input(Some(message)) => s.on_input(message).await,
            Wake::Internal(Some(message)) => s.on_internal(message).await,
            Wake::Live(Some(event)) => s.on_live(event).await,
            Wake::Live(None) => {
                break Some("Listening for speech stopped working.".to_string());
            }
            // 10. The assistant said goodbye, and it has been heard.
            Wake::Goodbye => break None,
            // The beat after the last thing played is over: settled below,
            // like everything else.
            Wake::Update => {}
            // 6. A turn has gone a while with nothing to say.
            Wake::Filler => s.think_aloud(),
            Wake::Narrate => s.narrator.wake(),
        }
        // 13. News from background work, said now if this is a gap in which to
        // say it. Before `sync`, which tells the interface what it started.
        s.settle_updates();
        s.sync();
        // 10. Once the goodbye has played, the end -- after a moment for its
        // last word to leave the speaker, and not if anything happens first.
        if s.said_goodbye() {
            s.goodbye_at.get_or_insert_with(|| Instant::now() + GOODBYE_TAIL);
        } else {
            s.goodbye_at = None;
        }
    };
    s.stop(error).await;
}

/// Wait until `at`, or for ever when there is nothing to wait for.
async fn wait_until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

impl Session {
    // ---- telling the transport ------------------------------------------

    fn send(&self, output: VoiceOutput) {
        // A transport that has gone is noticed by the loop, which is waiting
        // on `closed`.
        let _ = self.out.send(output);
    }

    fn emit(&self, event: VoiceEvent) {
        self.send(VoiceOutput::Event(event));
    }

    /// Told to the interface, and written to the log too: on screen it is one
    /// line that goes as soon as the person speaks again.
    fn trouble(&self, message: impl Into<String>) {
        let message = message.into();
        tracing::warn!("voice: {message}");
        self.emit(VoiceEvent::Trouble { message });
    }

    /// Tell the detector how much it takes, and the interface what the
    /// session is doing -- each only when it has changed.
    fn sync(&mut self) {
        let state = self.derive_state();
        // 12. The sound of working: while the assistant is working out what
        // to say and has nothing to play yet -- its words still being made
        // into a voice count -- and never while the person talks, while
        // anything is playing or held, or while it waits on them. Nor while a
        // turn that has said nothing waits for the moment to say a few words
        // (6): those come first, and the sound is for a wait that goes on
        // after them. Told before the state, so a transport never hears it
        // over the person.
        // Nor while dictating (17): what they say is being typed, which takes
        // no time worth filling, and there is no turn to wait for.
        let working = !self.stopping
            && self.dictation.is_none()
            && matches!(
                state,
                VoiceState::Understanding | VoiceState::Thinking | VoiceState::Speaking
            )
            && !self.narrator.playing()
            && !self.paused
            && self.filler_at().is_none();
        self.set_working(working);
        // Phrases are rehearsed while only listening: making one alongside a
        // reply could hold up a sentence of it on a voice on this computer.
        if state == VoiceState::Listening {
            for phrase in self.to_rehearse.drain(..) {
                self.voice.rehearse(phrase.to_string());
            }
        }
        // Not guarded for the sound of working: most of it is silence, a
        // speaker may not be playing it at all, and a short "stop" said while
        // a slow tool runs must be heard. A soft tone is not speech to the
        // detector, and echo cancellation hears it as it hears the voice.
        let mode =
            if self.audio_outstanding() { DetectorMode::Guarded } else { DetectorMode::Open };
        if mode != self.mode {
            self.mode = mode;
            self.control.set_mode(mode);
        }
        if state != self.state {
            self.state = state;
            self.emit(VoiceEvent::State { state });
        }
    }

    fn set_working(&mut self, working: bool) {
        if working != self.working {
            self.working = working;
            self.send(VoiceOutput::Working(working));
        }
    }

    fn derive_state(&self) -> VoiceState {
        // Something being read aloud that has nothing ready to play is being
        // worked on, as a turn is.
        let waiting_on_turn = self.turn.as_ref().is_some_and(|t| !t.done)
            || self.reading.is_some()
            || !self.to_read.is_empty();
        if self.speaking {
            VoiceState::Hearing
        } else if self.understanding > 0 {
            VoiceState::Understanding
        } else if self.confirm.as_ref().is_some_and(|c| !c.voice) {
            VoiceState::WaitingForClick
        } else if self.asking() {
            VoiceState::Asking
        } else if self.audio_outstanding() {
            VoiceState::Speaking
        } else if waiting_on_turn {
            VoiceState::Thinking
        } else {
            VoiceState::Listening
        }
    }

    // ---- what the transport tells us -------------------------------------

    async fn on_input(&mut self, input: VoiceInput) {
        match input {
            VoiceInput::Audio(samples) => {
                if !self.muted {
                    self.control.feed(samples);
                }
            }
            VoiceInput::Played { utterance } => self.on_played(utterance),
            VoiceInput::Muted(muted) => {
                self.muted = muted;
                if muted {
                    // Whatever was half heard is forgotten, and what is being
                    // said goes on: held playback is let go.
                    self.control.reset();
                    self.speaking = false;
                    if let Some(id) = self.talking.take() {
                        self.utterances.remove(&id);
                    }
                    self.resume_if_paused();
                }
            }
            VoiceInput::Screen(screen) => self.screen = screen.map(|s| *s),
            VoiceInput::Say(text) => {
                if !self.stopping {
                    for sentence in sentences(&text) {
                        self.say(sentence);
                    }
                }
            }
            // 13. Never said at once: queued for the next gap, which the loop
            // looks for after every wake. None is dropped while it waits.
            VoiceInput::Update(text) => {
                if !self.stopping && !text.trim().is_empty() {
                    self.updates.push_back(text);
                }
            }
            // 2. Heard before there was a session, by the wake word's
            // listener, with nothing of ours playing: their own words.
            VoiceInput::Spoken(text) => {
                let text = text.trim().to_string();
                let busy = self.turn.as_ref().is_some_and(|t| !t.done) || self.audio_outstanding();
                if self.stopping || text.is_empty() {
                    return;
                }
                // 17. Dictated, if that is what is going on: it is no turn.
                if self.dictating() {
                    self.on_dictation(text).await;
                } else if !busy {
                    // 16. What came after the name is looked at as anything
                    // said is: a filler ("Jimmy, um") is nothing, and a plain
                    // goodbye ("Jimmy, bye") is not put to the model.
                    if text::is_filler(&text) {
                        return;
                    }
                    if text::is_closing(&text) {
                        self.close_by_voice().await;
                        return;
                    }
                    self.start_turn(Said { text, clear: true, confidence: None });
                }
            }
            // 14. The listening sound: asked for once, and over nothing else.
            // Nothing is made of the moment after it. It has no words, so
            // there is nothing for an echo check to match, and what is said
            // straight after it is what the person says once they hear that
            // the session is listening: their own, and clear to approve what
            // they ask for ("type I'm running late").
            VoiceInput::Chime => {
                if !self.stopping && !self.ending {
                    self.send(VoiceOutput::Chime);
                }
            }
            // Handled by the loop, which must not leave it to us.
            VoiceInput::Stop => {}
        }
    }

    /// (1) Listening, and what was heard.
    async fn on_live(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::Started { utterance } => {
                if self.muted {
                    return;
                }
                self.speaking = true;
                self.talking = Some(utterance);
                self.utterances.insert(
                    utterance,
                    Utterance {
                        answers: self.answerable_question(),
                        over_audio: self.audio_outstanding() || self.tail_in_the_air(),
                        over_playing: self.audio_outstanding(),
                    },
                );
                // 4. They may be talking over it: hold it where it is until
                // the words say whether they are.
                if self.audio_outstanding() && !self.paused {
                    self.paused = true;
                    self.narrator.pause();
                    self.send(VoiceOutput::Pause);
                }
            }
            LiveEvent::Ended { utterance, .. } => {
                if self.muted {
                    self.utterances.remove(&utterance);
                    return;
                }
                self.speaking = false;
                self.talking = None;
                self.understanding += 1;
                // Started while muted, and unmuted since: nothing is known
                // of it.
                self.utterances.entry(utterance).or_default();
            }
            LiveEvent::Transcribed { utterance, result, confidence, .. } => {
                // Dropped when it ended, so it is neither counted nor heard.
                let Some(facts) = self.utterances.remove(&utterance) else { return };
                self.understanding = self.understanding.saturating_sub(1);
                if self.stopping {
                    return;
                }
                match result {
                    // 8. Carry on.
                    Err(e) => {
                        self.trouble(e.message);
                        self.resume_if_paused();
                    }
                    Ok(text) => self.on_words(text.trim().to_string(), facts, confidence).await,
                }
            }
        }
    }

    // ---- what the tasks report -------------------------------------------

    async fn on_internal(&mut self, message: Internal) {
        match message {
            Internal::Synthesised(done) => self.on_synthesised(done),
            Internal::Agent { turn, event } => self.on_agent(turn, event),
            Internal::TurnDone { turn, result } => self.on_turn_done(turn, result).await,
            Internal::ReadingOpened { reading, result } => self.on_reading_opened(reading, result),
            Internal::ReadingPiece { reading, piece } => self.on_reading_piece(reading, piece),
            Internal::Typed { dictation, text, result } => {
                self.on_typed(dictation, text, result).await;
            }
        }
    }

    // ---- words -------------------------------------------------------------

    /// What to do with what somebody said, heard as surely as `confidence`
    /// says -- which only goes with the words to a turn they begin, and
    /// decides nothing here.
    async fn on_words(&mut self, text: String, utterance: Utterance, confidence: Option<f32>) {
        // 16. Nothing, or nothing but a filler ("um", "hmm"): not a turn,
        // not an interruption, and not an answer either -- a question being
        // waited on is not asked again for it.
        if text.is_empty() || text::is_filler(&text) {
            self.resume_if_paused();
            return;
        }
        // 7. An answer to the question just asked: only if they began after it
        // had finished, so that the question cannot approve itself through
        // the speakers, and only to the question it was said to.
        let current = self.confirm.as_ref().filter(|c| c.voice).and_then(|c| c.question);
        let answers_it = utterance.answers.is_some() && utterance.answers == current;
        if answers_it && self.asking() {
            match confirm::spoken_answer(&text) {
                SpokenAnswer::Yes => return self.answer_confirmation(ConfirmAnswer::Confirm),
                SpokenAnswer::No => return self.answer_confirmation(ConfirmAnswer::Decline),
                SpokenAnswer::Unclear => {
                    if self.is_echo(&text) {
                        self.resume_if_paused();
                        return;
                    }
                    // A stop word is not an unclear answer, and nor is a
                    // goodbye ("that's all"): each falls through to being
                    // what it is -- the turn stopped, or the conversation
                    // ended -- rather than the question asked again.
                    if !text::is_stop_word(&text) && !text::is_closing(&text) {
                        self.resume_if_paused();
                        self.ask_again_or_click();
                        return;
                    }
                }
            }
        }
        // Said over the question, too soon after it, or to another one. It
        // cannot approve anything, but "no" is safe to take at its word, and a
        // "yes" is no reason to throw the question away: it goes on, and is
        // answered when it has finished.
        if !answers_it && current.is_some() {
            match confirm::spoken_answer(&text) {
                SpokenAnswer::No => return self.answer_confirmation(ConfirmAnswer::Decline),
                SpokenAnswer::Yes => return self.resume_if_paused(),
                SpokenAnswer::Unclear => {}
            }
        }
        // 4. Their own voice or ours coming back: carry on as if nothing
        // happened.
        let in_the_air = utterance.over_audio || self.audio_outstanding();
        if in_the_air && self.is_echo(&text) {
            self.resume_if_paused();
            return;
        }
        // 16. A word or two of what was being said, coming back, is the room
        // and not the person -- but only when they began while it was playing:
        // after it, a word or two is as likely to be their answer to it
        // ("Friday", to "Thursday or Friday?"). Never a stop word, which a
        // reply is as likely to contain as anything and which must always stop
        // it; and never a word that answers (`is_echo_fragment`).
        if utterance.over_playing
            && !text::is_stop_word(&text)
            && self.is_fragment_of_what_was_said(&text)
        {
            self.resume_if_paused();
            return;
        }
        // 16. Somebody listening says "mm-hmm" over a reply: they are
        // following, and it goes on. Said after it, or over something that is
        // only the end of it, it is as much an answer as anything.
        if utterance.over_playing && text::is_backchannel(&text) {
            self.resume_if_paused();
            return;
        }
        // 17. What is said while dictating is typed, or ends the dictation.
        if self.dictating() {
            self.on_dictation(text).await;
            return;
        }
        // 15. Once it is ending, manners do not take the goodbye back: only
        // something meant does.
        if self.ending && text::is_courtesy(&text) {
            self.resume_if_paused();
            return;
        }
        // 15. A plain goodbye ends it, without a model's say-so.
        if text::is_closing(&text) {
            self.close_by_voice().await;
            return;
        }
        if text::is_stop_word(&text) {
            self.interrupt(None).await;
        } else {
            self.interrupt(Some(Said { text, clear: !utterance.over_audio, confidence })).await;
        }
    }

    fn is_echo(&mut self, heard: &str) -> bool {
        let spoken = self.recently_said(ECHO_WINDOW);
        text::sounds_like_echo(heard, &spoken)
    }

    /// (16) Whether `heard` is one or two words of what was said in the last
    /// [`FRAGMENT_WINDOW`], and no answer.
    fn is_fragment_of_what_was_said(&mut self, heard: &str) -> bool {
        let spoken = self.recently_said(FRAGMENT_WINDOW);
        text::is_echo_fragment(heard, &spoken)
    }

    /// Everything said in the last `window`, joined; anything older than
    /// [`ECHO_WINDOW`] is forgotten.
    fn recently_said(&mut self, window: Duration) -> String {
        let now = Instant::now();
        while self.said.front().is_some_and(|(at, _)| now.duration_since(*at) > ECHO_WINDOW) {
            self.said.pop_front();
        }
        self.said
            .iter()
            .filter(|(at, _)| now.duration_since(*at) <= window)
            .map(|(_, text)| text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// (15) They said they were done: stop whatever is running exactly as a
    /// stop word does -- the turn cancelled, what is queued cleared, a
    /// question dropped, the stored reply cut to what was heard -- and say
    /// goodbye, in the session's own words, as the model would have, and end
    /// once it has been heard (`said_goodbye`).
    ///
    /// No turn begins, so nothing is announced as theirs: the thread has no
    /// message for it, and the model is not asked. A turn that was running is
    /// cancelled, and so reports no goodbye of its own (10); `ending` is set
    /// here, after it was cancelled, and stays set when that turn is done. Only
    /// real words, which begin a turn, take it back.
    async fn close_by_voice(&mut self) {
        self.interrupt(None).await;
        let goodbye = self.phrasebook.deal(Errand::Goodbye);
        self.say(goodbye.to_string());
        self.ending = true;
    }

    /// (4) Talking over it, or stopping it: throw away what is queued, stop the
    /// turn, and -- once the turn has ended, so that nothing it writes lands
    /// after -- put the stored reply right and begin on `prompt`, if there
    /// is one.
    ///
    /// Words that arrive while that is still going on replace the one held
    /// prompt; a stop word drops it.
    async fn interrupt(&mut self, prompt: Option<Said>) {
        let running = self.turn.as_ref().is_some_and(|t| !t.done);
        let active = running || self.audio_outstanding();
        self.pending_prompt = prompt;
        // Whatever was being read aloud is over: they said stop, or moved on.
        self.reading = None;
        self.to_read.clear();
        if self.audio_outstanding() || self.paused {
            self.clear_audio();
        }
        self.confirm = None;
        if running {
            if let Some(t) = self.turn.as_mut()
                && !t.cancelling
            {
                t.cancelling = true;
                t.cancel_landed = self.assistant.cancel();
            }
            // Carried on by `on_turn_done`.
            return;
        }
        if active {
            self.cut_reply().await;
        }
        if let Some(prompt) = self.pending_prompt.take() {
            self.start_turn(prompt);
        }
    }

    // ---- turns -------------------------------------------------------------

    /// (2) Run a turn on `prompt`. The words are announced only now, as the
    /// turn really begins, so the thread never shows a yes or no, or a stop
    /// word, as a message.
    fn start_turn(&mut self, said: Said) {
        if self.stopping {
            return;
        }
        self.emit(VoiceEvent::Heard { text: said.text.clone() });
        let id = self.next_turn;
        self.next_turn += 1;
        self.turn = Some(TurnState::new(id));
        self.confirm = None;
        self.reading = None;
        self.to_read.clear();
        // 10. They had more to say after all.
        self.ending = false;

        let events = self.tx.clone();
        let sink: Sink = Arc::new(move |event| {
            let _ = events.send(Internal::Agent { turn: id, event });
        });
        let screen = self.screen.clone();
        let turn = with_spoken_confidence(said.confidence, || {
            self.assistant.turn(said.text, said.clear, screen, sink)
        });
        let tx = self.tx.clone();
        tokio::spawn(async move {
            // A turn that panics must still be a turn that ended, or the
            // session would wait on it for ever.
            let result = match tokio::spawn(turn).await {
                Ok(result) => result,
                Err(e) => Err(CommandError::new(codes::PANIC, format!("the turn failed: {e}"))),
            };
            let _ = tx.send(Internal::TurnDone { turn: id, result });
        });
    }

    async fn on_turn_done(&mut self, turn: u64, result: CommandResult<TurnOutcome>) {
        let Some(t) = self.turn.as_mut().filter(|t| t.id == turn) else { return };
        t.done = true;
        let cancelling = t.cancelling;
        // Whatever the turn said is all it will say.
        self.narrator.flush();
        let failed_already = t.failed;
        self.confirm = None;
        // 10. A turn talked over is not a goodbye that was heard.
        if !cancelling && matches!(&result, Ok(outcome) if outcome.ended_voice) {
            self.ending = true;
        }
        // 17. The microphone is handed over: from here, what is said is typed.
        // Not by a turn that was talked over -- they have moved on -- nor by
        // one that said goodbye.
        if !cancelling
            && matches!(&result, Ok(outcome) if outcome.dictate && !outcome.ended_voice)
            && self.dictation.is_none()
        {
            self.begin_dictation();
        }
        // 11. What it was asked to read aloud is read after its reply -- not
        // for a turn somebody talked over, who has moved on.
        if !cancelling && let Ok(outcome) = &result {
            self.to_read.extend(outcome.read_aloud.iter().cloned());
            self.read_next();
        }
        // A turn that returns an error is a turn that failed, whether or not
        // it said so first.
        if let Err(e) = result
            && !cancelling
            && !failed_already
        {
            // It may have failed before it said anything, and the reply the
            // thread opened for it is waiting to hear how it ended -- after
            // whatever of it the screen has not been shown yet.
            self.show(turn, &AgentEvent::Failed { message: e.message.clone() });
            self.turn_failed(e.message);
        }
        // Nothing more of it is shown: a turn talked over ends with what was
        // heard of it (`ReplyCut`), not with what it was holding back.
        self.shown.remove(&turn);
        if cancelling {
            self.cut_reply().await;
            if let Some(prompt) = self.pending_prompt.take() {
                self.start_turn(prompt);
            }
        }
    }

    /// (3) Tell the interface once every sentence of the reply has played:
    /// it was heard whole, whatever is read aloud after it.
    fn heard_whole(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        if t.heard_whole || t.cancelling || !t.flushed || t.reply_played < t.reply_total {
            return;
        }
        let Some(message_id) = t.message_id.clone() else { return };
        t.heard_whole = true;
        self.emit(VoiceEvent::ReplyHeard { message_id });
    }

    /// (8) Say so, and carry on.
    fn turn_failed(&mut self, message: String) {
        if let Some(t) = self.turn.as_mut() {
            t.failed = true;
        }
        self.trouble(message);
        self.say(SORRY.to_string());
    }

    /// (5) If some of the reply was not heard, make the stored one read what
    /// was. The model's memory of the conversation then matches the person's.
    /// Not before the turn has ended, which is why it is only ever called
    /// once the turn is done.
    async fn cut_reply(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        if t.cut {
            return;
        }
        t.cut = true;
        let Some(message_id) = t.message_id.clone() else { return };
        if !t.unheard() {
            return;
        }
        let heard = t.heard.join(" ");
        let kept = self.assistant.keep_heard(message_id.clone(), heard.clone());
        match tokio::time::timeout(CUT_TIMEOUT, kept).await {
            Ok(Ok(())) => self.emit(VoiceEvent::ReplyCut { message_id, text: heard }),
            Ok(Err(e)) => self.trouble(e.message),
            Err(_) => self.trouble("The reply could not be updated to what was heard."),
        }
    }

    /// (10) The assistant ended the conversation and everything it had to say
    /// has been heard: its turn is over, nothing is playing or waiting to, and
    /// nobody is talking over the goodbye or waiting to be understood -- their
    /// words decide, and any that are not an echo or a stop begin a turn.
    /// Nor is anything still being typed, or waiting to be (17): what a
    /// dictation was said before the goodbye is theirs, and the session
    /// stopping would drop it.
    fn said_goodbye(&self) -> bool {
        self.ending
            && self.dictation.is_none()
            && self.turn.as_ref().is_none_or(|t| t.done)
            && self.reading.is_none()
            && self.to_read.is_empty()
            && !self.audio_outstanding()
            && !self.speaking
            && self.understanding == 0
            && self.pending_prompt.is_none()
    }

    // ---- dictation -------------------------------------------------------------

    /// (17) Whether what is said is being typed, and nobody has said it is
    /// over.
    fn dictating(&self) -> bool {
        self.dictation.as_ref().is_some_and(|d| d.then.is_none())
    }

    /// (17) The turn asked for a dictation, and its reply is on its way: from
    /// here nothing begins a turn. The reply ("Go ahead.") may still be
    /// playing, and what comes back of it is checked like anything else.
    fn begin_dictation(&mut self) {
        let id = self.next_dictation;
        self.next_dictation += 1;
        self.dictation = Some(Dictation {
            id,
            queue: VecDeque::new(),
            typing: false,
            continues_line: false,
            then: None,
        });
        self.emit(VoiceEvent::Dictation { active: true });
    }

    /// (17) What was said, while dictating: the end of it, or more of it.
    ///
    /// Ending it by saying so is what "that's all" and "I'm done" do before
    /// they are goodbyes, and a goodbye that is not also that ("bye", "talk
    /// to you later"), or that has one with it ("that's all, bye"), ends
    /// both. A stop word ends it too: it is what they
    /// say to anything they want over with.
    async fn on_dictation(&mut self, text: String) {
        if text::is_end_of_dictation(&text) && text::has_goodbye(&text) {
            // "That's all, bye": both. Typed up to, and then the conversation
            // ends, without a word about it being typed.
            self.end_dictation(AfterDictation::Close).await;
        } else if text::is_end_of_dictation(&text) || text::is_stop_word(&text) {
            self.hush().await;
            self.end_dictation(AfterDictation::Say).await;
        } else if text::is_closing(&text) {
            self.end_dictation(AfterDictation::Close).await;
        } else {
            let continues_line = self.dictation.as_ref().is_some_and(|d| d.continues_line);
            let Some(typed) = text::dictated(&text, continues_line) else {
                self.resume_if_paused();
                return;
            };
            // Said over what is playing: it is theirs that is wanted now.
            self.hush().await;
            if let Some(d) = self.dictation.as_mut() {
                // Known now, not when it has been typed: the next thing said
                // may be heard before this has landed.
                d.continues_line = !typed.ends_with(['\n', '\r']);
                d.queue.push_back(typed);
            }
            self.settle_dictation().await;
        }
    }

    /// (17) Whatever of ours is playing or held is let go: they are talking,
    /// and it was not that they wanted to hear.
    async fn hush(&mut self) {
        if self.audio_outstanding() || self.paused {
            self.clear_audio();
            self.cut_reply().await;
        }
    }

    /// (17) It is over, once what was said before is typed.
    async fn end_dictation(&mut self, then: AfterDictation) {
        if let Some(d) = self.dictation.as_mut()
            && d.then.is_none()
        {
            d.then = Some(then);
        }
        self.settle_dictation().await;
    }

    /// (17) Type the next stretch, if none is being typed; if there is none to
    /// type and it has been said to be over, end it.
    async fn settle_dictation(&mut self) {
        let Some(d) = self.dictation.as_mut() else { return };
        if d.typing {
            return;
        }
        if let Some(text) = d.queue.pop_front() {
            d.typing = true;
            let id = d.id;
            let typing = self.assistant.type_text(text.clone());
            let tx = self.tx.clone();
            tokio::spawn(async move {
                // Typing that panics must still be typing that ended, or the
                // dictation would wait on it for ever.
                let result = match tokio::spawn(typing).await {
                    Ok(result) => result,
                    Err(_) => Err("Typing failed.".to_string()),
                };
                let _ = tx.send(Internal::Typed { dictation: id, text, result });
            });
            return;
        }
        let Some(then) = d.then else { return };
        self.dictation = None;
        self.emit(VoiceEvent::Dictation { active: false });
        match then {
            AfterDictation::Say => {
                // Not over a turn that has begun since: it has its own words.
                if !self.ending && self.turn.as_ref().is_none_or(|t| t.done) {
                    let phrase = self.phrasebook.deal(Errand::Typed);
                    self.say(phrase.to_string());
                }
            }
            AfterDictation::Close => self.close_by_voice().await,
        }
    }

    /// (17) A stretch has been typed -- or could not be, and then nothing
    /// more is: what was waiting is dropped, the person is told, and it is over.
    async fn on_typed(&mut self, dictation: u64, text: String, result: Result<(), String>) {
        let Some(d) = self.dictation.as_mut().filter(|d| d.id == dictation) else { return };
        d.typing = false;
        match result {
            Ok(()) => {
                self.emit(VoiceEvent::Typed { text });
                self.settle_dictation().await;
            }
            Err(message) => {
                let then = d.then;
                self.dictation = None;
                self.trouble(message);
                self.say(SORRY_TYPING.to_string());
                self.emit(VoiceEvent::Dictation { active: false });
                // They had said goodbye: that stands.
                if then == Some(AfterDictation::Close) {
                    self.close_by_voice().await;
                }
            }
        }
    }

    // ---- updates from background work ------------------------------------------

    /// (13) Whether this is a gap in which an update may be said: nobody to
    /// talk over, nothing of the session's own to talk over, and nothing it is
    /// in the middle of that an update would break into.
    ///
    /// - Nobody is talking or being understood, and no words wait to begin a
    ///   turn. An update never cuts in while the person is talking.
    /// - **Muted does not matter.** Muting stops the session listening; what it
    ///   says itself -- a reply, something read aloud -- goes on playing, and
    ///   so does an update. (While muted nobody can be heard to talk over it,
    ///   but they chose that, and can unmute or press stop.)
    /// - No turn is running -- one that has ended counts, and its reply is
    ///   then all in the narrator, so "nothing outstanding" below is also
    ///   "the reply has played".
    /// - No confirmation is waiting, whether it is asked aloud or on a card:
    ///   a question has to be the last thing they heard.
    /// - Nothing is being read aloud or about to be, and nothing of the
    ///   session's own is queued, being made or playing.
    /// - The conversation is **not ending**. The goodbye is the last thing
    ///   said; an update after it would keep the person on a call they have
    ///   just been told is over. It stays queued, and is said if they talk
    ///   again and the conversation goes on. The goodbye logic does not look
    ///   at updates, so one never holds it up.
    /// - **Nothing is being dictated** (17). Every word they say is going
    ///   onto a page, and an update said into the middle of it would be
    ///   heard as a break in what they were saying, and be typed. It waits
    ///   for the dictation to be over.
    fn at_a_gap(&self) -> bool {
        !self.stopping
            && !self.ending
            && self.dictation.is_none()
            && !self.speaking
            && !self.paused
            && self.understanding == 0
            && self.pending_prompt.is_none()
            && self.turn.as_ref().is_none_or(|t| t.done)
            && self.confirm.is_none()
            && self.reading.is_none()
            && self.to_read.is_empty()
            && !self.audio_outstanding()
    }

    /// (13) Say the waiting updates if this is the gap for it, after the beat
    /// of silence that follows whatever was last played -- or note when that
    /// beat is up, so the loop wakes for it. Called after every wake.
    fn settle_updates(&mut self) {
        if self.updates.is_empty() || !self.at_a_gap() {
            self.update_at = None;
            return;
        }
        // The end of the last sentence may still be in the air, and the person
        // who is about to answer it has not had their moment: the beat the
        // echo check allows for is also the beat they are given.
        if let Some(at) = self.last_played.map(|at| at + ECHO_TAIL)
            && at > Instant::now()
        {
            self.update_at = Some(at);
            return;
        }
        self.update_at = None;
        self.say_updates();
    }

    /// (13) Say everything waiting, together, as the session's own speech:
    /// not part of any reply, and in the echo record like anything said. Not
    /// said again if the person talks over it. Past [`MAX_SAID_TOGETHER`] the
    /// rest are counted, not read.
    fn say_updates(&mut self) {
        let said: Vec<Vec<String>> = self
            .updates
            .drain(..)
            .map(|update| sentences(&update))
            .filter(|parts| !parts.is_empty())
            .collect();
        if said.is_empty() {
            return;
        }
        let total = said.len();
        self.say(text::update_lead(total).to_string());
        for sentence in said.into_iter().take(MAX_SAID_TOGETHER).flatten() {
            self.say(sentence);
        }
        if total > MAX_SAID_TOGETHER {
            self.say(text::more_updates(total - MAX_SAID_TOGETHER));
        }
    }

    /// (9) Cancel any turn, clear what is queued, cut the reply, and say so.
    async fn stop(&mut self, error: Option<String>) {
        self.stopping = true;
        // 17. What was being typed is the last of it; the interface is told
        // it is over before the session is.
        let dictating = self.dictation.take().is_some();
        self.pending_prompt = None;
        self.updates.clear();
        self.update_at = None;
        self.confirm = None;
        self.reading = None;
        self.to_read.clear();
        self.set_working(false);
        if let Some(t) = self.turn.as_mut()
            && !t.done
        {
            t.cancelling = true;
            t.cancel_landed = self.assistant.cancel();
        }
        self.clear_audio();
        // The turn writes its reply down as it ends, so the reply is not
        // rewritten until it has. The wait is bounded: a turn that will not
        // end is not worth holding the end of the session for.
        let deadline = Instant::now() + STOP_TIMEOUT;
        while self.turn.as_ref().is_some_and(|t| !t.done) {
            match tokio::time::timeout_at(deadline, self.internal.recv()).await {
                Ok(Some(message @ (Internal::Agent { .. } | Internal::TurnDone { .. }))) => {
                    self.on_internal(message).await;
                }
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => break,
            }
        }
        self.cut_reply().await;
        if dictating {
            self.emit(VoiceEvent::Dictation { active: false });
        }
        self.emit(VoiceEvent::Ended { error });
    }

    // ---- the turn's events ---------------------------------------------------

    /// 2, 3, 6, 7 and 8: what a turn says, as it says it.
    fn on_agent(&mut self, turn: u64, event: AgentEvent) {
        // The screen sees everything, whether or not it is spoken -- the
        // reply without its marks.
        self.show(turn, &event);
        let Some(t) = self.turn.as_mut().filter(|t| t.id == turn) else { return };
        if let AgentEvent::Started { message_id } = &event {
            t.message_id.get_or_insert_with(|| message_id.clone());
            // A turn stopped before it had registered cannot be cancelled;
            // asked again, now that it has.
            if t.cancelling && !t.cancel_landed {
                t.cancel_landed = self.assistant.cancel();
            }
        }
        if t.cancelling {
            return;
        }
        match event {
            AgentEvent::Delta { text } => {
                for sentence in t.splitter.push(&text) {
                    self.enqueue_reply(sentence);
                }
            }
            // Nothing is said twice: the splitter hands out only what it has
            // not already.
            AgentEvent::Retrying { text } => {
                for sentence in t.splitter.replace(&text) {
                    self.enqueue_reply(sentence);
                }
            }
            AgentEvent::Finished { .. } => {
                let tail = t.splitter.finish();
                t.flushed = true;
                self.confirm = None;
                if let Some(tail) = tail {
                    self.enqueue_reply(tail);
                }
                self.narrator.flush();
                self.heard_whole();
            }
            AgentEvent::Failed { message } => {
                self.confirm = None;
                self.turn_failed(message);
            }
            // 6. Something is about to take a while: a few words for it, if
            // this is a moment for them -- after whatever the model wrote
            // before the call, which is a moment for its own.
            AgentEvent::ToolPreparing { name, .. } => {
                self.text_before_a_tool();
                self.tool_phrase(&name);
            }
            AgentEvent::ToolStarted { call_id, name, .. } => {
                self.resolve_confirmation(&call_id);
                self.text_before_a_tool();
                self.tool_phrase(&name);
            }
            AgentEvent::ToolFinished { call_id, .. } => self.resolve_confirmation(&call_id),
            AgentEvent::ConfirmationRequired { call_id, name, subject, kind, .. } => {
                self.begin_confirmation(call_id, &name, kind, subject);
            }
            AgentEvent::Started { .. } | AgentEvent::Thinking { .. } => {}
        }
    }

    /// Tell the screen about `event`, from turn `turn`. The reply's text is
    /// shown as [`script::shown`] has it, a piece at a time: a mark is held
    /// back until it closes, and whatever is held is let go before the turn
    /// is said to be over.
    fn show(&mut self, turn: u64, event: &AgentEvent) {
        let shown = self.shown.entry(turn).or_default();
        let event = match event {
            AgentEvent::Delta { text } => {
                let text = shown.push(text);
                if text.is_empty() {
                    return;
                }
                AgentEvent::Delta { text }
            }
            AgentEvent::Retrying { text } => AgentEvent::Retrying { text: shown.replace(text) },
            AgentEvent::Finished { .. } | AgentEvent::Failed { .. } => {
                let rest = shown.finish();
                self.shown.remove(&turn);
                if !rest.is_empty() {
                    self.emit(VoiceEvent::Agent { event: AgentEvent::Delta { text: rest } });
                }
                event.clone()
            }
            other => other.clone(),
        };
        self.emit(VoiceEvent::Agent { event });
    }

    // ---- saying something while it works -----------------------------------

    /// (3) A tool call ends the text before it, so whatever the splitter was
    /// holding back to see what came next is a sentence now. Held, "Let me
    /// check your calendar." waited for the words after the call, and was
    /// said in front of the answer, long after it was meant.
    fn text_before_a_tool(&mut self) {
        let Some(t) = self.turn.as_mut() else { return };
        if let Some(tail) = t.splitter.finish() {
            self.enqueue_reply(tail);
        }
        // Nor does it wait for more to be said with it: nothing comes until
        // the tool is done.
        self.narrator.flush();
    }

    /// (6) A tool is about to run. Ending the conversation takes no time, and
    /// "One moment" -- or "Hmm, let me think" while the goodbye is written --
    /// says the opposite of what is happening.
    ///
    /// Nor for handing over the microphone (17): "Okay, one sec." in front of
    /// "Go ahead." has them waiting for nothing.
    fn tool_phrase(&mut self, tool: &str) {
        if tool != super::END_TOOL && tool != super::DICTATE_TOOL {
            self.fill(Errand::of(tool));
        } else if let Some(t) = self.turn.as_mut() {
            t.waited = true;
        }
    }

    /// (6) When the turn under way, having said nothing at all, has waited
    /// long enough for a few words to be said for it. Until then the working
    /// sound waits too.
    fn filler_at(&self) -> Option<Instant> {
        let after = self.pacing.filler_after?;
        let t =
            self.turn.as_ref().filter(|t| !t.done && !t.cancelling && !t.spoken && !t.waited)?;
        Some(t.began + after)
    }

    /// (6) That moment has come: "Hmm, let me think." -- unless it is not a
    /// moment for words after all, when the working sound has it.
    fn think_aloud(&mut self) {
        if let Some(t) = self.turn.as_mut() {
            t.waited = true;
        }
        self.fill(Errand::Thinking);
    }

    /// (6) Say a few words for what the assistant is busy with, if this is a
    /// moment for them, and have the next for the same errand rehearsed.
    fn fill(&mut self, errand: Errand) {
        if !self.may_fill() {
            return;
        }
        let phrase = self.phrasebook.deal(errand);
        if let Some(t) = self.turn.as_mut() {
            t.phrases += 1;
        }
        self.say(phrase.to_string());
        if self.pacing.filler_after.is_some() {
            let next = self.phrasebook.peek(errand);
            self.to_rehearse.push(next);
        }
    }

    /// (6) Whether a phrase may be said now. Only for a turn still working,
    /// with nothing else being said or about to be, nobody talking or being
    /// understood, and no question waiting on them. The first words of a
    /// turn may come at once -- its reply's count, so a model that said "let
    /// me check" itself is not echoed -- and later ones only once the working
    /// sound has had the floor for [`AGAIN_AFTER`].
    fn may_fill(&self) -> bool {
        let Some(t) = self.turn.as_ref() else { return false };
        if t.done || t.cancelling || t.failed || t.phrases >= MAX_PHRASES {
            return false;
        }
        if self.stopping
            || self.speaking
            || self.understanding > 0
            || self.confirm.is_some()
            || self.audio_outstanding()
        {
            return false;
        }
        !t.spoken || self.last_played.is_some_and(|at| at.elapsed() >= self.pacing.again_after)
    }

    // ---- confirmations -------------------------------------------------------

    /// (7) A call is waiting on a person.
    fn begin_confirmation(&mut self, call_id: String, tool: &str, kind: String, subject: String) {
        let voice = confirm::may_answer_aloud(&kind, tool, &subject);
        let question = voice.then(|| confirm::question(&kind, &subject));
        self.confirm = Some(Confirm {
            call_id,
            kind,
            subject,
            voice,
            asked: false,
            question: None,
            played_at: None,
            unclear: 0,
        });
        match question {
            Some(question) => {
                let id = self.enqueue(question, Kind::Question);
                if let Some(c) = self.confirm.as_mut() {
                    c.question = Some(id);
                }
            }
            // Only a click can answer it, and the card is on screen.
            None => {
                let line = self.approval_line();
                self.say(line)
            }
        }
    }

    /// Whether a spoken question is out and its answer is awaited.
    fn asking(&self) -> bool {
        self.confirm.as_ref().is_some_and(|c| c.voice && c.asked)
    }

    /// The question somebody starting to talk now could be answering: one that
    /// has been out for long enough that it is not what is heard.
    fn answerable_question(&self) -> Option<u64> {
        let c = self.confirm.as_ref().filter(|c| c.voice && c.asked)?;
        c.played_at.filter(|at| at.elapsed() >= ANSWER_GRACE)?;
        c.question
    }

    /// Whether the end of what was last played may still be coming back.
    fn tail_in_the_air(&self) -> bool {
        self.last_played.is_some_and(|at| at.elapsed() < ECHO_TAIL)
    }

    fn answer_confirmation(&mut self, answer: ConfirmAnswer) {
        if let Some(c) = self.confirm.take() {
            self.assistant.answer(&c.call_id, answer);
        }
        self.resume_if_paused();
    }

    /// Something that was no answer: ask once more, and then leave it to the
    /// click.
    fn ask_again_or_click(&mut self) {
        let Some(c) = self.confirm.as_mut() else { return };
        c.unclear += 1;
        c.asked = false;
        c.played_at = None;
        if c.unclear == 1 {
            let question = confirm::question(&c.kind, &c.subject);
            let id = self.enqueue(question, Kind::Question);
            if let Some(c) = self.confirm.as_mut() {
                c.question = Some(id);
            }
        } else {
            self.fall_back_to_click();
        }
    }

    fn fall_back_to_click(&mut self) {
        if let Some(c) = self.confirm.as_mut() {
            c.voice = false;
        }
        let line = self.approval_line();
        self.say(line);
    }

    /// What is said of a question only a click can answer: what it is about,
    /// from its sanitised subject, and where the card is.
    fn approval_line(&self) -> String {
        match &self.confirm {
            Some(c) => confirm::approval_line(self.needs_a_click, &c.kind, &c.subject),
            None => self.needs_a_click.to_string(),
        }
    }

    /// The card was answered where it is drawn, or the call ran or failed
    /// without it: nothing is being waited on.
    fn resolve_confirmation(&mut self, call_id: &str) {
        if self.confirm.as_ref().is_some_and(|c| c.call_id == call_id) {
            self.confirm = None;
        }
    }

    // ---- speaking --------------------------------------------------------------

    fn audio_outstanding(&self) -> bool {
        self.narrator.outstanding()
    }

    /// Queue a sentence of the reply. The splitter hands out sentences already
    /// made speakable, so they are not put through [`text::speakable`] a
    /// second time. Nothing to say, nothing queued.
    fn enqueue_reply(&mut self, sentence: String) {
        let text = sentence.trim().to_string();
        if text.is_empty() {
            return;
        }
        if let Some(t) = self.turn.as_mut() {
            t.reply_total += 1;
        }
        self.enqueue(text, Kind::Reply);
    }

    /// Say something of the session's own: not part of the reply.
    fn say(&mut self, text: String) {
        self.enqueue(text, Kind::Own);
    }

    /// (3) The narrator starts on it as soon as it may, and holds it back while
    /// the transport already has enough.
    ///
    /// Only the model's reply is said with its marks (`{word|respelling}`):
    /// a question about a call, something read aloud, an update, the
    /// session's own words are said as written, so that a stranger's text in
    /// any of them cannot have the voice say what is not there. See
    /// [`script`].
    fn enqueue(&mut self, text: String, kind: Kind) -> u64 {
        if let Some(t) = self.turn.as_mut().filter(|t| !t.done) {
            t.spoken = true;
        }
        let text = if kind == Kind::Reply { text } else { script::inert(&text) };
        self.narrator.say(text, kind)
    }

    fn on_synthesised(&mut self, done: Synthesised) {
        match self.narrator.finished(done) {
            Narrated::Ready { sentence, speech } => {
                self.said.push_back((Instant::now(), script::shown(&sentence.text)));
                self.send(VoiceOutput::Play {
                    utterance: sentence.id,
                    samples: speech.samples,
                    sample_rate: speech.sample_rate,
                });
                // Somebody began talking after what was playing had ended:
                // this must not start over them.
                if self.speaking && !self.paused {
                    self.paused = true;
                    self.narrator.pause();
                    self.send(VoiceOutput::Pause);
                }
            }
            // 8. A sentence that cannot be said is skipped.
            Narrated::Failed { sentence, error } => {
                if let Some(e) = error {
                    self.trouble(e.message);
                }
                // Never going to be played, so its not being heard says nothing
                // about whether the person stopped listening: the reply on
                // screen stays whole.
                if sentence.tag == Kind::Reply
                    && let Some(t) = self.turn.as_mut()
                {
                    t.reply_total = t.reply_total.saturating_sub(1);
                    self.heard_whole();
                }
                if sentence.tag == Kind::Reading {
                    self.read_one();
                }
                self.skipped(&sentence);
            }
            // Cleared since: what was asked for is not wanted.
            Narrated::Stale => {}
        }
    }

    fn skipped(&mut self, sentence: &Sentence<Kind>) {
        // A question that cannot be asked is not going to be answered.
        if sentence.tag == Kind::Question
            && self.confirm.as_ref().is_some_and(|c| c.question == Some(sentence.id))
        {
            self.fall_back_to_click();
        }
    }

    /// The transport says `utterance` has played, and so has everything
    /// before it.
    fn on_played(&mut self, utterance: u64) {
        // Cleared since, or never sent: it names nothing, and nothing comes
        // back.
        for sentence in self.narrator.played(utterance) {
            self.last_played = Some(Instant::now());
            match sentence.tag {
                Kind::Reply => {
                    if let Some(t) = self.turn.as_mut() {
                        t.reply_played += 1;
                        t.heard.push(script::shown(&sentence.text));
                    }
                    self.heard_whole();
                }
                Kind::Question => {
                    if let Some(c) = self.confirm.as_mut()
                        && c.question == Some(sentence.id)
                    {
                        c.asked = true;
                        c.played_at = Some(Instant::now());
                    }
                }
                Kind::Reading => self.read_one(),
                Kind::Own => {}
            }
        }
    }

    // ---- reading aloud -----------------------------------------------------

    /// (11) Start on the next thing the turn asked to have read, if nothing
    /// is being read.
    fn read_next(&mut self) {
        if self.reading.is_none()
            && let Some(what) = self.to_read.pop_front()
        {
            self.start_reading(what);
        }
    }

    /// (11) Open what a turn asked to have read aloud. Its text may take a
    /// moment -- an article fetched, a model asked -- so it is opened on a
    /// task of its own, and the reply plays meanwhile.
    fn start_reading(&mut self, what: ReadAloud) {
        if self.stopping {
            return;
        }
        let id = self.next_reading;
        self.next_reading += 1;
        let opening = self.assistant.open_reading(what);
        let tx = self.tx.clone();
        let mut reading = Reading::new(id);
        reading.task = Some(
            tokio::spawn(async move {
                let result = opening.await;
                let _ = tx.send(Internal::ReadingOpened { reading: id, result });
            })
            .abort_handle(),
        );
        self.reading = Some(reading);
    }

    fn on_reading_opened(&mut self, id: u64, result: CommandResult<PieceStream>) {
        let Some(reading) = self.reading.as_mut().filter(|r| r.id == id) else { return };
        let mut pieces = match result {
            Ok(pieces) => pieces,
            Err(e) => {
                // Said, since they asked for it out loud: in its own words
                // when those are meant for a person ("There is nothing in
                // this email to read."), and plainly when they are not.
                self.reading = None;
                self.trouble(e.message.clone());
                let said = if e.code == codes::INVALID { e.message } else { COULD_NOT_READ.into() };
                self.say(said);
                self.read_next();
                return;
            }
        };
        // One piece for every permit: the session hands them out as it wants
        // more, so nothing is written far ahead of what is heard.
        let more = Arc::new(Semaphore::new(0));
        let permits = more.clone();
        let tx = self.tx.clone();
        reading.more = Some(more);
        reading.task = Some(
            tokio::spawn(async move {
                loop {
                    let Ok(permit) = permits.acquire().await else { return };
                    permit.forget();
                    let piece = pieces.next().await;
                    let last = !matches!(piece, Some(Ok(_)));
                    if tx.send(Internal::ReadingPiece { reading: id, piece }).is_err() || last {
                        return;
                    }
                }
            })
            .abort_handle(),
        );
        self.read_on();
    }

    fn on_reading_piece(&mut self, id: u64, piece: Option<CommandResult<Piece>>) {
        let Some(reading) = self.reading.as_mut().filter(|r| r.id == id) else { return };
        reading.asked = false;
        let mut said = Vec::new();
        let mut failed = None;
        match piece {
            Some(Ok(piece)) => {
                if piece.part != reading.part {
                    said.extend(reading.splitter.finish());
                    reading.splitter = SentenceSplitter::new();
                    reading.part = piece.part;
                }
                said.extend(reading.splitter.push(&script::inert(&piece.text)));
            }
            Some(Err(e)) => {
                said.extend(reading.splitter.finish());
                reading.ended = true;
                failed = Some(e.message);
            }
            None => {
                said.extend(reading.splitter.finish());
                reading.ended = true;
            }
        }
        for sentence in said {
            let text = sentence.trim().to_string();
            if text.is_empty() {
                continue;
            }
            if let Some(reading) = self.reading.as_mut() {
                reading.queued += 1;
                reading.read_any = true;
            }
            self.enqueue(text, Kind::Reading);
        }
        if self.reading.as_ref().is_some_and(|r| r.ended) {
            self.narrator.flush();
        }
        if let Some(message) = failed {
            let any = self.reading.as_ref().is_some_and(|r| r.read_any);
            self.trouble(message);
            self.say(if any { COULD_NOT_FINISH } else { COULD_NOT_READ }.to_string());
        }
        self.read_on();
    }

    /// One sentence of what is being read has played, or could not be said.
    fn read_one(&mut self) {
        if let Some(reading) = self.reading.as_mut() {
            reading.queued = reading.queued.saturating_sub(1);
        }
        self.read_on();
    }

    /// Ask for more of what is being read, if little enough of it is waiting
    /// to be played; let it go once all of it has been.
    fn read_on(&mut self) {
        let Some(reading) = self.reading.as_mut() else { return };
        if reading.finished() {
            self.reading = None;
            self.read_next();
            return;
        }
        if reading.ended || reading.asked || reading.queued >= READ_AHEAD {
            return;
        }
        if let Some(more) = &reading.more {
            reading.asked = true;
            more.add_permits(1);
        }
    }

    /// Throw away everything queued, being synthesised or held by the
    /// transport.
    fn clear_audio(&mut self) {
        self.narrator.clear();
        self.paused = false;
        self.send(VoiceOutput::Clear);
    }

    /// Let held playback go on, unless somebody is talking again by now: their
    /// next words decide.
    fn resume_if_paused(&mut self) {
        if self.paused && !self.speaking {
            self.paused = false;
            self.narrator.resume();
            self.send(VoiceOutput::Resume);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::detect::{Detected, SpeechDetector};
    use crate::speech::synth::{Speech, Synthesiser};
    use crate::speech::utterance::{HeardWords, UtteranceTranscriber};
    use crate::voice::BoxFuture;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use tokio::sync::Notify;

    // ---- the fakes ---------------------------------------------------------

    /// Sentinel audio: `[1]` is somebody starting to talk, `[2]` their stopping.
    struct FakeDetector {
        modes: Arc<Mutex<Vec<DetectorMode>>>,
    }

    impl SpeechDetector for FakeDetector {
        fn push(&mut self, samples: &[i16]) -> Vec<Detected> {
            match samples {
                [1] => vec![Detected::Started],
                [2] => vec![Detected::Ended { samples: vec![2], start_ms: 0 }],
                _ => Vec::new(),
            }
        }
        fn set_mode(&mut self, mode: DetectorMode) {
            self.modes.lock().unwrap().push(mode);
        }
        fn reset(&mut self) {}
    }

    /// Hears what it is told to, one utterance at a time, as sure of it as
    /// it is told to be.
    struct FakeHearing(Mutex<VecDeque<HeardWords>>);

    impl UtteranceTranscriber for FakeHearing {
        fn hear<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<String>> {
            Box::pin(async move { Ok(self.hear_scored(samples).await?.text) })
        }

        fn hear_scored<'a>(
            &'a self,
            _samples: &'a [i16],
        ) -> BoxFuture<'a, CommandResult<HeardWords>> {
            let next = self.0.lock().unwrap().pop_front().unwrap_or_default();
            Box::pin(async move { Ok(next) })
        }
    }

    /// Says everything, at once, as long as a person would take to say it,
    /// and remembers what it was asked to.
    struct FakeSynthesiser {
        asked: Arc<Mutex<Vec<String>>>,
        /// Every sentence fails, as with a voice whose key is wrong.
        fails: Arc<AtomicBool>,
    }

    impl Synthesiser for FakeSynthesiser {
        fn synthesise<'a>(&'a self, text: &'a str) -> BoxFuture<'a, CommandResult<Speech>> {
            self.asked.lock().unwrap().push(text.to_string());
            let fails = self.fails.load(Ordering::SeqCst);
            Box::pin(async move {
                if fails {
                    return Err(CommandError::new(codes::INVALID, "the voice is unavailable"));
                }
                // Fifteen characters a second, at a thousand samples a second.
                let samples = vec![5; text.chars().count() * 1000 / 15 + 1];
                Ok(Speech { samples, sample_rate: 1000 })
            })
        }
    }

    /// What a scripted turn does: sends its events, optionally waits to be
    /// stopped or answered, then ends.
    struct Script {
        events: Vec<AgentEvent>,
        /// Wait for a cancel or an answer before ending.
        hang: bool,
        /// Send `Finished` as it ends, as a real turn does unless it failed.
        finish: Option<&'static str>,
        /// End in this error.
        error: Option<&'static str>,
    }

    #[derive(Default)]
    struct Record {
        scripts: Mutex<VecDeque<Script>>,
        prompts: Mutex<Vec<String>>,
        cancels: AtomicUsize,
        answers: Mutex<Vec<(String, ConfirmAnswer)>>,
        cuts: Mutex<Vec<(String, String)>>,
        running: AtomicBool,
        cancelled: AtomicBool,
        release: Notify,
        /// Whether each turn's words were heard with nothing of ours audible.
        clear: Mutex<Vec<bool>>,
        /// How sure the recogniser was of each turn's words, as the turn was
        /// told (`spoken_confidence`).
        confidence: Mutex<Vec<Option<f32>>>,
        /// What the next turn asks to have read aloud.
        read_aloud: Mutex<Vec<ReadAloud>>,
        /// What opening each gives, in turn: its pieces, or why not.
        reading: Mutex<VecDeque<CommandResult<Vec<Piece>>>>,
        /// What was opened to be read, and how many of its pieces were taken.
        opened: Mutex<Vec<ReadAloud>>,
        /// Every piece of what is read fails, as a model gone wrong does.
        fail_reading: Mutex<bool>,
        pulled: Arc<AtomicUsize>,
        /// How long a turn takes between one event and the next, as a model
        /// working through its tools does. None at all unless set.
        between: Mutex<Option<Duration>>,
        /// The next turn hands the microphone over to a dictation.
        dictate: AtomicBool,
        /// Everything the session asked to have typed, in order, including
        /// what could not be.
        typed: Mutex<Vec<String>>,
        /// Typing fails with this, as with nothing to type into.
        type_fails: Mutex<Option<String>>,
        /// How long typing a stretch takes, as a paste does.
        type_takes: Mutex<Option<Duration>>,
    }

    struct FakeAssistant(Arc<Record>);

    impl VoiceAssistant for FakeAssistant {
        fn turn(
            &self,
            prompt: String,
            heard_clear: bool,
            _on_screen: Option<OnScreen>,
            sink: Sink,
        ) -> BoxFuture<'static, CommandResult<TurnOutcome>> {
            let record = self.0.clone();
            record.prompts.lock().unwrap().push(prompt);
            record.clear.lock().unwrap().push(heard_clear);
            // Where the real assistant reads it: in this call.
            record.confidence.lock().unwrap().push(spoken_confidence());
            let script = record.scripts.lock().unwrap().pop_front().unwrap_or(Script {
                events: Vec::new(),
                hang: false,
                finish: Some("unscripted"),
                error: None,
            });
            record.running.store(true, Ordering::SeqCst);
            record.cancelled.store(false, Ordering::SeqCst);
            // As the real turn reads it from the calls that ran.
            let ends = script.events.iter().any(|e| {
                matches!(e, AgentEvent::ToolStarted { name, .. } if name == crate::voice::END_TOOL)
            });
            let read_aloud = std::mem::take(&mut *record.read_aloud.lock().unwrap());
            let dictate = record.dictate.swap(false, Ordering::SeqCst);
            let between = *record.between.lock().unwrap();
            Box::pin(async move {
                for (at, event) in script.events.into_iter().enumerate() {
                    if let Some(between) = between.filter(|_| at > 0) {
                        tokio::time::sleep(between).await;
                    }
                    (sink)(event);
                }
                if script.hang {
                    record.release.notified().await;
                }
                let stopped = record.cancelled.load(Ordering::SeqCst);
                record.running.store(false, Ordering::SeqCst);
                if let Some(id) = script.finish {
                    (sink)(AgentEvent::Finished { message_id: id.to_string() });
                }
                match script.error {
                    Some(message) => Err(CommandError::new(codes::AGENT, message)),
                    None => Ok(TurnOutcome {
                        stopped,
                        ended_voice: ends && !stopped,
                        read_aloud: if stopped { Vec::new() } else { read_aloud },
                        dictate: dictate && !stopped,
                    }),
                }
            })
        }

        fn cancel(&self) -> bool {
            if !self.0.running.load(Ordering::SeqCst) {
                return false;
            }
            self.0.cancels.fetch_add(1, Ordering::SeqCst);
            self.0.cancelled.store(true, Ordering::SeqCst);
            self.0.release.notify_one();
            true
        }

        fn answer(&self, call_id: &str, answer: ConfirmAnswer) -> bool {
            self.0.answers.lock().unwrap().push((call_id.to_string(), answer));
            self.0.release.notify_one();
            true
        }

        fn keep_heard(
            &self,
            message_id: String,
            heard: String,
        ) -> BoxFuture<'static, CommandResult<()>> {
            self.0.cuts.lock().unwrap().push((message_id, heard));
            Box::pin(async { Ok(()) })
        }

        fn type_text(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
            let record = self.0.clone();
            Box::pin(async move {
                let takes = *record.type_takes.lock().unwrap();
                if let Some(takes) = takes {
                    tokio::time::sleep(takes).await;
                }
                record.typed.lock().unwrap().push(text);
                let fails = record.type_fails.lock().unwrap().clone();
                match fails {
                    Some(message) => Err(message),
                    None => Ok(()),
                }
            })
        }

        fn open_reading(&self, what: ReadAloud) -> BoxFuture<'static, CommandResult<PieceStream>> {
            self.0.opened.lock().unwrap().push(what);
            let reading = self.0.reading.lock().unwrap().pop_front().unwrap_or(Ok(Vec::new()));
            let pulled = self.0.pulled.clone();
            let fails = *self.0.fail_reading.lock().unwrap();
            Box::pin(async move {
                let pieces = reading?;
                if fails {
                    let failure = CommandError::new(codes::QUICK, "the model went away");
                    return Ok(futures::stream::iter([Err(failure)]).boxed());
                }
                let stream = futures::stream::iter(pieces).map(move |piece| {
                    pulled.fetch_add(1, Ordering::SeqCst);
                    Ok(piece)
                });
                Ok(stream.boxed())
            })
        }
    }

    // ---- the rig -----------------------------------------------------------

    const FIRST: &str = "The weather today is sunny and quite warm in town.";
    const SECOND: &str = "Tomorrow it will rain heavily for most of the afternoon.";

    fn started(id: &str) -> AgentEvent {
        AgentEvent::Started { message_id: id.to_string() }
    }

    fn delta(text: &str) -> AgentEvent {
        AgentEvent::Delta { text: text.to_string() }
    }

    /// A reply that has said two whole sentences and begun a third, and is
    /// still going until somebody stops it.
    fn long_reply() -> Script {
        Script {
            events: vec![started("m1"), delta(&format!("{FIRST} {SECOND} And on the"))],
            hang: true,
            finish: Some("m1"),
            error: None,
        }
    }

    fn short_reply(id: &'static str, text: &str) -> Script {
        Script {
            events: vec![started(id), delta(text)],
            hang: false,
            finish: Some(id),
            error: None,
        }
    }

    /// A reply that ends the conversation, as a model calling
    /// [`crate::voice::END_TOOL`] and then saying goodbye does.
    fn goodbye(id: &'static str, text: &str) -> Script {
        Script {
            events: vec![
                started(id),
                AgentEvent::ToolPreparing {
                    call_id: "end".into(),
                    name: crate::voice::END_TOOL.into(),
                },
                AgentEvent::ToolStarted {
                    call_id: "end".into(),
                    name: crate::voice::END_TOOL.into(),
                    arguments: serde_json::json!({}),
                },
                delta(text),
            ],
            hang: false,
            finish: Some(id),
            error: None,
        }
    }

    fn confirmation(kind: &str, subject: &str) -> Script {
        confirmation_for("web_search", kind, subject)
    }

    fn confirmation_for(tool: &str, kind: &str, subject: &str) -> Script {
        Script {
            events: vec![
                started("m1"),
                AgentEvent::ConfirmationRequired {
                    call_id: "c1".to_string(),
                    name: tool.to_string(),
                    subject: subject.to_string(),
                    arguments: serde_json::json!({}),
                    kind: kind.to_string(),
                    site: None,
                    can_park: false,
                },
            ],
            hang: true,
            finish: Some("m1"),
            error: None,
        }
    }

    struct Rig {
        link: VoiceLink,
        record: Arc<Record>,
        asked: Arc<Mutex<Vec<String>>>,
        modes: Arc<Mutex<Vec<DetectorMode>>>,
        voice_fails: Arc<AtomicBool>,
        seen: Vec<VoiceOutput>,
    }

    /// What most tests run with: nothing said before there is something to
    /// say, and the working sound from the start, as before there were
    /// fillers. A tool phrase still comes, once in a turn this quick.
    const QUIET: Pacing =
        Pacing { filler_after: None, again_after: AGAIN_AFTER, first_wait: Duration::ZERO };

    impl Rig {
        /// A session whose assistant plays `scripts` in turn and whose
        /// microphone hears `heard` in turn.
        async fn start(scripts: Vec<Script>, heard: &[&str]) -> Rig {
            Self::start_paced(scripts, heard, QUIET).await
        }

        /// [`Rig::start`], saying things of its own on `pacing`.
        async fn start_paced(scripts: Vec<Script>, heard: &[&str], pacing: Pacing) -> Rig {
            let heard = heard
                .iter()
                .map(|h| HeardWords { text: h.to_string(), confidence: None })
                .collect();
            Self::start_hearing(scripts, heard, pacing).await
        }

        /// [`Rig::start_paced`], with a microphone that hears `heard` in turn,
        /// as sure of each as it says.
        async fn start_hearing(
            scripts: Vec<Script>,
            heard: Vec<HeardWords>,
            pacing: Pacing,
        ) -> Rig {
            let record = Arc::new(Record::default());
            record.scripts.lock().unwrap().extend(scripts);
            let asked = Arc::new(Mutex::new(Vec::new()));
            let modes = Arc::new(Mutex::new(Vec::new()));
            let voice_fails = Arc::new(AtomicBool::new(false));
            let live = LiveTranscription::start(
                Box::new(FakeDetector { modes: modes.clone() }),
                Arc::new(FakeHearing(Mutex::new(heard.into()))),
            );
            let link = spawn_with(
                VoiceParts {
                    live,
                    synthesiser: Arc::new(FakeSynthesiser {
                        asked: asked.clone(),
                        fails: voice_fails.clone(),
                    }),
                    assistant: Arc::new(FakeAssistant(record.clone())),
                    needs_a_click: confirm::NEEDS_A_CLICK,
                },
                pacing,
            );
            let mut rig = Rig { link, record, asked, modes, voice_fails, seen: Vec::new() };
            rig.until("the first state", |o| is_state(o, VoiceState::Listening)).await;
            rig
        }

        fn send(&self, input: VoiceInput) {
            self.link.input.send(input).expect("the session is listening");
        }

        /// Somebody starts talking.
        fn begin(&self) {
            self.send(VoiceInput::Audio(vec![1]));
        }

        /// ... and stops.
        fn end(&self) {
            self.send(VoiceInput::Audio(vec![2]));
        }

        fn talk(&self) {
            self.begin();
            self.end();
        }

        async fn next(&mut self) -> Option<VoiceOutput> {
            tokio::time::timeout(Duration::from_secs(5), self.link.output.recv())
                .await
                .expect("timed out waiting for the session")
        }

        /// Read outputs, keeping them, until `hit`. Its index in `seen`.
        async fn until(&mut self, what: &str, hit: impl Fn(&VoiceOutput) -> bool) -> usize {
            loop {
                let output = self
                    .next()
                    .await
                    .unwrap_or_else(|| panic!("the session ended waiting for {what}"));
                let found = hit(&output);
                self.seen.push(output);
                if found {
                    return self.seen.len() - 1;
                }
            }
        }

        /// The id of the next sentence played.
        async fn next_play(&mut self) -> u64 {
            let at =
                self.until("a sentence to play", |o| matches!(o, VoiceOutput::Play { .. })).await;
            match &self.seen[at] {
                VoiceOutput::Play { utterance, .. } => *utterance,
                _ => unreachable!(),
            }
        }

        /// Report everything played until the session is listening again.
        async fn play_out(&mut self) {
            loop {
                let output = self.next().await.expect("the session ended");
                let (play, done) = match &output {
                    VoiceOutput::Play { utterance, .. } => (Some(*utterance), false),
                    other => (None, is_state(other, VoiceState::Listening)),
                };
                self.seen.push(output);
                if let Some(utterance) = play {
                    self.send(VoiceInput::Played { utterance });
                }
                if done {
                    return;
                }
            }
        }

        /// Keep whatever the session has put out already, without waiting for
        /// more.
        fn drain(&mut self) {
            while let Ok(output) = self.link.output.try_recv() {
                self.seen.push(output);
            }
        }

        fn states(&self) -> Vec<VoiceState> {
            self.seen
                .iter()
                .filter_map(|o| match o {
                    VoiceOutput::Event(VoiceEvent::State { state }) => Some(*state),
                    _ => None,
                })
                .collect()
        }

        fn events(&self) -> Vec<&VoiceEvent> {
            self.seen
                .iter()
                .filter_map(|o| match o {
                    VoiceOutput::Event(event) => Some(event),
                    _ => None,
                })
                .collect()
        }

        fn heard_texts(&self) -> Vec<String> {
            self.events()
                .into_iter()
                .filter_map(|e| match e {
                    VoiceEvent::Heard { text } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        }

        fn count(&self, what: impl Fn(&VoiceOutput) -> bool) -> usize {
            self.seen.iter().filter(|o| what(o)).count()
        }

        fn said(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }

        fn answers(&self) -> Vec<(String, ConfirmAnswer)> {
            self.record.answers.lock().unwrap().clone()
        }
    }

    fn is_state(output: &VoiceOutput, want: VoiceState) -> bool {
        matches!(output, VoiceOutput::Event(VoiceEvent::State { state }) if *state == want)
    }

    fn in_order(states: &[VoiceState], want: &[VoiceState]) -> bool {
        let mut wanted = want.iter();
        let mut next = wanted.next();
        for state in states {
            if Some(state) == next {
                next = wanted.next();
            }
        }
        next.is_none()
    }

    async fn eventually(what: &str, check: impl Fn() -> bool) {
        for _ in 0..200 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never became true: {what}");
    }

    // ---- the tests ---------------------------------------------------------

    #[tokio::test]
    async fn a_plain_exchange() {
        let mut rig = Rig::start(
            vec![short_reply("m1", &format!("{FIRST} {SECOND}"))],
            &["what is the weather"],
        )
        .await;
        rig.talk();
        rig.play_out().await;

        assert!(
            in_order(
                &rig.states(),
                &[
                    VoiceState::Listening,
                    VoiceState::Hearing,
                    VoiceState::Understanding,
                    VoiceState::Thinking,
                    VoiceState::Speaking,
                    VoiceState::Listening,
                ]
            ),
            "{:?}",
            rig.states()
        );
        assert_eq!(rig.heard_texts(), ["what is the weather"]);
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather"]);
        assert_eq!(rig.said().join(" "), format!("{FIRST} {SECOND}"));
        // The words came back before the audio, and the turn's own events
        // reached the screen.
        let heard_at =
            rig.events().iter().position(|e| matches!(e, VoiceEvent::Heard { .. })).expect("heard");
        let started_at = rig
            .events()
            .iter()
            .position(|e| matches!(e, VoiceEvent::Agent { event: AgentEvent::Started { .. } }))
            .expect("started");
        assert!(heard_at < started_at);
        // Everything was heard, so the stored reply is left alone.
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::ReplyCut { .. }))), 0);
        assert!(rig.record.cuts.lock().unwrap().is_empty());
        // The detector was guarded while it spoke, and is open again.
        let modes = rig.modes.clone();
        eventually("guarded then open", move || {
            let modes = modes.lock().unwrap();
            modes.contains(&DetectorMode::Guarded) && modes.last() == Some(&DetectorMode::Open)
        })
        .await;
    }

    #[tokio::test]
    async fn a_barge_in_that_was_only_an_echo_resumes() {
        let mut rig = Rig::start(vec![long_reply()], &["what is the weather", FIRST]).await;
        rig.talk();
        rig.next_play().await;
        // Something that is the assistant's own sentence comes back.
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the resume", |o| matches!(o, VoiceOutput::Resume)).await;

        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0, "the turn went on");
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 0);
        assert_eq!(rig.heard_texts(), ["what is the weather"], "nothing new was announced");
    }

    #[tokio::test]
    async fn a_barge_in_with_real_words_cuts_the_reply_and_starts_a_new_turn() {
        let mut rig = Rig::start(
            vec![long_reply(), short_reply("m2", "Your calendar is free all day tomorrow.")],
            &["what is the weather", "actually tell me about my calendar tomorrow"],
        )
        .await;
        rig.talk();
        // Two sentences are with the transport; only the first is heard.
        let first = rig.next_play().await;
        rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: first });
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the new turn", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text })
                if text == "actually tell me about my calendar tomorrow")
        })
        .await;

        let order: Vec<&str> = rig
            .seen
            .iter()
            .filter_map(|o| match o {
                VoiceOutput::Pause => Some("pause"),
                VoiceOutput::Clear => Some("clear"),
                VoiceOutput::Event(VoiceEvent::ReplyCut { .. }) => Some("cut"),
                VoiceOutput::Event(VoiceEvent::Heard { .. }) => Some("heard"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["heard", "pause", "clear", "cut", "heard"]);
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
        // What was kept is exactly what played: the first sentence.
        let first_said = rig.said()[0].clone();
        assert_eq!(*rig.record.cuts.lock().unwrap(), [("m1".to_string(), first_said.clone())]);
        assert!(rig.events().iter().any(|e| matches!(
            e, VoiceEvent::ReplyCut { message_id, text } if message_id == "m1" && *text == first_said
        )));
        assert_eq!(
            *rig.record.prompts.lock().unwrap(),
            ["what is the weather", "actually tell me about my calendar tomorrow"]
        );
        rig.play_out().await;
    }

    #[tokio::test]
    async fn sentences_behind_the_first_are_said_together_and_a_clip_cut_off_was_not_heard() {
        // Three whole sentences at once, and the reply still going.
        let reply = Script {
            events: vec![
                started("m1"),
                delta(&format!("{FIRST} Then it clears. By evening it is dry. And on")),
            ],
            hang: true,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(
            vec![reply, short_reply("m2", "Your calendar is free all day tomorrow.")],
            &["what is the weather", "actually tell me about my calendar tomorrow"],
        )
        .await;
        rig.talk();
        let first = rig.next_play().await;
        rig.next_play().await;
        // The first alone, as soon as it could be; the two behind it together.
        assert_eq!(rig.said(), [FIRST, "Then it clears. By evening it is dry."]);

        // The first is heard, and the clip behind it is talked over.
        rig.send(VoiceInput::Played { utterance: first });
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the new turn", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text })
                if text == "actually tell me about my calendar tomorrow")
        })
        .await;
        // Neither sentence of the clip was heard, so neither is kept.
        assert_eq!(*rig.record.cuts.lock().unwrap(), [("m1".to_string(), FIRST.to_string())]);
        rig.play_out().await;
    }

    #[tokio::test]
    async fn the_screen_and_what_was_heard_have_the_words_and_the_voice_the_marks() {
        let marked = "Say hello to {Siobhan|shiv-AWN} for me, it has been a while.";
        let mut rig = Rig::start(
            vec![Script {
                events: vec![
                    started("m1"),
                    delta("Say hello to {Sio"),
                    delta("bhan|shiv-AWN} for me, it has been a while. "),
                    delta(SECOND),
                    delta(" And then"),
                ],
                hang: true,
                finish: Some("m1"),
                error: None,
            }],
            &["say hello", "stop"],
        )
        .await;
        rig.talk();
        let first = rig.next_play().await;
        rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: first });
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the cut", |o| matches!(o, VoiceOutput::Event(VoiceEvent::ReplyCut { .. })))
            .await;

        // The voice was handed the mark, to say the name as it is said.
        assert_eq!(rig.said()[0], marked);
        // The screen was shown the name, a piece at a time.
        let shown: String = rig
            .events()
            .iter()
            .filter_map(|e| match e {
                VoiceEvent::Agent { event: AgentEvent::Delta { text } } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(shown.starts_with("Say hello to Siobhan for me, it has been a while. "), "{shown}");
        assert!(!shown.contains('{') && !shown.contains("shiv"), "{shown}");
        // And what is kept of the reply is what was heard: the words.
        assert_eq!(
            *rig.record.cuts.lock().unwrap(),
            [("m1".to_string(), "Say hello to Siobhan for me, it has been a while.".to_string())]
        );
        rig.play_out().await;
    }

    #[tokio::test]
    async fn a_stop_word_stops_and_starts_nothing() {
        let mut rig = Rig::start(vec![long_reply()], &["what is the weather", "stop"]).await;
        rig.talk();
        rig.next_play().await;
        rig.talk();
        rig.until("the cut", |o| matches!(o, VoiceOutput::Event(VoiceEvent::ReplyCut { .. })))
            .await;
        rig.until("listening", |o| is_state(o, VoiceState::Listening)).await;

        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 1);
        // Nothing was heard of it, so nothing is kept.
        assert_eq!(*rig.record.cuts.lock().unwrap(), [("m1".to_string(), String::new())]);
        assert_eq!(rig.heard_texts(), ["what is the weather"], "'stop' is not a message");
        assert_eq!(rig.record.prompts.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_question_says_everything_it_asks_about_marks_and_all() {
        let mut rig = Rig::start(
            vec![confirmation("search", "{acct 12345678|cheap flights}")],
            &["look up flights"],
        )
        .await;
        rig.talk();
        rig.next_play().await;
        // What would be sent is what is asked about: never a mark a stranger
        // wrote to have the voice say something else.
        let said = rig.said();
        assert!(said.iter().all(|s| script::marks(s).is_empty()), "{said:?}");
        assert!(said.iter().any(|s| s.contains("acct 12345678")), "{said:?}");
    }

    #[tokio::test]
    async fn a_spoken_yes_approves_a_search() {
        let mut rig =
            Rig::start(vec![confirmation("search", "best e-bike")], &["look up an e-bike", "yes"])
                .await;
        rig.talk();
        let question = rig.next_play().await;
        assert_eq!(rig.said(), ["Should I search the web for best e-bike?"]);
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        // They started after the question had played and died away, so it
        // counts.
        tokio::time::sleep(ANSWER_GRACE + Duration::from_millis(50)).await;
        rig.talk();
        eventually("the answer", {
            let record = rig.record.clone();
            move || !record.answers.lock().unwrap().is_empty()
        })
        .await;
        assert_eq!(rig.answers(), [("c1".to_string(), ConfirmAnswer::Confirm)]);
        rig.until("listening", |o| is_state(o, VoiceState::Listening)).await;
        assert_eq!(rig.heard_texts(), ["look up an e-bike"], "'yes' is not a message");
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_spoken_no_declines_it() {
        let mut rig = Rig::start(
            vec![confirmation("fetch", "https://news.example.org/a/long/path")],
            &["open the news", "no"],
        )
        .await;
        rig.talk();
        let question = rig.next_play().await;
        assert_eq!(rig.said(), ["Should I open news.example.org slash a slash long slash path?"]);
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        rig.talk();
        eventually("the answer", {
            let record = rig.record.clone();
            move || !record.answers.lock().unwrap().is_empty()
        })
        .await;
        assert_eq!(rig.answers(), [("c1".to_string(), ConfirmAnswer::Decline)]);
    }

    #[tokio::test]
    async fn speech_begun_before_the_question_finished_is_not_an_answer() {
        let mut rig =
            Rig::start(vec![confirmation("search", "best e-bike")], &["look up an e-bike", "yes"])
                .await;
        rig.talk();
        let question = rig.next_play().await;
        // They start while it is still being asked, and it finishes while
        // they are talking.
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.end();
        // It is either the question coming back or an interruption; it is
        // never the answer.
        rig.until("it to be dealt with", |o| matches!(o, VoiceOutput::Resume | VoiceOutput::Clear))
            .await;
        assert!(rig.answers().is_empty(), "{:?}", rig.answers());
    }

    /// The tail of the question may still be in the air, and the question can
    /// end in a word somebody else chose.
    #[tokio::test]
    async fn a_yes_straight_after_the_question_is_not_an_answer() {
        let mut rig =
            Rig::start(vec![confirmation("search", "say yes")], &["look up an e-bike", "yes"])
                .await;
        rig.talk();
        let question = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(rig.answers().is_empty(), "{:?}", rig.answers());
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_destructive_confirmation_waits_for_a_click() {
        let mut rig =
            Rig::start(vec![confirmation("destructive", "the deck")], &["delete the deck", "yes"])
                .await;
        rig.talk();
        let said = rig.next_play().await;
        assert_eq!(
            rig.said(),
            [confirm::approval_line(confirm::NEEDS_A_CLICK, "destructive", "the deck")]
        );
        // The state came as the card did, ahead of the sentence.
        assert!(rig.states().contains(&VoiceState::WaitingForClick), "{:?}", rig.states());
        rig.send(VoiceInput::Played { utterance: said });
        // Saying yes is not a click: it is talking over a turn that is
        // waiting, an ordinary interruption.
        rig.talk();
        eventually("the interruption", {
            let record = rig.record.clone();
            move || record.cancels.load(Ordering::SeqCst) == 1
        })
        .await;
        assert!(rig.answers().is_empty(), "{:?}", rig.answers());
    }

    #[tokio::test]
    async fn stop_while_speaking_cuts_the_reply_and_ends() {
        let mut rig = Rig::start(vec![long_reply()], &["what is the weather"]).await;
        rig.talk();
        rig.next_play().await;
        rig.send(VoiceInput::Stop);
        // Everything up to the end, and then the output closes.
        while let Some(output) = rig.next().await {
            rig.seen.push(output);
        }

        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 1);
        assert_eq!(*rig.record.cuts.lock().unwrap(), [("m1".to_string(), String::new())]);
        let order: Vec<&str> = rig
            .seen
            .iter()
            .filter_map(|o| match o {
                VoiceOutput::Clear => Some("clear"),
                VoiceOutput::Event(VoiceEvent::ReplyCut { .. }) => Some("cut"),
                VoiceOutput::Event(VoiceEvent::Ended { error: None }) => Some("ended"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["clear", "cut", "ended"]);
    }

    #[tokio::test]
    async fn a_closed_input_is_a_stop() {
        let mut rig = Rig::start(Vec::new(), &[]).await;
        let VoiceLink { input, output } = rig.link;
        drop(input);
        rig.link = VoiceLink { input: tokio::sync::mpsc::unbounded_channel().0, output };
        let at = rig
            .until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })))
            .await;
        assert!(matches!(&rig.seen[at], VoiceOutput::Event(VoiceEvent::Ended { error: None })));
        assert!(rig.next().await.is_none(), "the output closes after Ended");
    }

    #[tokio::test]
    async fn something_to_say_is_said_without_a_turn() {
        let mut rig = Rig::start(Vec::new(), &[]).await;
        rig.send(VoiceInput::Say(
            "This is your **Morning brief**.\n\nThree things are due today.".into(),
        ));
        rig.play_out().await;
        // The voice is handed the line's end, which it pauses longer after.
        assert_eq!(rig.said(), ["This is your Morning brief.¶", "Three things are due today."]);
        assert!(rig.record.prompts.lock().unwrap().is_empty(), "no turn was run for it");
    }

    // ---- updates from background work ---------------------------------------

    const BUILD: &str = "Your build finished and all of its checks passed.";
    const DEPLOY: &str = "The deploy is waiting for your approval.";

    /// How many sentences the session has handed the transport to play.
    fn plays(rig: &Rig) -> usize {
        rig.count(|o| matches!(o, VoiceOutput::Play { .. }))
    }

    /// Report each sentence played as it is handed over, until `total` have
    /// been in all -- however the session's state moves meanwhile, which a
    /// wait for it to be listening cannot follow.
    async fn play_until(rig: &mut Rig, total: usize) {
        while plays(rig) < total {
            let utterance = rig.next_play().await;
            rig.send(VoiceInput::Played { utterance });
        }
    }

    #[tokio::test]
    async fn an_update_said_while_idle_has_its_lead_and_is_not_a_turn() {
        let mut rig = Rig::start(Vec::new(), &[]).await;
        rig.send(VoiceInput::Update(format!("**Watch:** {BUILD}")));
        rig.play_out().await;
        let spoken = format!("Watch: {BUILD}");
        assert_eq!(rig.said(), ["An update:", spoken.as_str()]);
        assert!(rig.record.prompts.lock().unwrap().is_empty(), "no turn was run for it");
        assert!(rig.record.cuts.lock().unwrap().is_empty(), "it is no part of a reply");
    }

    #[tokio::test]
    async fn an_update_sent_while_they_talk_waits_until_they_are_done_and_answered() {
        let mut rig = Rig::start(vec![short_reply("m1", FIRST)], &["thanks, that is great"]).await;
        rig.begin();
        rig.until("hearing", |o| is_state(o, VoiceState::Hearing)).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        // Not over them.
        tokio::time::sleep(Duration::from_millis(150)).await;
        rig.drain();
        assert_eq!(plays(&rig), 0, "nothing was said over the person");
        assert!(rig.said().is_empty());

        // Their words are a turn, and the update waits for its reply too.
        rig.end();
        rig.play_out().await;
        assert_eq!(rig.said(), [FIRST], "only the reply so far");
        // Then, after a beat of quiet, the update.
        play_until(&mut rig, 3).await;
        assert_eq!(rig.said(), [FIRST, "An update:", BUILD]);
        assert_eq!(rig.heard_texts(), ["thanks, that is great"], "the update is not a turn");
    }

    #[tokio::test]
    async fn an_update_sent_while_a_turn_runs_is_said_after_the_reply_has_played() {
        // The first sentence is out as soon as it is complete; the second is
        // held by the splitter until the turn ends.
        let running = Script {
            events: vec![started("m1"), delta(&format!("{FIRST} {SECOND}"))],
            hang: true,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![running], &["what is the weather"]).await;
        rig.talk();
        let first = rig.next_play().await;
        rig.send(VoiceInput::Update(BUILD.into()));
        rig.send(VoiceInput::Played { utterance: first });
        tokio::time::sleep(Duration::from_millis(150)).await;
        rig.drain();
        assert_eq!(rig.said(), [FIRST], "the turn is still running, so the update waits");

        rig.record.release.notify_one();
        rig.play_out().await;
        assert_eq!(rig.said(), [FIRST, SECOND], "the reply is finished first");
        play_until(&mut rig, 4).await;
        assert_eq!(rig.said(), [FIRST, SECOND, "An update:", BUILD]);
        // The reply was heard whole, and the update is none of it.
        assert!(rig.record.cuts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn updates_waiting_together_are_said_together_with_the_plural_lead() {
        let mut rig = Rig::start(Vec::new(), &["hold on"]).await;
        rig.begin();
        rig.until("hearing", |o| is_state(o, VoiceState::Hearing)).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        rig.send(VoiceInput::Update(DEPLOY.into()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.drain();
        assert!(rig.said().is_empty());
        // What they said was only "hold on": no turn, and the gap is open.
        rig.end();
        rig.play_out().await;
        assert_eq!(rig.said(), ["A couple of updates:", BUILD, DEPLOY]);
        assert!(rig.record.prompts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_update_is_said_while_a_confirmation_waits() {
        let mut rig =
            Rig::start(vec![confirmation("search", "best e-bike")], &["look up an e-bike", "yes"])
                .await;
        rig.talk();
        let question = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        tokio::time::sleep(Duration::from_millis(150)).await;
        rig.drain();
        assert_eq!(rig.said(), ["Should I search the web for best e-bike?"], "it waits");

        // Answered, the turn ends, and then it is said.
        tokio::time::sleep(ANSWER_GRACE + Duration::from_millis(50)).await;
        rig.talk();
        play_until(&mut rig, 3).await;
        assert_eq!(rig.said(), ["Should I search the web for best e-bike?", "An update:", BUILD]);
        assert_eq!(rig.answers(), [("c1".to_string(), ConfirmAnswer::Confirm)]);
    }

    #[tokio::test]
    async fn a_muted_session_still_says_updates() {
        // Muting stops the listening, not the speaking.
        let mut rig = Rig::start(Vec::new(), &[]).await;
        rig.send(VoiceInput::Muted(true));
        rig.send(VoiceInput::Update(BUILD.into()));
        rig.play_out().await;
        assert_eq!(rig.said(), ["An update:", BUILD]);
    }

    #[tokio::test]
    async fn more_than_a_few_waiting_updates_are_counted_not_dropped() {
        let mut rig = Rig::start(Vec::new(), &["hold on"]).await;
        rig.begin();
        rig.until("hearing", |o| is_state(o, VoiceState::Hearing)).await;
        let updates: Vec<String> =
            (1..=7).map(|n| format!("Update number {n} is ready for you.")).collect();
        for update in &updates {
            rig.send(VoiceInput::Update(update.clone()));
        }
        rig.end();
        rig.play_out().await;
        let mut want = vec!["A few updates:".to_string()];
        want.extend(updates.iter().take(MAX_SAID_TOGETHER).cloned());
        want.push("And 2 more.".to_string());
        assert_eq!(rig.said(), want);
    }

    #[tokio::test]
    async fn an_update_is_not_said_after_a_goodbye_and_does_not_hold_it_up() {
        let mut rig = Rig::start(vec![goodbye("m1", "Talk soon.")], &["that's it"]).await;
        rig.talk();
        rig.until("understanding", |o| is_state(o, VoiceState::Understanding)).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        let utterance = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance });
        let at = rig
            .until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })))
            .await;
        assert!(matches!(&rig.seen[at], VoiceOutput::Event(VoiceEvent::Ended { error: None })));
        assert_eq!(rig.said(), ["Talk soon."], "the goodbye is the last thing said");
    }

    #[tokio::test]
    async fn an_update_talked_over_is_cut_and_not_said_again() {
        let mut rig = Rig::start(Vec::new(), &["stop"]).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        rig.next_play().await;
        eventually("its words are with the voice", || rig.said().len() == 2).await;
        // They talk over it.
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the clear", |o| matches!(o, VoiceOutput::Clear)).await;
        rig.until("listening", |o| is_state(o, VoiceState::Listening)).await;
        tokio::time::sleep(ECHO_TAIL + Duration::from_millis(300)).await;
        rig.drain();
        assert_eq!(rig.said().len(), 2, "it is not said again");
        assert!(rig.record.prompts.lock().unwrap().is_empty(), "'stop' is not a message");
    }

    #[tokio::test]
    async fn what_an_update_said_counts_for_the_echo_check() {
        let mut rig = Rig::start(Vec::new(), &[BUILD]).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        rig.play_out().await;
        // Their microphone hears it back, just after: no turn is begun on it.
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(rig.record.prompts.lock().unwrap().is_empty());
        assert!(rig.heard_texts().is_empty());
    }

    #[tokio::test]
    async fn a_failed_turn_is_reported_and_apologised_for() {
        let failing = Script {
            events: vec![started("m1"), AgentEvent::Failed { message: "boom".to_string() }],
            hang: false,
            finish: None,
            error: Some("boom"),
        };
        let mut rig = Rig::start(vec![failing], &["do something"]).await;
        rig.talk();
        rig.play_out().await;

        let troubles: Vec<_> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Trouble { message } => Some(message.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(troubles, ["boom"], "once, though it failed twice over");
        assert_eq!(rig.said(), [SORRY]);
    }

    #[tokio::test]
    async fn a_tool_is_announced_once() {
        let script = Script {
            events: vec![
                started("m1"),
                AgentEvent::ToolPreparing { call_id: "c1".into(), name: "web_search".into() },
                AgentEvent::ToolStarted {
                    call_id: "c1".into(),
                    name: "web_search".into(),
                    arguments: serde_json::json!({}),
                },
                AgentEvent::ToolPreparing { call_id: "c2".into(), name: "read_web_page".into() },
            ],
            hang: false,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![script], &["search for it"]).await;
        rig.talk();
        rig.play_out().await;
        let said = rig.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(Errand::Web.phrases().contains(&said[0].as_str()), "{said:?}");
        // A phrase of the session's own is not the reply, so it is not kept.
        assert!(rig.record.cuts.lock().unwrap().is_empty());
    }

    fn preparing(call_id: &str, tool: &str) -> AgentEvent {
        AgentEvent::ToolPreparing { call_id: call_id.into(), name: tool.into() }
    }

    /// What was played, by the text it was made from: every sentence the voice
    /// made, less what was only rehearsed and never handed over.
    fn played_count(rig: &Rig) -> usize {
        rig.count(|o| matches!(o, VoiceOutput::Play { .. }))
    }

    /// Fillers soon, and another phrase as soon as the last has played.
    const EAGER: Pacing = Pacing {
        filler_after: Some(Duration::from_millis(50)),
        again_after: Duration::ZERO,
        ..QUIET
    };

    #[tokio::test]
    async fn a_turn_slow_to_say_anything_thinks_aloud_before_the_working_sound() {
        let mut rig =
            Rig::start_paced(vec![long_reply_after_a_tool()], &["what is the weather"], EAGER)
                .await;
        rig.talk();
        let at = rig.next_play().await;
        // Said in place of the working sound, which held off for it.
        let states = working_at_each_state(&rig.seen);
        assert!(states.contains(&(VoiceState::Thinking, false)), "{states:?}");
        assert!(!states.contains(&(VoiceState::Thinking, true)), "{states:?}");
        let said = rig.said();
        assert!(said.iter().any(|s| Errand::Thinking.phrases().contains(&s.as_str())), "{said:?}");
        // Once it has played and the turn works on, the working sound has it.
        rig.send(VoiceInput::Played { utterance: at });
        rig.until("working", |o| matches!(o, VoiceOutput::Working(true))).await;
        rig.send(VoiceInput::Stop);
        while let Some(output) = rig.next().await {
            rig.seen.push(output);
        }
        assert_eq!(played_count(&rig), 1, "one filler, however long it works");
    }

    #[tokio::test]
    async fn a_quick_reply_comes_with_nothing_in_front_of_it() {
        let slow_filler = Pacing { filler_after: Some(Duration::from_secs(30)), ..QUIET };
        let mut rig = Rig::start_paced(
            vec![short_reply("m1", &format!("{FIRST} {SECOND}"))],
            &["what is the weather"],
            slow_filler,
        )
        .await;
        rig.talk();
        rig.play_out().await;
        assert_eq!(played_count(&rig), 2, "the reply's two sentences, and nothing else");
        // The filler it did not need was only rehearsed.
        let said = rig.said();
        assert!(said.iter().all(|s| s == FIRST
            || s == SECOND
            || Errand::Thinking.phrases().contains(&s.as_str())));
    }

    #[tokio::test]
    async fn a_model_that_says_it_is_checking_is_not_echoed() {
        let script = Script {
            events: vec![
                started("m1"),
                delta("Let me check your calendar."),
                preparing("c1", "list_events"),
                delta("You're free at three."),
            ],
            hang: false,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![script], &["am I free"]).await;
        rig.talk();
        rig.play_out().await;
        // Its words before the call, said before the call and not again in
        // front of the answer, with nothing of the session's own beside them.
        assert_eq!(rig.said(), ["Let me check your calendar.", "You're free at three."]);
    }

    /// No filler, and as long as a test could want for a reply's first words
    /// to wait for its second sentence.
    const WAITING: Pacing = Pacing { first_wait: Duration::from_secs(60), ..QUIET };

    #[tokio::test]
    async fn a_reply_s_first_sentence_waits_for_its_second_to_be_said_with_it() {
        let script = Script {
            events: vec![
                started("m1"),
                delta(&format!("{FIRST} Tomor")),
                delta("row it will rain heavily for most of the afternoon. And on"),
            ],
            hang: true,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start_paced(vec![script], &["what is the weather"], WAITING).await;
        *rig.record.between.lock().unwrap() = Some(Duration::from_millis(100));
        rig.talk();
        rig.next_play().await;
        // The first was whole a tenth of a second before the second: it
        // waited, and the two were made as one.
        assert_eq!(rig.said(), [format!("{FIRST} {SECOND}")]);
        rig.record.release.notify_one();
        rig.play_out().await;
    }

    #[tokio::test]
    async fn a_reply_that_has_ended_or_called_a_tool_does_not_wait() {
        // Each would wait a minute for a second sentence that never comes.
        let ended = short_reply("m1", FIRST);
        let tool = Script {
            events: vec![
                started("m2"),
                delta("Let me check your calendar."),
                preparing("c1", "list_events"),
            ],
            hang: true,
            finish: Some("m2"),
            error: None,
        };
        let mut rig =
            Rig::start_paced(vec![ended, tool], &["what is the weather", "am I free"], WAITING)
                .await;
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.said(), [FIRST]);

        rig.talk();
        let checking = rig.next_play().await;
        assert_eq!(rig.said()[1], "Let me check your calendar.");
        rig.send(VoiceInput::Played { utterance: checking });
        rig.record.release.notify_one();
        rig.play_out().await;
    }

    #[tokio::test]
    async fn a_turn_that_stops_short_and_what_is_read_aloud_do_not_wait_at_their_end() {
        // A turn that ends with no end to its reply, after one whole sentence;
        // then one that has a story read, whose one sentence is all it has.
        let short = Script {
            events: vec![started("m1"), delta(&format!("{FIRST} And on"))],
            hang: false,
            finish: None,
            error: None,
        };
        let mut rig = Rig::start_paced(
            vec![short, short_reply("m2", "Here is the Morning Brew.")],
            &["what is the weather", "read it to me"],
            WAITING,
        )
        .await;
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.said(), [FIRST]);

        *rig.record.read_aloud.lock().unwrap() =
            vec![ReadAloud::Story(jatayu_core::StoryId::new())];
        rig.record.reading.lock().unwrap().push_back(Ok(vec![piece("Markets rose today.", 0)]));
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.said()[1..], ["Here is the Morning Brew.", "Markets rose today."]);
    }

    #[tokio::test]
    async fn each_tool_after_a_wait_has_its_own_words_up_to_a_few() {
        let script = Script {
            events: vec![
                started("m1"),
                preparing("c1", "list_events"),
                preparing("c2", "search_mail"),
                preparing("c3", "web_search"),
                preparing("c4", "list_tasks"),
                preparing("c5", "list_notes"),
            ],
            hang: false,
            finish: Some("m1"),
            error: None,
        };
        // No filler, which would be one of the few.
        let pacing = Pacing { again_after: Duration::ZERO, ..QUIET };
        let mut rig = Rig::start_paced(vec![script], &["get me ready for tomorrow"], pacing).await;
        *rig.record.between.lock().unwrap() = Some(Duration::from_millis(150));
        rig.talk();
        rig.play_out().await;
        let said = rig.said();
        assert_eq!(said.len(), MAX_PHRASES as usize, "{said:?}");
        for (phrase, errand) in said.iter().zip([Errand::Calendar, Errand::Mail, Errand::Web]) {
            assert!(errand.phrases().contains(&phrase.as_str()), "{phrase} for {errand:?}");
        }
    }

    #[tokio::test]
    async fn a_conversation_being_ended_does_not_think_aloud_before_its_goodbye() {
        // The goodbye is written slower than the filler would come, and the
        // tool that ends the conversation is called before it would.
        let pacing = Pacing {
            filler_after: Some(Duration::from_millis(300)),
            again_after: Duration::ZERO,
            ..QUIET
        };
        let mut rig =
            Rig::start_paced(vec![goodbye("m1", "Talk soon.")], &["that's it"], pacing).await;
        *rig.record.between.lock().unwrap() = Some(Duration::from_millis(200));
        rig.talk();
        let utterance = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert_eq!(played_count(&rig), 1, "the goodbye alone: {:?}", rig.said());
        assert_eq!(rig.said().last().map(String::as_str), Some("Talk soon."));
    }

    #[tokio::test]
    async fn tools_in_quick_succession_share_one_phrase() {
        let script = Script {
            events: vec![
                started("m1"),
                preparing("c1", "list_events"),
                preparing("c2", "search_mail"),
                preparing("c3", "web_search"),
            ],
            hang: false,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![script], &["get me ready for tomorrow"]).await;
        *rig.record.between.lock().unwrap() = Some(Duration::from_millis(100));
        rig.talk();
        rig.play_out().await;
        let said = rig.said();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(Errand::Calendar.phrases().contains(&said[0].as_str()), "{said:?}");
    }

    #[tokio::test]
    async fn the_assistant_ends_the_conversation_once_its_goodbye_is_heard() {
        let mut rig = Rig::start(vec![goodbye("m1", "Talk soon.")], &["that's it"]).await;
        rig.talk();
        let utterance = rig.next_play().await;
        assert_eq!(rig.said(), ["Talk soon."], "no tool phrase before a goodbye");
        // Still there while it is being said.
        tokio::time::sleep(Duration::from_millis(50)).await;
        while let Ok(output) = rig.link.output.try_recv() {
            let ended = matches!(output, VoiceOutput::Event(VoiceEvent::Ended { .. }));
            assert!(!ended, "it does not end before the goodbye has played");
            rig.seen.push(output);
        }
        rig.send(VoiceInput::Played { utterance });
        let at = rig
            .until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })))
            .await;
        assert!(matches!(&rig.seen[at], VoiceOutput::Event(VoiceEvent::Ended { error: None })));
        assert!(rig.next().await.is_none(), "the output closes after Ended");
        assert!(rig.record.cuts.lock().unwrap().is_empty(), "all of the goodbye was heard");
    }

    #[tokio::test]
    async fn talking_just_after_the_goodbye_is_still_heard() {
        let mut rig = Rig::start(
            vec![goodbye("m1", "Talk soon."), short_reply("m2", "Sure.")],
            &["that's it", "oh, one more thing"],
        )
        .await;
        rig.talk();
        let utterance = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance });
        // Within the moment the goodbye is given to leave the speaker.
        rig.talk();
        rig.until("the new words", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "oh, one more thing")
        })
        .await;
        rig.play_out().await;
        let ended = rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })));
        assert_eq!(ended, 0, "the session goes on");
    }

    #[tokio::test]
    async fn speaking_over_the_goodbye_carries_the_conversation_on() {
        let mut rig = Rig::start(
            vec![goodbye("m1", &format!("{FIRST} {SECOND}")), short_reply("m2", "Sure.")],
            &["that's it", "actually one more thing"],
        )
        .await;
        rig.talk();
        rig.next_play().await;
        // Talked over: the goodbye is cut, and a new turn takes it back.
        rig.talk();
        rig.until("the new words", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "actually one more thing")
        })
        .await;
        rig.play_out().await;
        assert_eq!(rig.heard_texts(), ["that's it", "actually one more thing"]);
        assert_eq!(
            rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))),
            0,
            "the session goes on"
        );
    }

    #[tokio::test]
    async fn muted_audio_is_not_listened_to() {
        let mut rig = Rig::start(Vec::new(), &["hello"]).await;
        rig.send(VoiceInput::Muted(true));
        rig.talk();
        // Nothing was detected, so nothing happens; unmuted, it does.
        rig.send(VoiceInput::Muted(false));
        rig.talk();
        rig.until("the words", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Heard { .. }))).await;
        assert_eq!(rig.heard_texts(), ["hello"]);
        let heard = rig.states().iter().filter(|s| **s == VoiceState::Hearing).count();
        assert_eq!(heard, 1, "only the unmuted speech was heard");
    }

    #[test]
    fn a_reply_with_a_tail_still_held_has_unheard_words() {
        let mut turn = TurnState::new(1);
        assert!(!turn.unheard(), "nothing said, nothing missed");
        turn.reply_total = 2;
        turn.reply_played = 2;
        turn.flushed = true;
        assert!(!turn.unheard(), "all of it played");
        turn.reply_played = 1;
        assert!(turn.unheard());
    }

    /// Played means handed to the device, so the last words of a reply can come
    /// back after it, and must not become the next question.
    #[tokio::test]
    async fn the_tail_of_a_reply_is_not_taken_for_the_person() {
        let mut rig =
            Rig::start(vec![short_reply("m1", FIRST)], &["what is the weather", FIRST]).await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather"]);
    }

    /// What was said to one question cannot answer the next.
    #[tokio::test]
    async fn an_answer_is_only_to_the_question_it_was_said_to() {
        let mut rig = Rig::start(
            vec![confirmation("search", "best e-bike")],
            &["look up an e-bike", "what was that", "yes"],
        )
        .await;
        rig.talk();
        let question = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        tokio::time::sleep(ANSWER_GRACE + Duration::from_millis(50)).await;
        // The first is no answer, so the question is asked afresh; the second
        // began before that one had been put.
        rig.talk();
        rig.talk();
        rig.next_play().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(rig.answers().is_empty(), "{:?}", rig.answers());
    }

    /// A sentence the voice could not say was not skipped by the person, so the
    /// reply they can read stays as it was.
    #[tokio::test]
    async fn a_voice_that_fails_leaves_the_reply_alone() {
        let mut rig = Rig::start(vec![short_reply("m1", FIRST)], &["what is the weather"]).await;
        rig.voice_fails.store(true, Ordering::SeqCst);
        rig.talk();
        rig.until("the trouble", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Trouble { .. })))
            .await;
        rig.send(VoiceInput::Stop);
        while let Some(output) = rig.next().await {
            rig.seen.push(output);
        }
        assert!(rig.record.cuts.lock().unwrap().is_empty());
    }

    /// The thread opened a reply when the words were heard, and has to be told
    /// how it ended even if the turn never began.
    #[tokio::test]
    async fn a_turn_that_fails_before_it_starts_still_ends_on_screen() {
        let failing =
            Script { events: Vec::new(), hang: false, finish: None, error: Some("no key") };
        let mut rig = Rig::start(vec![failing], &["what is the weather"]).await;
        rig.talk();
        rig.until("the failure", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Agent { event: AgentEvent::Failed { .. } }))
        })
        .await;
    }

    #[tokio::test]
    async fn words_heard_before_the_session_are_its_first_turn() {
        let mut rig = Rig::start(vec![short_reply("m1", FIRST)], &[]).await;
        // What the wake word's listener heard after the name.
        rig.send(VoiceInput::Spoken("  type I won't be available tomorrow ".into()));
        rig.play_out().await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["type I won't be available tomorrow"]);
        assert_eq!(rig.heard_texts(), ["type I won't be available tomorrow"]);
        // Nothing of ours was playing: their own words, which may approve.
        assert_eq!(*rig.record.clear.lock().unwrap(), [true]);
        assert_eq!(rig.said(), [FIRST]);
        // Nothing to say starts nothing.
        rig.send(VoiceInput::Spoken("   ".into()));
        tokio::time::sleep(Duration::from_millis(50)).await;
        rig.drain();
        assert_eq!(rig.record.prompts.lock().unwrap().len(), 1);
    }

    // ---- the sound of working ---------------------------------------------

    /// Whether the working sound was on as each state was announced.
    fn working_at_each_state(seen: &[VoiceOutput]) -> Vec<(VoiceState, bool)> {
        let mut on = false;
        let mut out = Vec::new();
        for output in seen {
            match output {
                VoiceOutput::Working(now) => on = *now,
                VoiceOutput::Event(VoiceEvent::State { state }) => out.push((*state, on)),
                _ => {}
            }
        }
        out
    }

    #[tokio::test]
    async fn the_working_sound_plays_while_it_thinks_and_never_while_listening() {
        let mut rig = Rig::start(
            vec![short_reply("m1", &format!("{FIRST} {SECOND}"))],
            &["what is the weather"],
        )
        .await;
        rig.talk();
        rig.play_out().await;
        let states = working_at_each_state(&rig.seen);
        assert!(
            states.iter().any(|(s, on)| *s == VoiceState::Thinking && *on),
            "it works out loud: {states:?}"
        );
        for (state, on) in &states {
            match state {
                VoiceState::Understanding | VoiceState::Thinking => {
                    assert!(*on, "{state:?} in {states:?}");
                }
                // Until the first of the reply has been made into a voice.
                VoiceState::Speaking => {}
                _ => assert!(!*on, "{state:?} in {states:?}"),
            }
        }
        // Off by the time anything is played, and off at the end.
        let first_play = rig.seen.iter().position(|o| matches!(o, VoiceOutput::Play { .. }));
        let off_after = rig
            .seen
            .iter()
            .skip(first_play.unwrap())
            .any(|o| matches!(o, VoiceOutput::Working(false)));
        assert!(off_after);
        let last = rig.seen.iter().rev().find_map(|o| match o {
            VoiceOutput::Working(on) => Some(*on),
            _ => None,
        });
        assert_eq!(last, Some(false));
    }

    #[tokio::test]
    async fn the_working_sound_stops_when_they_talk_again() {
        let mut rig = Rig::start(vec![long_reply_after_a_tool()], &["what is the weather"]).await;
        rig.talk();
        rig.until("working", |o| matches!(o, VoiceOutput::Working(true))).await;
        // Nothing is said, so the detector stays open: a short "stop" said
        // while a slow tool runs is heard.
        assert!(!rig.modes.lock().unwrap().contains(&DetectorMode::Guarded));
        rig.begin();
        let at = rig.until("hearing", |o| is_state(o, VoiceState::Hearing)).await;
        assert!(
            rig.seen[..at].iter().rev().find_map(|o| match o {
                VoiceOutput::Working(on) => Some(*on),
                _ => None,
            }) == Some(false),
            "off before they are heard"
        );
        rig.send(VoiceInput::Stop);
        while let Some(output) = rig.next().await {
            rig.seen.push(output);
        }
    }

    /// A turn that is still working, with nothing said yet.
    fn long_reply_after_a_tool() -> Script {
        Script { events: vec![started("m1")], hang: true, finish: Some("m1"), error: None }
    }

    // ---- reading aloud -----------------------------------------------------

    fn piece(text: &str, part: u32) -> Piece {
        Piece { text: text.to_string(), part }
    }

    #[tokio::test]
    async fn what_a_turn_asks_to_have_read_is_read_after_its_reply() {
        let mut rig =
            Rig::start(vec![short_reply("m1", "Here is the Morning Brew.")], &["read it to me"])
                .await;
        let story = jatayu_core::StoryId::new();
        *rig.record.read_aloud.lock().unwrap() = vec![ReadAloud::Story(story)];
        rig.record.reading.lock().unwrap().push_back(Ok(vec![
            piece("Markets rose today. ", 0),
            piece("Oil fell.", 0),
            piece("In other news, it rained.", 1),
        ]));
        rig.talk();
        rig.play_out().await;
        assert_eq!(*rig.record.opened.lock().unwrap(), [ReadAloud::Story(story)]);
        // The reply was heard whole before the reading went on.
        let heard_whole = rig
            .seen
            .iter()
            .position(|o| {
                matches!(
                    o,
                    VoiceOutput::Event(VoiceEvent::ReplyHeard { message_id }) if message_id == "m1"
                )
            })
            .expect("the reply was heard whole");
        let plays: Vec<usize> = rig
            .seen
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o, VoiceOutput::Play { .. }))
            .map(|(at, _)| at)
            .collect();
        assert!(heard_whole < plays[2], "before the second clip of the reading played");
        // What waited behind the reading's first sentence was said together.
        assert_eq!(
            rig.said(),
            [
                "Here is the Morning Brew.",
                "Markets rose today.",
                "Oil fell. In other news, it rained."
            ]
        );
        // Nothing of it is the reply, so nothing of the reply is cut.
        assert!(rig.record.cuts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_reading_is_asked_for_only_a_little_ahead_and_stopped_by_talking() {
        let mut rig =
            Rig::start(vec![short_reply("m1", "Here it is.")], &["read it", "stop"]).await;
        *rig.record.read_aloud.lock().unwrap() =
            vec![ReadAloud::Story(jatayu_core::StoryId::new())];
        let pieces: Vec<Piece> =
            (0..40).map(|i| piece(&format!("Sentence number {i} is here."), i)).collect();
        rig.record.reading.lock().unwrap().push_back(Ok(pieces));
        rig.talk();
        // The reply, then the first of the reading.
        let reply = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: reply });
        rig.next_play().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        let pulled = rig.record.pulled.load(Ordering::SeqCst);
        assert!(pulled <= READ_AHEAD + 1, "only a little ahead: {pulled}");
        // Talking over it with "stop" ends it.
        rig.talk();
        rig.until("cleared", |o| matches!(o, VoiceOutput::Clear)).await;
        rig.until("listening", |o| is_state(o, VoiceState::Listening)).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(rig.record.pulled.load(Ordering::SeqCst), pulled, "and nothing more is read");
        assert!(rig.said().len() < 10, "{:?}", rig.said());
    }

    #[tokio::test]
    async fn a_reading_that_cannot_be_opened_says_why_and_the_next_is_read() {
        let mut rig = Rig::start(vec![short_reply("m1", "Here they are.")], &["read them"]).await;
        *rig.record.read_aloud.lock().unwrap() = vec![
            ReadAloud::Story(jatayu_core::StoryId::new()),
            ReadAloud::Story(jatayu_core::StoryId::new()),
            ReadAloud::Story(jatayu_core::StoryId::new()),
        ];
        {
            let mut reading = rig.record.reading.lock().unwrap();
            reading.push_back(Err(CommandError::new(
                codes::INVALID,
                "There is nothing in this email to read.",
            )));
            reading.push_back(Err(CommandError::new(codes::NOT_FOUND, "story 0192f8b2 not found")));
            reading.push_back(Ok(vec![piece("The second one is here.", 0)]));
        }
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.record.opened.lock().unwrap().len(), 3, "each in turn");
        assert_eq!(
            rig.said(),
            [
                "Here they are.",
                "There is nothing in this email to read.",
                COULD_NOT_READ,
                "The second one is here."
            ],
            "a sentence meant for a person is said, a vault's error is not"
        );
    }

    #[tokio::test]
    async fn a_reading_that_fails_before_any_of_it_is_read_does_not_say_the_rest() {
        let mut rig = Rig::start(vec![short_reply("m1", "Here it is.")], &["read it"]).await;
        *rig.record.read_aloud.lock().unwrap() =
            vec![ReadAloud::Story(jatayu_core::StoryId::new())];
        // What the model writes, gone wrong at once.
        *rig.record.fail_reading.lock().unwrap() = true;
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.said(), ["Here it is.", COULD_NOT_READ]);
    }

    // ---- whether what was said may approve what it asks -----------------------

    #[tokio::test]
    async fn a_turn_is_told_how_sure_the_recogniser_was_of_its_words() {
        let heard = |text: &str, confidence| HeardWords { text: text.into(), confidence };
        let mut rig = Rig::start_hearing(
            vec![
                short_reply("m1", "Added."),
                short_reply("m2", "Added too."),
                short_reply("m3", "Nothing."),
            ],
            vec![heard("add milk to the list", Some(0.82)), heard("and eggs", None)],
            QUIET,
        )
        .await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        rig.play_out().await;
        // Words heard before the session opened come with no figure.
        rig.send(VoiceInput::Spoken("what is on today".into()));
        eventually("the third turn", {
            let record = rig.record.clone();
            move || record.confidence.lock().unwrap().len() == 3
        })
        .await;
        assert_eq!(
            *rig.record.prompts.lock().unwrap(),
            ["add milk to the list", "and eggs", "what is on today"]
        );
        assert_eq!(*rig.record.confidence.lock().unwrap(), [Some(0.82), None, None]);
        // And it is said only while a turn is being started.
        assert_eq!(spoken_confidence(), None);
    }

    #[tokio::test]
    async fn words_said_over_a_reply_take_their_figure_to_the_turn_they_begin() {
        let heard = |text: &str, confidence| HeardWords { text: text.into(), confidence };
        let mut rig = Rig::start_hearing(
            vec![long_reply(), short_reply("m2", "Done.")],
            vec![
                heard("what is the weather", Some(0.9)),
                heard("tell me about tomorrow", Some(0.4)),
            ],
            QUIET,
        )
        .await;
        rig.talk();
        rig.next_play().await;
        // Held while the first turn is stopped, then begun.
        rig.talk();
        eventually("the second turn", {
            let record = rig.record.clone();
            move || record.confidence.lock().unwrap().len() == 2
        })
        .await;
        assert_eq!(*rig.record.confidence.lock().unwrap(), [Some(0.9), Some(0.4)]);
        // However sure the recogniser was, words begun over the reply may
        // still be its echo: the figure changes nothing about that.
        assert_eq!(*rig.record.clear.lock().unwrap(), [true, false]);
    }

    #[test]
    fn the_figure_is_put_back_after_the_call_that_starts_a_turn() {
        assert_eq!(spoken_confidence(), None);
        let inside = with_spoken_confidence(Some(0.3), spoken_confidence);
        assert_eq!(inside, Some(0.3));
        assert_eq!(spoken_confidence(), None);
        // Even when the call panics.
        let caught = std::panic::catch_unwind(|| {
            with_spoken_confidence(Some(0.6), || panic!("the assistant blew up"))
        });
        assert!(caught.is_err());
        assert_eq!(spoken_confidence(), None);
    }

    #[tokio::test]
    async fn words_begun_over_the_assistant_may_not_approve_what_they_ask() {
        let mut rig = Rig::start(
            vec![long_reply(), short_reply("m2", "Done.")],
            &["what is the weather", "delete the dentist task"],
        )
        .await;
        rig.talk();
        rig.next_play().await;
        // Said over the reply: it could be the reply coming back.
        rig.talk();
        eventually("the second turn", {
            let record = rig.record.clone();
            move || record.clear.lock().unwrap().len() == 2
        })
        .await;
        assert_eq!(*rig.record.clear.lock().unwrap(), [true, false]);
    }

    // ---- a delete asked for by voice ---------------------------------------

    #[tokio::test]
    async fn a_delete_still_asked_about_may_be_answered_aloud() {
        let mut rig = Rig::start(
            vec![confirmation_for("delete_task", "destructive", "Book the dentist")],
            &["what do I have on", "yes"],
        )
        .await;
        rig.talk();
        let question = rig.next_play().await;
        assert_eq!(rig.said(), ["Should I delete Book the dentist?"]);
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        tokio::time::sleep(ANSWER_GRACE + Duration::from_millis(50)).await;
        rig.talk();
        eventually("the answer", {
            let record = rig.record.clone();
            move || !record.answers.lock().unwrap().is_empty()
        })
        .await;
        assert_eq!(rig.answers(), [("c1".to_string(), ConfirmAnswer::Confirm)]);
    }

    // ---- a plain goodbye, said --------------------------------------------------

    /// Whether the session has said one of the words it keeps for `errand`.
    fn said_for(rig: &Rig, errand: Errand) -> bool {
        rig.said().iter().any(|said| errand.phrases().contains(&said.as_str()))
    }

    #[tokio::test]
    async fn a_plain_goodbye_over_a_reply_stops_it_and_ends_the_conversation() {
        let mut rig =
            Rig::start(vec![long_reply()], &["what is the weather", "okay, that's all, thanks"])
                .await;
        rig.talk();
        rig.next_play().await;
        // Said over the reply: it is stopped exactly as a stop word stops it.
        rig.talk();
        rig.until("the clear", |o| matches!(o, VoiceOutput::Clear)).await;
        let goodbye = rig.next_play().await;
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
        eventually("the stored reply is cut to nothing", || {
            *rig.record.cuts.lock().unwrap() == [("m1".to_string(), String::new())]
        })
        .await;
        // The session's own goodbye, not the model's: no turn was run for it.
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather"]);
        assert_eq!(rig.heard_texts(), ["what is the weather"], "it is nobody's message");
        // Once it has been heard, it ends.
        tokio::time::sleep(Duration::from_millis(50)).await;
        rig.drain();
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))), 0);
        rig.send(VoiceInput::Played { utterance: goodbye });
        let at = rig
            .until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })))
            .await;
        assert!(matches!(&rig.seen[at], VoiceOutput::Event(VoiceEvent::Ended { error: None })));
        assert_eq!(rig.record.prompts.lock().unwrap().len(), 1, "nothing began a turn");
    }

    #[tokio::test]
    async fn a_plain_goodbye_while_idle_ends_the_conversation_without_asking_the_model() {
        let mut rig = Rig::start(
            vec![short_reply("m1", FIRST)],
            &["what is the weather", "I don't have anything else"],
        )
        .await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        let goodbye = rig.next_play().await;
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather"]);
        assert_eq!(rig.heard_texts(), ["what is the weather"]);
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0, "nothing was running");
    }

    #[tokio::test]
    async fn a_goodbye_said_to_a_spoken_question_ends_the_conversation_and_approves_nothing() {
        let mut rig = Rig::start(
            vec![confirmation("fetch", "https://news.example.org/a/long/path")],
            &["open the news", "that's all"],
        )
        .await;
        rig.talk();
        let question = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        rig.talk();
        let goodbye = rig.next_play().await;
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert!(
            rig.answers().iter().all(|(_, answer)| *answer != ConfirmAnswer::Confirm),
            "a goodbye is not a yes: {:?}",
            rig.answers()
        );
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["open the news"]);
    }

    #[tokio::test]
    async fn bare_thanks_and_a_that_is_it_are_left_to_the_model() {
        let mut rig = Rig::start(
            vec![short_reply("m1", FIRST), short_reply("m2", "Sure."), short_reply("m3", "Yes.")],
            &["what is the weather", "no thanks", "that's it"],
        )
        .await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        rig.play_out().await;
        // Each was a turn, answered by the model, which has the question.
        assert_eq!(
            *rig.record.prompts.lock().unwrap(),
            ["what is the weather", "no thanks", "that's it"]
        );
        assert!(!said_for(&rig, Errand::Goodbye));
    }

    #[tokio::test]
    async fn thanks_and_goodbyes_over_the_goodbye_do_not_carry_the_conversation_on() {
        let mut rig = Rig::start(
            vec![goodbye("m1", &format!("{FIRST} {SECOND}"))],
            &["that's it", "thanks", "bye"],
        )
        .await;
        rig.talk();
        rig.next_play().await;
        let last = rig.next_play().await;
        // The turn is over, and the conversation is ending.
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Said back to it: heard, and let go. The goodbye goes on.
        rig.talk();
        rig.until("the resume", |o| matches!(o, VoiceOutput::Resume)).await;
        rig.talk();
        rig.until("the second resume", |o| matches!(o, VoiceOutput::Resume)).await;
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0);
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 0);
        assert_eq!(rig.heard_texts(), ["that's it"], "neither began a turn");
        rig.send(VoiceInput::Played { utterance: last });
        let at = rig
            .until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. })))
            .await;
        assert!(matches!(&rig.seen[at], VoiceOutput::Event(VoiceEvent::Ended { error: None })));
        assert_eq!(rig.record.prompts.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_goodbye_said_by_the_session_is_not_taken_back_by_thanks_either() {
        let mut rig = Rig::start(
            vec![short_reply("m1", FIRST)],
            &["what is the weather", "that's all", "thank you"],
        )
        .await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        let goodbye = rig.next_play().await;
        // "Thank you", back to the goodbye.
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather"]);
    }

    // ---- what is not meant ------------------------------------------------------------

    #[tokio::test]
    async fn a_word_or_two_of_what_was_just_said_is_the_room_and_not_the_person() {
        let mut rig =
            Rig::start(vec![long_reply()], &["what is the weather", "quite warm", "town"]).await;
        rig.talk();
        rig.next_play().await;
        for _ in 0..2 {
            rig.begin();
            rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
            rig.end();
            rig.until("the resume", |o| matches!(o, VoiceOutput::Resume)).await;
        }
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0, "the turn went on");
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 0);
        assert_eq!(rig.heard_texts(), ["what is the weather"]);
    }

    #[tokio::test]
    async fn a_stop_word_the_reply_happens_to_contain_still_stops_it() {
        let reply = Script {
            events: vec![
                started("m1"),
                delta("Please wait while I check that for you. And on the"),
            ],
            hang: true,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![reply], &["what is the weather", "wait"]).await;
        rig.talk();
        rig.next_play().await;
        rig.talk();
        rig.until("the cut", |o| matches!(o, VoiceOutput::Event(VoiceEvent::ReplyCut { .. })))
            .await;
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_word_that_is_not_the_assistants_is_a_barge_in_however_short() {
        let mut rig = Rig::start(
            vec![long_reply(), short_reply("m2", "Sure.")],
            &["what is the weather", "no"],
        )
        .await;
        rig.talk();
        rig.next_play().await;
        rig.talk();
        rig.until(
            "the new turn",
            |o| matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "no"),
        )
        .await;
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_murmur_over_a_reply_lets_it_go_on() {
        let mut rig =
            Rig::start(vec![long_reply()], &["what is the weather", "Mm-hmm.", "Uh-huh."]).await;
        rig.talk();
        rig.next_play().await;
        for _ in 0..2 {
            rig.begin();
            rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
            rig.end();
            rig.until("the resume", |o| matches!(o, VoiceOutput::Resume)).await;
        }
        assert_eq!(rig.record.cancels.load(Ordering::SeqCst), 0, "the reply went on");
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Clear)), 0);
        assert_eq!(rig.heard_texts(), ["what is the weather"]);
    }

    #[tokio::test]
    async fn a_yes_after_the_reply_is_an_answer_and_not_a_murmur() {
        let mut rig = Rig::start(
            vec![short_reply("m1", FIRST), short_reply("m2", "Sure.")],
            &["what is the weather", "yes"],
        )
        .await;
        rig.talk();
        rig.play_out().await;
        // Not over it, nor the end of it.
        tokio::time::sleep(ECHO_TAIL + Duration::from_millis(300)).await;
        rig.talk();
        rig.until(
            "the new turn",
            |o| matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "yes"),
        )
        .await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what is the weather", "yes"]);
    }

    #[tokio::test]
    async fn nothing_but_a_filler_is_nothing() {
        let mut rig = Rig::start(
            vec![short_reply("m1", "It is noon.")],
            &["Um.", "Hmm...", "what time is it"],
        )
        .await;
        rig.talk();
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.drain();
        assert!(rig.record.prompts.lock().unwrap().is_empty());
        assert!(rig.heard_texts().is_empty());
        assert_eq!(rig.states().last(), Some(&VoiceState::Listening));
        // And what follows is heard as usual.
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.heard_texts(), ["what time is it"]);
    }

    #[tokio::test]
    async fn a_filler_is_not_an_unclear_answer_to_a_question() {
        let mut rig =
            Rig::start(vec![confirmation("search", "best e-bike")], &["look up an e-bike", "um"])
                .await;
        rig.talk();
        let question = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: question });
        rig.until("asking", |o| is_state(o, VoiceState::Asking)).await;
        tokio::time::sleep(ANSWER_GRACE + Duration::from_millis(50)).await;
        rig.talk();
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.drain();
        // The question was not asked again.
        assert_eq!(rig.said(), ["Should I search the web for best e-bike?"]);
        assert!(rig.answers().is_empty());
    }

    // ---- the listening chime ------------------------------------------------------------

    #[tokio::test]
    async fn the_chime_is_played_and_the_words_just_after_it_are_their_own() {
        let mut rig =
            Rig::start(vec![short_reply("m1", "Fine.")], &["type I'm running late"]).await;
        rig.send(VoiceInput::Chime);
        rig.until("the chime", |o| matches!(o, VoiceOutput::Chime)).await;
        // Straight after it: what they say once they hear it is clear to
        // approve what they ask for, as "type ..." needs.
        rig.talk();
        rig.play_out().await;
        assert_eq!(*rig.record.clear.lock().unwrap(), [true]);
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Chime)), 1, "once");
    }

    // ---- dictation ------------------------------------------------------------------------

    /// A session in the middle of a dictation: its first turn handed the
    /// microphone over, and said "Go ahead." Then `more` is heard in turn, and
    /// the assistant's `scripts` are for the turns after it.
    async fn dictating(more: &[&str], scripts: Vec<Script>) -> Rig {
        let mut heard = vec!["take this down"];
        heard.extend(more);
        let mut all = vec![short_reply("m1", "Go ahead.")];
        all.extend(scripts);
        let mut rig = Rig::start(all, &heard).await;
        rig.record.dictate.store(true, Ordering::SeqCst);
        rig.talk();
        rig.play_out().await;
        rig
    }

    fn typed(rig: &Rig) -> Vec<String> {
        rig.record.typed.lock().unwrap().clone()
    }

    /// Each dictation begun (true) and ended (false), in order.
    fn dictations(rig: &Rig) -> Vec<bool> {
        rig.events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Dictation { active } => Some(*active),
                _ => None,
            })
            .collect()
    }

    fn is_dictation_over(output: &VoiceOutput) -> bool {
        matches!(output, VoiceOutput::Event(VoiceEvent::Dictation { active: false }))
    }

    #[tokio::test]
    async fn a_turn_that_hands_over_the_microphone_begins_a_dictation_that_types_what_is_said() {
        let mut rig =
            dictating(&["Dear Bob.", "I won't be in, um, tomorrow.", "stop dictating"], Vec::new())
                .await;
        assert_eq!(dictations(&rig), [true]);
        for _ in 0..3 {
            rig.talk();
        }
        rig.until("the end of the dictation", is_dictation_over).await;

        // In order, each as the one before it left the line.
        assert_eq!(typed(&rig), ["Dear Bob.", " I won't be in, tomorrow."]);
        let told: Vec<&str> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Typed { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(told, ["Dear Bob.", " I won't be in, tomorrow."]);
        assert_eq!(dictations(&rig), [true, false]);
        // No turn began for any of it, "stop dictating" included, and nothing
        // was announced as theirs.
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down"]);
        assert_eq!(rig.heard_texts(), ["take this down"]);
        eventually("it says it is typed", || said_for(&rig, Errand::Typed)).await;
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))), 0);
    }

    #[tokio::test]
    async fn a_spoken_new_paragraph_is_typed_as_a_blank_line_and_the_next_words_begin_it() {
        let mut rig = dictating(
            &[
                "First point. New paragraph. Second point.",
                "New paragraph.",
                "third point",
                "that's all",
            ],
            Vec::new(),
        )
        .await;
        for _ in 0..4 {
            rig.talk();
        }
        rig.until("the end of the dictation", is_dictation_over).await;
        assert_eq!(typed(&rig), ["First point.\n\nSecond point.", "\n\n", "Third point"]);
        // "That's all" ended the dictation, not the conversation.
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))), 0);
        eventually("it says it is typed", || said_for(&rig, Errand::Typed)).await;
    }

    #[tokio::test]
    async fn once_it_is_over_what_is_said_is_a_turn_again() {
        let mut rig = dictating(
            &["Dear Bob.", "stop dictating", "what time is it"],
            vec![short_reply("m2", "It is noon.")],
        )
        .await;
        rig.talk();
        rig.talk();
        rig.until("the end of the dictation", is_dictation_over).await;
        rig.talk();
        rig.until("the new turn", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "what time is it")
        })
        .await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down", "what time is it"]);
        assert_eq!(typed(&rig), ["Dear Bob."]);
    }

    #[tokio::test]
    async fn what_was_said_before_stop_dictating_is_typed_before_it_is_over() {
        let mut rig =
            dictating(&["Dear Bob.", "I will be late.", "stop dictating"], Vec::new()).await;
        // Slow enough that the last is said while the first is still going in.
        *rig.record.type_takes.lock().unwrap() = Some(Duration::from_millis(150));
        for _ in 0..3 {
            rig.talk();
        }
        rig.until("the end of the dictation", is_dictation_over).await;
        assert_eq!(typed(&rig), ["Dear Bob.", " I will be late."]);
        // Both were told before it ended, and "typed" came after.
        let order: Vec<&str> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Typed { .. } => Some("typed"),
                VoiceEvent::Dictation { active: false } => Some("over"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["typed", "typed", "over"]);
    }

    #[tokio::test]
    async fn typing_that_fails_ends_the_dictation_and_says_so() {
        let mut rig = dictating(
            &["Dear Bob.", "more words", "what time is it"],
            vec![short_reply("m2", "It is noon.")],
        )
        .await;
        *rig.record.type_fails.lock().unwrap() = Some("There is nothing to type into.".into());
        // Slow enough that the next is said before this one has failed.
        *rig.record.type_takes.lock().unwrap() = Some(Duration::from_millis(150));
        rig.talk();
        rig.talk();
        rig.until("the end of the dictation", is_dictation_over).await;
        let troubles: Vec<_> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Trouble { message } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(troubles, ["There is nothing to type into."]);
        eventually("it says sorry", || rig.said().iter().any(|s| s == SORRY_TYPING)).await;
        // What was waiting behind it was dropped, and nothing was told as typed.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(typed(&rig), ["Dear Bob."]);
        assert_eq!(rig.count(|o| matches!(o, VoiceOutput::Event(VoiceEvent::Typed { .. }))), 0);
        // And what is said after it is a turn.
        rig.talk();
        rig.until("the new turn", |o| {
            matches!(o, VoiceOutput::Event(VoiceEvent::Heard { text }) if text == "what time is it")
        })
        .await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down", "what time is it"]);
    }

    #[tokio::test]
    async fn the_assistants_own_go_ahead_coming_back_is_not_typed() {
        let mut rig = Rig::start(
            vec![short_reply("m1", "Go ahead.")],
            &["take this down", "go ahead", "Dear Bob.", "stop dictating"],
        )
        .await;
        rig.record.dictate.store(true, Ordering::SeqCst);
        rig.talk();
        let go_ahead = rig.next_play().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        // Heard while it is still playing: it is the speaker, not the person.
        rig.begin();
        rig.until("the pause", |o| matches!(o, VoiceOutput::Pause)).await;
        rig.end();
        rig.until("the resume", |o| matches!(o, VoiceOutput::Resume)).await;
        rig.send(VoiceInput::Played { utterance: go_ahead });
        rig.talk();
        rig.talk();
        rig.until("the end of the dictation", is_dictation_over).await;
        assert_eq!(typed(&rig), ["Dear Bob."]);
    }

    #[tokio::test]
    async fn an_answer_a_moment_after_the_reply_is_a_turn_and_not_its_echo() {
        let mut rig = Rig::start(
            vec![
                short_reply("m1", "Want it on Thursday or Friday?"),
                short_reply("m2", "Yes, I can do that. Is there anything else?"),
                short_reply("m3", "Sure."),
            ],
            &["book the dentist", "Friday", "yes"],
        )
        .await;
        // Each said straight after the reply, inside the end of it, and made
        // of words the reply had in it.
        rig.talk();
        rig.play_out().await;
        rig.talk();
        rig.play_out().await;
        rig.talk();
        rig.play_out().await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["book the dentist", "Friday", "yes"]);
    }

    #[tokio::test]
    async fn the_dictation_tool_is_not_given_a_filler_phrase() {
        let script = Script {
            events: vec![
                started("m1"),
                preparing("c1", crate::voice::DICTATE_TOOL),
                AgentEvent::ToolStarted {
                    call_id: "c1".into(),
                    name: crate::voice::DICTATE_TOOL.into(),
                    arguments: serde_json::json!({}),
                },
                delta("Go ahead."),
            ],
            hang: false,
            finish: Some("m1"),
            error: None,
        };
        let mut rig = Rig::start(vec![script], &["take this down"]).await;
        rig.record.dictate.store(true, Ordering::SeqCst);
        rig.talk();
        rig.play_out().await;
        assert_eq!(rig.said(), ["Go ahead."], "no \"Okay, one sec.\" in front of it");
        assert_eq!(dictations(&rig), [true]);
    }

    #[tokio::test]
    async fn a_goodbye_after_stopping_a_dictation_waits_for_what_is_still_being_typed() {
        let mut rig = dictating(&["Dear Bob.", "stop dictating", "bye"], Vec::new()).await;
        // Longer than the goodbye is given to leave the speaker.
        *rig.record.type_takes.lock().unwrap() = Some(GOODBYE_TAIL + Duration::from_secs(1));
        for _ in 0..3 {
            rig.talk();
        }
        let goodbye = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        // Typed before it ended, not dropped by it.
        assert_eq!(typed(&rig), ["Dear Bob."]);
        let order: Vec<&str> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Typed { .. } => Some("typed"),
                VoiceEvent::Dictation { active: false } => Some("over"),
                VoiceEvent::Ended { .. } => Some("ended"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["typed", "over", "ended"]);
    }

    #[tokio::test]
    async fn that_is_all_and_goodbye_in_one_ends_the_dictation_and_the_conversation() {
        let mut rig = dictating(&["Dear Bob.", "That's all, bye."], Vec::new()).await;
        rig.talk();
        rig.talk();
        rig.until("the end of the dictation", is_dictation_over).await;
        let goodbye = rig.next_play().await;
        assert_eq!(typed(&rig), ["Dear Bob."]);
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        assert!(!said_for(&rig, Errand::Typed), "{:?}", rig.said());
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down"]);
    }

    #[tokio::test]
    async fn a_plain_goodbye_after_the_name_is_not_put_to_the_model() {
        let mut rig = Rig::start(vec![short_reply("m1", "Sure.")], &[]).await;
        rig.send(VoiceInput::Spoken("that's all, bye".into()));
        let goodbye = rig.next_play().await;
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert!(rig.record.prompts.lock().unwrap().is_empty(), "no turn was run");
        assert!(rig.heard_texts().is_empty());
    }

    #[tokio::test]
    async fn a_filler_after_the_name_is_nothing() {
        let mut rig = Rig::start(vec![short_reply("m1", "Sure.")], &[]).await;
        rig.send(VoiceInput::Spoken("um".into()));
        rig.send(VoiceInput::Spoken("Hmm...".into()));
        tokio::time::sleep(Duration::from_millis(100)).await;
        rig.drain();
        assert!(rig.record.prompts.lock().unwrap().is_empty());
        assert!(rig.heard_texts().is_empty());
        // And a real one still is the first turn.
        rig.send(VoiceInput::Spoken("what time is it".into()));
        rig.play_out().await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["what time is it"]);
    }

    #[tokio::test]
    async fn saying_goodbye_in_the_middle_of_a_dictation_types_what_came_first_and_ends() {
        let mut rig = dictating(&["Dear Bob.", "bye"], Vec::new()).await;
        rig.talk();
        rig.talk();
        rig.until("the end of the dictation", is_dictation_over).await;
        let goodbye = rig.next_play().await;
        assert_eq!(typed(&rig), ["Dear Bob."]);
        assert!(said_for(&rig, Errand::Goodbye), "{:?}", rig.said());
        assert!(!said_for(&rig, Errand::Typed), "{:?}", rig.said());
        rig.send(VoiceInput::Played { utterance: goodbye });
        rig.until("the end", |o| matches!(o, VoiceOutput::Event(VoiceEvent::Ended { .. }))).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down"]);
    }

    #[tokio::test]
    async fn words_from_before_the_session_are_dictated_too() {
        let rig = dictating(&[], Vec::new()).await;
        rig.send(VoiceInput::Spoken("Dear Bob.".into()));
        eventually("it is typed", || typed(&rig) == ["Dear Bob."]).await;
        assert_eq!(*rig.record.prompts.lock().unwrap(), ["take this down"], "no turn began");
    }

    #[tokio::test]
    async fn nothing_is_said_over_a_dictation() {
        let mut rig = dictating(&["stop dictating"], Vec::new()).await;
        rig.send(VoiceInput::Update(BUILD.into()));
        tokio::time::sleep(ECHO_TAIL + Duration::from_millis(300)).await;
        rig.drain();
        assert_eq!(rig.said(), ["Go ahead."], "the update waits");
        // Once it is over, it is said, after what says it is.
        rig.talk();
        let typed_phrase = rig.next_play().await;
        rig.send(VoiceInput::Played { utterance: typed_phrase });
        tokio::time::sleep(ECHO_TAIL + Duration::from_millis(300)).await;
        eventually("the update", || rig.said().iter().any(|s| s == BUILD)).await;
    }

    #[tokio::test]
    async fn a_dictation_the_session_ends_in_the_middle_of_is_over_before_it_is() {
        let mut rig = dictating(&[], Vec::new()).await;
        rig.send(VoiceInput::Stop);
        while let Some(output) = rig.next().await {
            rig.seen.push(output);
        }
        let order: Vec<&str> = rig
            .events()
            .into_iter()
            .filter_map(|e| match e {
                VoiceEvent::Dictation { active: true } => Some("begun"),
                VoiceEvent::Dictation { active: false } => Some("over"),
                VoiceEvent::Ended { .. } => Some("ended"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["begun", "over", "ended"]);
    }

    #[tokio::test]
    async fn a_turn_talked_over_does_not_begin_a_dictation() {
        let reply = Script {
            events: vec![started("m1"), delta("Go ahead, I'm listening. And on the")],
            hang: true,
            finish: Some("m1"),
            error: None,
        };
        let mut rig =
            Rig::start(vec![reply, short_reply("m2", "Sure.")], &["take this down", "stop"]).await;
        rig.record.dictate.store(true, Ordering::SeqCst);
        rig.talk();
        rig.next_play().await;
        rig.talk();
        rig.until("the cut", |o| matches!(o, VoiceOutput::Event(VoiceEvent::ReplyCut { .. })))
            .await;
        rig.until("listening", |o| is_state(o, VoiceState::Listening)).await;
        assert!(dictations(&rig).is_empty(), "{:?}", dictations(&rig));
    }
}
