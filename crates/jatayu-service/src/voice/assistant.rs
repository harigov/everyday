//! The real assistant behind a session, and how a session is opened on one.
//!
//! [`ServiceAssistant`] is the half of [`VoiceAssistant`] that touches the
//! vault: it runs a turn exactly as [`Service::send_message`] does, only
//! spoken, and it is the only place that rewrites a stored reply to what was
//! heard of it. [`Service::voice_open`] gets the two speech parts a session
//! needs from [`crate::speech`] and starts it.

use super::{BoxFuture, TurnOutcome, VoiceAssistant, VoiceInput, VoiceLink, VoiceParts, session};
use crate::agent::{ConfirmAnswer, Reach, Sink, Turn, Typist};
use crate::desk::Desk;
use crate::error::{CommandError, CommandResult, codes};
use crate::listen::ReadAloud;
use crate::service::{Service, blocking};
use crate::speech::access::{ClientSpeech, HeardFrom};
use crate::speech::detect::Tuning;
use crate::speech::expect::Occasion;
use crate::speech::listen::PieceStream;
use jatayu_core::agent::onscreen::OnScreen;
use jatayu_core::chat::Via;
use jatayu_core::{ConversationId, MessageId, Vault};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a session's changes are announced under, so the window that is
/// talking can tell them from somebody else's.
const ORIGIN: &str = "voice";

/// The same, for a session on a call through a chat: no window is talking, so
/// every window refreshes, as for a typed turn from a chat.
const CALL_ORIGIN: &str = "chat";

/// Where the person talking is, as far as the assistant is concerned: which
/// decides whether the turn is offered a desktop, a typist and a say over
/// destructive calls.
#[derive(Clone)]
pub enum Seat {
    /// This computer's own session -- a window's voice mode, the talk key, the
    /// wake word: this process's desk, its typist if one was lent, and the
    /// owner's voice checked as Settings says.
    Here,
    /// A call through a chat, or a phone or browser paired with this
    /// computer: no desk, no typist, no voice check, and a destructive call
    /// always asks.
    Away,
    /// A paired desktop the owner sits at, connected to this vault from
    /// another computer. In every way the assistant cares about it is "here",
    /// only reached through that desktop's desk -- `desk` is `None` while its
    /// `/v1/desk` socket is not attached, and then nothing of the desktop is
    /// offered but what the voice socket itself carries. `typist` is there
    /// only for a talk-key or wake session, and comes from that voice socket.
    AtDesk { desk: Option<Arc<dyn Desk>>, typist: Option<Arc<dyn Typist>> },
}

impl Seat {
    /// Whether the person is at a computer of their own, rather than away.
    fn is_here(&self) -> bool {
        !matches!(self, Seat::Away)
    }
}

/// [`VoiceAssistant`] over a [`Service`] and one conversation.
pub struct ServiceAssistant {
    pub service: Arc<Service>,
    pub conversation: ConversationId,
    /// The chat a call came through, when it did: the turn is then told where
    /// the person is, as a typed turn from that chat is. `None` at this
    /// computer.
    pub via: Option<Via>,
    /// What types where the person was typing, for a conversation started
    /// on this computer's desktop with the talk key: each turn is offered
    /// `type_text` with it. See [`Typist`].
    pub typist: Option<Arc<dyn Typist>>,
    /// Opened by the wake word, not a key or a click: see
    /// [`Turn::woken`](crate::agent::Turn::woken).
    pub woken: bool,
    /// Where the person is: see [`Seat`].
    pub seat: Seat,
    /// Whether the first turn of a conversation the wake word opened on a
    /// remote desktop has been taken yet. The desktop's own spotter hears
    /// the name and may send it on with what follows; the first transcript
    /// has it taken off, as a local wake session's is
    /// ([`crate::speech::wake::heard`]). Once, because later turns are said
    /// to a conversation that is already going.
    pub first_turn_done: AtomicBool,
}

