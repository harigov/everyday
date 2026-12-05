//! The service's half of chat links: the supervised task each switched-on
//! link runs as, where each one stands, and the turn a chat message becomes.
//!
//! What talks to a chat server lives in `jatayu-chat`, which depends on this
//! crate rather than the other way round -- it is the heaviest dependency the
//! application has, and nothing here should rebuild because of it. The shell
//! (the desktop app, `jatayu serve`) hands it in through
//! [`Service::set_chat_runner`], the way it hands in the event sink and the
//! supervisor. See `jatayu_core::chat` for what a link is, and
//! `docs/plans/chat.md` for the whole design.
//!
//! # Who starts and stops a link
//!
//! [`reconcile`] does, and nothing else. It reads the saved settings and
//! brings the supervisor in line with them: the same shape mail's
//! `register_account_tasks` has, except that it also *stops* what the
//! settings no longer ask for, because a link can be switched off or removed
//! while the vault stays open. It runs when the vault unlocks, when the shell
//! installs the runner, and after every save or removal -- so there is one
//! place that decides what should be running, however it came to be asked.
//!
//! # Reaching the owner unasked
//!
//! A link's relay answers the owner, and that used to be all it did. A
//! routine that should send its result to the owner's chat, or ask them
//! something while it works, needs to reach that relay from outside: the
//! relay registers a [`ChatOutlet`] for its link while it runs
//! ([`Service::open_chat_outlet`]), and the scheduler looks it up by the
//! link a routine names. No outlet means the link is not running here right
//! now, and the routine says so in its log rather than waiting for one.
//!
//! # Verifying the owner
//!
//! The owner can verify the bot from their chat client the way they verify
//! anybody, by comparing emoji. The bot has no screen to show its half on,
//! so its half is Settings → Chat: a link's task registers a
//! [`ChatVerifier`] while it runs, reports what it sees as [`ChatTrust`],
//! and the pane answers through `answer_chat_verification`. Only the owner's
//! requests are ever taken up; that is the connector's to enforce.
//!
//! # Which of the owner's devices the bot trusts
//!
//! The owner's Matrix ID is not enough to be believed: anybody who signs in
//! to that account on a new device, and the homeserver itself, can send
//! events under it. So a link carries a hand-picked list of the owner's
//! device ids ([`jatayu_core::chat::MatrixLink::trusted_devices`]), and
//! only an encrypted message sent from one of them is answered. A running
//! bot registers a [`ChatDevices`], through which Settings → Chat lists the
//! owner's devices as the bot sees them and hands it a changed list at once;
//! it also reports, through [`Service::report_untrusted_chat_device`], the
//! device that last tried to talk without being on the list, so the pane can
//! say so and a desktop notification can be raised, once per device. Only
//! this computer may change the list -- its own window, or a program of the
//! same user over the local socket, which is how a headless `jatayu serve`
//! gets one; a device that could add itself would make the list worth nothing
//! -- and that is enforced by the command (`domains::chat`).
//!
//! The supervisor keeps a task's factory after the task stops (that is how a
//! lock and an unlock bring it back), and has no way to forget one. A link
//! that was switched off or removed therefore still has a factory on file,
//! and `Supervisor::restart_registered` will start it once more on the next
//! unlock. That is harmless by contract: [`ChatRunner::run`] answers
//! `Ok(Outcome::Done)` at once for a link that is gone or off, which is what
//! "do not try again until the settings change" means.

use crate::agent::{ConfirmAnswer, Reach, Sink, Turn, Turned};
use crate::error::CommandResult;
use crate::events::{Change, Kind, Notification, Op};
use crate::service::Service;
use crate::supervisor::{TaskFuture, TaskState};
use futures::future::BoxFuture;
use jatayu_core::chat::{ChatLink, Via};
use jatayu_core::{ChatLinkId, ConversationId, FileId, Vault};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::watch;

/// The half of chat that lives in `jatayu-chat`.
pub trait ChatRunner: Send + Sync + 'static {
    /// One link's long-running task: sign in, listen, answer. Supervised
    /// under [`task_key`], so it is restarted with backoff when it answers
    /// `Err`, stopped when the vault locks and started again when it
    /// unlocks. `Ok(Outcome::Done)` means "do not try again until the
    /// settings change" -- the link was switched off, or needs signing in.
    fn run(
        &self,
        service: Arc<Service>,
        vault: Arc<Vault>,
        link: ChatLinkId,
        stop: watch::Receiver<bool>,
    ) -> TaskFuture;
}

/// Backslash-escape what Markdown would otherwise act on, so that a task
/// called `*urgent* call_back` is shown as written rather than as emphasis.
/// For a person's own words going into a message that is otherwise markup:
/// the relay's, and a reminder's.
pub fn escape_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// One message from the owner's chat, as [`Service::chat_turn_input`] runs it.
pub struct ChatTurnInput {
    pub via: Via,
    pub conversation: ConversationId,
    pub prompt: String,
    /// Pictures sent with it, each with its name.
    pub pictures: Vec<(Vec<u8>, String)>,
    /// Files sent with it that are not pictures, each with its name.
    pub documents: Vec<(Vec<u8>, String)>,
    /// The background job the message is a reply to, when the owner replied
    /// to one of its updates. See [`crate::agent::Turn::about_job`].
    pub about_job: Option<jatayu_core::JobId>,
}

/// What a voice note said, as the conversation recogniser heard it.
#[derive(Debug, Clone, PartialEq)]
pub struct HeardNote {
    /// The words, in order. Empty when nothing was made out.
    pub words: String,
    /// How sure the recogniser was of them, 0 to 1, when it says: the least
    /// sure stretch of a note heard in several. `None` is not known, never
    /// "unsure". See [`crate::agent::Turn::spoken_confidence`].
    pub confidence: Option<f32>,
}

/// What became of listening to a voice note before its turn.
///
/// The relay listens first when a question was waiting on the owner -- a
/// voice note that says "yes" answers it -- and hands what it heard on, so
/// the turn does not listen a second time.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Listened {
    /// Not listened to yet: [`Service::chat_voice_turn`] does.
    #[default]
    NotYet,
    /// Listened to, and these words made out.
    Heard(HeardNote),
    /// Listened to, and nothing came of it -- no recogniser, a recording
    /// that could not be read, no words in it: the turn takes it as the file
    /// it is, as every recording was before.
    Failed,
}

/// A voice note from the owner's chat, as [`Service::chat_voice_turn`] runs
/// it: [`ChatTurnInput`], with the recording in place of the typed words.
pub struct ChatVoiceInput {
    pub via: Via,
    pub conversation: ConversationId,
    /// The recording as it came, with its name.
    pub clip: (Vec<u8>, String),
    pub listened: Listened,
    /// Pictures sent just before it, each with its name.
    pub pictures: Vec<(Vec<u8>, String)>,
    /// Other files sent just before it, each with its name.
    pub documents: Vec<(Vec<u8>, String)>,
    /// As [`ChatTurnInput::about_job`]: the owner recorded it as a reply to
    /// one of a job's updates.
    pub about_job: Option<jatayu_core::JobId>,
}

/// The longest voice note heard as something said, in milliseconds. A
/// recording longer than this is a recording -- a meeting, a lecture -- and
/// goes to the assistant as the file it is, for the reader that takes a
/// recording a stretch at a time and carries on where it stopped.
const LONGEST_NOTE_MS: u64 = 10 * 60 * 1000;

