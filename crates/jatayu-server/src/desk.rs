//! A paired desktop lending its desk over the wire.
//!
//! A desktop the person paired *as a desk* ([`jatayu_service::ctx::Caller::Desktop`])
//! keeps one WebSocket open on `/v1/desk` while it is connected. Over it, this
//! computer's assistant asks that desktop to do what only a desktop can --
//! open a page or a file, pause the music, type into the focused field, put a
//! question on the panel -- and the desktop says what it can do and whether
//! the person is at it. Here those requests are wrapped as the service's own
//! traits (`Desk`, `Typist`, `DeskAsker`, `Presence`) and attached to the
//! person's `Service` ([`jatayu_service::Service::attach_desk`]) for as long as
//! the socket is open.
//!
//! # The conversation
//!
//! JSON text frames, camelCase, tagged by `type`. The desktop speaks first
//! with [`DeskClient::Hello`] -- what its desk can do, whether it has a
//! typist and wants the assistant's questions, whether the person is at it --
//! and is answered with [`DeskServer::Accepted`]. After that this end sends
//! [`DeskServer::Request`]s (one desk or typist call each, answered by a
//! [`DeskClient::Reply`] with the same id), questions for its panel
//! ([`DeskServer::Confirm`], [`DeskServer::Ask`], answered by `Answered`,
//! `AskedAnswer` or `NotPut`) and a ring for a timer that ran out. The desktop
//! sends [`DeskClient::Update`] whenever what it said in its hello changed.
//!
//! # When the desktop goes away
//!
//! A desk is only as good as its socket, so everything waiting on one ends
//! when it does, each in the way that cannot do harm. A request resolves as an
//! error in words fit to tell the person. A question put on the panel resolves
//! as *not put* (`None`), never as a refusal: nobody said no, and the caller
//! goes on as it would with no desk, parking the call or asking elsewhere. A
//! timer that rings with the socket gone is raised as a notification instead
//! (`Notification::for_user`), so a timer set from a laptop that has since
//! closed is not lost.
//!
//! Only one socket per device is live: a second connect from the same device
//! closes the first, which is a desktop reconnecting after a network blip the
//! server has not yet noticed.

use crate::frames::{Frame, text};
use futures::future::BoxFuture;
use jatayu_core::id::FileId;
use jatayu_service::Service;
use jatayu_service::agent::proactive::{DeskNow, Presence};
use jatayu_service::agent::{ConfirmAnswer, Typist};
use jatayu_service::asking::{DeskAsk, DeskAsker, DeskQuestion};
use jatayu_service::desk::hub::DeskLink;
use jatayu_service::desk::{
    Abilities, Desk, DeskSetting, InstalledApp, MediaAction, NowPlaying, Timer, Volume,
    VolumeChange,
};
use jatayu_service::events::Notification;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::oneshot;

/// How long a connected desktop has to say hello before it is turned away.
const HELLO_WITHIN: Duration = Duration::from_secs(15);

/// What a request that is waiting when the socket closes resolves as.
const WENT_AWAY: &str = "Your computer went away.";

/// What a request nobody answered in time resolves as.
const TOO_SLOW: &str = "Your computer didn't answer in time.";

/// What an answer this end could not read resolves as.
const UNREADABLE: &str = "Your computer answered something unexpected.";

/// How long each call waits for its reply: opening, launching and copying may
/// start an application; media, volume and the settings are a message on the
/// session bus; typing and reading the selection are keystrokes and must not
/// leave a spoken turn hanging.
const OPENING: Duration = Duration::from_secs(15);
const QUICK: Duration = Duration::from_secs(10);
const TYPING: Duration = Duration::from_secs(8);
const SELECTION: Duration = Duration::from_secs(5);

// ---- the wire ------------------------------------------------------------

/// What the desktop says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DeskClient {
    /// First, and once: everything this end needs to answer the traits'
    /// synchronous questions without asking.
    Hello {
        #[serde(default)]
        protocol: u32,
        #[serde(default)]
        abilities: Abilities,
        /// A typist exists (the talk key is available): it is asked at the
        /// moment of typing, and says so if there is none then.
        #[serde(default)]
        typist: bool,
        /// The person wants the assistant's questions on this desktop's panel
        /// ([`DeskAsker::wanted`]).
        #[serde(default)]
        asks_wanted: bool,
        /// The application with focus ([`Typist::focused_app`]).
        #[serde(default)]
        focused_app: Option<String>,
        /// Whether the person is at this desktop. `None`: it does not say,
        /// and the assistant has no sense of it from here.
        #[serde(default)]
        presence: Option<DeskNow>,
    },
    /// Whatever of the hello changed. A field left out is unchanged.
    Update {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        abilities: Option<Abilities>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asks_wanted: Option<bool>,
        /// `Some(None)`: no application has focus now.
        #[serde(
            default,
            deserialize_with = "double_option",
            skip_serializing_if = "Option::is_none"
        )]
        focused_app: Option<Option<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        presence: Option<DeskNow>,
    },
    /// The answer to one [`DeskServer::Request`].
    Reply { id: u64, result: DeskResult },
    /// The person answered a [`DeskServer::Confirm`].
    Answered { id: String, answer: ConfirmWire },
    /// The person answered a [`DeskServer::Ask`]; `None` dismissed it.
    AskedAnswer {
        id: String,
        #[serde(default)]
        answer: Option<String>,
    },
    /// A question this desktop chose not to put -- its panel is off, its
    /// vault locked -- which is *not put* to the caller, not a refusal.
    NotPut { id: String },
}

