//! The wake word: calling the assistant by name instead of pressing the talk
//! key.
//!
//! Switched on in Settings → AI features, the microphone is listened to
//! whenever nothing else needs it, and "Jatayu, type I won't be available
//! tomorrow" -- the wake word, [`NAME`], followed by a request -- begins a
//! conversation exactly as the talk key does ([`crate::talk`]): the card in the corner, the answer spoken, typing
//! where the person was typing. What came after the name is its first turn;
//! the name alone opens it and listens. It ends after a short quiet, and the
//! listening for the name starts again.
//!
//! The listening is the service's ([`jatayu_service::speech::wake`]): a
//! model trained on the one name hears it, and the recogniser voice mode
//! uses writes down what came after it, with nothing kept and nothing said
//! without the name ever leaving it. The name is the same for everybody and
//! cannot be changed.
//!
//! A window looking at a vault on another computer listens too, but the
//! listening cannot be the server's: that would send everything said in this
//! room across the connection. The same small model that spots the name for
//! the service ([`jatayu_service::speech::spotter`]) runs here instead, over
//! the microphone, and only when it is sure ([`SURE`]) does anything leave:
//! the audio that came after the name, and then the conversation as the talk
//! key's is ([`listen_remote`]). This module decides when to listen
//! -- [`hold_back`] -- and holds the microphone while it does. It never claims
//! the microphone from anything: voice mode, voice typing, a meeting being
//! recorded, write-by-voice, something being read aloud and the talk key's
//! conversation all come first, and it stops for them within half a second
//! of their starting and listens again when they are done; so does another
//! application's call, unless that is switched off. See
//! `docs/plans/wake-word.md`.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::speech::spotter::{Model, Spotter};
use jatayu_service::speech::wake::{NAME, WakeLink, Woken};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::audio::engine::{AudioEngine, EngineEvent, EngineOptions, EngineSink};
use crate::state::{AppState, SessionHandle};

// ---- the per-machine setting -------------------------------------------------

/// The wake word's setting on this machine, beside the talk key's: the
/// microphone it listens to is this computer's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub enabled: bool,
    /// Stop listening while another application has the microphone: on a
    /// call, what is said is for the call.
    pub pause_in_calls: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: false, pause_in_calls: true }
    }
}

const FILE: &str = "wake.json";

/// The setting as last read or saved: read from its file once, then kept
/// here, since [`look`] wants it twice a second and [`set_wake_settings`] is
/// the one thing that changes it.
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

fn save_config(config: &Config) -> Result<(), String> {
    crate::machine_config::save(FILE, config)?;
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(config.clone());
    Ok(())
}

fn load_config() -> Config {
    let mut kept = CONFIG.lock().unwrap_or_else(|e| e.into_inner());
    kept.get_or_insert_with(|| crate::machine_config::load(FILE)).clone()
}

// ---- deciding when to listen -------------------------------------------------

/// How often whether to listen is looked at: how long something that wants
/// the microphone shares it with this before this lets go.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How often, while it listens, the microphone's filters are looked at
/// again: their models may have finished downloading
/// ([`crate::microphone::filters`]). Changed, it opens again with the new
/// within this.
const FILTERS_CHECK: Duration = Duration::from_secs(15);

/// How long after the listening could not be started -- no speech model, the
/// microphone refused -- before it is tried again.
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Why it is not listening when it is switched on. Each is a moment, not a
/// fault: it listens again when the reason has gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reason {
    Off,
    Locked,
    /// Something of this application's has the microphone, or the speakers
    /// are reading something aloud that the microphone would hear.
    Busy,
    /// A conversation is going on -- one the name began, or the key.
    Talking,
    /// Another application has the microphone.
    Call,
}

/// What is true now that decides whether to listen, gathered so that the
/// rule itself ([`reason`]) is a function of nothing else.
#[derive(Debug, Clone, Copy, Default)]
struct Now {
    enabled: bool,
    unlocked: bool,
    busy: bool,
    talking: bool,
    pause_in_calls: bool,
    others_have_microphone: bool,
}

