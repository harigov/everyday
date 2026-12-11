//! Dictating from a desktop connected from another computer.
//!
//! The desktop has the microphone; this computer has the speech models and
//! the person's word lists. The session runs here
//! ([`jatayu_service::Service::dictation_open_from`]) and its audio and events
//! cross one WebSocket, `/v1/dictation` -- the same shape as `/v1/voice`
//! (`crate::voice`). The desktop's half is
//! `RemoteClient::dictation_open`, which hands its caller the same
//! [`DictationLink`] a session on its own computer would.
//!
//! # On the wire
//!
//! ```text
//!   client -> here  text    {"type":"open","voiceCheck":..,"device":..}   first, once
//!                           endAfterPause {ms}, stop, cancel, failed {message}
//!                   binary  one tag byte (0 audio, 1 backlog), then 16 kHz
//!                           mono audio as little-endian i16
//!   here -> client  text    {"type":"opened"} or {"type":"failed",..}, then
//!                           {"type":"event","event":<DictationEvent>}
//! ```
//!
//! The strictness of the "only my voice" check is the desktop's own Settings,
//! said in `open`: the microphone is its, so is the choice.

use crate::frames::{Frame, LOST, bytes_to_samples, samples_to_bytes, text};
use jatayu_core::speech::DeviceSpeech;
use jatayu_service::ctx::Scope;
use jatayu_service::error::CommandError;
use jatayu_service::speech::access::HeardFrom;
use jatayu_service::speech::dictate::{
    DictationEnd, DictationEvent, DictationInput, DictationLink,
};
use jatayu_service::speech::owner::Strictness;
use jatayu_service::{Ctx, Service};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Where a client opens a session.
pub const ROUTE: &str = crate::wire::path::DICTATION;

/// First byte of a binary frame of microphone audio.
const TAG_AUDIO: u8 = 0;
/// First byte of a binary frame of audio heard before the session opened.
const TAG_BACKLOG: u8 = 1;

/// What a client says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClientMessage {
    /// Open a session. First, and only once.
    Open {
        #[serde(default)]
        voice_check: Option<Strictness>,
        /// What this device chose to hear and speak with instead of what the
        /// computer uses: see [`crate::engine`]. A computer too old to know
        /// it uses its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceSpeech>,
    },
    /// End it after this much quiet once something has been said; `None`
    /// waits to be told to stop again.
    EndAfterPause {
        #[serde(default)]
        ms: Option<u64>,
    },
    Stop,
    Cancel,
    /// The microphone failed, in words for the person.
    Failed {
        message: String,
    },
}

/// What this end says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    /// The session is open: what follows is it.
    Opened,
    /// It could not be: no speech model chosen here, the vault locked, a
    /// scope the device lacks. The socket closes after this.
    Failed {
        code: String,
        message: String,
    },
    Event {
        event: DictationEvent,
    },
}

/// What a client hands its session, as the frame that carries it here.
fn input_frame(input: DictationInput) -> Frame {
    let tagged = |tag: u8, samples: &[i16]| {
        let mut bytes = Vec::with_capacity(1 + samples.len() * 2);
        bytes.push(tag);
        samples_to_bytes(samples, &mut bytes);
        Frame::Binary(bytes)
    };
    match input {
        DictationInput::Audio(samples) => tagged(TAG_AUDIO, &samples),
        DictationInput::Backlog(samples) => tagged(TAG_BACKLOG, &samples),
        DictationInput::Stop => text(&ClientMessage::Stop),
        DictationInput::Cancel => text(&ClientMessage::Cancel),
        DictationInput::EndAfterPause(wait) => text(&ClientMessage::EndAfterPause {
            ms: wait.map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)),
        }),
        DictationInput::Failed(message) => text(&ClientMessage::Failed { message }),
    }
}

/// A binary frame from the client as what it carries; `None` for an empty
/// one or a tag nobody knows.
fn audio_input(bytes: &[u8]) -> Option<DictationInput> {
    let (tag, rest) = bytes.split_first()?;
    match *tag {
        TAG_AUDIO => Some(DictationInput::Audio(bytes_to_samples(rest))),
        TAG_BACKLOG => Some(DictationInput::Backlog(bytes_to_samples(rest))),
        _ => None,
    }
}