/// The most bytes of a voice note that are listened to. Ten minutes of Opus
/// is a few megabytes and of 48 kHz WAV under sixty; anything bigger is not
/// a note.
const LARGEST_NOTE_BYTES: usize = 64 * 1000 * 1000;

/// The longest stretch of a voice note the recogniser is handed at once, in
/// milliseconds: what one utterance can be, for a recogniser on this computer
/// and a server alike.
const PIECE_MS: u64 = 25_000;

/// How far back from the end of a stretch the place to cut it is looked for,
/// in milliseconds: the quietest moment in it, so a word is not cut in two.
const CUT_LOOK_MS: u64 = 5_000;

/// The length of the moments compared to find the quietest, in milliseconds.
const CUT_FRAME_MS: u64 = 50;

/// The routine run a message to the owner comes from -- or the background job,
/// whose finished answer is sent to the chat it was asked in the same way.
///
/// The chat names the routine, so a question arriving out of nowhere says
/// whose it is; carries a reply on in the run's own conversation, so "yes,
/// and move the other one too" has everything the run knew; and lets
/// `!stop` stop the run while it is waiting on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromRun {
    pub routine: String,
    /// The run's transcript. `None` only for a run whose transcript could
    /// not be saved, which then has nothing for a reply to carry on -- and
    /// for a background job's update, which is sent at once rather than in
    /// turn with the chat (see [`ChatOutlet::post`]) and carries on nowhere:
    /// a reply to it is routed by [`FromRun::job`] instead.
    pub conversation: Option<ConversationId>,
    /// The background job the message is from, if it is one's: a reply to
    /// it is then a turn about that job ([`crate::agent::Turn::about_job`]).
    pub job: Option<jatayu_core::JobId>,
}

/// A running link's way to the owner, for whatever is not a reply to them.
///
/// Registered by the relay for as long as it runs. Each call goes to the
/// owner's private chat on that link, in turn with whatever that chat is
/// already doing: a question waits for a turn the owner started to finish,
/// as a second message from them would.
pub trait ChatOutlet: Send + Sync + 'static {
    /// Send `markdown` to the owner. `Err` says why it could not go -- the
    /// owner has not joined the bot's room yet, the server refused -- in
    /// words for the run log.
    ///
    /// A post that names no conversation (`from.conversation` is `None`)
    /// and names a job -- a background job's update -- is sent at once, not
    /// queued behind a turn or a call the chat is having: an update that
    /// waited for the end of an hour-long call would be no update. A reply
    /// to it is a turn about that job.
    fn post(&self, from: FromRun, markdown: String) -> BoxFuture<'static, Result<(), String>>;

    /// Put a tool call to the owner -- the same `kind`, `subject`,
    /// `can_park` and `site` a chat turn's own confirmation carries -- and
    /// wait for their answer. Never yes unless they said so: silence past the
    /// relay's timeout comes back as later where that is on offer and no
    /// otherwise, and a question that could not be put at all -- no room
    /// yet, the relay stopping -- as no. `site`, when given, is offered as
    /// "always allow" ([`ConfirmAnswer::TrustSite`]).
    fn confirm(
        &self,
        from: FromRun,
        kind: String,
        subject: String,
        can_park: bool,
        site: Option<String>,
    ) -> BoxFuture<'static, ConfirmAnswer>;

    /// Ask the owner a question in the model's own words, offering `choices`
    /// if there are any, and wait for what they type. `None` when nothing
    /// came back in time.
    fn ask(
        &self,
        from: FromRun,
        question: String,
        choices: Vec<String>,
    ) -> BoxFuture<'static, Option<String>>;

    /// Call the owner, say `spoken` when they pick up, and stay on the line
    /// for whatever they ask, in the run's own conversation. Answers as soon
    /// as it is known whether they picked up, not when the call ends. When
    /// they do not -- or there is no calling on this link, or another call
    /// has the line -- `markdown` is posted instead, as [`ChatOutlet::post`]
    /// would, and the answer says why. `Err` only when even that failed.
    fn call(
        &self,
        from: FromRun,
        markdown: String,
        spoken: String,
    ) -> BoxFuture<'static, Result<CallDelivered, String>> {
        let _ = spoken;
        let post = self.post(from, markdown);
        Box::pin(async move {
            post.await?;
            Ok(CallDelivered::Messaged { why: "this chat link cannot make calls".into() })
        })
    }

    /// Send the owner pictures a run made, kept in Files, as pictures: after
    /// its result has been posted or said. Answers how many went; `Err` only
    /// when none could be sent at all, in words for the run log. A picture
    /// trashed since the run is skipped.
    fn show(
        &self,
        from: FromRun,
        pictures: Vec<FileId>,
    ) -> BoxFuture<'static, Result<usize, String>> {
        let _ = (from, pictures);
        Box::pin(async { Err("this chat link cannot send pictures".to_string()) })
    }
}

/// How a result that was to be said on a call reached the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallDelivered {
    /// They picked up and heard it; the call goes on without the run.
    PickedUp,
    /// It was posted as a message instead, for the reason given: they did
    /// not pick up, or calling was not possible.
    Messaged { why: String },
    /// They saw it was ringing and declined -- on their phone's call card or
    /// notification (`crate::push::calls`). They were reached, and are not
    /// rung again; `written` says the message went to their chat instead.
    Declined { written: bool },
}

/// A running link's half of interactive verification: the owner comparing
/// emoji between their chat client and this application, so each side knows
/// the other's encryption keys are the ones they appear to be.
///
/// Registered by the link's task while its connector is listening. The bot
/// has no screen of its own, so the emoji it sees are shown in Settings →
/// Chat ([`ChatTrust`]) and the answer comes from there -- never from the
/// chat itself, which is the very channel the comparison is meant to check.
pub trait ChatVerifier: Send + Sync + 'static {
    /// Answer the comparison in verification `flow`, or cancel it. `Err`
    /// says why it could not be done, in words for the settings pane, with a
    /// code that tells a verification that is over or not ready yet
    /// (`conflict`) from a server that could not be reached (`network`).
    fn answer(
        &self,
        flow: String,
        answer: VerificationAnswer,
    ) -> BoxFuture<'static, CommandResult<()>>;

    /// Ask the owner to verify the bot, from this side: their chat client
    /// shows the request, and the emoji appear here once they accept it.
    fn start(&self) -> BoxFuture<'static, CommandResult<()>>;
}

/// A running link's view of the owner's devices, and the way to change which
/// of them it trusts.
///
/// Registered by the link's task while its connector is signed in, beside
/// [`ChatVerifier`]: both are the bot's own knowledge, which only the running
/// bot has.
pub trait ChatDevices: Send + Sync + 'static {
    /// The owner's devices as the bot sees them now, asking the server for
    /// the current list first. `Err` says why that could not be done, in
    /// words for the settings pane.
    fn list(&self) -> BoxFuture<'static, CommandResult<Vec<ChatDevice>>>;

    /// Trust exactly `devices` from now on, and no other device of the
    /// owner's. Takes effect at once, without the bot restarting; the caller
    /// has saved the list already, so a bot that is not running picks it up
    /// from there when it starts.
    fn trust(&self, devices: Vec<String>) -> BoxFuture<'static, CommandResult<()>>;
}

/// One of the owner's devices, as the settings pane lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDevice {
    pub device_id: String,
    /// The name its owner gave it ("Element on iPhone"), if it has one.
    pub display_name: Option<String>,
    /// Whether the owner's account has signed it. Shown, because it is what
    /// other chat apps show -- and not what decides anything here: only the
    /// list does.
    pub cross_signed: bool,
    /// Whether the bot trusts it: it is on the list.
    pub trusted: bool,
}

