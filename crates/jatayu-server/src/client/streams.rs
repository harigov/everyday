//! The socket sessions a desktop opens on the computer holding its vault:
//! voice (with the talk key's typing and the wake word), dictation, Listen.
//!
//! CONTRACT STUB (multi-user, wave 1b): the streams owner writes these over
//! one shared socket opener, as `RemoteClient::voice_open` already does for
//! voice.

use super::RemoteClient;
use jatayu_service::agent::Typist;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_service::listen::{ListenOpened, ListenSource};
use jatayu_service::speech::SpeechOpts;
use jatayu_service::speech::dictate::DictationLink;
use jatayu_service::speech::owner::Strictness;
use jatayu_service::voice::VoiceLink;
use std::sync::Arc;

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
}

fn not_yet(what: &str) -> CommandError {
    CommandError::new(codes::UNSUPPORTED, format!("{what} over a connection is not built yet"))
}

impl RemoteClient {
    /// Dictate on the computer at the other end: this desktop's microphone
    /// up, the words down, as one session there. See `crate::dictation`.
    pub async fn dictation_open(&self, opts: SpeechOpts) -> CommandResult<DictationLink> {
        let _ = opts;
        Err(not_yet("Dictation"))
    }

    /// Read `source` aloud on the computer at the other end, played here.
    /// See `crate::listen`.
    pub async fn listen_open(
        &self,
        source: ListenSource,
        speed: f32,
    ) -> CommandResult<ListenOpened> {
        let _ = (source, speed);
        Err(not_yet("Listening"))
    }

    /// [`RemoteClient::voice_open`], saying more about the session: whether
    /// the talk key or the wake word began it, and with a typist to answer the
    /// other end's requests to type. See `crate::voice`.
    pub async fn voice_open_with(
        &self,
        conversation: jatayu_core::ConversationId,
        open: VoiceOpen,
    ) -> CommandResult<VoiceLink> {
        self.voice_open(conversation, open.on_screen).await
    }
}