/// Why not to listen now, or `None` to listen.
fn reason(now: Now) -> Option<Reason> {
    if !now.enabled {
        Some(Reason::Off)
    } else if !now.unlocked {
        Some(Reason::Locked)
    } else if now.busy {
        Some(Reason::Busy)
    } else if now.talking {
        Some(Reason::Talking)
    } else if now.pause_in_calls && now.others_have_microphone {
        Some(Reason::Call)
    } else {
        None
    }
}

/// [`reason`], as things stand.
fn hold_back(app: &AppHandle, config: &Config) -> Option<Reason> {
    let state = app.state::<AppState>();
    let busy = state.voice().lock().unwrap().is_some()
        || state.capture().lock().unwrap().is_some()
        || state.dictation().lock().unwrap().is_some()
        || state.listen().lock().unwrap().is_some();
    reason(Now {
        enabled: config.enabled,
        unlocked: state.is_unlocked(),
        busy,
        talking: crate::talk::is_talking(),
        pause_in_calls: config.pause_in_calls,
        others_have_microphone: app.state::<crate::micwatch::MicWatch>().others_using(),
    })
}

/// Listening, and why not when it is not.
#[derive(Default)]
struct Listener {
    /// The task that listens, from the moment it is started until it is
    /// stopped or has stopped by itself.
    task: Option<tauri::async_runtime::JoinHandle<()>>,
    /// The microphone is open and the name is being listened for.
    hearing: bool,
    /// Why it could not listen when it last tried, in words for Settings.
    problem: Option<String>,
    /// Not tried again before this, after it could not listen.
    retry_at: Option<Instant>,
    /// The listening that is running (or last ran) is this computer's own
    /// spotter for a vault on another computer, not the service's.
    remote: bool,
    /// When the vault was first seen open since it was last seen locked:
    /// listening starts [`crate::talk::SETTLE_AFTER_UNLOCK`] after it.
    unlocked_since: Option<Instant>,
}

static LISTENER: Mutex<Listener> = Mutex::new(Listener {
    task: None,
    hearing: false,
    problem: None,
    retry_at: None,
    remote: false,
    unlocked_since: None,
});

fn listener() -> MutexGuard<'static, Listener> {
    LISTENER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the microphone is open for the wake word right now. For
/// `micwatch` on a Mac too old to say which program holds the microphone,
/// where this listening would otherwise look like somebody else's call.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn hearing() -> bool {
    listener().hearing
}

/// Look after the listening for the life of the process: start it when it
/// may run and stop it when it may not.
pub fn install(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            look(&app);
        }
    });
}

/// Start or stop the listening, as [`hold_back`] says now.
fn look(app: &AppHandle) {
    let config = load_config();
    // Off, as it is unless somebody turned it on: nothing else to look at.
    let held_back = if config.enabled { hold_back(app, &config) } else { Some(Reason::Off) };
    // Followed whether or not it is switched on, so that switching it on in
    // Settings long after an unlock starts it at once.
    let unlocked = app.state::<AppState>().is_unlocked();
    let remote = app.state::<AppState>().is_remote();
    let mut listener = listener();
    listener.unlocked_since = match listener.unlocked_since {
        _ if !unlocked => None,
        None => Some(Instant::now()),
        since => since,
    };
    if listener.task.as_ref().is_some_and(|task| task.inner().is_finished()) {
        listener.task = None;
        listener.hearing = false;
    }
    // Listening that was begun for the other kind of vault -- the window was
    // pointed at a server, or back -- is over: its listener has nothing to
    // hear from any more.
    if listener.task.is_some() && listener.remote != remote {
        stop(&mut listener);
    }
    match (held_back, listener.task.is_some()) {
        (Some(_), true) => stop(&mut listener),
        (None, false) => {
            if listener.retry_at.is_some_and(|at| Instant::now() < at) {
                return;
            }
            // Just unlocked: the recogniser, unless it is still in memory,
            // waits for the first screen to have read the vault. See
            // `talk::SETTLE_AFTER_UNLOCK`.
            if settling(listener.unlocked_since, Instant::now())
                && !jatayu_service::speech::ready::recogniser_resident()
            {
                return;
            }
            listener.retry_at = None;
            listener.remote = remote;
            listener.task = Some(tauri::async_runtime::spawn(listen(app.clone())));
        }
        _ => {}
    }
}

