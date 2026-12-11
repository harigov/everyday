//! Talking to the assistant from another device.
//!
//! A phone paired with this computer has a microphone and a speaker and none
//! of the models: the voice session runs here
//! ([`Service::voice_open_remote`]), and its audio and its events cross one
//! WebSocket, `/v1/voice`. The other device's half is
//! [`RemoteClient::voice_open`](crate::client::RemoteClient::voice_open),
//! which hands its caller the same [`VoiceLink`] a session on its own
//! computer would -- so everything above it, the microphone and the speaker,
//! the echo cancelling, the bar on screen, is the desktop's own voice
//! transport, unchanged.
//!
//! # On the wire
//!
//! ```text
//!   client -> here  text    {"type":"open","conversationId":..,"onScreen":..}   first, once
//!                           (and, from a desktop's talk key or wake word,
//!                           "typing", "woken", "voiceCheck", "focusedApp",
//!                           and "device", what it hears and speaks with
//!                           itself: see [`crate::engine`])
//!                           {"type":"played","utterance":n}, muted, screen, stop,
//!                           focus {app} (the app with the keyboard changed),
//!                           spoken {text}, chime (the wake word's first words),
//!                           typeResult / selectionResult (answers, below)
//!                   binary  microphone audio: 16 kHz mono, little-endian i16
//!   here -> client  text    {"type":"opened"} or {"type":"failed",..}, then
//!                           pause, resume, clear, working, chime,
//!                           {"type":"event","event":<VoiceEvent>}, and, to a
//!                           session that offered to type, typeText {id,text}
//!                           and selectedText {id}: this end asking that
//!                           desktop's keyboard (see [`RemoteTypist`])
//!                   binary  audio to play: utterance (u64 LE), sample rate
//!                           (u32 LE), then the samples (i16 LE)
//! ```
//!
//! Plain PCM rather than a codec: 16 kHz speech is 32 kB a second up and
//! about that down, nothing on a home network or a tailnet, and it keeps a
//! codec out of a phone build that has none.
//!
//! The two halves are [`relay`] here and [`link_over`] there, each working on
//! channels of [`Frame`]s rather than on a WebSocket library's own types, so
//! they can be run against each other in a test without either.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use jatayu_core::ConversationId;
use jatayu_core::agent::onscreen::OnScreen;
use jatayu_core::speech::DeviceSpeech;
use jatayu_service::Service;
use jatayu_service::agent::Typist;
use jatayu_service::ctx::Ctx;
use jatayu_service::error::CommandError;
use jatayu_service::speech::owner::Strictness;
use jatayu_service::voice::assistant::RemoteOpen;
use jatayu_service::voice::{VoiceEvent, VoiceInput, VoiceLink, VoiceOutput};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::frames::{bytes_to_samples, parse_play, play_frame, samples_to_bytes, text};
// The socket helpers began here and moved to `crate::frames`; the routes and
// the client still reach them by these names.
pub use crate::frames::{Frame, LOST, axum_socket, tungstenite_socket, until};

/// Where a client opens a session.
pub const ROUTE: &str = crate::wire::path::VOICE;

/// What a client says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClientMessage {
    /// Open a session on this conversation. First, and only once.
    Open {
        conversation_id: ConversationId,
        #[serde(default)]
        on_screen: Option<Value>,
        /// The talk key or the wake word began it: "type that" types into
        /// this desktop, through [`ServerMessage::TypeText`]. A client that
        /// says nothing here is a window's microphone button, as before.
        #[serde(default)]
        typing: bool,
        /// The wake word began it.
        #[serde(default)]
        woken: bool,
        /// This desktop's "only my voice" strictness, `None` for not
        /// checking.
        #[serde(default)]
        voice_check: Option<Strictness>,
        /// The app with focus on this desktop as the session began.
        #[serde(default)]
        focused_app: Option<String>,
        /// What this device chose to hear and speak with instead of what the
        /// computer uses: see [`crate::engine`]. A computer too old to know
        /// it uses its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceSpeech>,
    },
    Played {
        utterance: u64,
    },
    Muted {
        muted: bool,
    },
    Screen {
        #[serde(default)]
        on_screen: Option<Value>,
    },
    Stop,
    /// The app with focus on this desktop is now `app`: sent by a client with
    /// a typist whenever it changes, so a later turn is told the app the
    /// person is in now and not the one they were in as the session opened.
    /// An older server does not know it and drops it as unreadable.
    Focus {
        #[serde(default)]
        app: Option<String>,
    },
    /// What the person said after the wake word, before the session opened,
    /// to be taken as their first turn.
    Spoken {
        text: String,
    },
    /// Play the listening chime, as the wake word's session begins.
    Chime,
    /// The answer to [`ServerMessage::TypeText`]: `error` says why not.
    TypeResult {
        id: u64,
        #[serde(default)]
        error: Option<String>,
    },
    /// The answer to [`ServerMessage::SelectedText`]: the text, or `error`.
    SelectionResult {
        id: u64,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
}