/// This end of a session: the client's frames into `link`, and its events
/// back out, until the client goes -- which throws the session away, as
/// nobody is left to want the words -- or the session ends.
pub async fn relay(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
    link: DictationLink,
) {
    let DictationLink { input, mut events } = link;
    loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                None | Some(Frame::Close) => {
                    let _ = input.send(DictationInput::Cancel);
                    break;
                }
                Some(Frame::Binary(bytes)) => match audio_input(&bytes) {
                    Some(audio) => {
                        let _ = input.send(audio);
                    }
                    None => tracing::debug!("a dictation client sent audio that was not tagged"),
                },
                Some(Frame::Text(raw)) => match serde_json::from_str::<ClientMessage>(&raw) {
                    Ok(ClientMessage::EndAfterPause { ms }) => {
                        let _ = input.send(DictationInput::EndAfterPause(
                            ms.map(Duration::from_millis),
                        ));
                    }
                    Ok(ClientMessage::Stop) => {
                        let _ = input.send(DictationInput::Stop);
                    }
                    Ok(ClientMessage::Cancel) => {
                        let _ = input.send(DictationInput::Cancel);
                    }
                    Ok(ClientMessage::Failed { message }) => {
                        let _ = input.send(DictationInput::Failed(message));
                    }
                    Ok(ClientMessage::Open { .. }) => {}
                    Err(e) => {
                        tracing::debug!(error = %e, "a dictation client sent something unreadable")
                    }
                },
            },
            event = events.recv() => match event {
                // Over, and everything it had to say has been sent.
                None => break,
                Some(event) => {
                    if out.send(text(&ServerMessage::Event { event })).is_err() {
                        let _ = input.send(DictationInput::Cancel);
                        break;
                    }
                }
            },
        }
    }
    let _ = out.send(Frame::Close);
}

/// Run one dictation session for a client on this socket. Called by the route
/// after authentication, with the person's own `Service`. The first frame
/// must open it.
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
    let Ok(ClientMessage::Open { voice_check, device }) = serde_json::from_str(&first) else {
        return fail(CommandError::new("invalid", "a dictation session starts with an open"));
    };
    // The route checks this before the upgrade; a session never relies on
    // that alone.
    if let Err(e) = ctx.require(Scope::Agent) {
        return fail(e);
    }
    let (frames, client) = match crate::engine::asking(frames, &out, device) {
        Ok(asking) => asking,
        Err(e) => return fail(e),
    };
    match service.dictation_open_from(HeardFrom::Client(voice_check), &client).await {
        Err(e) => fail(e),
        Ok(link) => {
            let _ = out.send(text(&ServerMessage::Opened));
            relay(frames, out, link).await;
        }
    }
}