impl VoiceAssistant for ServiceAssistant {
    fn turn(
        &self,
        prompt: String,
        heard_clear: bool,
        on_screen: Option<OnScreen>,
        sink: Sink,
    ) -> BoxFuture<'static, CommandResult<TurnOutcome>> {
        let service = self.service.clone();
        let conversation = self.conversation;
        let via = self.via.clone();
        let typist = match &self.seat {
            Seat::Here => self.typist.clone(),
            Seat::AtDesk { typist, .. } => typist.clone(),
            Seat::Away => None,
        }
        .filter(|_| via.is_none());
        let woken = self.woken;
        let origin = if via.is_some() { CALL_ORIGIN } else { ORIGIN };
        let here = via.is_none() && self.seat.is_here();
        // What they asked for is theirs to have done -- unless it may be an
        // echo, or they are on a call through a chat or talking from another
        // device, where a destructive call always asks.
        let voice_approves = heard_clear && here;
        // A session opened here -- the window's voice mode, the talk key, the
        // wake word -- is somebody at this computer, and one at a paired
        // desktop is somebody at that desk; a call through a chat, or a phone
        // paired with it, is somebody somewhere else. A desk seat is held to
        // this computer's rule on approval, as a desktop that held its own
        // vault would be: a clearly heard request from the person at their
        // own desk is its own go-ahead, and the owner-voice check the desktop
        // asked for has already kept other voices out.
        let desk = match &self.seat {
            Seat::Here => here.then(|| service.desk()).flatten(),
            Seat::AtDesk { desk, .. } => desk.clone(),
            Seat::Away => None,
        };
        let first_wake_turn = woken
            && matches!(self.seat, Seat::AtDesk { .. })
            && !self.first_turn_done.swap(true, Ordering::AcqRel);
        // How sure the recogniser was of `prompt`, when a session is starting
        // this turn on words it heard: said only during this call, so read
        // here and not in the future. Weighed by the heard-right check, never
        // by `voice_approves`.
        //
        // Words not heard clear -- begun while something of the session's own
        // was audible -- count as not sure at all: on a call, where
        // `voice_approves` is false anyway, the heard-right rule would
        // otherwise let an echo of Jatayu's own read-back pass for the
        // person's words. They are read back and wait for a yes instead.
        let spoken_confidence = if heard_clear { session::spoken_confidence() } else { Some(0.0) };
        Box::pin(async move {
            let prompt = if first_wake_turn { without_the_name(prompt) } else { prompt };
            let vault = service.require()?;
            let turned = crate::agent::run_turn_routed(Turn {
                caller_withheld: Vec::new(),
                spoken_confidence,
                service: service.clone(),
                vault,
                pending: service.pending(),
                conversation,
                prompt,
                // Nothing is sent but words: no picture or file is handed
                // over by talking.
                pictures: Vec::new(),
                files: Vec::new(),
                on_screen,
                page: None,
                channel: sink,
                // Somebody is there, so a destructive call stops and asks --
                // see `confirm` for which of those a voice may answer.
                unattended: None,
                drafting: None,
                // At this computer, or on a call through a chat.
                via,
                // What the model writes is read aloud, and it is told so.
                spoken: true,
                voice_approves,
                woken,
                reach: Reach { typist, desk, ..Reach::default() },
                job: None,
                follow_up: None,
                about_job: None,
                max_steps: None,
                tier: None,
                read_only: false,
                effort: None,
            })
            .await?;
            service.announce_turn(&turned, conversation, Some(origin.to_string()));
            Ok(TurnOutcome {
                stopped: turned.stopped,
                ended_voice: turned.ended_voice,
                read_aloud: turned.read_aloud,
                dictate: turned.dictate,
            })
        })
    }

    fn cancel(&self) -> bool {
        self.service.pending().cancel(self.conversation)
    }

    fn answer(&self, call_id: &str, answer: ConfirmAnswer) -> bool {
        self.service.pending().answer(call_id, answer)
    }

    fn keep_heard(
        &self,
        message_id: String,
        heard: String,
    ) -> BoxFuture<'static, CommandResult<()>> {
        let service = self.service.clone();
        let conversation = self.conversation;
        let origin = if self.via.is_some() { CALL_ORIGIN } else { ORIGIN };
        Box::pin(async move {
            let vault = service.require()?;
            let changed =
                blocking(move || keep_heard_in(&vault, conversation, &message_id, &heard)).await?;
            if changed {
                service.events().changed(crate::events::Change {
                    kind: crate::events::Kind::Conversation,
                    op: crate::events::Op::Updated,
                    id: Some(conversation.to_string()),
                    ids: Vec::new(),
                    origin: Some(origin.to_string()),
                });
            }
            Ok(())
        })
    }

    fn open_reading(&self, what: ReadAloud) -> BoxFuture<'static, CommandResult<PieceStream>> {
        let service = self.service.clone();
        Box::pin(async move { service.read_aloud_text(what).await })
    }

    /// Type a stretch of a dictation through the same typist `type_text` uses,
    /// so it lands where that would. In a conversation the wake word opened
    /// no line break is typed ([`without_line_breaks`]).
    fn type_text(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
        let typist = match &self.seat {
            Seat::Here => self.typist.clone(),
            Seat::AtDesk { typist, .. } => typist.clone(),
            Seat::Away => None,
        };
        let woken = self.woken;
        Box::pin(async move {
            let Some(typist) = typist else {
                return Err("I can't type from here.".to_string());
            };
            let text = if woken { without_line_breaks(&text) } else { text };
            typist.type_text(text).await
        })
    }
}