/// An owner's device that wrote to the bot while not on the list, and was
/// ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatUntrustedDevice {
    pub device_id: String,
    pub display_name: Option<String>,
    /// When it last tried.
    pub at: Timestamp,
}

impl ChatUntrustedDevice {
    /// The device as a person would name it: "Element on iPhone", or its id
    /// when it has no name.
    pub fn label(&self) -> &str {
        let name = self.display_name.as_deref().map(str::trim).unwrap_or_default();
        if name.is_empty() { &self.device_id } else { name }
    }
}

/// What the person said about the emoji.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerificationAnswer {
    /// They are the same on both screens.
    Match,
    /// They are not: something is between the two, and the other side is
    /// told so.
    Mismatch,
    /// Stop without saying either.
    Cancel,
}

/// How far a verification has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VerificationStage {
    /// Asked for, by either side; the emoji are not ready yet.
    Requested,
    /// The emoji are ready to compare, and an answer is wanted here.
    Comparing,
    /// They matched here; waiting for the other side to say so too.
    Confirmed,
    /// Both sides said they matched: verified.
    Done,
    /// Stopped, by either side or by a timeout. `detail` says why.
    Cancelled,
}

/// One of the seven pictures a verification compares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationEmoji {
    pub symbol: String,
    /// Its name as the specification gives it, which chat clients show under
    /// the picture: "Dog", "Rocket".
    pub name: String,
}

/// The verification a link's bot is in, or was last in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatVerification {
    /// The service's id for this verification, which an answer names so that
    /// it cannot land on a newer one.
    pub flow: String,
    pub stage: VerificationStage,
    /// Whether this side asked, from Settings.
    pub we_started: bool,
    /// The owner's device on the other end, by the name they gave it, or its
    /// id. `None` until it is known.
    pub device: Option<String>,
    /// Seven, while comparing; empty before.
    pub emoji: Vec<VerificationEmoji>,
    /// The same comparison as three numbers, for a client that shows those.
    pub decimals: Option<[u16; 3]>,
    /// A sentence about where it stands: why it was cancelled, mostly.
    pub detail: String,
    pub since: Timestamp,
}

/// What a link's bot knows of trust between itself and its owner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTrust {
    /// Whether the bot has verified the owner's identity. `None` when it
    /// cannot say: not running, or the owner's keys are not known yet.
    pub owner_verified: Option<bool>,
    pub verification: Option<ChatVerification>,
}

/// The supervisor key a link's task runs under.
pub fn task_key(link: ChatLinkId) -> String {
    format!("chat:{link}")
}

/// Where a link stands, in a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatState {
    /// Switched off, or nothing has started it this session.
    Off,
    /// Signing in, or reconnecting.
    Connecting,
    /// Listening.
    Online,
    /// The sign-in is missing or was refused: it needs a password in
    /// Settings before anything else will happen.
    NeedsSignIn,
    /// Something keeps going wrong; it is being retried.
    Failing,
}

/// Where a link stands, for the settings pane.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStatus {
    pub state: ChatState,
    /// One sentence somebody can act on: "Signed in as @jatayu:example.org.
    /// Waiting for @someone:example.org to accept the invitation."
    pub detail: String,
    pub since: Timestamp,
}

/// This session's chat state: the runner the shell installed, and the last
/// status each link reported. Held by [`Service`].
#[derive(Default)]
pub struct ChatHub {
    pub(crate) runner: RwLock<Option<Arc<dyn ChatRunner>>>,
    pub(crate) status: RwLock<HashMap<ChatLinkId, ChatStatus>>,
    /// The outlet each running link's relay has registered.
    pub(crate) outlets: RwLock<HashMap<ChatLinkId, Arc<dyn ChatOutlet>>>,
    /// What each running link last said about trust with its owner.
    pub(crate) trust: RwLock<HashMap<ChatLinkId, ChatTrust>>,
    /// The verifier each running link has registered.
    pub(crate) verifiers: RwLock<HashMap<ChatLinkId, Arc<dyn ChatVerifier>>>,
    /// The device view each running link has registered.
    pub(crate) devices: RwLock<HashMap<ChatLinkId, Arc<dyn ChatDevices>>>,
    /// The device of a link's owner that last wrote without being trusted.
    pub(crate) untrusted: RwLock<HashMap<ChatLinkId, ChatUntrustedDevice>>,
    /// The notice keys already raised this session, one per link and device:
    /// a device that keeps trying is not a notification each time.
    pub(crate) untrusted_told: Mutex<HashSet<String>>,
}

impl Service {
    /// Install the runner, and start every switched-on link if a vault is
    /// already open.
    ///
    /// The shell calls this once, after it has installed the supervisor the
    /// tasks will be registered on. Usually no vault is open yet and this
    /// only records the runner -- unlocking starts the links. The
    /// `jatayu serve --keychain` case is the exception: its vault is
    /// already unlocked by the time the shell gets here, and nothing would
    /// ever call [`reconcile`] for it otherwise.
    ///
    /// Only a process that holds the vault's write claim starts anything: a
    /// reply to a chat message is a write (the conversation it lands in), and
    /// two windows on one vault must not both answer the same phone.
    pub fn set_chat_runner(self: &Arc<Self>, runner: Arc<dyn ChatRunner>) {
        *self.chat.runner.write().unwrap() = Some(runner);
        if let Some(vault) = self.get()
            && vault.is_unlocked()
            && vault.is_writable()
        {
            reconcile(self, &vault);
        }
    }

    pub fn chat_runner(&self) -> Option<Arc<dyn ChatRunner>> {
        self.chat.runner.read().unwrap().clone()
    }

    /// Record where a link stands, and tell any open settings pane.
    ///
    /// The change carries the link's supervisor key, the same id the
    /// supervisor's own announcements for that task use, so a pane that
    /// already reloads on a `backgroundTask` change for `chat:<id>` needs no
    /// second rule for what the connector says about itself.
    pub fn report_chat_status(
        &self,
        link: ChatLinkId,
        state: ChatState,
        detail: impl Into<String>,
    ) {
        let status = ChatStatus { state, detail: detail.into(), since: Timestamp::now() };
        self.chat.status.write().unwrap().insert(link, status);
        self.chat_link_changed(link);
    }

    /// Tell any open settings pane that what it shows of `link` moved.
    ///
    /// The change carries the link's supervisor key, the id the
    /// supervisor's own announcements for that task use, so one rule in the
    /// pane covers the task, its status and its trust alike.
    fn chat_link_changed(&self, link: ChatLinkId) {
        self.events().changed(Change {
            kind: Kind::BackgroundTask,
            op: Op::Updated,
            id: Some(task_key(link)),
            ids: Vec::new(),
            origin: None,
        });
    }

    /// The last status `link` reported, or [`ChatState::Off`] if none.
    pub fn chat_status(&self, link: ChatLinkId) -> ChatStatus {
        self.chat.status.read().unwrap().get(&link).cloned().unwrap_or(ChatStatus {
            state: ChatState::Off,
            detail: String::new(),
            since: Timestamp::now(),
        })
    }