/// What a request came to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DeskResult {
    /// It worked. `value` is what the call answers with, `null` for the ones
    /// that answer nothing.
    Ok {
        #[serde(default)]
        value: Value,
    },
    /// It did not, in words fit to tell the person.
    Err { message: String },
}

/// What the person answered a card, as it crosses the wire:
/// [`ConfirmAnswer`] without depending on how it is spelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConfirmWire {
    Yes,
    No,
    Later,
    /// Yes, and always for this website.
    Always,
}

impl From<ConfirmAnswer> for ConfirmWire {
    fn from(answer: ConfirmAnswer) -> Self {
        match answer {
            ConfirmAnswer::Confirm => ConfirmWire::Yes,
            ConfirmAnswer::Decline => ConfirmWire::No,
            ConfirmAnswer::Later => ConfirmWire::Later,
            ConfirmAnswer::TrustSite => ConfirmWire::Always,
        }
    }
}

impl From<ConfirmWire> for ConfirmAnswer {
    fn from(answer: ConfirmWire) -> Self {
        match answer {
            ConfirmWire::Yes => ConfirmAnswer::Confirm,
            ConfirmWire::No => ConfirmAnswer::Decline,
            ConfirmWire::Later => ConfirmAnswer::Later,
            ConfirmWire::Always => ConfirmAnswer::TrustSite,
        }
    }
}

/// What this end says.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DeskServer {
    /// The hello was taken: this desktop's desk is now the assistant's.
    Accepted { device_id: String },
    /// It was not. The socket closes after this.
    Rejected { code: String, message: String },
    /// One desk or typist call; answer with a [`DeskClient::Reply`] of the
    /// same id.
    Request { id: u64, call: DeskCall },
    /// A question for the panel.
    Confirm { question: DeskQuestion },
    /// A question in words for the panel.
    Ask { ask: DeskAsk },
    /// A question put earlier is settled or no longer wanted: take it down.
    Withdraw { id: String },
    /// A timer ran out. Nothing waits for an answer.
    Ring { timer: Timer },
    /// This end is done with the socket.
    Close,
}

/// One call on the desktop's [`Desk`] or [`Typist`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DeskCall {
    /// Answers `null`.
    OpenUrl { url: String },
    /// Answers `null`. The desktop fetches the bytes itself, from the
    /// computer holding the vault, and opens a temporary copy.
    OpenFile { id: FileId },
    /// Answers `null`.
    ShowSection { section: String },
    /// Answers `InstalledApp[]`.
    Apps,
    /// Answers `null`.
    Launch { id: String },
    /// Answers `NowPlaying | null`.
    Media { action: MediaAction },
    /// Answers `Volume`.
    Volume { change: VolumeChange },
    /// Answers `bool`: whether the setting is on afterwards.
    Setting {
        setting: DeskSetting,
        #[serde(default)]
        on: Option<bool>,
    },
    /// Answers `null`.
    LockScreen,
    /// Answers `null`.
    Copy { text: String },
    /// Answers `null`.
    TypeText { text: String },
    /// Answers `string`.
    SelectedText,
}

/// A field that may be absent (unchanged), present and `null` (now nothing),
/// or present with a value -- which a bare `Option<Option<T>>` cannot tell
/// apart, since `null` and absent both read as the outer `None`.
fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

// ---- one connected desktop -----------------------------------------------

/// What a socket is waiting on and what the desktop last said about itself,
/// under one lock so that "the socket is gone" and "this was registered" can
/// never disagree.
#[derive(Default)]
struct Inner {
    /// The socket has ended: nothing new is registered and everything that
    /// was has been dropped, which is how each waiter finds out.
    gone: bool,
    requests: HashMap<u64, oneshot::Sender<DeskResult>>,
    confirms: HashMap<String, oneshot::Sender<Option<ConfirmAnswer>>>,
    asks: HashMap<String, oneshot::Sender<Option<Option<String>>>>,
    abilities: Abilities,
    asks_wanted: bool,
    focused_app: Option<String>,
    presence: DeskNow,
}