/// `prompt` without the wake word at its start, as a local wake session's
/// first turn is handed over ([`crate::speech::wake::heard`]). Only the name
/// said leaves nothing to take it off to, and an empty turn is worse than one
/// that begins with the name, so that is left as it is.
fn without_the_name(prompt: String) -> String {
    match crate::speech::wake::heard(&prompt, &[crate::speech::wake::NAME.to_string()]) {
        Some(rest) if !rest.is_empty() => rest,
        _ => prompt,
    }
}

/// `text` with every run of line breaks made one space.
///
/// What a conversation the wake word began types has none: what said the name
/// may have been a video, and a line break typed into a terminal or a chat is
/// Enter. `type_text` the tool is held to the same rule without asking first
/// (`ConfirmGate::typing_question`); a dictation has nobody to ask, and so
/// leaves the breaks out, where it could otherwise send a message half
/// written.
fn without_line_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for c in text.chars() {
        if matches!(c, '\r' | '\n') {
            if !in_break && !out.ends_with(' ') {
                out.push(' ');
            }
            in_break = true;
        } else {
            in_break = false;
            out.push(c);
        }
    }
    out
}

/// Make the stored reply `message_id` read `heard`, and say whether anything
/// was written.
///
/// A reply with nothing heard of it and no tool calls is deleted rather than
/// left as a blank line; one that ran tools is kept, because the thread must
/// go on showing what was done. A message that is no longer there -- the
/// turn removed it, or the thread was deleted while somebody was talking -- is
/// not an error: there is nothing left to correct.
fn keep_heard_in(
    vault: &Vault,
    conversation: ConversationId,
    message_id: &str,
    heard: &str,
) -> CommandResult<bool> {
    let id = MessageId::parse(message_id).map_err(|_| {
        CommandError::new(codes::INVALID, format!("{message_id:?} is not a message id"))
    })?;
    let Some(mut message) = vault.messages(conversation)?.into_iter().find(|m| m.id == id) else {
        return Ok(false);
    };
    if heard.trim().is_empty() && message.tool_calls.is_empty() {
        vault.delete_message(id)?;
        return Ok(true);
    }
    message.content = heard.to_string();
    vault.save_message(&message)?;
    Ok(true)
}

impl Service {
    /// Begin talking in `conversation`: get the listening and the voice ready,
    /// and start the session.
    ///
    /// Refuses, in words that say where to go, when the vault is locked, the
    /// speech model or the voice is not chosen (or lacks its key), or a model
    /// that has to be on this computer has not been downloaded -- all of which
    /// [`Service::live_transcription`] and [`Service::speech_synthesiser`]
    /// check. Loading what is there can take seconds, so it happens here and
    /// not in the session, which starts listening at once. A recogniser on
    /// this computer is the exception: it goes on loading while the person
    /// talks, and their first words wait for whatever of it is left.
    pub async fn voice_open(
        self: &Arc<Self>,
        conversation: ConversationId,
    ) -> CommandResult<VoiceLink> {
        self.voice_open_via(conversation, None).await
    }