    /// What a settings pane should say about `link`: what the connector last
    /// reported, corrected by what the supervisor can see of its task. See
    /// [`resolve_status`] for the rules.
    ///
    /// A correction is remembered, so the `since` of "failing" or "off" names
    /// the moment it was first seen rather than moving every time the pane
    /// asks. It raises no change of its own: whoever is asking is the pane.
    pub(crate) fn resolved_chat_status(&self, link: &ChatLink, writable: bool) -> ChatStatus {
        let reported = self.chat.status.read().unwrap().get(&link.id).cloned();
        let task = self.supervisor().state(&task_key(link.id));
        let idle = if self.chat_runner().is_none() {
            "Chat is not running in this program."
        } else if !writable {
            "Another Jatayu window has this vault open for writing; the bot runs there."
        } else {
            "Not running."
        };
        let resolved =
            resolve_status(reported.clone(), link.enabled, task.as_ref(), idle, Timestamp::now());
        if reported.as_ref() != Some(&resolved) {
            self.chat.status.write().unwrap().insert(link.id, resolved.clone());
        }
        resolved
    }

    /// Make `outlet` the way to reach `link`'s owner, until
    /// [`Service::close_chat_outlet`]. A relay calls this once it is up.
    pub fn open_chat_outlet(&self, link: ChatLinkId, outlet: Arc<dyn ChatOutlet>) {
        self.chat.outlets.write().unwrap().insert(link, outlet);
    }

    /// Withdraw `outlet`, if it is still the one registered for `link`. A
    /// relay that is stopping says so with the outlet it opened, so that one
    /// stopping late cannot remove the outlet of the relay that replaced it.
    pub fn close_chat_outlet(&self, link: ChatLinkId, outlet: &Arc<dyn ChatOutlet>) {
        let mut outlets = self.chat.outlets.write().unwrap();
        if outlets.get(&link).is_some_and(|open| Arc::ptr_eq(open, outlet)) {
            outlets.remove(&link);
        }
    }

    /// How to reach `link`'s owner right now, if its relay is running here.
    pub fn chat_outlet(&self, link: ChatLinkId) -> Option<Arc<dyn ChatOutlet>> {
        self.chat.outlets.read().unwrap().get(&link).cloned()
    }

    /// Record what `link`'s bot knows of trust with its owner, and tell any
    /// open settings pane -- with the same change a status report raises.
    pub fn report_chat_trust(&self, link: ChatLinkId, trust: ChatTrust) {
        self.chat.trust.write().unwrap().insert(link, trust);
        self.chat_link_changed(link);
    }

    /// What `link`'s bot last said about trust; nothing known if it has not.
    pub fn chat_trust(&self, link: ChatLinkId) -> ChatTrust {
        self.chat.trust.read().unwrap().get(&link).cloned().unwrap_or_default()
    }

    /// Make `verifier` the way to answer `link`'s verifications, until
    /// [`Service::close_chat_verifier`]. A link's task calls this once its
    /// connector is signed in.
    pub fn open_chat_verifier(&self, link: ChatLinkId, verifier: Arc<dyn ChatVerifier>) {
        self.chat.verifiers.write().unwrap().insert(link, verifier);
    }

    /// Withdraw `verifier`, if it is still the one registered for `link`, and
    /// forget what it said about trust: a bot that is not running is in no
    /// verification, and cannot vouch for anybody's keys.
    pub fn close_chat_verifier(&self, link: ChatLinkId, verifier: &Arc<dyn ChatVerifier>) {
        let closed = {
            let mut verifiers = self.chat.verifiers.write().unwrap();
            let ours = verifiers.get(&link).is_some_and(|open| Arc::ptr_eq(open, verifier));
            if ours {
                verifiers.remove(&link);
            }
            ours
        };
        // Said, so a pane showing the emoji of a verification that just died
        // takes them away rather than offering buttons nobody can answer.
        if closed && self.chat.trust.write().unwrap().remove(&link).is_some() {
            self.chat_link_changed(link);
        }
    }

    /// How to answer `link`'s verifications, if it is running here.
    pub fn chat_verifier(&self, link: ChatLinkId) -> Option<Arc<dyn ChatVerifier>> {
        self.chat.verifiers.read().unwrap().get(&link).cloned()
    }

    /// Make `devices` the way to see and change the owner's trusted devices
    /// for `link`, until [`Service::close_chat_devices`].
    pub fn open_chat_devices(&self, link: ChatLinkId, devices: Arc<dyn ChatDevices>) {
        self.chat.devices.write().unwrap().insert(link, devices);
    }

    /// Withdraw `devices`, if it is still the one registered for `link`.
    pub fn close_chat_devices(&self, link: ChatLinkId, devices: &Arc<dyn ChatDevices>) {
        let mut open = self.chat.devices.write().unwrap();
        if open.get(&link).is_some_and(|open| Arc::ptr_eq(open, devices)) {
            open.remove(&link);
        }
    }

    /// The owner's devices through `link`'s running bot, if it is running
    /// here.
    pub fn chat_devices(&self, link: ChatLinkId) -> Option<Arc<dyn ChatDevices>> {
        self.chat.devices.read().unwrap().get(&link).cloned()
    }

    /// Record that `device`, one of `link`'s owner's, wrote to the bot and
    /// was ignored for not being trusted; tell any open settings pane, and --
    /// the first time this session for this device -- raise a notification,
    /// so somebody who is not looking at Settings still finds out why the
    /// assistant is not answering.
    ///
    /// The notification says which device and nothing of what it wrote.
    pub fn report_untrusted_chat_device(&self, link: ChatLinkId, device: ChatUntrustedDevice) {
        let key = format!("chat-untrusted:{link}:{}", device.device_id);
        let first = self.chat.untrusted_told.lock().unwrap().insert(key.clone());
        let label = device.label().to_owned();
        self.chat.untrusted.write().unwrap().insert(link, device);
        self.chat_link_changed(link);
        if first {
            self.events().notify(
                Notification::warning(format!("\"{label}\" is not trusted by the assistant yet"))
                    .body(
                        "A device of yours wrote to the assistant over Matrix and was ignored. \
                         Pick the devices it should trust in Settings \u{2192} Chat.",
                    )
                    .for_user()
                    .key(key),
            );
        }
    }

    /// What `link`'s bot last said about an untrusted device of the owner's
    /// trying to talk to it.
    pub fn chat_untrusted_device(&self, link: ChatLinkId) -> Option<ChatUntrustedDevice> {
        self.chat.untrusted.read().unwrap().get(&link).cloned()
    }

    /// A trusted list was saved for `link`: whichever device it names is no
    /// longer one that was turned away, so the pane stops saying so.
    pub(crate) fn settle_untrusted_chat_device(&self, link: ChatLinkId, trusted: &[String]) {
        let mut untrusted = self.chat.untrusted.write().unwrap();
        if untrusted.get(&link).is_some_and(|d| trusted.contains(&d.device_id)) {
            untrusted.remove(&link);
        }
    }

    /// Forget what `link` last reported -- once the link itself is gone.
    pub(crate) fn forget_chat_status(&self, link: ChatLinkId) {
        self.chat.status.write().unwrap().remove(&link);
        self.chat.trust.write().unwrap().remove(&link);
        self.chat.untrusted.write().unwrap().remove(&link);
    }

    /// One turn that arrived through a chat link: the rail's
    /// `send_message`, for somebody who is not at this machine.
    ///
    /// Creates the conversation, marked with `via`, if it does not exist.
    /// A destructive call still asks when this message did not ask for it,
    /// whatever `confirm_destructive` says. One this message did ask for, or
    /// that they already agreed to, does not: the message is the yes. The
    /// context tells the model where the person is writing from.
    /// Raises the same change events `send_message` does, stamped with the
    /// origin `"chat"`.
    ///
    /// `pictures` are what the owner sent with `prompt`, as the chat service
    /// handed them over, each with its name. They are made into pictures for
    /// the model and stored first -- see [`crate::pictures`] -- and one that
    /// cannot be read fails the turn with a sentence saying so, before
    /// anything is written, so the owner can send another. Each is kept in
    /// Files as well: see [`Service::chat_turn_with_files`].
    pub async fn chat_turn(
        self: &Arc<Self>,
        via: Via,
        conversation: ConversationId,
        prompt: String,
        pictures: Vec<(Vec<u8>, String)>,
        sink: Sink,
    ) -> CommandResult<Turned> {
        self.chat_turn_with_files(via, conversation, prompt, pictures, Vec::new(), sink).await
    }

