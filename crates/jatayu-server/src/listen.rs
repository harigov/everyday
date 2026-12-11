//! Listening on a desktop connected from another computer.
//!
//! The words are read aloud by this computer's voice
//! ([`jatayu_service::Service::listen_open_from`]) and played on the desktop's
//! speakers: one WebSocket, `/v1/listen`, carrying the same play frames as
//! `/v1/voice`. The desktop's half is `RemoteClient::listen_open`, which hands
//! its caller the same [`jatayu_service::listen::ListenOpened`] a session on
//! its own computer would.
//!
//! # On the wire
//!
//! ```text
//!   client -> here  text    {"type":"open","source":<ListenSource>,"speed":1.0,"from":0}
//!                           first, once
//!                           played {utterance}, pause, resume, skip {by},
//!                           speed {multiple}, stop
//!   here -> client  text    {"type":"opened","title":..,"notice":..} or
//!                           {"type":"failed",..}, then pause, resume, clear,
//!                           {"type":"event","event":<ListenEvent>}
//!                   binary  audio to play: utterance (u64 LE), sample rate
//!                           (u32 LE), then the samples (i16 LE)
//! ```
//!
//! `from` is the sentence to begin at: where the reading was left. A desktop
//! too old to send it is read to from the top, and a computer too old to know
//! it reads from the top whatever it is sent.
//!
//! What may be read is the scope of what it reads: a mail thread needs the
//! mail scope, a story the news scope, a brief the agent scope.

use crate::frames::{Frame, LOST, parse_play, play_frame, text};
use jatayu_core::speech::DeviceSpeech;
use jatayu_service::ctx::Scope;
use jatayu_service::error::CommandError;
use jatayu_service::listen::{ListenOpened, ListenSource};
use jatayu_service::speech::listen::{ListenEvent, ListenInput, ListenLink, ListenOutput};
use jatayu_service::{Ctx, Service};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Where a client opens a session.
pub const ROUTE: &str = crate::wire::path::LISTEN;

/// What a client says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClientMessage {
    /// Open a session on `source` at `speed`, beginning at sentence `from`.
    /// First, and only once.
    Open {
        source: ListenSource,
        #[serde(default = "even")]
        speed: f32,
        /// Where the reading was left; 0, the top, when an older desktop
        /// does not say.
        #[serde(default)]
        from: u32,
        /// What this device chose to hear and speak with instead of what the
        /// computer uses: see [`crate::engine`]. A computer too old to know
        /// it uses its own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<DeviceSpeech>,
    },
    Played {
        utterance: u64,
    },
    Pause,
    Resume,
    Skip {
        by: i32,
    },
    Speed {
        multiple: f32,
    },
    Stop,
}

/// The voice's own speed.
fn even() -> f32 {
    1.0
}

/// What this end says, as text.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    /// The session is open: what follows is it.
    Opened {
        title: String,
        #[serde(default)]
        notice: Option<String>,
    },
    /// It could not be: no voice chosen here, the vault locked, a source that
    /// may not go to a model. The socket closes after this.
    Failed {
        code: String,
        message: String,
    },
    Pause,
    Resume,
    Clear,
    Event {
        event: ListenEvent,
    },
}

/// The scope reading `source` needs: its own.
pub(crate) fn scope_for(source: &ListenSource) -> Scope {
    match source {
        ListenSource::MailThread { .. } => Scope::Mail,
        ListenSource::Story { .. } => Scope::News,
        ListenSource::Brief { .. } => Scope::Agent,
    }
}

/// What a client hands its session, as the frame that carries it here.
fn input_frame(input: ListenInput) -> Frame {
    match input {
        ListenInput::Played { utterance } => text(&ClientMessage::Played { utterance }),
        ListenInput::Pause => text(&ClientMessage::Pause),
        ListenInput::Resume => text(&ClientMessage::Resume),
        ListenInput::Skip(by) => text(&ClientMessage::Skip { by }),
        ListenInput::Speed(multiple) => text(&ClientMessage::Speed { multiple }),
        ListenInput::Stop => text(&ClientMessage::Stop),
    }
}