/// The socket to one desktop, shared by the four traits wrapping it.
struct Link {
    out: UnboundedSender<Frame>,
    next_id: AtomicU64,
    inner: Mutex<Inner>,
    /// For a ring that cannot be delivered. Weak, because the service holds
    /// this link and a strong one back would keep both alive for ever.
    service: Weak<Service>,
}

impl Link {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Say something. `false` if it cannot be heard: the socket has ended.
    fn send(&self, message: &DeskServer) -> bool {
        !self.lock().gone && self.out.send(text(message)).is_ok()
    }

    /// The socket ended: drop every waiter, so each finds out.
    fn close(&self) {
        let mut inner = self.lock();
        inner.gone = true;
        inner.requests.clear();
        inner.confirms.clear();
        inner.asks.clear();
    }

    /// One call, and its answer's value. Errors are in words fit to tell the
    /// person -- the desktop's own, or that it went away or was too slow.
    async fn request(&self, call: DeskCall, within: Duration) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut inner = self.lock();
            if inner.gone {
                return Err(WENT_AWAY.into());
            }
            inner.requests.insert(id, tx);
        }
        if self.out.send(text(&DeskServer::Request { id, call })).is_err() {
            self.lock().requests.remove(&id);
            return Err(WENT_AWAY.into());
        }
        match tokio::time::timeout(within, rx).await {
            Ok(Ok(DeskResult::Ok { value })) => Ok(value),
            Ok(Ok(DeskResult::Err { message })) => Err(message),
            Ok(Err(_)) => Err(WENT_AWAY.into()),
            Err(_) => {
                self.lock().requests.remove(&id);
                Err(TOO_SLOW.into())
            }
        }
    }

    /// Something the desktop said after its hello.
    fn heard(&self, message: DeskClient) {
        let mut inner = self.lock();
        match message {
            // A second hello says nothing new.
            DeskClient::Hello { .. } => {}
            DeskClient::Update { abilities, asks_wanted, focused_app, presence } => {
                if let Some(abilities) = abilities {
                    inner.abilities = abilities;
                }
                if let Some(wanted) = asks_wanted {
                    inner.asks_wanted = wanted;
                }
                if let Some(app) = focused_app {
                    inner.focused_app = app;
                }
                if let Some(presence) = presence {
                    inner.presence = presence;
                }
            }
            DeskClient::Reply { id, result } => {
                // A reply to a request that timed out has nobody to tell.
                if let Some(waiting) = inner.requests.remove(&id) {
                    let _ = waiting.send(result);
                }
            }
            DeskClient::Answered { id, answer } => {
                if let Some(waiting) = inner.confirms.remove(&id) {
                    let _ = waiting.send(Some(answer.into()));
                }
            }
            DeskClient::AskedAnswer { id, answer } => {
                if let Some(waiting) = inner.asks.remove(&id) {
                    let _ = waiting.send(Some(answer));
                }
            }
            DeskClient::NotPut { id } => {
                if let Some(waiting) = inner.confirms.remove(&id) {
                    let _ = waiting.send(None);
                }
                if let Some(waiting) = inner.asks.remove(&id) {
                    let _ = waiting.send(None);
                }
            }
        }
    }
}

/// A question on the desktop's panel, taken down again if whoever asked stops
/// waiting -- its turn cancelled, its run timed out -- before it was settled.
struct Placed {
    link: Arc<Link>,
    id: String,
    live: bool,
}

impl Drop for Placed {
    fn drop(&mut self) {
        if !self.live {
            return;
        }
        {
            let mut inner = self.link.lock();
            inner.confirms.remove(&self.id);
            inner.asks.remove(&self.id);
        }
        self.link.send(&DeskServer::Withdraw { id: self.id.clone() });
    }
}

/// The desktop's [`Desk`], at the other end of the socket.
struct RemoteDesk(Arc<Link>);

impl RemoteDesk {
    /// A call whose answer is nothing but whether it worked.
    fn done(&self, call: DeskCall, within: Duration) -> BoxFuture<'static, Result<(), String>> {
        let link = self.0.clone();
        Box::pin(async move { link.request(call, within).await.map(|_| ()) })
    }

    /// A call whose answer is a value of type `T`.
    fn value<T: serde::de::DeserializeOwned + Send + 'static>(
        &self,
        call: DeskCall,
        within: Duration,
    ) -> BoxFuture<'static, Result<T, String>> {
        let link = self.0.clone();
        Box::pin(async move {
            let value = link.request(call, within).await?;
            serde_json::from_value(value).map_err(|_| UNREADABLE.to_string())
        })
    }
}

impl Desk for RemoteDesk {
    fn abilities(&self) -> Abilities {
        self.0.lock().abilities.clone()
    }