    /// [`Service::chat_turn`], for an owner who sent files too: documents,
    /// films, recordings -- anything that is not a picture for the model to
    /// look at -- each with its name.
    ///
    /// Every one is saved into Files, origin `Chat`, as the file it is: the
    /// original, not the 2048-pixel copy a model is shown, which is made for
    /// a picture as before and kept with the message. The assistant is handed
    /// the ids with the message, so it can name and read them (a file it was
    /// handed it may always read, whatever Settings → Files says about the
    /// rest) and link to them.
    ///
    /// The order is the point. Pictures are made ready for the model first, so
    /// one that cannot be read fails the turn before anything is written, as
    /// it always did. Only then is anything put in the files folder. A picture
    /// that cannot be kept there is not worth failing the turn for -- the
    /// model still has its copy, and the question is still answerable -- but a
    /// document that cannot is: there is nothing else to do with it, and the
    /// owner is told why in the sentence the turn fails with.
    pub async fn chat_turn_with_files(
        self: &Arc<Self>,
        via: Via,
        conversation: ConversationId,
        prompt: String,
        pictures: Vec<(Vec<u8>, String)>,
        documents: Vec<(Vec<u8>, String)>,
        sink: Sink,
    ) -> CommandResult<Turned> {
        let input =
            ChatTurnInput { via, conversation, prompt, pictures, documents, about_job: None };
        self.chat_turn_input(input, sink).await
    }

    /// [`Service::chat_turn_with_files`], with everything a chat can say about
    /// the message in one place -- including which background job it is about,
    /// when the owner sent it as a reply to one of the job's updates. See
    /// [`ChatTurnInput`].
    pub async fn chat_turn_input(
        self: &Arc<Self>,
        input: ChatTurnInput,
        sink: Sink,
    ) -> CommandResult<Turned> {
        self.chat_turn_as(input, None, sink).await
    }

    /// A voice note from the owner's chat, run as what they said.
    ///
    /// It is heard with the conversation recogniser (Settings → Models), as
    /// voice mode hears an utterance -- unless the relay already listened, see
    /// [`Listened`] -- and its words run as a spoken turn: the model is told
    /// it is being talked to and writes for the ear, since the reply goes back
    /// as a voice message too, and the recogniser's confidence goes with the
    /// words ([`crate::agent::Turn::spoken_confidence`]). Nothing a voice
    /// note says approves a change by itself: as for every chat turn, a
    /// destructive call asks in the chat.
    ///
    /// The recording is kept in Files, origin `Chat`, as every recording sent
    /// over a chat was, but it is not handed to the turn as a file nor queued
    /// to be read: its words are the message, and reading it again would hear
    /// it twice.
    ///
    /// When it cannot be heard -- no recogniser chosen or downloaded, a build
    /// without the codec it is in, a recording longer than a note, nothing in
    /// it to make out -- it goes to the assistant exactly as a recording
    /// always went: kept in Files, handed over with no words, read by the
    /// background reader.
    pub async fn chat_voice_turn(
        self: &Arc<Self>,
        input: ChatVoiceInput,
        sink: Sink,
    ) -> CommandResult<Turned> {
        let ChatVoiceInput {
            via,
            conversation,
            clip,
            listened,
            pictures,
            mut documents,
            about_job,
        } = input;
        let heard = match listened {
            Listened::NotYet => match self.hear_voice_note(&clip.0, &clip.1).await {
                Ok(heard) => Some(heard),
                Err(e) => {
                    tracing::info!(error = %e.message, "a voice note could not be heard; it goes to the assistant as a file");
                    None
                }
            },
            Listened::Heard(heard) => Some(heard),
            Listened::Failed => None,
        };
        let Some(heard) = heard.filter(|heard| !heard.words.trim().is_empty()) else {
            documents.push(clip);
            let input = ChatTurnInput {
                via,
                conversation,
                prompt: String::new(),
                pictures,
                documents,
                about_job,
            };
            return self.chat_turn_as(input, None, sink).await;
        };
        let input = ChatTurnInput {
            via,
            conversation,
            prompt: heard.words.trim().to_string(),
            pictures,
            documents,
            about_job,
        };
        let voice = Voice { clip, confidence: heard.confidence };
        self.chat_turn_as(input, Some(voice), sink).await
    }

    /// Hear a voice note: decode it to the 16 kHz a recogniser takes and hand
    /// it to the conversation recogniser, a stretch of at most
    /// [`PIECE_MS`] at a time, cut where it is quietest. Refuses, in a
    /// sentence, a recogniser that is not set up, a recording that cannot be
    /// read in this build, and one too long to be a note
    /// ([`LONGEST_NOTE_MS`]). Words that are empty mean nothing was made out.
    pub async fn hear_voice_note(
        self: &Arc<Self>,
        clip: &[u8],
        filename: &str,
    ) -> CommandResult<HeardNote> {
        let vault = self.require_unlocked()?;
        if clip.len() > LARGEST_NOTE_BYTES {
            return Err(crate::error::CommandError::new(
                crate::error::codes::INVALID,
                "That recording is too long to hear as a message.",
            ));
        }
        // Asked first, so a recogniser that is not set up says so before a
        // recording is decoded for nothing; and told to get ready, since one
        // on this computer takes seconds to load.
        let ears =
            self.utterance_transcriber(crate::speech::expect::Occasion::Conversation).await?;
        ears.warm();
        let (bytes, name) = (clip.to_vec(), filename.to_string());
        let samples = crate::service::blocking(move || decode_note(&vault, &bytes, &name)).await?;
        let mut words: Vec<String> = Vec::new();
        let mut confidence: Option<f32> = None;
        for piece in pieces(&samples) {
            let heard = ears.hear_scored(piece).await?;
            let said = heard.text.trim();
            if said.is_empty() {
                continue;
            }
            words.push(said.to_string());
            // The least sure stretch speaks for the note: one misheard word
            // is enough to pass on the wrong thing.
            if let Some(sure) = heard.confidence.filter(|c| c.is_finite()) {
                confidence = Some(confidence.map_or(sure, |least: f32| least.min(sure)));
            }
        }
        Ok(HeardNote { words: words.join(" "), confidence })
    }

