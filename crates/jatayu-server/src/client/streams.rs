//! The socket sessions a desktop opens on the computer holding its vault:
//! voice (with the talk key's typing and the wake word), dictation, Listen.
//!
//! Each is the same few steps over the client's one socket opener
//! (`RemoteClient::open_socket`): upgrade `GET <route>` to a WebSocket, say
//! `open`, wait for the other end's `opened` or `failed`, and hand back the
//! same link a session on this computer would. A computer too old to know the
//! route answers `unsupported`, which the caller shows as "not
//! available" rather than as a broken connection.

use super::RemoteClient;
use crate::frames::{Frame, LOST};
use crate::wire::path;
use jatayu_core::speech::DeviceSpeech;
use jatayu_service::agent::Typist;
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::listen::{ListenOpened, ListenSource};
use jatayu_service::speech::SpeechOpts;
use jatayu_service::speech::dictate::DictationLink;
use jatayu_service::speech::owner::Strictness;
use jatayu_service::voice::VoiceLink;
use std::sync::Arc;
use std::time::Duration;

/// How long opening a session may take, the other end's model loading
/// included, before this computer is taken to have gone quiet.
const OPENING: Duration = Duration::from_secs(60);

/// How a desktop opens a voice session on the computer holding its vault.
/// Mirrors [`jatayu_service::voice::assistant::RemoteOpen`] plus what stays on
/// this side: the typist that answers the server's requests to type.
#[derive(Default, Clone)]
pub struct VoiceOpen {
    /// What is on this window's screen, for the assistant's context.
    pub on_screen: Option<serde_json::Value>,
    /// Types into whatever has focus here, when the talk key or the wake word
    /// began the session. `None`: the microphone button in a window.
    pub typist: Option<Arc<dyn Typist>>,
    /// The wake word began it.
    pub woken: bool,
    /// This desktop's "only my voice" strictness, `None` for not checking.
    pub voice_check: Option<Strictness>,
    /// The app with focus here as the session began.
    pub focused_app: Option<String>,
    /// What this device chose to hear and speak with: see [`crate::engine`].
    pub device: DeviceSpeech,
}

/// What an `open` says of `device`: nothing, when it chose nothing.
fn said(device: DeviceSpeech) -> Option<DeviceSpeech> {
    (device != DeviceSpeech::default()).then_some(device)
}

impl RemoteClient {
    /// Dictate on the computer at the other end: this desktop's microphone
    /// up, the words down, as one session there. See `crate::dictation`.
    pub async fn dictation_open(
        &self,
        opts: SpeechOpts,
        device: DeviceSpeech,
    ) -> CommandResult<DictationLink> {
        use crate::dictation::{ClientMessage, ServerMessage};
        let opening = async {
            let (frames, out) = self
                .open_socket(
                    path::DICTATION,
                    None,
                    "that computer did not open a dictation session",
                    true,
                )
                .await?;
            let open = ClientMessage::Open { voice_check: opts.voice_check, device: said(device) };
            let _ = out.send(crate::frames::text(&open));
            let mut frames = crate::engine::answering(frames, out.clone());
            match frames.recv().await {
                Some(Frame::Text(raw)) => match serde_json::from_str::<ServerMessage>(&raw) {
                    Ok(ServerMessage::Opened) => Ok(crate::dictation::link_over(frames, out)),
                    Ok(ServerMessage::Failed { code, message }) => {
                        Err(CommandError { code, message })
                    }
                    _ => Err(unexpected()),
                },
                _ => Err(CommandError::new("network", LOST)),
            }
        };
        tokio::time::timeout(OPENING, opening).await.unwrap_or_else(|_| Err(too_slow()))
    }

    /// Read `source` aloud on the computer at the other end from sentence
    /// `from` (0 is the top), played here. A computer too old to know where
    /// to begin reads from the top. See `crate::listen`.
    pub async fn listen_open(
        &self,
        source: ListenSource,
        speed: f32,
        from: u32,
        device: DeviceSpeech,
    ) -> CommandResult<ListenOpened> {
        use crate::listen::{ClientMessage, ServerMessage};
        let opening = async {
            let (frames, out) = self
                .open_socket(
                    path::LISTEN,
                    None,
                    "that computer did not open a listening session",
                    true,
                )
                .await?;
            let open = ClientMessage::Open { source, speed, from, device: said(device) };
            let _ = out.send(crate::frames::text(&open));
            let mut frames = crate::engine::answering(frames, out.clone());
            match frames.recv().await {
                Some(Frame::Text(raw)) => match serde_json::from_str::<ServerMessage>(&raw) {
                    Ok(ServerMessage::Opened { title, notice }) => {
                        let link = crate::listen::link_over(frames, out);
                        Ok(ListenOpened { link, title, notice })
                    }
                    Ok(ServerMessage::Failed { code, message }) => {
                        Err(CommandError { code, message })
                    }
                    _ => Err(unexpected()),
                },
                _ => Err(CommandError::new("network", LOST)),
            }
        };
        tokio::time::timeout(OPENING, opening).await.unwrap_or_else(|_| Err(too_slow()))
    }

    /// [`RemoteClient::voice_open`], saying more about the session: whether
    /// the talk key or the wake word began it, and with a typist to answer the
    /// other end's requests to type. See `crate::voice`.
    pub async fn voice_open_with(
        &self,
        conversation: jatayu_core::ConversationId,
        open: VoiceOpen,
    ) -> CommandResult<VoiceLink> {
        use crate::voice::{ClientMessage, ServerMessage};
        let VoiceOpen { on_screen, typist, woken, voice_check, focused_app, device } = open;
        let opening = async {
            let (frames, out) = self
                .open_socket(path::VOICE, None, "that computer did not open a voice session", false)
                .await?;
            // Typing is offered only with a typist to answer it; the app the
            // person was in is theirs to name, or the typist's to tell.
            let focused_app =
                focused_app.or_else(|| typist.as_ref().and_then(|typist| typist.focused_app()));
            let message = ClientMessage::Open {
                conversation_id: conversation,
                on_screen,
                typing: typist.is_some(),
                woken,
                voice_check,
                focused_app,
                device: said(device),
            };
            let _ = out.send(crate::frames::text(&message));
            let mut frames = crate::engine::answering(frames, out.clone());
            match frames.recv().await {
                Some(Frame::Text(raw)) => match serde_json::from_str::<ServerMessage>(&raw) {
                    Ok(ServerMessage::Opened) => {
                        Ok(crate::voice::link_over_with(frames, out, typist))
                    }
                    Ok(ServerMessage::Failed { code, message }) => {
                        Err(CommandError { code, message })
                    }
                    _ => Err(unexpected()),
                },
                _ => Err(CommandError::new("network", LOST)),
            }
        };
        tokio::time::timeout(OPENING, opening).await.unwrap_or_else(|_| Err(too_slow()))
    }
}

fn unexpected() -> CommandError {
    CommandError::new("network", "that computer said something unexpected")
}

fn too_slow() -> CommandError {
    CommandError::new("network", "your computer did not start in time")
}