    /// [`Service::voice_open`], for a call that came through the chat `via`:
    /// each turn is run as a turn from that chat is (the model is told where
    /// the person is), only spoken. The conversation is the chat's, and is not
    /// created here -- the relay picks or makes it, as it does for a message.
    pub async fn voice_open_via(
        self: &Arc<Self>,
        conversation: ConversationId,
        via: Option<Via>,
    ) -> CommandResult<VoiceLink> {
        let here = ClientSpeech::default();
        self.open_voice(conversation, via, None, false, Seat::Here, None, here).await
    }

    /// [`Service::voice_open`], for somebody talking from another device
    /// paired with this computer -- a phone, through `jatayu-server`'s
    /// `/v1/voice` -- which sends what its microphone hears and plays what
    /// comes back. The models and the turn are this computer's.
    ///
    /// As a typed turn from a paired device is, it is somebody who is not at
    /// this computer: nothing of its desktop is offered, and the device needs
    /// the agent scope. As on a call, what is heard is never checked against
    /// the owner's recorded voice -- a phone's microphone sounds nothing like
    /// the one it was recorded on -- and what a voice asks to change is asked
    /// about aloud or on that device's screen rather than taken as approved.
    pub async fn voice_open_remote(
        self: &Arc<Self>,
        conversation: ConversationId,
        ctx: &crate::ctx::Ctx,
    ) -> CommandResult<VoiceLink> {
        ctx.require(crate::ctx::Scope::Agent)?;
        let theirs = ClientSpeech::default();
        self.open_voice(conversation, None, None, false, Seat::Away, None, theirs).await
    }

    /// [`Service::voice_open_remote`], for a session a device opened saying
    /// more about itself (`/v1/voice`'s opening message): whether the talk key
    /// or the wake word began it (`open.typing`, `open.woken`), how strictly
    /// that desktop checks the owner's voice, and which app has focus there.
    ///
    /// A paired desktop the person is sitting at ([`crate::ctx::Ctx::is_present`])
    /// with its desk attached gets that desk -- and, for a talk-key or wake
    /// session, `typist`, which types into that desktop -- exactly as this
    /// computer's own talk key would. Any other device is away, as
    /// [`Service::voice_open_remote`] always is.
    ///
    /// A desk seat is as this computer's own about changes: what is heard
    /// clearly from the person at their desk is its own go-ahead. What is
    /// heard is checked against the owner's voice with `open.voice_check`,
    /// and `open.woken` is honoured. A desk that is not attached yet (its
    /// `/v1/desk` socket not up) does not take those away: the seat is that
    /// desktop's all the same, with no desk to ask on and the typist the voice
    /// socket carries.
    ///
    /// `client` is what that device chose to hear and speak with.
    pub async fn voice_open_remote_with(
        self: &Arc<Self>,
        conversation: ConversationId,
        ctx: &crate::ctx::Ctx,
        open: RemoteOpen,
        typist: Option<Arc<dyn Typist>>,
        client: ClientSpeech,
    ) -> CommandResult<VoiceLink> {
        ctx.require(crate::ctx::Scope::Agent)?;
        // `open.focused_app` has no place of its own on a turn: the typist
        // the desktop lent is what reads it (`Typist::focused_app`), so it is
        // not used here.
        let desk = if ctx.is_present() { self.desk_for(&ctx.caller) } else { None };
        let desktop = matches!(ctx.caller, crate::ctx::Caller::Desktop(_));
        if desk.is_none() && !(ctx.is_present() && desktop) {
            return self
                .open_voice(conversation, None, None, false, Seat::Away, None, client)
                .await;
        }
        // Only a talk-key or wake session types into the desktop.
        let typist =
            if open.typing { typist.or_else(|| self.typist_for(&ctx.caller)) } else { None };
        self.open_voice(
            conversation,
            None,
            None,
            open.woken,
            Seat::AtDesk { desk, typist },
            open.voice_check,
            client,
        )
        .await
    }