/// Whether the vault, open since `unlocked_since`, was unlocked too lately at
/// `now` for listening to start by itself.
fn settling(unlocked_since: Option<Instant>, now: Instant) -> bool {
    unlocked_since
        .is_none_or(|since| now.saturating_duration_since(since) < crate::talk::SETTLE_AFTER_UNLOCK)
}

fn stop(listener: &mut Listener) {
    if let Some(task) = listener.task.take() {
        task.abort();
    }
    listener.hearing = false;
}

/// Open the microphone again, with what has changed about it since --
/// Settings' filters ([`crate::microphone`]) -- if it is listening; and try
/// again now if it could not.
pub fn relisten(app: &AppHandle) {
    {
        let mut listener = listener();
        stop(&mut listener);
        listener.problem = None;
        listener.retry_at = None;
    }
    look(app);
}

/// Could not listen: say why, and try again later.
fn refused(why: String) {
    tracing::info!(problem = %why, "wake word: not listening");
    let mut listener = listener();
    listener.problem = Some(why);
    listener.hearing = false;
    listener.retry_at = Some(Instant::now() + RETRY_AFTER);
}

/// Listen until the name is heard, then hand over to the talk key's
/// conversation. Aborted when listening must stop; the microphone and the
/// listener go with it.
async fn listen(app: AppHandle) {
    match app.state::<AppState>().session() {
        SessionHandle::Local(service) => listen_local(app, service).await,
        SessionHandle::Remote(_) => listen_remote(app).await,
    }
}

/// [`listen`] over the service in this process, which hears the name itself.
async fn listen_local(app: AppHandle, service: Arc<jatayu_service::service::Service>) {
    let WakeLink { input, mut woken } = match service.wake_open().await {
        Ok(link) => link,
        Err(e) => return refused(e.message),
    };
    let sink: EngineSink = Arc::new(move |event| match event {
        EngineEvent::Microphone(block) => {
            let _ = input.send(block);
        }
        EngineEvent::Failed(message) => {
            tracing::info!(error = %message, "wake word: the microphone failed");
        }
        EngineEvent::Played(_) => {}
    });
    let options = EngineOptions { microphone: true, speaker: false, echo_cancellation: false };
    let filters = crate::microphone::filters();
    let cleanup = crate::microphone::cleanup(&crate::remote::Session::Local(service.clone())).await;
    let engine = match AudioEngine::start(options, cleanup, sink).await {
        Ok(engine) => engine,
        Err(e) => return refused(e.to_string()),
    };
    {
        let mut listener = listener();
        listener.hearing = true;
        listener.problem = None;
    }
    let mut filters_check = tokio::time::interval(FILTERS_CHECK);
    filters_check.tick().await;
    loop {
        tokio::select! {
            heard = woken.recv() => {
                let Some(Woken { rest }) = heard else { break };
                // Something may have taken the microphone in the moment it
                // took to hear the name: what was said was for that.
                if hold_back(&app, &load_config()).is_some() {
                    continue;
                }
                drop(engine);
                listener().hearing = false;
                crate::talk::wake(&app, rest);
                return;
            }
            _ = filters_check.tick() => {
                // A filter now there or gone: [`look`] starts it again, with
                // the new.
                if crate::microphone::filters() != filters {
                    drop(engine);
                    listener().hearing = false;
                    return;
                }
            }
        }
    }
    // The recogniser went away; tried again in a while.
    drop(engine);
    refused("Listening for the name stopped unexpectedly.".into());
}

// ---- a vault on another computer ---------------------------------------------