/// What this end says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    /// The session is open: what follows is it.
    Opened,
    /// It could not be: no voice chosen here, the vault locked, a scope the
    /// device lacks. The socket closes after this.
    Failed {
        code: String,
        message: String,
    },
    Pause,
    Resume,
    Clear,
    Working {
        on: bool,
    },
    Chime,
    Event {
        event: VoiceEvent,
    },
    /// Type `text` where this desktop's cursor is. Answered with
    /// [`ClientMessage::TypeResult`] under the same `id`.
    TypeText {
        id: u64,
        text: String,
    },
    /// Read what is selected on this desktop. Answered with
    /// [`ClientMessage::SelectionResult`] under the same `id`.
    SelectedText {
        id: u64,
    },
}

/// A session's output, as the frame that carries it to the client.
fn output_frame(output: VoiceOutput) -> Frame {
    match output {
        VoiceOutput::Play { utterance, samples, sample_rate } => {
            play_frame(utterance, sample_rate, &samples)
        }
        VoiceOutput::Pause => text(&ServerMessage::Pause),
        VoiceOutput::Resume => text(&ServerMessage::Resume),
        VoiceOutput::Clear => text(&ServerMessage::Clear),
        VoiceOutput::Working(on) => text(&ServerMessage::Working { on }),
        VoiceOutput::Chime => text(&ServerMessage::Chime),
        VoiceOutput::Event(event) => text(&ServerMessage::Event { event }),
    }
}

/// What a client hands its session, as the frame that carries it here.
/// `None` for what the session here is handed directly (updates,
/// explanations). The wake word's first words and chime cross, so that a
/// desktop connected from another computer can be woken by name.
fn input_frame(input: VoiceInput) -> Option<Frame> {
    Some(match input {
        VoiceInput::Audio(samples) => {
            let mut bytes = Vec::new();
            samples_to_bytes(&samples, &mut bytes);
            Frame::Binary(bytes)
        }
        VoiceInput::Played { utterance } => text(&ClientMessage::Played { utterance }),
        VoiceInput::Muted(muted) => text(&ClientMessage::Muted { muted }),
        VoiceInput::Screen(on_screen) => text(&ClientMessage::Screen {
            on_screen: on_screen.and_then(|s| serde_json::to_value(*s).ok()),
        }),
        VoiceInput::Stop => text(&ClientMessage::Stop),
        VoiceInput::Spoken(words) => text(&ClientMessage::Spoken { text: words }),
        VoiceInput::Chime => text(&ClientMessage::Chime),
        VoiceInput::Say(_) | VoiceInput::Update(_) => return None,
    })
}

fn screen(on_screen: Option<Value>) -> VoiceInput {
    VoiceInput::Screen(on_screen.as_ref().and_then(OnScreen::lenient).map(Box::new))
}

/// This end of a session: the client's frames into `link`, and what it says
/// back out, until either the client goes -- which stops the session -- or
/// the session ends.
pub async fn relay(frames: UnboundedReceiver<Frame>, out: UnboundedSender<Frame>, link: VoiceLink) {
    relay_with(frames, out, link, None).await;
}