    fn open_url(&self, url: String) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::OpenUrl { url }, OPENING)
    }

    fn open_file(&self, id: FileId) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::OpenFile { id }, OPENING)
    }

    fn show_section(&self, section: String) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::ShowSection { section }, OPENING)
    }

    fn apps(&self) -> BoxFuture<'static, Result<Vec<InstalledApp>, String>> {
        self.value(DeskCall::Apps, QUICK)
    }

    fn launch(&self, id: String) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::Launch { id }, OPENING)
    }

    fn media(&self, action: MediaAction) -> BoxFuture<'static, Result<Option<NowPlaying>, String>> {
        self.value(DeskCall::Media { action }, QUICK)
    }

    fn volume(&self, change: VolumeChange) -> BoxFuture<'static, Result<Volume, String>> {
        self.value(DeskCall::Volume { change }, QUICK)
    }

    fn setting(
        &self,
        setting: DeskSetting,
        on: Option<bool>,
    ) -> BoxFuture<'static, Result<bool, String>> {
        self.value(DeskCall::Setting { setting, on }, QUICK)
    }

    fn lock_screen(&self) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::LockScreen, QUICK)
    }

    fn copy(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
        self.done(DeskCall::Copy { text }, OPENING)
    }

    fn ring(&self, timer: Timer) {
        if self.0.send(&DeskServer::Ring { timer: timer.clone() }) {
            return;
        }
        // Nobody to ring it at: say so where the person will see it, as a
        // notification that reaches them, rather than lose the timer.
        let title = match timer.label.as_deref().filter(|label| !label.is_empty()) {
            Some(label) => format!("Timer: {label}"),
            None => "Your timer is up".to_string(),
        };
        if let Some(service) = self.0.service.upgrade() {
            service.events().notify(Notification::warning(title).for_user());
        }
    }
}

/// The desktop's [`Typist`]: its talk key's, asked at the moment of typing.
struct RemoteTypist(Arc<Link>);

impl Typist for RemoteTypist {
    fn type_text(&self, text: String) -> BoxFuture<'static, Result<(), String>> {
        let link = self.0.clone();
        Box::pin(async move { link.request(DeskCall::TypeText { text }, TYPING).await.map(|_| ()) })
    }

    fn selected_text(&self) -> BoxFuture<'static, Result<String, String>> {
        let link = self.0.clone();
        Box::pin(async move {
            let value = link.request(DeskCall::SelectedText, SELECTION).await?;
            serde_json::from_value(value).map_err(|_| UNREADABLE.to_string())
        })
    }

    fn focused_app(&self) -> Option<String> {
        self.0.lock().focused_app.clone()
    }
}

/// The desktop's panel, as a [`DeskAsker`].
struct RemoteDeskAsker(Arc<Link>);

impl DeskAsker for RemoteDeskAsker {
    fn confirm(&self, question: DeskQuestion) -> BoxFuture<'static, Option<ConfirmAnswer>> {
        let link = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            {
                let mut inner = link.lock();
                if inner.gone {
                    return None;
                }
                inner.confirms.insert(question.id.clone(), tx);
            }
            let mut placed = Placed { link: link.clone(), id: question.id.clone(), live: true };
            if !link.send(&DeskServer::Confirm { question }) {
                // Never put: `placed` takes the entry back out.
                return None;
            }
            // A dropped sender is the socket going: not put. An explicit
            // `None` is the desktop declining to put it.
            let answer = rx.await.ok().flatten();
            placed.live = false;
            answer
        })
    }

    fn ask(&self, ask: DeskAsk) -> BoxFuture<'static, Option<Option<String>>> {
        let link = self.0.clone();
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            {
                let mut inner = link.lock();
                if inner.gone {
                    return None;
                }
                inner.asks.insert(ask.id.clone(), tx);
            }
            let mut placed = Placed { link: link.clone(), id: ask.id.clone(), live: true };
            if !link.send(&DeskServer::Ask { ask }) {
                return None;
            }
            let answer = rx.await.ok().flatten();
            placed.live = false;
            answer
        })
    }

    /// Take the card down, and settle what was waiting on it the way a
    /// withdrawn question is settled: declined, or dismissed.
    fn withdraw(&self, id: &str) {
        {
            let mut inner = self.0.lock();
            if let Some(waiting) = inner.confirms.remove(id) {
                let _ = waiting.send(Some(ConfirmAnswer::Decline));
            }
            if let Some(waiting) = inner.asks.remove(id) {
                let _ = waiting.send(Some(None));
            }
        }
        self.0.send(&DeskServer::Withdraw { id: id.to_string() });
    }

    fn wanted(&self) -> bool {
        self.0.lock().asks_wanted
    }
}

/// Whether the person is at the desktop, as it last said. Locked, which is
/// to say nobody there, once the socket is gone.
struct RemotePresence(Arc<Link>);

impl Presence for RemotePresence {
    fn desk(&self) -> DeskNow {
        let inner = self.0.lock();
        if inner.gone {
            return DeskNow { locked: true, ..DeskNow::default() };
        }
        inner.presence.clone()
    }
}

// ---- serving ---------------------------------------------------------------