/// How sure of the name the spotter must have grown ([`Spotter::peak`]) for
/// this computer to wake the assistant on a server. The service's own
/// listening lets its recogniser agree and asks this much only when it does
/// not; here there is no recogniser to ask, and a false wake sends a stranger's
/// sentence off the machine, so it is always this strict: 0.04 false wakes an
/// hour, against 0.31 at the model's own threshold.
const SURE: f32 = 0.99;

/// How much audio is kept, so that what followed the name is still in hand
/// when the spotter has grown sure of it.
const KEEP: usize = 3 * 16_000;

/// How long after a hit the spotter's score is let grow before it is judged:
/// a hit is reported as soon as a step reaches the model's threshold, often
/// before the name is over. Eight steps of 80 ms.
const CONFIRM: u64 = 8 * jatayu_service::speech::spotter::STEP as u64;

/// What is kept of the microphone, and the one hit being waited on. Plain
/// counting, apart from the spotter, so that it can be tested without a model.
#[derive(Default)]
struct Tail {
    /// The newest [`KEEP`] samples heard.
    ring: std::collections::VecDeque<i16>,
    /// How many samples have been heard in all, on the spotter's clock.
    fed: u64,
    /// The sample a hit says the name ended by, until it is judged.
    pending: Option<u64>,
}

impl Tail {
    fn push(&mut self, block: &[i16]) {
        self.fed += block.len() as u64;
        self.ring.extend(block.iter().copied());
        let over = self.ring.len().saturating_sub(KEEP);
        self.ring.drain(..over);
    }

    /// The spotter heard the name, ending by `end`. One is judged at a time.
    fn hit(&mut self, end: u64) {
        if self.pending.is_none() {
            self.pending = Some(end);
        }
    }

    /// The hit that has waited long enough to be judged, now no longer
    /// waited on.
    fn due(&mut self) -> Option<u64> {
        let end = self.pending.filter(|end| self.fed >= end + CONFIRM)?;
        self.pending = None;
        Some(end)
    }

    /// The room's quiet: the level of the quietest tenth of the frames kept,
    /// which reach back to before the name.
    fn quiet_level(&self) -> f32 {
        let kept: Vec<i16> = self.ring.iter().copied().collect();
        let mut levels = frame_levels(&kept);
        if levels.is_empty() {
            return 0.0;
        }
        levels.sort_by(f32::total_cmp);
        levels[levels.len() / 10]
    }

    /// What was heard after sample `end`, which is all that is ever sent:
    /// nothing from before it.
    fn after(&self, end: u64) -> Vec<i16> {
        let first = self.fed - self.ring.len() as u64;
        let skip = end.saturating_sub(first).min(self.ring.len() as u64) as usize;
        self.ring.iter().skip(skip).copied().collect()
    }
}

/// The loudness of each 20 ms frame of `audio`, as RMS on the sample scale.
fn frame_levels(audio: &[i16]) -> Vec<f32> {
    audio
        .as_chunks::<SPEECH_FRAME>()
        .0
        .iter()
        .map(|frame| {
            let sum: f32 = frame.iter().map(|&s| f32::from(s) * f32::from(s)).sum();
            (sum / SPEECH_FRAME as f32).sqrt()
        })
        .collect()
}

/// 20 ms at 16 kHz.
const SPEECH_FRAME: usize = 320;

/// Whether what was heard after the name holds speech, judged by loudness
/// alone: no recogniser runs on this computer for a vault on a server.
///
/// The audio is at least [`CONFIRM`] long (the spotter waits that long to be
/// sure), but a hit can come before the name is over, so its first 320 ms is
/// skipped. What is left counts as speech when enough frames stand well above
/// `quiet` -- the room's own level, from the seconds kept around the name --
/// and above a floor no voice falls under. When in doubt it says no, which
/// plays the listening sound: the answer to the name said alone, and
/// harmless otherwise.
fn holds_speech(audio: &[i16], quiet: f32) -> bool {
    const NAME_TAIL: usize = 16 * SPEECH_FRAME;
    const FLOOR: f32 = 300.0;
    const RISE: f32 = 3.0;
    const VOICED_FRAMES: usize = 5;
    let Some(rest) = audio.get(NAME_TAIL..) else { return false };
    let bar = (quiet * RISE).max(FLOOR);
    frame_levels(rest).iter().filter(|&&level| level > bar).count() >= VOICED_FRAMES
}