/// [`relay`], with the typist the client's answers to type and read the
/// selection go to. `None` for a session that never offered to type.
pub async fn relay_with(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
    link: VoiceLink,
    typist: Option<Arc<RemoteTypist>>,
) {
    let VoiceLink { input, mut output } = link;
    loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                None | Some(Frame::Close) => {
                    // The client is gone: nobody is there to hear the rest.
                    let _ = input.send(VoiceInput::Stop);
                    break;
                }
                Some(Frame::Binary(bytes)) => {
                    let _ = input.send(VoiceInput::Audio(bytes_to_samples(&bytes)));
                }
                Some(Frame::Text(raw)) => match serde_json::from_str::<ClientMessage>(&raw) {
                    Ok(ClientMessage::Played { utterance }) => {
                        let _ = input.send(VoiceInput::Played { utterance });
                    }
                    Ok(ClientMessage::Muted { muted }) => {
                        let _ = input.send(VoiceInput::Muted(muted));
                    }
                    Ok(ClientMessage::Screen { on_screen }) => {
                        let _ = input.send(screen(on_screen));
                    }
                    Ok(ClientMessage::Stop) => {
                        let _ = input.send(VoiceInput::Stop);
                    }
                    Ok(ClientMessage::Focus { app }) => {
                        if let Some(typist) = &typist {
                            typist.set_focused(app);
                        }
                    }
                    Ok(ClientMessage::Spoken { text: words }) => {
                        let _ = input.send(VoiceInput::Spoken(words));
                    }
                    Ok(ClientMessage::Chime) => {
                        let _ = input.send(VoiceInput::Chime);
                    }
                    Ok(ClientMessage::TypeResult { id, error }) => {
                        if let Some(typist) = &typist {
                            typist.answer(id, error.map_or(Ok(None), Err));
                        }
                    }
                    Ok(ClientMessage::SelectionResult { id, text: selected, error }) => {
                        if let Some(typist) = &typist {
                            typist.answer(id, match error {
                                Some(error) => Err(error),
                                None => Ok(Some(selected.unwrap_or_default())),
                            });
                        }
                    }
                    Ok(ClientMessage::Open { .. }) => {}
                    Err(e) => tracing::debug!(error = %e, "a voice client sent something unreadable"),
                },
            },
            said = output.recv() => match said {
                // Over, and everything it had to say has been sent.
                None => break,
                Some(said) => {
                    if out.send(output_frame(said)).is_err() {
                        let _ = input.send(VoiceInput::Stop);
                        break;
                    }
                }
            },
        }
    }
    // Anything the session was still waiting on the desktop for will not come.
    if let Some(typist) = &typist {
        typist.close();
    }
    let _ = out.send(Frame::Close);
}

/// A session opened by a client over a socket: the first frame names the
/// conversation, and the session is this service's to run.
pub async fn serve(
    service: Arc<Service>,
    ctx: Ctx,
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) {
    let fail = |e: CommandError| {
        let _ = out.send(text(&ServerMessage::Failed { code: e.code, message: e.message }));
        let _ = out.send(Frame::Close);
    };
    let Some(Frame::Text(first)) = frames.recv().await else { return };
    let Ok(ClientMessage::Open {
        conversation_id,
        on_screen,
        typing,
        woken,
        voice_check,
        focused_app,
        device,
    }) = serde_json::from_str(&first)
    else {
        return fail(CommandError::new(
            "invalid",
            "a voice session starts by saying which conversation",
        ));
    };
    // Only a session the talk key or the wake word began has a field of this
    // desktop's to type into.
    let typist = typing.then(|| RemoteTypist::new(out.clone(), focused_app.clone()));
    let open = RemoteOpen { typing, woken, voice_check, focused_app };
    let offered = typist.clone().map(|t| t as Arc<dyn Typist>);
    let (frames, client) = match crate::engine::asking(frames, &out, device) {
        Ok(asking) => asking,
        Err(e) => return fail(e),
    };
    match service.voice_open_remote_with(conversation_id, &ctx, open, offered, client).await {
        Err(e) => fail(e),
        Ok(link) => {
            let _ = link.input.send(screen(on_screen));
            let _ = out.send(text(&ServerMessage::Opened));
            relay_with(frames, out, link, typist).await;
        }
    }
}

/// How long the desktop has to type what it was asked to.
const TYPE_WAIT: Duration = Duration::from_secs(8);

/// How often a desktop looks for a change of the app with the keyboard.
const FOCUS_POLL: Duration = Duration::from_secs(1);

/// How long the desktop has to read what is selected.
const SELECTION_WAIT: Duration = Duration::from_secs(5);

/// What a request to the desktop is answered with: `Some` text for a
/// selection, `None` for a typing that went through; the error says why not.
type Answer = Result<Option<String>, String>;