/// A session's output, as the frame that carries it to the client.
fn output_frame(output: ListenOutput) -> Frame {
    match output {
        ListenOutput::Play { utterance, samples, sample_rate } => {
            play_frame(utterance, sample_rate, &samples)
        }
        ListenOutput::Pause => text(&ServerMessage::Pause),
        ListenOutput::Resume => text(&ServerMessage::Resume),
        ListenOutput::Clear => text(&ServerMessage::Clear),
        ListenOutput::Event(event) => text(&ServerMessage::Event { event }),
    }
}

/// This end of a session: the client's frames into `link`, and what it says
/// back out, until the client goes -- which stops the session -- or the
/// session ends.
pub async fn relay(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
    link: ListenLink,
) {
    let ListenLink { input, mut output } = link;
    loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                None | Some(Frame::Close) => {
                    let _ = input.send(ListenInput::Stop);
                    break;
                }
                // Nothing is sent up as binary.
                Some(Frame::Binary(_)) => {}
                Some(Frame::Text(raw)) => match serde_json::from_str::<ClientMessage>(&raw) {
                    Ok(ClientMessage::Played { utterance }) => {
                        let _ = input.send(ListenInput::Played { utterance });
                    }
                    Ok(ClientMessage::Pause) => {
                        let _ = input.send(ListenInput::Pause);
                    }
                    Ok(ClientMessage::Resume) => {
                        let _ = input.send(ListenInput::Resume);
                    }
                    Ok(ClientMessage::Skip { by }) => {
                        let _ = input.send(ListenInput::Skip(by));
                    }
                    Ok(ClientMessage::Speed { multiple }) => {
                        let _ = input.send(ListenInput::Speed(multiple));
                    }
                    Ok(ClientMessage::Stop) => {
                        let _ = input.send(ListenInput::Stop);
                    }
                    Ok(ClientMessage::Open { .. }) => {}
                    Err(e) => tracing::debug!(error = %e, "a listen client sent something unreadable"),
                },
            },
            said = output.recv() => match said {
                // Over, and everything it had to say has been sent.
                None => break,
                Some(said) => {
                    if out.send(output_frame(said)).is_err() {
                        let _ = input.send(ListenInput::Stop);
                        break;
                    }
                }
            },
        }
    }
    let _ = out.send(Frame::Close);
}

/// Run one Listen session for a client on this socket. Called by the route
/// after authentication, with the person's own `Service`. The first frame
/// says what to read.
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
    let Ok(ClientMessage::Open { source, speed, from, device }) = serde_json::from_str(&first)
    else {
        return fail(CommandError::new(
            "invalid",
            "a listen session starts by saying what to read",
        ));
    };
    // The route cannot know what is asked for; this is where the scope of
    // what is read is checked.
    if let Err(e) = ctx.require(scope_for(&source)) {
        return fail(e);
    }
    let (frames, client) = match crate::engine::asking(frames, &out, device) {
        Ok(asking) => asking,
        Err(e) => return fail(e),
    };
    match service.listen_open_for(source, speed, from as usize, client).await {
        Err(e) => fail(e),
        Ok(ListenOpened { link, title, notice }) => {
            let _ = out.send(text(&ServerMessage::Opened { title, notice }));
            relay(frames, out, link).await;
        }
    }
}