    /// [`Service::chat_turn_input`], or the turn a heard voice note runs:
    /// `voice` makes it spoken, carries the recogniser's confidence, and has
    /// the recording kept in Files without it being handed to the turn.
    async fn chat_turn_as(
        self: &Arc<Self>,
        input: ChatTurnInput,
        voice: Option<Voice>,
        sink: Sink,
    ) -> CommandResult<Turned> {
        let ChatTurnInput { via, conversation, prompt, pictures, documents, about_job } = input;
        let vault = self.require()?;
        if pictures.len() > crate::pictures::MAX_PER_MESSAGE {
            return Err(crate::error::CommandError::new(
                crate::error::codes::INVALID,
                format!(
                    "That is more pictures than I can look at at once. Send at most {} with \
                     one question.",
                    crate::pictures::MAX_PER_MESSAGE
                ),
            ));
        }
        if pictures.len() + documents.len() > crate::pictures::MAX_FILES_PER_MESSAGE {
            return Err(crate::error::CommandError::new(
                crate::error::codes::INVALID,
                format!(
                    "That is more files than I can take at once. Send at most {} with one \
                     message.",
                    crate::pictures::MAX_FILES_PER_MESSAGE
                ),
            ));
        }
        let mut stored = Vec::with_capacity(pictures.len());
        for (bytes, filename) in &pictures {
            stored.push(crate::pictures::store(&vault, bytes.clone(), filename.clone()).await?);
        }

        let mut files = Vec::with_capacity(pictures.len() + documents.len());
        for (bytes, filename) in pictures {
            match keep_in_files(&vault, bytes, filename).await {
                Ok(id) => files.push(id),
                Err(e) => tracing::warn!(
                    error = %e.message,
                    "could not keep a picture from a chat in Files; the model still has its copy"
                ),
            }
        }
        for (bytes, filename) in documents {
            let kept = keep_in_files(&vault, bytes, filename.clone()).await.map_err(|e| {
                crate::error::CommandError::new(
                    &e.code,
                    format!("I couldn't save {filename:?} to your Files: {}", e.message),
                )
            })?;
            files.push(kept);
        }
        // What was handed over is in Files, but the catalog has not read it:
        // its type, duration and thumbnail come from the background probe,
        // as for every file that arrives. Then the recordings, films and
        // pictures among them are read at once, so their words are ready, or
        // nearly, when the model reaches for them.
        crate::files::probe_later(self, &vault, files.clone());
        crate::extract::queue::prefetch_later(self, &vault, files.clone());
        // A voice note is kept as any recording sent over a chat is, and
        // probed so Files shows how long it is -- but not queued to be read,
        // nor handed to the turn: what it says is the prompt. Not worth
        // failing the turn for: the words were heard.
        let (spoken, spoken_confidence) = match voice {
            Some(Voice { clip: (bytes, filename), confidence }) => {
                match keep_in_files(&vault, bytes, filename).await {
                    Ok(id) => crate::files::probe_later(self, &vault, vec![id]),
                    Err(e) => tracing::warn!(
                        error = %e.message,
                        "could not keep a voice note from a chat in Files; its words were heard"
                    ),
                }
                (true, confidence)
            }
            None => (false, None),
        };

        let turned = crate::agent::run_turn_routed(Turn {
            caller_withheld: Vec::new(),
            spoken_confidence,
            service: self.clone(),
            vault,
            pending: self.pending(),
            conversation,
            prompt,
            pictures: stored,
            files,
            // Whoever is writing from a phone cannot be looking at this
            // application's screen, so there is nothing on it to describe.
            on_screen: None,
            page: None,
            channel: sink,
            // Somebody is there to ask: a destructive call stops and waits
            // for their answer in the chat.
            unattended: None,
            // Only a dream drafts.
            drafting: None,
            via: Some(via),
            // A voice note's words are talked, and its reply is said back:
            // the model writes for the ear. What was said approves nothing
            // by itself, as on a call through a chat.
            spoken,
            voice_approves: false,
            woken: false,
            // The owner is right there in the chat; a scheduled run's ways of
            // reaching them are not needed.
            reach: Reach::default(),
            job: None,
            follow_up: None,
            about_job,
            max_steps: None,
            tier: None,
            read_only: false,
            effort: None,
        })
        .await?;
        // What the tools wrote, then the thread -- the same two things, in
        // the same order, `send_message` says, so an open window refreshes
        // for a phone's request exactly as it does for its own.
        self.announce_turn(&turned, conversation, Some("chat".to_string()));
        Ok(turned)
    }
}

/// A heard voice note's half of [`Service::chat_turn_as`]: the recording, to
/// keep, and how sure the recogniser was of its words.
struct Voice {
    clip: (Vec<u8>, String),
    confidence: Option<f32>,
}

/// A voice note's sound, 16 kHz mono, read from a private scratch copy (the
/// decoder reads files) that is removed again however the reading ended.
/// Refuses one longer than [`LONGEST_NOTE_MS`]. Blocking.
fn decode_note(vault: &Vault, bytes: &[u8], name: &str) -> CommandResult<Vec<i16>> {
    use std::ops::ControlFlow;
    let path = crate::extract::queue::write_scratch(vault, name, bytes)?;
    let limit = crate::speech::pcm::sample_count(LONGEST_NOTE_MS);
    let mut samples: Vec<i16> = Vec::new();
    let mut too_long = false;
    let read = crate::speech::decode::decode_file(&path, 1_000, &mut |chunk: &[i16]| {
        if samples.len() + chunk.len() > limit {
            too_long = true;
            return ControlFlow::Break(());
        }
        samples.extend_from_slice(chunk);
        ControlFlow::Continue(())
    });
    let _ = std::fs::remove_file(&path);
    read?;
    if too_long {
        return Err(crate::error::CommandError::new(
            crate::error::codes::INVALID,
            "That recording is too long to hear as a message.",
        ));
    }
    Ok(samples)
}