struct TypistInner {
    out: UnboundedSender<Frame>,
    pending: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
    next: AtomicU64,
    /// The app with the keyboard now: set from the first `open` and then
    /// by each `focus` the client sends.
    focused: Mutex<Option<String>>,
}

/// The desktop's keyboard, as the session here sees it: a [`Typist`] whose
/// every call is a request over the socket, answered by the client's own
/// typist. A call that is not answered in time -- the desktop busy, asleep,
/// gone -- is an error in words for the person, never a wait without end.
pub struct RemoteTypist {
    inner: Arc<TypistInner>,
}

impl RemoteTypist {
    /// A typist speaking over `out`, telling the session `focused_app` is the
    /// app that had the keyboard.
    pub fn new(out: UnboundedSender<Frame>, focused_app: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            inner: Arc::new(TypistInner {
                out,
                pending: Mutex::new(HashMap::new()),
                next: AtomicU64::new(1),
                focused: Mutex::new(focused_app),
            }),
        })
    }

    /// The client's answer to request `id`. One nobody waits for any more --
    /// it timed out -- is dropped.
    pub fn answer(&self, id: u64, answer: Answer) {
        let waiting = self.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        if let Some(waiting) = waiting {
            let _ = waiting.send(answer);
        }
    }

    /// The client says the app with the keyboard is now `app`.
    pub fn set_focused(&self, app: Option<String>) {
        *self.inner.focused.lock().unwrap_or_else(|e| e.into_inner()) = app;
    }

    /// The socket is gone: every call still waiting fails now rather than at
    /// its timeout.
    pub fn close(&self) {
        self.inner.pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn call(
        &self,
        request: impl FnOnce(u64) -> ServerMessage + Send + 'static,
        wait: Duration,
    ) -> BoxFuture<'static, Answer> {
        let inner = self.inner.clone();
        Box::pin(async move {
            let gone = || "This computer is no longer connected.".to_string();
            let id = inner.next.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            inner.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
            if inner.out.send(text(&request(id))).is_err() {
                inner.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                return Err(gone());
            }
            match tokio::time::timeout(wait, rx).await {
                Ok(Ok(answer)) => answer,
                // The sender was dropped: the socket closed.
                Ok(Err(_)) => Err(gone()),
                Err(_) => {
                    inner.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    Err("This computer did not answer in time.".to_string())
                }
            }
        })
    }
}

impl Typist for RemoteTypist {
    fn type_text(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
        let call = self.call(move |id| ServerMessage::TypeText { id, text }, TYPE_WAIT);
        Box::pin(async move { call.await.map(|_| ()) })
    }