/// The sockets open now, by service and device, so that a desktop that
/// reconnects closes the one it left behind. The number says which socket is
/// whose, so that a closing socket removes only its own entry.
type Live = Mutex<HashMap<(usize, String), (u64, UnboundedSender<Frame>)>>;

fn live() -> &'static Live {
    static LIVE: OnceLock<Live> = OnceLock::new();
    LIVE.get_or_init(Default::default)
}

/// Lend the desk of paired desktop `device_id` to `service` for as long as
/// this socket is open. Called by the route after authentication.
pub async fn serve(
    service: Arc<Service>,
    device_id: String,
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) {
    let refuse = |code: &str, message: &str| {
        let _ = out.send(text(&DeskServer::Rejected {
            code: code.to_string(),
            message: message.to_string(),
        }));
        let _ = out.send(Frame::Close);
    };

    let first = match tokio::time::timeout(HELLO_WITHIN, frames.recv()).await {
        Ok(Some(Frame::Text(raw))) => serde_json::from_str::<DeskClient>(&raw).ok(),
        _ => None,
    };
    let Some(DeskClient::Hello { abilities, typist, asks_wanted, focused_app, presence, .. }) =
        first
    else {
        return refuse("invalid", "the first thing a desk says is hello");
    };

    let link = Arc::new(Link {
        out: out.clone(),
        next_id: AtomicU64::new(1),
        inner: Mutex::new(Inner {
            abilities,
            asks_wanted,
            focused_app,
            presence: presence.clone().unwrap_or_default(),
            ..Inner::default()
        }),
        service: Arc::downgrade(&service),
    });

    // One socket per device: the one before this is a desktop that
    // reconnected, and is closed.
    static SOCKETS: AtomicU64 = AtomicU64::new(1);
    let mine = SOCKETS.fetch_add(1, Ordering::Relaxed);
    let key = (Arc::as_ptr(&service) as usize, device_id.clone());
    let before =
        live().lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone(), (mine, out.clone()));
    if let Some((_, old)) = before {
        let _ = old.send(Frame::Close);
    }

    let attachment = service.attach_desk(
        device_id.clone(),
        DeskLink {
            desk: Arc::new(RemoteDesk(link.clone())),
            typist: typist.then(|| Arc::new(RemoteTypist(link.clone())) as Arc<dyn Typist>),
            asker: Some(Arc::new(RemoteDeskAsker(link.clone()))),
            presence: presence.map(|_| Arc::new(RemotePresence(link.clone())) as Arc<dyn Presence>),
        },
    );
    let _ = out.send(text(&DeskServer::Accepted { device_id: device_id.clone() }));

    while let Some(frame) = frames.recv().await {
        match frame {
            Frame::Text(raw) => match serde_json::from_str::<DeskClient>(&raw) {
                Ok(message) => link.heard(message),
                Err(e) => tracing::debug!(error = %e, "a desk message did not parse"),
            },
            Frame::Binary(_) => {}
            Frame::Close => break,
        }
    }

    // Everything waiting on this desktop ends now, before the desk is taken
    // away, so none of it is left holding a socket that is not there.
    link.close();
    drop(attachment);
    let _ = out.send(Frame::Close);
    let mut open = live().lock().unwrap_or_else(|e| e.into_inner());
    if open.get(&key).is_some_and(|(number, _)| *number == mine) {
        open.remove(&key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_service::ctx::Caller;
    use serde_json::json;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn what_the_desktop_says_is_camel_case_and_tagged() {
        let hello = DeskClient::Hello {
            protocol: 7,
            abilities: Abilities { media: true, ..Abilities::default() },
            typist: true,
            asks_wanted: true,
            focused_app: Some("Slack".into()),
            presence: Some(DeskNow { idle_seconds: Some(3), ..DeskNow::default() }),
        };
        let wire = serde_json::to_value(&hello).unwrap();
        assert_eq!(wire["type"], "hello");
        assert_eq!(wire["asksWanted"], true);
        assert_eq!(wire["focusedApp"], "Slack");
        assert_eq!(wire["presence"]["idleSeconds"], 3);
        assert_eq!(serde_json::from_value::<DeskClient>(wire).unwrap(), hello);

        // A hello that says almost nothing is still a hello.
        let bare: DeskClient = serde_json::from_value(json!({"type": "hello"})).unwrap();
        assert!(matches!(
            bare,
            DeskClient::Hello { typist: false, asks_wanted: false, presence: None, .. }
        ));
    }

    #[test]
    fn an_update_tells_no_focus_from_no_news() {
        let nothing: DeskClient = serde_json::from_value(json!({"type": "update"})).unwrap();
        assert_eq!(
            nothing,
            DeskClient::Update {
                abilities: None,
                asks_wanted: None,
                focused_app: None,
                presence: None
            }
        );
        let cleared: DeskClient =
            serde_json::from_value(json!({"type": "update", "focusedApp": null})).unwrap();
        assert!(matches!(cleared, DeskClient::Update { focused_app: Some(None), .. }));
        let named: DeskClient =
            serde_json::from_value(json!({"type": "update", "focusedApp": "Firefox"})).unwrap();
        assert!(
            matches!(named, DeskClient::Update { focused_app: Some(Some(ref a)), .. } if a == "Firefox")
        );
        // And what is written reads back as what it was.
        for message in [cleared, named, nothing] {
            let wire = serde_json::to_string(&message).unwrap();
            assert_eq!(serde_json::from_str::<DeskClient>(&wire).unwrap(), message, "{wire}");
        }
    }

    #[test]
    fn replies_and_answers_round_trip() {
        for message in [
            DeskClient::Reply { id: 4, result: DeskResult::Ok { value: json!({"percent": 40}) } },
            DeskClient::Reply { id: 5, result: DeskResult::Err { message: "No.".into() } },
            DeskClient::Answered { id: "q".into(), answer: ConfirmWire::Always },
            DeskClient::AskedAnswer { id: "a".into(), answer: Some("blue".into()) },
            DeskClient::AskedAnswer { id: "a".into(), answer: None },
            DeskClient::NotPut { id: "q".into() },
        ] {
            let wire = serde_json::to_string(&message).unwrap();
            assert_eq!(serde_json::from_str::<DeskClient>(&wire).unwrap(), message, "{wire}");
        }
        let ok: DeskClient =
            serde_json::from_value(json!({"type": "reply", "id": 1, "result": {"type": "ok"}}))
                .unwrap();
        assert_eq!(ok, DeskClient::Reply { id: 1, result: DeskResult::Ok { value: Value::Null } });
        let answered =
            serde_json::to_value(DeskClient::Answered { id: "q".into(), answer: ConfirmWire::Yes })
                .unwrap();
        assert_eq!(answered, json!({"type": "answered", "id": "q", "answer": "yes"}));
    }

    #[test]
    fn what_the_server_says_round_trips() {
        let calls = vec![
            DeskCall::OpenUrl { url: "https://example.com".into() },
            DeskCall::OpenFile { id: FileId::new() },
            DeskCall::ShowSection { section: "todo".into() },
            DeskCall::Apps,
            DeskCall::Launch { id: "org.gnome.Nautilus.desktop".into() },
            DeskCall::Media { action: MediaAction::Toggle },
            DeskCall::Volume { change: VolumeChange::Up(Some(5)) },
            DeskCall::Volume { change: VolumeChange::Mute },
            DeskCall::Setting { setting: DeskSetting::DarkMode, on: Some(true) },
            DeskCall::Setting { setting: DeskSetting::NightLight, on: None },
            DeskCall::LockScreen,
            DeskCall::Copy { text: "hi".into() },
            DeskCall::TypeText { text: "hello".into() },
            DeskCall::SelectedText,
        ];
        let mut messages: Vec<DeskServer> = calls
            .into_iter()
            .enumerate()
            .map(|(id, call)| DeskServer::Request { id: id as u64, call })
            .collect();
        messages.extend([
            DeskServer::Accepted { device_id: "d".into() },
            DeskServer::Rejected { code: "invalid".into(), message: "no".into() },
            DeskServer::Confirm {
                question: DeskQuestion {
                    id: "q".into(),
                    from: "Research".into(),
                    kind: "outward".into(),
                    subject: "send a mail".into(),
                    can_park: true,
                    site: None,
                },
            },
            DeskServer::Ask {
                ask: DeskAsk {
                    id: "a".into(),
                    from: "Routine".into(),
                    question: "Which one?".into(),
                    choices: vec!["A".into(), "B".into()],
                    conversation: Some("thread-1".into()),
                    ends: true,
                },
            },
            DeskServer::Withdraw { id: "q".into() },
            DeskServer::Ring {
                timer: Timer {
                    id: 1,
                    label: Some("pasta".into()),
                    set: jiff::Timestamp::UNIX_EPOCH,
                    ends: jiff::Timestamp::UNIX_EPOCH,
                    zone: "UTC".into(),
                },
            },
            DeskServer::Close,
        ]);
        for message in messages {
            let wire = serde_json::to_string(&message).unwrap();
            assert_eq!(serde_json::from_str::<DeskServer>(&wire).unwrap(), message, "{wire}");
        }
        let request = serde_json::to_value(DeskServer::Request {
            id: 3,
            call: DeskCall::Volume { change: VolumeChange::Set(30) },
        })
        .unwrap();
        assert_eq!(request["type"], "request");
        assert_eq!(request["call"]["type"], "volume");
        assert_eq!(request["call"]["change"], json!({"action": "set", "percent": 30}));
    }

    #[test]
    fn every_answer_a_card_can_get_survives_the_wire() {
        for answer in [
            ConfirmAnswer::Confirm,
            ConfirmAnswer::Decline,
            ConfirmAnswer::Later,
            ConfirmAnswer::TrustSite,
        ] {
            assert_eq!(ConfirmAnswer::from(ConfirmWire::from(answer)), answer);
        }
    }

    /// A desk on the far end of two channels, and what it is told.
    struct Far {
        /// What the desktop sends the server.
        up: UnboundedSender<Frame>,
        /// What the server sends the desktop.
        down: UnboundedReceiver<Frame>,
    }

    impl Far {
        fn say(&self, message: &DeskClient) {
            self.up.send(text(message)).unwrap();
        }

        async fn hear(&mut self) -> DeskServer {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.down.recv())
                .await
                .expect("the server said nothing")
                .expect("the server hung up");
            let Frame::Text(raw) = frame else { panic!("{frame:?}") };
            serde_json::from_str(&raw).unwrap()
        }
    }

    async fn connected(service: &Arc<Service>, device: &str) -> (Far, tokio::task::JoinHandle<()>) {
        let (up, frames) = unbounded_channel();
        let (out, down) = unbounded_channel();
        let handle = tokio::spawn(serve(service.clone(), device.into(), frames, out));
        let mut far = Far { up, down };
        far.say(&DeskClient::Hello {
            protocol: 0,
            abilities: Abilities { volume: true, media: true, ..Abilities::default() },
            typist: true,
            asks_wanted: true,
            focused_app: Some("Slack".into()),
            presence: Some(DeskNow { window_focused: true, ..DeskNow::default() }),
        });
        assert!(
            matches!(far.hear().await, DeskServer::Accepted { device_id } if device_id == device)
        );
        (far, handle)
    }

    #[tokio::test]
    async fn a_connected_desk_is_that_devices_and_answers_its_calls() {
        let service = Arc::new(Service::new());
        let (mut far, handle) = connected(&service, "laptop").await;

        let desk = service.desk_for(&Caller::Desktop("laptop".into())).expect("attached");
        assert!(service.desk_for(&Caller::Desktop("other".into())).is_none());
        assert!(desk.abilities().volume);
        assert!(service.typist_for(&Caller::Desktop("laptop".into())).is_some());
        assert_eq!(
            service.typist_for(&Caller::Desktop("laptop".into())).unwrap().focused_app().as_deref(),
            Some("Slack")
        );

        let asked = tokio::spawn(desk.volume(VolumeChange::Status));
        let DeskServer::Request { id, call } = far.hear().await else { panic!("a request") };
        assert_eq!(call, DeskCall::Volume { change: VolumeChange::Status });
        far.say(&DeskClient::Reply {
            id,
            result: DeskResult::Ok { value: json!({"percent": 35, "muted": false}) },
        });
        assert_eq!(asked.await.unwrap().unwrap(), Volume { percent: 35, muted: false });

        // The desktop's own words for why not reach the caller as they are.
        let refused = tokio::spawn(desk.open_url("https://example.com".into()));
        let DeskServer::Request { id, .. } = far.hear().await else { panic!("a request") };
        far.say(&DeskClient::Reply {
            id,
            result: DeskResult::Err { message: "No browser.".into() },
        });
        assert_eq!(refused.await.unwrap().unwrap_err(), "No browser.");

        // An update moves what the traits answer without asking.
        far.say(&DeskClient::Update {
            abilities: None,
            asks_wanted: None,
            focused_app: Some(Some("Firefox".into())),
            presence: None,
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while service
                .typist_for(&Caller::Desktop("laptop".into()))
                .unwrap()
                .focused_app()
                .as_deref()
                != Some("Firefox")
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the update was never applied");

        drop(far);
        handle.await.unwrap();
        assert!(service.desk_for(&Caller::Desktop("laptop".into())).is_none());
    }

    #[tokio::test]
    async fn a_socket_that_drops_resolves_what_waited_on_it_and_never_as_a_refusal() {
        let service = Arc::new(Service::new());
        let (mut far, handle) = connected(&service, "laptop").await;
        let desk = service.desk_for(&Caller::Desktop("laptop".into())).unwrap();
        let asker = service.desk_asker_any().expect("an asker that wants questions");

        let call = tokio::spawn(desk.media(MediaAction::Status));
        let confirm = tokio::spawn(asker.confirm(DeskQuestion {
            id: "q1".into(),
            from: "Research".into(),
            kind: "outward".into(),
            subject: "send".into(),
            can_park: false,
            site: None,
        }));
        let ask = tokio::spawn(asker.ask(DeskAsk {
            id: "a1".into(),
            from: "Routine".into(),
            question: "Which?".into(),
            choices: vec![],
            conversation: None,
            ends: false,
        }));
        // All three reached the desktop before it went.
        for _ in 0..3 {
            far.hear().await;
        }
        drop(far);
        handle.await.unwrap();

        assert_eq!(call.await.unwrap().unwrap_err(), WENT_AWAY);
        assert_eq!(confirm.await.unwrap(), None, "not put is not declined");
        assert_eq!(ask.await.unwrap(), None);
        // And a request made now fails at once rather than waiting.
        assert_eq!(desk.lock_screen().await.unwrap_err(), WENT_AWAY);
    }

    #[tokio::test]
    async fn a_card_is_answered_declined_when_withdrawn_and_not_put_when_refused() {
        let service = Arc::new(Service::new());
        let (mut far, _handle) = connected(&service, "laptop").await;
        let asker = service.desk_asker_any().unwrap();
        let question = |id: &str| DeskQuestion {
            id: id.into(),
            from: "Research".into(),
            kind: "outward".into(),
            subject: "send".into(),
            can_park: false,
            site: None,
        };

        let answered = tokio::spawn(asker.confirm(question("one")));
        assert!(matches!(far.hear().await, DeskServer::Confirm { .. }));
        far.say(&DeskClient::Answered { id: "one".into(), answer: ConfirmWire::Later });
        assert_eq!(answered.await.unwrap(), Some(ConfirmAnswer::Later));

        let refused = tokio::spawn(asker.confirm(question("two")));
        assert!(matches!(far.hear().await, DeskServer::Confirm { .. }));
        far.say(&DeskClient::NotPut { id: "two".into() });
        assert_eq!(refused.await.unwrap(), None);

        let withdrawn = tokio::spawn(asker.confirm(question("three")));
        assert!(matches!(far.hear().await, DeskServer::Confirm { .. }));
        asker.withdraw("three");
        assert_eq!(withdrawn.await.unwrap(), Some(ConfirmAnswer::Decline));
        assert!(matches!(far.hear().await, DeskServer::Withdraw { id } if id == "three"));

        // A question whose asker gave up is taken down from the panel.
        let abandoned = tokio::spawn(asker.confirm(question("four")));
        assert!(matches!(far.hear().await, DeskServer::Confirm { .. }));
        abandoned.abort();
        assert!(matches!(far.hear().await, DeskServer::Withdraw { id } if id == "four"));
    }

    #[tokio::test]
    async fn a_second_socket_from_the_same_device_replaces_the_first() {
        let service = Arc::new(Service::new());
        let (mut first, first_done) = connected(&service, "laptop").await;
        let (_second, _second_done) = connected(&service, "laptop").await;
        // The first is told to go, and its going leaves the second's desk.
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    match first.down.recv().await {
                        Some(Frame::Close) | None => break true,
                        Some(_) => {}
                    }
                }
            })
            .await,
            Ok(true)
        );
        drop(first);
        first_done.await.unwrap();
        assert!(service.desk_for(&Caller::Desktop("laptop".into())).is_some());
    }

    #[tokio::test]
    async fn something_other_than_hello_first_is_turned_away() {
        let service = Arc::new(Service::new());
        let (up, frames) = unbounded_channel();
        let (out, mut down) = unbounded_channel();
        up.send(text(&DeskClient::NotPut { id: "x".into() })).unwrap();
        serve(service.clone(), "laptop".into(), frames, out).await;
        let Some(Frame::Text(raw)) = down.recv().await else { panic!("a refusal") };
        assert!(matches!(
            serde_json::from_str::<DeskServer>(&raw).unwrap(),
            DeskServer::Rejected { .. }
        ));
        assert!(service.desk_for(&Caller::Desktop("laptop".into())).is_none());
    }

    #[tokio::test]
    async fn a_timer_rings_at_the_desktop_and_without_one_becomes_a_notification() {
        use jatayu_service::events::{EventSink, Reach};

        struct Hear(Mutex<Vec<Notification>>);
        impl EventSink for Hear {
            fn notify(&self, notification: Notification) {
                self.0.lock().unwrap().push(notification);
            }
        }
        let timer = |label: Option<&str>| Timer {
            id: 1,
            label: label.map(str::to_string),
            set: jiff::Timestamp::UNIX_EPOCH,
            ends: jiff::Timestamp::UNIX_EPOCH,
            zone: "UTC".into(),
        };
        let service = Arc::new(Service::new());
        let heard = Arc::new(Hear(Mutex::new(Vec::new())));
        service.set_events(heard.clone());
        let (mut far, handle) = connected(&service, "laptop").await;
        let desk = service.desk_for(&Caller::Desktop("laptop".into())).unwrap();

        // With the socket up, it rings there and nowhere else.
        desk.ring(timer(Some("pasta")));
        assert!(matches!(far.hear().await, DeskServer::Ring { timer } if timer.id == 1));
        assert!(heard.0.lock().unwrap().is_empty());

        // With it gone, the person is told where they will see it.
        drop(far);
        handle.await.unwrap();
        desk.ring(timer(Some("pasta")));
        let notes = heard.0.lock().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].title, "Timer: pasta");
        assert!(matches!(notes[0].reach, Reach::User));
    }
}