    /// [`Service::voice_open`], for a conversation started on this
    /// computer's desktop rather than in a window -- the talk key -- where
    /// "type that ..." types into whatever the person was typing in, through
    /// `typist`. `woken` when the wake word opened it rather than the key:
    /// see [`Turn::woken`](crate::agent::Turn::woken).
    pub async fn voice_open_typing(
        self: &Arc<Self>,
        conversation: ConversationId,
        typist: Arc<dyn Typist>,
        woken: bool,
    ) -> CommandResult<VoiceLink> {
        let here = ClientSpeech::default();
        self.open_voice(conversation, None, Some(typist), woken, Seat::Here, None, here).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn open_voice(
        self: &Arc<Self>,
        conversation: ConversationId,
        via: Option<Via>,
        typist: Option<Arc<dyn Typist>>,
        woken: bool,
        seat: Seat,
        voice_check: Option<crate::speech::owner::Strictness>,
        client: ClientSpeech,
    ) -> CommandResult<VoiceLink> {
        self.require_unlocked()?;
        // The voice first: listening starts a recogniser loading, which a
        // voice that is missing would leave running for a session that never
        // opened.
        let synthesiser = self.client_synthesiser(1.0, &client).await?;
        // A desk is checked as that desktop's own Settings say; a call, a phone
        // or a browser never is; this computer's own is checked by this
        // process's Settings.
        let from = match &seat {
            _ if via.is_some() => HeardFrom::Call,
            Seat::Away => HeardFrom::Call,
            Seat::Here => HeardFrom::ThisComputer,
            Seat::AtDesk { .. } => HeardFrom::Client(voice_check),
        };
        let live = self
            .client_transcription(Tuning::CONVERSATION, Occasion::Conversation, from, &client)
            .await?;
        let link = session::spawn(VoiceParts {
            live,
            synthesiser,
            needs_a_click: if via.is_some() {
                super::confirm::NEEDS_A_TAP
            } else {
                super::confirm::NEEDS_A_CLICK
            },
            assistant: Arc::new(ServiceAssistant {
                service: self.clone(),
                conversation,
                via: via.clone(),
                // A call, or another device, has no desktop to type on.
                typist: typist.filter(|_| via.is_none() && matches!(seat, Seat::Here)),
                woken,
                seat,
                first_turn_done: AtomicBool::new(false),
            }),
        });
        // A call that rang their phone and was just answered there: the app
        // opened this session to pick it up, and the assistant first says
        // what it called about, as on a call through the chat. Not for a call
        // through the chat itself, which says its own. See `crate::push::calls`.
        if via.is_none()
            && let Some(words) = self.take_answer_words(conversation)
        {
            let _ = link.input.send(VoiceInput::Say(words));
        }
        // So background updates can be said in it. See `crate::reach`.
        self.register_voice(conversation, via, link.input.clone());
        Ok(link)
    }
}

/// What a device says about a voice session it opens from another computer
/// -- see [`Service::voice_open_remote_with`]. Every field defaults to what an
/// older client, which says none of it, meant: away, not typing, not woken.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteOpen {
    /// The talk key began it: "type that" types into the desktop.
    #[serde(default)]
    pub typing: bool,
    /// The wake word began it.
    #[serde(default)]
    pub woken: bool,
    /// That desktop's "only my voice" strictness, `None` for not checking.
    #[serde(default)]
    pub voice_check: Option<crate::speech::owner::Strictness>,
    /// The app with focus on that desktop when the session began.
    #[serde(default)]
    pub focused_app: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_is_taken_off_the_first_turn() {
        assert_eq!(without_the_name("Jatayu, what's next?".into()), "what's next?");
        assert_eq!(without_the_name("hey Jatayu what's next".into()), "what's next");
        // Not at the start: somebody talking about it, not to it.
        assert_eq!(without_the_name("I asked Jatayu".into()), "I asked Jatayu");
        // Only the name.
        assert_eq!(without_the_name("Jatayu".into()), "Jatayu");
    }

    #[test]
    fn a_run_of_line_breaks_is_one_space() {
        assert_eq!(without_line_breaks("Dear Bob,\n\nI am late."), "Dear Bob, I am late.");
        assert_eq!(without_line_breaks("one\r\ntwo\rthree\nfour"), "one two three four");
        // Not a second space where there is one already.
        assert_eq!(without_line_breaks("Hello. \nWorld"), "Hello. World");
        // Only breaks: only a space, which is harmless where it lands.
        assert_eq!(without_line_breaks("\n\n"), " ");
        assert_eq!(without_line_breaks("one line"), "one line");
        assert_eq!(without_line_breaks(""), "");
    }
}