/// This computer's own listening for the name, for a vault on a server.
struct ClientSpotter {
    spotter: Spotter,
    tail: Tail,
}

impl ClientSpotter {
    fn new(model: Arc<Model>) -> Self {
        Self { spotter: Spotter::new(model), tail: Tail::default() }
    }

    /// Hear another block of the microphone. `Some` when the name has been
    /// heard and the spotter is sure of it: what was said after it, and
    /// whether that held speech.
    fn hear(&mut self, block: &[i16]) -> Option<(Vec<i16>, bool)> {
        self.tail.push(block);
        for hit in self.spotter.push(block) {
            self.tail.hit(hit.end_sample);
        }
        let end = self.tail.due()?;
        (self.spotter.peak() >= SURE).then(|| {
            let after = self.tail.after(end);
            let spoken = holds_speech(&after, self.tail.quiet_level());
            (after, spoken)
        })
    }
}

/// [`listen`] for a vault on another computer: the name is spotted here, and
/// nothing leaves this computer until it is. Then the conversation opens as
/// the talk key's does, over the connection, and what followed the name is
/// its first audio.
async fn listen_remote(app: AppHandle) {
    let model = match Model::jatayu() {
        Ok(model) => model,
        Err(e) => return refused(e.message),
    };
    let (found, mut woken) = tokio::sync::mpsc::unbounded_channel::<(Vec<i16>, bool)>();
    let spotter = Mutex::new(ClientSpotter::new(model));
    let sink: EngineSink = Arc::new(move |event| match event {
        EngineEvent::Microphone(block) => {
            let after = spotter.lock().unwrap_or_else(|e| e.into_inner()).hear(&block);
            if let Some(after) = after {
                let _ = found.send(after);
            }
        }
        EngineEvent::Failed(message) => {
            tracing::info!(error = %message, "wake word: the microphone failed");
        }
        EngineEvent::Played(_) => {}
    });
    let options = EngineOptions { microphone: true, speaker: false, echo_cancellation: false };
    let filters = crate::microphone::filters();
    let session = app.state::<AppState>().session().as_session();
    let cleanup = crate::microphone::cleanup(&session).await;
    let engine = match AudioEngine::start(options, cleanup, sink).await {
        Ok(engine) => engine,
        Err(e) => return refused(e.to_string()),
    };
    {
        let mut listener = listener();
        listener.hearing = true;
        listener.problem = None;
    }
    let mut filters_check = tokio::time::interval(FILTERS_CHECK);
    filters_check.tick().await;
    loop {
        tokio::select! {
            heard = woken.recv() => {
                let Some((after, spoken)) = heard else { break };
                // Something may have taken the microphone in the moment it
                // took to hear the name: what was said was for that.
                if hold_back(&app, &load_config()).is_some() {
                    continue;
                }
                drop(engine);
                listener().hearing = false;
                crate::voice::set_prelude(after);
                crate::talk::wake_with_prelude(&app, spoken);
                return;
            }
            _ = filters_check.tick() => {
                if crate::microphone::filters() != filters {
                    drop(engine);
                    listener().hearing = false;
                    return;
                }
            }
        }
    }
    drop(engine);
    refused("Listening for the name stopped unexpectedly.".into());
}

// ---- commands ----------------------------------------------------------------