/// The client's end: a [`ListenLink`] whose session is at the other end of
/// `frames` and `out`, already opened (`ServerMessage::Opened` has been
/// read). It ends with `ListenEvent::Ended` as one here would -- carrying
/// [`LOST`] when the connection went first.
pub fn link_over(mut frames: UnboundedReceiver<Frame>, out: UnboundedSender<Frame>) -> ListenLink {
    let (input, mut inputs) = unbounded_channel::<ListenInput>();
    let (outputs, output) = unbounded_channel::<ListenOutput>();
    tokio::spawn(async move {
        let mut ended = false;
        let mut input_open = true;
        loop {
            tokio::select! {
                given = inputs.recv(), if input_open => match given {
                    // The transport let go of the link: as here, that is a
                    // stop. The session's own end is still waited for.
                    None => {
                        input_open = false;
                        if out.send(input_frame(ListenInput::Stop)).is_err() {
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
                    Some(Frame::Binary(bytes)) => {
                        let Some((utterance, sample_rate, samples)) = parse_play(&bytes) else {
                            continue;
                        };
                        if outputs.send(ListenOutput::Play { utterance, samples, sample_rate }).is_err() {
                            break;
                        }
                    }
                    Some(Frame::Text(raw)) => {
                        let said = match serde_json::from_str::<ServerMessage>(&raw) {
                            Ok(ServerMessage::Pause) => ListenOutput::Pause,
                            Ok(ServerMessage::Resume) => ListenOutput::Resume,
                            Ok(ServerMessage::Clear) => ListenOutput::Clear,
                            Ok(ServerMessage::Event { event }) => {
                                ended |= matches!(event, ListenEvent::Ended { .. });
                                ListenOutput::Event(event)
                            }
                            Ok(ServerMessage::Opened { .. } | ServerMessage::Failed { .. }) => continue,
                            Err(e) => {
                                tracing::debug!(error = %e, "the computer sent something unreadable");
                                continue;
                            }
                        };
                        if outputs.send(said).is_err() {
                            break;
                        }
                    }
                },
            }
        }
        let _ = out.send(Frame::Close);
        if !ended {
            let _ =
                outputs.send(ListenOutput::Event(ListenEvent::Ended { error: Some(LOST.into()) }));
        }
    });
    ListenLink { input, output }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::StoryId;
    use jatayu_core::id::ThreadId;
    use jatayu_service::speech::listen::ListenState;

    struct Wired {
        client: ListenLink,
        session_in: UnboundedReceiver<ListenInput>,
        session_out: UnboundedSender<ListenOutput>,
    }

    fn wired() -> Wired {
        let (up_tx, up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let (session_input, session_in) = unbounded_channel();
        let (session_out, session_output) = unbounded_channel();
        tokio::spawn(relay(
            up_rx,
            down_tx,
            ListenLink { input: session_input, output: session_output },
        ));
        Wired { client: link_over(down_rx, up_tx), session_in, session_out }
    }

    #[test]
    fn each_source_needs_its_own_scope() {
        let thread = ListenSource::MailThread { thread_id: ThreadId::new() };
        let story = ListenSource::Story { story_id: StoryId::new() };
        assert_eq!(scope_for(&thread), Scope::Mail);
        assert_eq!(scope_for(&story), Scope::News);
    }

    #[test]
    fn the_open_message_carries_the_source_and_the_place_and_defaults_the_rest() {
        let story = StoryId::new();
        let open = ClientMessage::Open {
            source: ListenSource::Story { story_id: story },
            speed: 1.25,
            from: 12,
            device: None,
        };
        let json = serde_json::to_string(&open).unwrap();
        assert!(json.contains(r#""type":"open""#) && json.contains(r#""storyId""#), "{json}");
        assert!(json.contains(r#""from":12"#), "{json}");
        // What an older desktop still sends, the choice there no longer is,
        // opens the same reading.
        let older = format!(
            r#"{{"type":"open","source":{{"type":"story","storyId":"{story}","asWritten":true}}}}"#
        );
        assert!(matches!(
            serde_json::from_str::<ClientMessage>(&older),
            Ok(ClientMessage::Open { source: ListenSource::Story { story_id }, .. }) if story_id == story
        ));
        match serde_json::from_str::<ClientMessage>(&json) {
            Ok(ClientMessage::Open { speed, from, .. }) => {
                assert!((speed - 1.25).abs() < 1e-6);
                assert_eq!(from, 12, "where the reading was left");
            }
            other => panic!("expected an open, got {other:?}"),
        }

        let thread = ThreadId::new();
        let bare =
            format!(r#"{{"type":"open","source":{{"type":"mailThread","threadId":"{thread}"}}}}"#);
        match serde_json::from_str::<ClientMessage>(&bare) {
            Ok(ClientMessage::Open { source, speed, from, device }) => {
                assert!(device.is_none());
                assert_eq!(source, ListenSource::MailThread { thread_id: thread });
                assert_eq!(speed, 1.0);
                assert_eq!(from, 0, "a desktop that does not say is read to from the top");
            }
            other => panic!("expected an open, got {other:?}"),
        }
    }

    #[test]
    fn the_opened_message_reads_without_a_notice() {
        let opened: ServerMessage =
            serde_json::from_str(r#"{"type":"opened","title":"A"}"#).unwrap();
        assert!(matches!(opened, ServerMessage::Opened { title, notice: None } if title == "A"));
    }

    #[tokio::test]
    async fn the_voice_comes_down_and_the_controls_go_up() {
        let mut w = wired();
        w.session_out
            .send(ListenOutput::Play { utterance: 2, samples: vec![1, -1, 7], sample_rate: 22_050 })
            .unwrap();
        w.session_out.send(ListenOutput::Pause).unwrap();
        w.session_out.send(ListenOutput::Resume).unwrap();
        w.session_out.send(ListenOutput::Clear).unwrap();
        w.session_out
            .send(ListenOutput::Event(ListenEvent::State { state: ListenState::Playing }))
            .unwrap();
        match w.client.output.recv().await {
            Some(ListenOutput::Play { utterance, samples, sample_rate }) => {
                assert_eq!((utterance, sample_rate), (2, 22_050));
                assert_eq!(samples, vec![1, -1, 7]);
            }
            other => panic!("expected audio to play, got {other:?}"),
        }
        assert!(matches!(w.client.output.recv().await, Some(ListenOutput::Pause)));
        assert!(matches!(w.client.output.recv().await, Some(ListenOutput::Resume)));
        assert!(matches!(w.client.output.recv().await, Some(ListenOutput::Clear)));
        assert!(matches!(
            w.client.output.recv().await,
            Some(ListenOutput::Event(ListenEvent::State { .. }))
        ));

        w.client.input.send(ListenInput::Played { utterance: 2 }).unwrap();
        w.client.input.send(ListenInput::Skip(-2)).unwrap();
        w.client.input.send(ListenInput::Speed(1.5)).unwrap();
        w.client.input.send(ListenInput::Pause).unwrap();
        w.client.input.send(ListenInput::Resume).unwrap();
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Played { utterance: 2 })));
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Skip(-2))));
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Speed(s)) if s == 1.5));
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Pause)));
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Resume)));
    }

    #[tokio::test]
    async fn the_client_leaving_stops_the_session() {
        let mut w = wired();
        drop(w.client);
        assert!(matches!(w.session_in.recv().await, Some(ListenInput::Stop)));
    }

    #[tokio::test]
    async fn a_connection_that_drops_ends_the_link_as_lost() {
        let (up_tx, _up_rx) = unbounded_channel();
        let (down_tx, down_rx) = unbounded_channel();
        let mut client = link_over(down_rx, up_tx);
        drop(down_tx);
        match client.output.recv().await {
            Some(ListenOutput::Event(ListenEvent::Ended { error: Some(e) })) => assert_eq!(e, LOST),
            other => panic!("expected the link to end as lost, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn the_session_ending_is_not_followed_by_lost() {
        let mut w = wired();
        w.session_out.send(ListenOutput::Event(ListenEvent::Ended { error: None })).unwrap();
        drop(w.session_out);
        assert!(matches!(
            w.client.output.recv().await,
            Some(ListenOutput::Event(ListenEvent::Ended { error: None }))
        ));
        assert!(w.client.output.recv().await.is_none());
    }
}