/// A voice note's samples in the stretches a recogniser is handed: none
/// longer than [`PIECE_MS`], each long one cut at the quietest
/// [`CUT_FRAME_MS`] in its last [`CUT_LOOK_MS`], so a pause is where the cut
/// falls rather than the middle of a word. A short note is one stretch.
fn pieces(samples: &[i16]) -> Vec<&[i16]> {
    let longest = crate::speech::pcm::sample_count(PIECE_MS);
    let look = crate::speech::pcm::sample_count(CUT_LOOK_MS).min(longest);
    let frame = crate::speech::pcm::sample_count(CUT_FRAME_MS).max(1);
    let mut out = Vec::new();
    let mut rest = samples;
    while rest.len() > longest {
        let start = longest - look;
        let loudness = |frame: &[i16]| -> u64 {
            frame.iter().map(|&s| (i64::from(s) * i64::from(s)) as u64).sum()
        };
        let quietest = rest[start..longest]
            .chunks(frame)
            .enumerate()
            .min_by_key(|(_, frame)| loudness(frame))
            .map_or(0, |(at, _)| at);
        let cut = (start + quietest * frame + frame / 2).clamp(1, longest);
        out.push(&rest[..cut]);
        rest = &rest[cut..];
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

/// Save what the owner sent into Files as it came, origin `Chat`, and answer
/// the new file's id. On the blocking pool: it writes the bytes to the files
/// folder and a record to the vault.
async fn keep_in_files(
    vault: &Arc<Vault>,
    bytes: Vec<u8>,
    filename: String,
) -> CommandResult<jatayu_core::FileId> {
    let vault = vault.clone();
    crate::service::blocking(move || {
        let name = file_name(&filename, &bytes);
        let options = jatayu_core::ImportOptions::new(jatayu_core::FileOrigin::Chat);
        Ok(vault.import_bytes(&bytes, &name, &options)?.id)
    })
    .await
}

/// What to call a file a chat sent: the name its sender's device gave it,
/// without any directories or control characters and at most 200 characters
/// -- or, when it came without one, a name made from what its bytes are.
fn file_name(given: &str, bytes: &[u8]) -> String {
    let base = given.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let clean: String =
        base.chars().take(200).map(|c| if c.is_control() { '_' } else { c }).collect();
    if !clean.is_empty() {
        return clean;
    }
    let mime = jatayu_core::media::sniff_mime(bytes);
    let stem = match mime.split('/').next().unwrap_or("") {
        "image" => "picture",
        "video" => "video",
        "audio" => "recording",
        _ => "file",
    };
    let extension = match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/heic" => "heic",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "video/mp4" => "mp4",
        "video/quicktime" => "mov",
        "video/webm" => "webm",
        "audio/mpeg" => "mp3",
        "audio/mp4" => "m4a",
        "audio/wav" => "wav",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        "application/pdf" => "pdf",
        _ => "bin",
    };
    format!("{stem}.{extension}")
}

/// Where a link stands, once what its connector last said is held up against
/// what the supervisor can see of its task.
///
/// The connector can only report what it knows from inside: it cannot say
/// that it panicked and is waiting to be restarted, or that it was never
/// started because the link is switched off. So the supervisor's view wins
/// wherever it knows something the connector could not:
///
/// - A link switched off is `Off`, whatever it last said about itself.
/// - A task backing off after a failure is `Failing`, with the error the
///   supervisor caught -- the connector never got to report it.
/// - An enabled link with no task at all is `Off`, with `idle` saying why.
/// - A task that has stopped on its own keeps the connector's last word if
///   that was `Off` or `NeedsSignIn` -- the two reasons a runner answers
///   `Done` -- and is `Off` otherwise, because "online" and "connecting" cannot
///   be true of something that is not running.
/// - A task starting or running with nothing to say for itself yet is
///   `Connecting`.
///
/// Pure, so each rule is a unit test rather than something to set up a
/// supervisor for.
pub(crate) fn resolve_status(
    reported: Option<ChatStatus>,
    enabled: bool,
    task: Option<&TaskState>,
    idle: &str,
    now: Timestamp,
) -> ChatStatus {
    // `reported` when it already says what the override would, so its
    // `since` is kept; a fresh status otherwise.
    let settle = |reported: Option<ChatStatus>, state: ChatState, detail: String| match reported {
        Some(r) if r.state == state && r.detail == detail => r,
        _ => ChatStatus { state, detail, since: now },
    };
    if !enabled {
        return settle(reported, ChatState::Off, "Switched off.".into());
    }
    match task {
        None => settle(reported, ChatState::Off, idle.to_string()),
        Some(TaskState::Backoff { last_error, .. }) => {
            settle(reported, ChatState::Failing, last_error.clone())
        }
        Some(TaskState::Stopped) => match reported {
            Some(r) if matches!(r.state, ChatState::Off | ChatState::NeedsSignIn) => r,
            other => settle(other, ChatState::Off, "Stopped.".into()),
        },
        Some(TaskState::Starting | TaskState::Running) => match reported {
            Some(r) if r.state != ChatState::Off => r,
            other => settle(other, ChatState::Connecting, "Starting.".into()),
        },
    }
}

/// Bring every link's task in line with the saved settings: start each
/// switched-on link, stop the rest, and keep the vault's key past the idle
/// timeout while any is on. Called on unlock, after a save or a removal,
/// and when the runner is installed.
///
/// Synchronous, because its callers are: `Service::unlocked` and
/// `Service::set_chat_runner` are plain functions. Starting a task is
/// synchronous anyway ([`crate::supervisor::Supervisor::ensure`] spawns it
/// and returns); stopping one is not, so the stops are spawned onto the
/// runtime and not waited for. A caller that must have the task gone before
/// it goes on -- one about to delete the link's files -- stops it itself
/// first, with [`restart_link`] or the supervisor directly.
///
/// A link whose task is already up is left alone rather than asked for
/// again: the supervisor treats a second `ensure` for a running key as "run
/// me once more when you finish", which for a task that has just been told to
/// stop is a pointless extra attempt.
pub fn reconcile(service: &Arc<Service>, vault: &Arc<Vault>) {
    // A backend that cannot hold the assistant cannot hold a link to it, and
    // that is not worth a warning on every unlock.
    if !vault.supports_agent() {
        return;
    }
    let settings = match vault.chat_settings() {
        Ok(settings) => settings,
        Err(e) => {
            tracing::warn!(error = %e, "could not read the chat links");
            return;
        }
    };
    // Before anything that needs a runner, and whether or not there is one:
    // the key must outlive the idle timer for as long as any link is on, so
    // the bot is not cut off from the vault in the middle of a conversation.
    vault.set_kept_for_chat(settings.any_enabled());

    let Some(runner) = service.chat_runner() else { return };
    let Ok(runtime) = tokio::runtime::Handle::try_current() else {
        // `ensure` spawns, and a spawn needs somewhere to go. Every real
        // caller is on the runtime; a bare thread asking is a bug worth a
        // line in the log rather than a panic in the middle of an unlock.
        tracing::warn!("chat links were not started: no async runtime is running here");
        return;
    };
    let supervisor = service.supervisor();

    let mut wanted: HashSet<String> = HashSet::new();
    for link in settings.links.iter().filter(|link| link.enabled) {
        let id = link.id;
        let key = task_key(id);
        wanted.insert(key.clone());
        let up = matches!(
            supervisor.state(&key),
            Some(TaskState::Starting | TaskState::Running | TaskState::Backoff { .. })
        );
        if up {
            continue;
        }
        let (service, vault, runner) = (service.clone(), vault.clone(), runner.clone());
        supervisor.ensure(key, move |stop| runner.run(service.clone(), vault.clone(), id, stop));
    }

    for (key, state) in supervisor.states() {
        if !key.starts_with("chat:") || wanted.contains(&key) || state == TaskState::Stopped {
            continue;
        }
        let supervisor = supervisor.clone();
        runtime.spawn(async move { supervisor.stop(&key).await });
    }
}

/// Stop `link`'s task and wait until it is gone, then [`reconcile`] -- so
/// a link whose settings just changed starts again from its new ones, and
/// one that was just switched off stays stopped.
///
/// What a save is: the running task holds the old settings (and, on Matrix,
/// the old account's open store), so the only way new ones take effect "at
/// once" is to end it and begin another.
pub async fn restart_link(service: &Arc<Service>, vault: &Arc<Vault>, link: ChatLinkId) {
    service.supervisor().stop(&task_key(link)).await;
    reconcile(service, vault);
}

/// Where a link keeps its own files -- for Matrix, the encrypted store of
/// its session, its encryption keys and its sync position.
///
/// Beside the vault's other local files for a backend that has some, so
/// that a vault copied to another machine takes its bot's identity along. A
/// Postgres vault has no directory worth writing to that would travel with it
/// (the same position mail's search index is in), so there the files live in
/// this device's config directory, under a name made from the vault's path so
/// two vaults on one machine never share a store.
pub fn state_dir(vault: &Vault, link: ChatLinkId) -> PathBuf {
    chat_root(vault).join(link.to_string())
}

fn chat_root(vault: &Vault) -> PathBuf {
    if vault.backend() == "postgres" {
        jatayu_vault::config_dir().join("chat").join(vault_dir_name(vault))
    } else {
        vault.store_root().join("chat")
    }
}

/// A stable, filesystem-safe name for `vault` -- the sixteen leading hex
/// digits of the BLAKE3 hash of its path.
///
/// Mail does the same job with the standard library's hasher, which is
/// fine for an index that can always be rebuilt. This is where a bot's
/// device keys live: losing the directory because a toolchain upgrade changed
/// the hash would mean signing the bot in again from scratch, so it uses a
/// hash whose output is fixed.
fn vault_dir_name(vault: &Vault) -> String {
    jatayu_core::fsutil::stable_path_name(vault.path())
}

/// The passphrase a link's local store is encrypted with: derived from the
/// vault's key, so it is never written down anywhere.
///
/// Distinct for every link, and different from every other key the vault
/// derives, by the label alone -- see [`Vault::derive_subkey`]. Hex because
/// the store takes a string. `Err(Locked)` when the vault has no key to
/// derive from, which is the right answer: a bot has no business opening its
/// store behind a locked vault.
pub fn store_passphrase(vault: &Vault, link: ChatLinkId) -> jatayu_core::Result<String> {
    let key = vault.derive_subkey(&store_key_label(link))?;
    Ok(jatayu_core::hex::encode(key.expose()))
}

/// The label a link's store key is derived under. An input to the cipher,
/// not a name: a different label is a different passphrase, and the link's
/// store -- its Matrix session and keys -- would no longer open.
fn store_key_label(link: ChatLinkId) -> String {
    format!("chat-store:{link}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_links_store_key_label_is_pinned() {
        // See `store_key_label`: this string is an input to the cipher.
        let link = ChatLinkId::parse("0190f0e0-0000-7000-8000-000000000001").unwrap();
        assert_eq!(store_key_label(link), "chat-store:0190f0e0-0000-7000-8000-000000000001");
    }

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).unwrap()
    }

    fn reported(state: ChatState, detail: &str, seconds: i64) -> Option<ChatStatus> {
        Some(ChatStatus { state, detail: detail.into(), since: at(seconds) })
    }

    fn backoff(error: &str) -> TaskState {
        TaskState::Backoff { until: at(500), last_error: error.into() }
    }

    #[test]
    fn a_link_switched_off_is_off_whatever_it_last_said() {
        let now = at(1_000);
        let s = resolve_status(
            reported(ChatState::Online, "Signed in.", 10),
            false,
            Some(&TaskState::Running),
            "Not running.",
            now,
        );
        assert_eq!(s.state, ChatState::Off);
        assert_eq!(s.since, now, "it just became off");
    }

    #[test]
    fn a_task_backing_off_is_failing_with_the_error_the_supervisor_caught() {
        let now = at(1_000);
        let s = resolve_status(
            reported(ChatState::Online, "Signed in.", 10),
            true,
            Some(&backoff("connection refused")),
            "Not running.",
            now,
        );
        assert_eq!(s.state, ChatState::Failing);
        assert_eq!(s.detail, "connection refused");
    }

    #[test]
    fn a_failure_already_known_keeps_its_since() {
        let s = resolve_status(
            reported(ChatState::Failing, "connection refused", 10),
            true,
            Some(&backoff("connection refused")),
            "Not running.",
            at(1_000),
        );
        assert_eq!(s.since, at(10), "asking again must not move the moment it began");
    }

    #[test]
    fn an_enabled_link_with_no_task_is_off_and_says_why() {
        let s = resolve_status(
            reported(ChatState::Online, "Signed in.", 10),
            true,
            None,
            "Chat is not running in this program.",
            at(1_000),
        );
        assert_eq!(s.state, ChatState::Off);
        assert_eq!(s.detail, "Chat is not running in this program.");
    }

    #[test]
    fn a_task_that_finished_keeps_a_reason_it_gave_and_drops_a_claim_it_cannot_keep() {
        let needs = reported(ChatState::NeedsSignIn, "The password was refused.", 10);
        let s = resolve_status(needs.clone(), true, Some(&TaskState::Stopped), "", at(1_000));
        assert_eq!(Some(s), needs, "needing a sign-in is why it stopped");

        let s = resolve_status(
            reported(ChatState::Online, "Signed in.", 10),
            true,
            Some(&TaskState::Stopped),
            "",
            at(1_000),
        );
        assert_eq!(s.state, ChatState::Off, "nothing stopped can be online");
    }

    #[test]
    fn a_running_task_is_what_the_connector_says_or_connecting_until_it_does() {
        let online = reported(ChatState::Online, "Signed in.", 10);
        let s = resolve_status(online.clone(), true, Some(&TaskState::Running), "", at(1_000));
        assert_eq!(Some(s), online);

        let s = resolve_status(None, true, Some(&TaskState::Starting), "", at(1_000));
        assert_eq!(s.state, ChatState::Connecting);
        let s = resolve_status(
            reported(ChatState::Off, "Switched off.", 10),
            true,
            Some(&TaskState::Running),
            "",
            at(1_000),
        );
        assert_eq!(s.state, ChatState::Connecting, "a stale `off` is not true of a running task");
    }

    #[test]
    fn an_untrusted_device_is_named_by_its_name_or_else_its_id() {
        let device = |name: Option<&str>| ChatUntrustedDevice {
            device_id: "KQZVMBXTHE".into(),
            display_name: name.map(str::to_owned),
            at: at(1_000),
        };
        assert_eq!(device(Some("  Element on iPhone ")).label(), "Element on iPhone");
        assert_eq!(device(Some("  ")).label(), "KQZVMBXTHE");
        assert_eq!(device(None).label(), "KQZVMBXTHE");
    }

    #[test]
    fn a_task_is_named_by_its_link() {
        let id = ChatLinkId::new();
        assert_eq!(task_key(id), format!("chat:{id}"));
    }

    #[test]
    fn a_file_from_a_chat_keeps_its_own_name_without_directories_or_control_characters() {
        assert_eq!(file_name("minutes.pdf", b"%PDF-1.7"), "minutes.pdf");
        assert_eq!(file_name("/storage/emulated/0/DCIM/IMG_1.jpg", b""), "IMG_1.jpg");
        assert_eq!(file_name("C:\\Users\\me\\notes.txt", b""), "notes.txt");
        assert_eq!(file_name("a\nb.txt", b""), "a_b.txt");
        assert_eq!(file_name(&"x".repeat(300), b"").chars().count(), 200);
    }

    #[test]
    fn a_file_from_a_chat_with_no_name_is_named_for_what_it_is() {
        assert_eq!(file_name("", b"\x89PNG\r\n\x1a\n...."), "picture.png");
        assert_eq!(file_name("  ", &[0xFF, 0xD8, 0xFF, 0xE0]), "picture.jpg");
        assert_eq!(file_name("", b"%PDF-1.7"), "file.pdf");
        assert_eq!(file_name("", b"OggS...."), "recording.ogg");
        assert_eq!(file_name("", b"nothing it knows"), "file.bin");
    }

    #[test]
    fn a_short_voice_note_is_heard_in_one_go() {
        let note = vec![1000i16; crate::speech::pcm::sample_count(8_000)];
        let heard = pieces(&note);
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].len(), note.len());
        assert!(pieces(&[]).is_empty(), "nothing is nothing to hear");
    }

    #[test]
    fn a_long_voice_note_is_cut_where_it_goes_quiet_and_nothing_is_lost() {
        let ms = crate::speech::pcm::sample_count;
        // Talking throughout, but for a pause two seconds before the first
        // stretch would have to end.
        let mut note = vec![8000i16; ms(60_000)];
        let pause = ms(PIECE_MS - 2_000)..ms(PIECE_MS - 1_800);
        for sample in &mut note[pause.clone()] {
            *sample = 0;
        }
        let heard = pieces(&note);
        assert!(heard.len() >= 3, "{} stretches", heard.len());
        assert!(heard.iter().all(|piece| piece.len() <= ms(PIECE_MS)), "none too long");
        assert_eq!(heard.iter().map(|piece| piece.len()).sum::<usize>(), note.len());
        assert!(
            pause.contains(&heard[0].len()),
            "the first cut falls in the pause: at {} of {:?}",
            heard[0].len(),
            pause
        );
    }
}