/// What Settings draws for the wake word.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeSettings {
    pub enabled: bool,
    /// The wake word, which is the same for everybody.
    pub name: &'static str,
    pub pause_in_calls: bool,
    /// The microphone is open and the name is being listened for.
    pub listening: bool,
    /// Why it could not listen when it last tried.
    pub problem: Option<String>,
    /// Why it is not listening right now, while switched on: a moment that
    /// will pass, unlike `problem`.
    pub waiting: Option<&'static str>,
}

impl Reason {
    /// Why it is waiting, as Settings says it. `None` for being switched
    /// off, which the switch says.
    fn waiting(self) -> Option<&'static str> {
        match self {
            Reason::Off => None,
            Reason::Locked => Some("Not listening while the vault is locked."),
            Reason::Busy => Some("Waiting while the microphone is in use here."),
            Reason::Talking => Some("Waiting for the conversation to end."),
            Reason::Call => Some("Waiting while another application has the microphone."),
        }
    }
}

fn settings(app: &AppHandle) -> WakeSettings {
    let config = load_config();
    let waiting = hold_back(app, &config).and_then(Reason::waiting);
    let listener = listener();
    // Switched on and free to listen, in the moment after an unlock.
    let starting = config.enabled
        && waiting.is_none()
        && listener.task.is_none()
        && settling(listener.unlocked_since, Instant::now());
    let waiting = waiting.or(starting.then_some("Starting in a moment."));
    WakeSettings {
        enabled: config.enabled,
        name: NAME,
        pause_in_calls: config.pause_in_calls,
        listening: listener.hearing,
        problem: if config.enabled { listener.problem.clone() } else { None },
        waiting,
    }
}

#[tauri::command]
pub async fn wake_settings(app: AppHandle) -> CommandResult<WakeSettings> {
    Ok(settings(&app))
}