    fn selected_text(&self) -> BoxFuture<'static, Result<String, String>> {
        let call = self.call(|id| ServerMessage::SelectedText { id }, SELECTION_WAIT);
        Box::pin(async move { call.await.map(Option::unwrap_or_default) })
    }

    fn focused_app(&self) -> Option<String> {
        self.inner.focused.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The client's end: a [`VoiceLink`] whose session is at the other end of
/// `frames` and `out`, already opened (`ServerMessage::Opened` has been
/// read). The link ends with `VoiceEvent::Ended` as one here would -- with
/// [`LOST`] when the connection went first.
pub fn link_over(frames: UnboundedReceiver<Frame>, out: UnboundedSender<Frame>) -> VoiceLink {
    link_over_with(frames, out, None)
}

/// [`link_over`], answering the other end's requests to type and to read the
/// selection with `typist`. With none, they are answered "cannot" at once, so
/// the session there is not left waiting.
pub fn link_over_with(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
    typist: Option<Arc<dyn Typist>>,
) -> VoiceLink {
    let (input, mut inputs) = unbounded_channel::<VoiceInput>();
    let (outputs, output) = unbounded_channel::<VoiceOutput>();
    tokio::spawn(async move {
        let mut ended = false;
        // The app with the keyboard changes while the person talks, and the
        // server only knows the one the session opened in; so each change is
        // sent on. Polled, because a typist is asked, not told.
        let mut last_focus = typist.as_ref().and_then(|t| t.focused_app());
        let mut focus_tick = tokio::time::interval(FOCUS_POLL);
        focus_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = focus_tick.tick(), if typist.is_some() => {
                    let now = typist.as_ref().and_then(|t| t.focused_app());
                    if now != last_focus {
                        last_focus = now.clone();
                        if out.send(text(&ClientMessage::Focus { app: now })).is_err() {
                            break;
                        }
                    }
                }
                given = inputs.recv() => match given {
                    // The transport let go of the link: the session is over
                    // for it.
                    None => break,
                    Some(given) => {
                        if let Some(frame) = input_frame(given)
                            && out.send(frame).is_err()
                        {
                            break;
                        }
                    }
                },
                frame = frames.recv() => match frame {
                    None | Some(Frame::Close) => break,
                    Some(Frame::Binary(bytes)) => {
                        let Some((utterance, sample_rate, samples)) = parse_play(&bytes) else {
                            continue;
                        };
                        let _ = outputs.send(VoiceOutput::Play { utterance, samples, sample_rate });
                    }
                    Some(Frame::Text(raw)) => {
                        let said = match serde_json::from_str::<ServerMessage>(&raw) {
                            Ok(ServerMessage::Pause) => VoiceOutput::Pause,
                            Ok(ServerMessage::Resume) => VoiceOutput::Resume,
                            Ok(ServerMessage::Clear) => VoiceOutput::Clear,
                            Ok(ServerMessage::Working { on }) => VoiceOutput::Working(on),
                            Ok(ServerMessage::Chime) => VoiceOutput::Chime,
                            Ok(ServerMessage::Event { event }) => {
                                ended |= matches!(event, VoiceEvent::Ended { .. });
                                VoiceOutput::Event(event)
                            }
                            Ok(ServerMessage::TypeText { id, text: typed }) => {
                                answer_typing(id, typed, typist.clone(), out.clone());
                                continue;
                            }
                            Ok(ServerMessage::SelectedText { id }) => {
                                answer_selection(id, typist.clone(), out.clone());
                                continue;
                            }
                            Ok(ServerMessage::Opened | ServerMessage::Failed { .. }) => continue,
                            Err(e) => {
                                tracing::debug!(error = %e, "the computer sent something unreadable");
                                continue;
                            }
                        };
                        let _ = outputs.send(said);
                    }
                },
            }
        }
        let _ = out.send(Frame::Close);
        if !ended {
            let _ =
                outputs.send(VoiceOutput::Event(VoiceEvent::Ended { error: Some(LOST.into()) }));
        }
    });
    VoiceLink { input, output }
}

/// Type `typed` with this desktop's typist, and tell the other end how it
/// went. Off the link's own loop, so a slow keyboard does not hold up audio.
fn answer_typing(
    id: u64,
    typed: String,
    typist: Option<Arc<dyn Typist>>,
    out: UnboundedSender<Frame>,
) {
    tokio::spawn(async move {
        let error = match typist {
            Some(typist) => typist.type_text(typed).await.err(),
            None => Some("This desktop cannot type for the assistant here.".to_string()),
        };
        let _ = out.send(text(&ClientMessage::TypeResult { id, error }));
    });
}