/// The client's end: a [`DictationLink`] whose session is at the other end of
/// `frames` and `out`, already opened (`ServerMessage::Opened` has been
/// read). It ends with `DictationEvent::Ended` as one here would -- with
/// [`LOST`] as its error, and what had been heard so far as its text, when
/// the connection went first.
pub fn link_over(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) -> DictationLink {
    let (input, mut inputs) = unbounded_channel::<DictationInput>();
    let (events_tx, events) = unbounded_channel::<DictationEvent>();
    tokio::spawn(async move {
        let mut ended = false;
        let mut heard = String::new();
        let mut input_open = true;
        loop {
            tokio::select! {
                given = inputs.recv(), if input_open => match given {
                    // The transport let go of the link: as here, that is a
                    // cancel. The session's own end is still waited for.
                    None => {
                        input_open = false;
                        if out.send(input_frame(DictationInput::Cancel)).is_err() {
                            break;
                        }
                    }
                    Some(given) => {
                        if out.send(input_frame(given)).is_err() {
                            break;
                        }
                    }
                },
                frame = frames.recv() => match frame {
                    None | Some(Frame::Close) => break,
                    // Dictation sends nothing as binary this way.
                    Some(Frame::Binary(_)) => {}
                    Some(Frame::Text(raw)) => match serde_json::from_str::<ServerMessage>(&raw) {
                        Ok(ServerMessage::Event { event }) => {
                            match &event {
                                DictationEvent::Heard { text } => heard.clone_from(text),
                                DictationEvent::Ended { .. } => ended = true,
                                _ => {}
                            }
                            if events_tx.send(event).is_err() {
                                break;
                            }
                        }
                        Ok(ServerMessage::Opened | ServerMessage::Failed { .. }) => {}
                        Err(e) => {
                            tracing::debug!(error = %e, "the computer sent something unreadable");
                        }
                    },
                },
            }
        }
        let _ = out.send(Frame::Close);
        if !ended {
            let _ = events_tx.send(DictationEvent::Ended {
                reason: DictationEnd::Failed,
                text: heard,
                error: Some(LOST.into()),
            });
        }
    });
    DictationLink { input, events }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_service::speech::dictate::DictationState;

    struct Wired {
        client: DictationLink,
        session_in: UnboundedReceiver<DictationInput>,
        session_out: UnboundedSender<DictationEvent>,
    }

    fn wired() -> Wired {
        let (up_tx, up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let (session_input, session_in) = unbounded_channel();
        let (session_out, session_events) = unbounded_channel();
        tokio::spawn(relay(
            up_rx,
            down_tx,
            DictationLink { input: session_input, events: session_events },
        ));
        Wired { client: link_over(down_rx, up_tx), session_in, session_out }
    }

    #[test]
    fn audio_frames_carry_a_tag_then_little_endian_samples() {
        let Frame::Binary(bytes) = input_frame(DictationInput::Audio(vec![1, -1])) else {
            panic!("audio is binary");
        };
        assert_eq!(bytes, vec![TAG_AUDIO, 1, 0, 0xff, 0xff]);
        let Frame::Binary(bytes) = input_frame(DictationInput::Backlog(vec![256])) else {
            panic!("backlog is binary");
        };
        assert_eq!(bytes, vec![TAG_BACKLOG, 0, 1]);
        assert!(matches!(audio_input(&bytes), Some(DictationInput::Backlog(s)) if s == vec![256]));
        assert!(audio_input(&[]).is_none());
        assert!(audio_input(&[9, 1, 2]).is_none());
        // A tag with nothing after it is audio of no length, not an error.
        assert!(
            matches!(audio_input(&[TAG_AUDIO]), Some(DictationInput::Audio(s)) if s.is_empty())
        );
    }

    #[test]
    fn the_messages_read_as_documented() {
        let open: ClientMessage = serde_json::from_str(r#"{"type":"open"}"#).unwrap();
        assert!(matches!(open, ClientMessage::Open { voice_check: None, device: None }));
        let pause: ClientMessage =
            serde_json::from_str(r#"{"type":"endAfterPause","ms":1500}"#).unwrap();
        assert!(matches!(pause, ClientMessage::EndAfterPause { ms: Some(1500) }));
        let cleared: ClientMessage =
            serde_json::from_str(r#"{"type":"endAfterPause","ms":null}"#).unwrap();
        assert!(matches!(cleared, ClientMessage::EndAfterPause { ms: None }));
        let failed =
            serde_json::to_value(ClientMessage::Failed { message: "no mic".into() }).unwrap();
        assert_eq!(failed, serde_json::json!({"type":"failed","message":"no mic"}));
        let opened = serde_json::to_value(ServerMessage::Opened).unwrap();
        assert_eq!(opened, serde_json::json!({"type":"opened"}));
    }

    #[tokio::test]
    async fn audio_and_controls_reach_the_session_and_its_words_come_back() {
        let mut w = wired();
        w.client.input.send(DictationInput::Backlog(vec![3, 4])).unwrap();
        w.client.input.send(DictationInput::Audio(vec![5])).unwrap();
        w.client
            .input
            .send(DictationInput::EndAfterPause(Some(Duration::from_millis(900))))
            .unwrap();
        w.client.input.send(DictationInput::Stop).unwrap();
        assert!(
            matches!(w.session_in.recv().await, Some(DictationInput::Backlog(s)) if s == vec![3, 4])
        );
        assert!(
            matches!(w.session_in.recv().await, Some(DictationInput::Audio(s)) if s == vec![5])
        );
        match w.session_in.recv().await {
            Some(DictationInput::EndAfterPause(Some(d))) => {
                assert_eq!(d, Duration::from_millis(900))
            }
            other => panic!("expected the pause, got {other:?}"),
        }
        assert!(matches!(w.session_in.recv().await, Some(DictationInput::Stop)));

        w.session_out.send(DictationEvent::State { state: DictationState::Listening }).unwrap();
        w.session_out.send(DictationEvent::Heard { text: "hello there".into() }).unwrap();
        assert!(matches!(
            w.client.events.recv().await,
            Some(DictationEvent::State { state: DictationState::Listening })
        ));
        assert!(matches!(
            w.client.events.recv().await,
            Some(DictationEvent::Heard { text }) if text == "hello there"
        ));
    }

    #[tokio::test]
    async fn the_session_ending_ends_the_link_once() {
        let mut w = wired();
        w.session_out
            .send(DictationEvent::Ended {
                reason: DictationEnd::Stopped,
                text: "done".into(),
                error: None,
            })
            .unwrap();
        drop(w.session_out);
        assert!(matches!(
            w.client.events.recv().await,
            Some(DictationEvent::Ended { reason: DictationEnd::Stopped, error: None, .. })
        ));
        assert!(w.client.events.recv().await.is_none());
    }

    #[tokio::test]
    async fn the_client_leaving_cancels_the_session() {
        let mut w = wired();
        drop(w.client);
        assert!(matches!(w.session_in.recv().await, Some(DictationInput::Cancel)));
    }

    #[tokio::test]
    async fn a_connection_that_drops_ends_lost_with_what_was_heard() {
        let (up_tx, _up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let mut client = link_over(down_rx, up_tx);
        down_tx
            .send(text(&ServerMessage::Event {
                event: DictationEvent::Heard { text: "half".into() },
            }))
            .unwrap();
        drop(down_tx);
        assert!(matches!(client.events.recv().await, Some(DictationEvent::Heard { .. })));
        match client.events.recv().await {
            Some(DictationEvent::Ended { reason: DictationEnd::Failed, text, error: Some(e) }) => {
                assert_eq!(e, LOST);
                assert_eq!(text, "half");
            }
            other => panic!("expected the link to end as lost, got {other:?}"),
        }
    }
}