/// Switch the wake word on or off, or change whether it stops for calls.
/// Listening starts again at once with what was chosen.
#[tauri::command]
pub async fn set_wake_settings(
    app: AppHandle,
    enabled: bool,
    pause_in_calls: Option<bool>,
) -> CommandResult<WakeSettings> {
    let mut config = load_config();
    config.enabled = enabled;
    config.pause_in_calls = pause_in_calls.unwrap_or(config.pause_in_calls);
    save_config(&config).map_err(|e| CommandError::new("wake", e))?;
    if !enabled {
        // Voice mode and voice typing were told to expect the name it
        // listened for; switched off, it is nothing to expect.
        if let Some(service) = app.state::<AppState>().local_service() {
            service.forget_wake_names();
        }
    }
    {
        // A refusal is worth trying again now that something has changed.
        let mut listener = listener();
        stop(&mut listener);
        listener.problem = None;
        listener.retry_at = None;
    }
    look(&app);
    Ok(settings(&app))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_after_the_name_hold_back_the_listening_sound() {
        let quiet = |n: usize| vec![20i16; n];
        let voice =
            |n: usize| (0..n).map(|i| if i % 2 == 0 { 4000 } else { -4000 }).collect::<Vec<i16>>();
        let tail = 16 * SPEECH_FRAME;
        let room = 20.0;
        let confirm = CONFIRM as usize;
        // Silence after the name: the name was said alone.
        assert!(!holds_speech(&quiet(confirm), room));
        // Too little to judge.
        assert!(!holds_speech(&quiet(tail + 100), room));
        // The end of the name in the first moment, then quiet.
        let mut name_end = voice(tail);
        name_end.extend(quiet(confirm - tail));
        assert!(!holds_speech(&name_end, room));
        // The command straight after the name, filling the whole window.
        assert!(holds_speech(&voice(confirm), room));
        // A pause, then the command.
        let mut command = quiet(tail + 3 * SPEECH_FRAME);
        command.extend(voice(confirm));
        assert!(holds_speech(&command, room));
        // A loud room is not speech by itself.
        assert!(!holds_speech(&voice(confirm), 4000.0));
    }

    #[test]
    fn the_room_is_as_quiet_as_its_quietest_moments() {
        let mut tail = Tail::default();
        tail.push(&vec![10i16; 16_000]);
        tail.push(
            &(0..16_000).map(|i| if i % 2 == 0 { 3000 } else { -3000 }).collect::<Vec<i16>>(),
        );
        assert!(tail.quiet_level() < 50.0);
    }

    fn free() -> Now {
        Now { enabled: true, unlocked: true, pause_in_calls: true, ..Now::default() }
    }

    #[test]
    fn it_listens_only_when_on_unlocked_here_and_nothing_else_needs_the_microphone() {
        assert_eq!(reason(free()), None);
        assert_eq!(reason(Now { enabled: false, ..free() }), Some(Reason::Off));
        assert_eq!(reason(Now { unlocked: false, ..free() }), Some(Reason::Locked));
        assert_eq!(reason(Now { busy: true, ..free() }), Some(Reason::Busy));
        assert_eq!(reason(Now { talking: true, ..free() }), Some(Reason::Talking));
    }

    #[test]
    fn nothing_before_the_name_is_ever_kept_for_sending() {
        let mut tail = Tail::default();
        tail.push(&(0..1000).map(|i| i as i16).collect::<Vec<_>>());
        tail.hit(600);
        assert_eq!(tail.due(), None, "the score is let grow first");
        tail.push(&vec![7; CONFIRM as usize]);
        let end = tail.due().expect("waited long enough");
        assert_eq!(end, 600);
        let after = tail.after(end);
        assert_eq!(after.len(), 1000 + CONFIRM as usize - 600);
        assert_eq!(after[0], 600, "the first sample after the name");
        assert_eq!(tail.due(), None, "judged once");
    }

    #[test]
    fn only_the_newest_three_seconds_are_held() {
        let mut tail = Tail::default();
        tail.push(&vec![1; KEEP]);
        tail.push(&[2; 100]);
        assert_eq!(tail.ring.len(), KEEP);
        assert_eq!(tail.fed, KEEP as u64 + 100);
        // A name that ended before what is held: only what is held can go.
        assert_eq!(tail.after(0).len(), KEEP);
        assert!(tail.after(u64::MAX).is_empty());
    }

    #[test]
    fn a_second_hit_waits_for_the_first_to_be_judged() {
        let mut tail = Tail::default();
        tail.hit(10);
        tail.hit(20);
        tail.push(&vec![0; 10 + CONFIRM as usize]);
        assert_eq!(tail.due(), Some(10));
    }

    #[test]
    fn a_call_stops_it_unless_that_is_switched_off() {
        let call = Now { others_have_microphone: true, ..free() };
        assert_eq!(reason(call), Some(Reason::Call));
        assert_eq!(reason(Now { pause_in_calls: false, ..call }), None);
    }

    #[test]
    fn it_waits_a_moment_after_an_unlock_before_listening_by_itself() {
        let unlocked = Instant::now();
        assert!(settling(None, unlocked), "not seen unlocked yet");
        assert!(settling(Some(unlocked), unlocked + Duration::from_secs(1)));
        assert!(!settling(Some(unlocked), unlocked + crate::talk::SETTLE_AFTER_UNLOCK));
        assert!(!settling(Some(unlocked), unlocked + Duration::from_secs(3600)));
    }

    #[test]
    fn it_is_off_until_switched_on_and_stops_for_calls() {
        let config = Config::default();
        assert!(!config.enabled);
        assert!(config.pause_in_calls);
        let saved: Config = serde_json::from_str(r#"{"enabled": true}"#).unwrap();
        assert!(saved.enabled && saved.pause_in_calls);
    }

    #[test]
    fn a_name_chosen_before_there_was_one_wake_word_is_left_behind() {
        // Saved when the names it answered to could be chosen: the setting
        // still reads, and the name is not written back.
        let saved: Config =
            serde_json::from_str(r#"{"enabled": true, "names": "Jimmy", "pauseInCalls": false}"#)
                .unwrap();
        assert_eq!(saved, Config { enabled: true, pause_in_calls: false });
        assert!(!serde_json::to_string(&saved).unwrap().contains("Jimmy"));
    }
}