/// Read what is selected with this desktop's typist, and send it back.
fn answer_selection(id: u64, typist: Option<Arc<dyn Typist>>, out: UnboundedSender<Frame>) {
    tokio::spawn(async move {
        let result = match typist {
            Some(typist) => typist.selected_text().await,
            None => Err("This desktop cannot read a selection for the assistant here.".to_string()),
        };
        let message = match result {
            Ok(selected) => {
                ClientMessage::SelectionResult { id, text: Some(selected), error: None }
            }
            Err(error) => ClientMessage::SelectionResult { id, text: None, error: Some(error) },
        };
        let _ = out.send(text(&message));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_service::voice::VoiceState;

    /// Both halves, back to back, with a stand-in session behind this end:
    /// what the stand-in is handed and what the client hears.
    struct Wired {
        client: VoiceLink,
        session_in: UnboundedReceiver<VoiceInput>,
        session_out: UnboundedSender<VoiceOutput>,
    }

    fn wired() -> Wired {
        let (up_tx, up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let (session_input, session_in) = unbounded_channel();
        let (session_out, session_output) = unbounded_channel();
        tokio::spawn(relay(
            up_rx,
            down_tx,
            VoiceLink { input: session_input, output: session_output },
        ));
        Wired { client: link_over(down_rx, up_tx), session_in, session_out }
    }

    #[tokio::test]
    async fn the_microphone_reaches_the_session_and_its_voice_comes_back() {
        let mut w = wired();
        w.client.input.send(VoiceInput::Audio(vec![0, 1, -1, i16::MAX, i16::MIN])).unwrap();
        match w.session_in.recv().await.unwrap() {
            VoiceInput::Audio(samples) => assert_eq!(samples, vec![0, 1, -1, i16::MAX, i16::MIN]),
            other => panic!("expected audio, got {other:?}"),
        }

        w.session_out
            .send(VoiceOutput::Play {
                utterance: 7,
                samples: vec![5, -5, 300],
                sample_rate: 24_000,
            })
            .unwrap();
        match w.client.output.recv().await.unwrap() {
            VoiceOutput::Play { utterance, samples, sample_rate } => {
                assert_eq!((utterance, sample_rate), (7, 24_000));
                assert_eq!(samples, vec![5, -5, 300]);
            }
            other => panic!("expected audio to play, got {other:?}"),
        }

        w.client.input.send(VoiceInput::Played { utterance: 7 }).unwrap();
        assert!(matches!(w.session_in.recv().await, Some(VoiceInput::Played { utterance: 7 })));
        w.client.input.send(VoiceInput::Muted(true)).unwrap();
        assert!(matches!(w.session_in.recv().await, Some(VoiceInput::Muted(true))));
    }

    #[tokio::test]
    async fn events_and_playback_controls_cross_in_order() {
        let mut w = wired();
        w.session_out
            .send(VoiceOutput::Event(VoiceEvent::State { state: VoiceState::Hearing }))
            .unwrap();
        w.session_out.send(VoiceOutput::Working(true)).unwrap();
        w.session_out.send(VoiceOutput::Pause).unwrap();
        w.session_out.send(VoiceOutput::Resume).unwrap();
        w.session_out.send(VoiceOutput::Clear).unwrap();
        w.session_out
            .send(VoiceOutput::Event(VoiceEvent::Heard { text: "add milk".into() }))
            .unwrap();

        assert!(matches!(
            w.client.output.recv().await,
            Some(VoiceOutput::Event(VoiceEvent::State { state: VoiceState::Hearing }))
        ));
        assert!(matches!(w.client.output.recv().await, Some(VoiceOutput::Working(true))));
        assert!(matches!(w.client.output.recv().await, Some(VoiceOutput::Pause)));
        assert!(matches!(w.client.output.recv().await, Some(VoiceOutput::Resume)));
        assert!(matches!(w.client.output.recv().await, Some(VoiceOutput::Clear)));
        match w.client.output.recv().await {
            Some(VoiceOutput::Event(VoiceEvent::Heard { text })) => assert_eq!(text, "add milk"),
            other => panic!("expected what was heard, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_session_ending_ends_the_link_once() {
        let mut w = wired();
        w.session_out.send(VoiceOutput::Event(VoiceEvent::Ended { error: None })).unwrap();
        drop(w.session_out);
        assert!(matches!(
            w.client.output.recv().await,
            Some(VoiceOutput::Event(VoiceEvent::Ended { error: None }))
        ));
        // Not a second "lost" after it.
        assert!(w.client.output.recv().await.is_none());
    }

    #[tokio::test]
    async fn the_client_leaving_stops_the_session() {
        let mut w = wired();
        drop(w.client);
        assert!(matches!(w.session_in.recv().await, Some(VoiceInput::Stop)));
    }

    #[tokio::test]
    async fn a_connection_that_drops_says_so() {
        let (up_tx, _up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let mut client = link_over(down_rx, up_tx);
        drop(down_tx);
        match client.output.recv().await {
            Some(VoiceOutput::Event(VoiceEvent::Ended { error: Some(e) })) => assert_eq!(e, LOST),
            other => panic!("expected the link to end as lost, got {other:?}"),
        }
    }

    #[test]
    fn what_the_session_is_handed_directly_does_not_cross() {
        assert!(input_frame(VoiceInput::Say("why".into())).is_none());
        assert!(input_frame(VoiceInput::Update("news".into())).is_none());
        assert!(matches!(input_frame(VoiceInput::Stop), Some(Frame::Text(_))));
    }

    #[tokio::test]
    async fn the_wake_words_first_words_and_chime_cross() {
        let mut w = wired();
        w.client.input.send(VoiceInput::Spoken("add milk".into())).unwrap();
        match w.session_in.recv().await.unwrap() {
            VoiceInput::Spoken(words) => assert_eq!(words, "add milk"),
            other => panic!("expected the first words, got {other:?}"),
        }
        w.client.input.send(VoiceInput::Chime).unwrap();
        assert!(matches!(w.session_in.recv().await, Some(VoiceInput::Chime)));
    }

    #[test]
    fn an_older_client_open_still_reads() {
        let old = r#"{"type":"open","conversationId":"00000000-0000-0000-0000-000000000000"}"#;
        match serde_json::from_str::<ClientMessage>(old) {
            Ok(ClientMessage::Open { typing, woken, voice_check, focused_app, .. }) => {
                assert!(!typing && !woken);
                assert!(voice_check.is_none() && focused_app.is_none());
            }
            other => panic!("expected an open, got {other:?}"),
        }
    }

    #[test]
    fn a_focus_message_reads_with_or_without_an_app() {
        let named: ClientMessage =
            serde_json::from_str(r#"{"type":"focus","app":"Mail"}"#).unwrap();
        assert!(matches!(named, ClientMessage::Focus { app: Some(a) } if a == "Mail"));
        let none: ClientMessage = serde_json::from_str(r#"{"type":"focus"}"#).unwrap();
        assert!(matches!(none, ClientMessage::Focus { app: None }));
    }

    #[test]
    fn the_typing_messages_use_camel_case_tags() {
        let asked =
            serde_json::to_value(ServerMessage::TypeText { id: 3, text: "hi".into() }).unwrap();
        assert_eq!(asked, serde_json::json!({"type":"typeText","id":3,"text":"hi"}));
        let selected = serde_json::to_value(ServerMessage::SelectedText { id: 4 }).unwrap();
        assert_eq!(selected, serde_json::json!({"type":"selectedText","id":4}));
        let answered: ClientMessage =
            serde_json::from_str(r#"{"type":"selectionResult","id":4,"text":"abc"}"#).unwrap();
        assert!(matches!(
            answered,
            ClientMessage::SelectionResult { id: 4, text: Some(t), error: None } if t == "abc"
        ));
    }

    /// A stand-in for the desktop's keyboard.
    struct Keys;
    impl Typist for Keys {
        fn type_text(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
            Box::pin(async move { if text == "bad" { Err("no field".into()) } else { Ok(()) } })
        }
        fn selected_text(&self) -> BoxFuture<'static, Result<String, String>> {
            Box::pin(async { Ok("picked".to_string()) })
        }
    }

    /// The server's typist against a client's link answering with `Keys`:
    /// requests cross, answers come back, errors keep their words.
    #[tokio::test]
    async fn the_server_types_and_reads_the_selection_through_the_client() {
        let (up_tx, up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let (session_input, _session_in) = unbounded_channel();
        let (_session_out, session_output) = unbounded_channel();
        // The typist writes to the same channel the relay does.
        let typist = RemoteTypist::new(down_tx.clone(), Some("Slack".into()));
        tokio::spawn(relay_with(
            up_rx,
            down_tx,
            VoiceLink { input: session_input, output: session_output },
            Some(typist.clone()),
        ));
        let keys: Arc<dyn Typist> = Arc::new(Keys);
        let _client = link_over_with(down_rx, up_tx, Some(keys));

        assert_eq!(typist.focused_app().as_deref(), Some("Slack"));
        assert_eq!(typist.type_text("hello".into()).await, Ok(()));
        assert_eq!(typist.type_text("bad".into()).await, Err("no field".to_string()));
        assert_eq!(typist.selected_text().await, Ok("picked".to_string()));
    }

    #[tokio::test]
    async fn a_client_with_no_typist_answers_cannot_at_once() {
        let (up_tx, up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let (session_input, _session_in) = unbounded_channel();
        let (_session_out, session_output) = unbounded_channel();
        let typist = RemoteTypist::new(down_tx.clone(), None);
        tokio::spawn(relay_with(
            up_rx,
            down_tx,
            VoiceLink { input: session_input, output: session_output },
            Some(typist.clone()),
        ));
        let _client = link_over(down_rx, up_tx);
        assert!(typist.type_text("x".into()).await.is_err());
    }
}
