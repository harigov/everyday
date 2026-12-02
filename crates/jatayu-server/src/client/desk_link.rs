//! This desktop's desk, lent to the computer holding its vault while it is
//! connected (`/v1/desk`) -- the client half of `crate::desk`.
//!
//! The desktop opens one WebSocket, says what its desk can do and whether the
//! person is at it, and then does what it is asked: opens a page, pauses the
//! music, types into the field with focus, puts a question on its panel. Every
//! answer comes from the [`DeskOffer`]'s own traits -- the very desk, panel and
//! typist the app would use on its own computer -- so a request from the other
//! end is exactly a request from this one.
//!
//! It is kept up until told to stop. A connection that drops is reopened with
//! a growing wait (a second, up to half a minute); a server that does not know
//! the route -- an older one -- or does not take this device as a desk simply
//! gets no desk, and is asked again only every ten minutes in case it has
//! been updated or the device re-paired. Neither is ever an error for the rest
//! of the connection.

use super::RemoteClient;
use crate::desk::{ConfirmWire, DeskCall, DeskClient, DeskResult, DeskServer};
use crate::frames::{Frame, text};
use crate::wire::path;
use jatayu_service::agent::Typist;
use jatayu_service::agent::proactive::{DeskNow, Presence};
use jatayu_service::asking::DeskAsker;
use jatayu_service::desk::{Abilities, Desk};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// The talk key's typist as of now: the typist belongs to a talk-key or
/// wake session, which comes and goes, so the offer holds a way to ask.
pub type TypistGetter = Arc<dyn Fn() -> Option<Arc<dyn Typist>> + Send + Sync>;

/// What this desktop lends: its desk, its panel, its talk key's typist and
/// whether the person is at it.
#[derive(Clone)]
pub struct DeskOffer {
    pub desk: Arc<dyn Desk>,
    pub asker: Option<Arc<dyn DeskAsker>>,
    pub typist: Option<TypistGetter>,
    pub presence: Option<Arc<dyn Presence>>,
}

/// How long to wait before the first retry, and the longest wait between two.
const BACKOFF_FROM: Duration = Duration::from_secs(1);
const BACKOFF_TO: Duration = Duration::from_secs(30);

/// How long to leave a server that does not offer a desk (or does not take
/// this device as one) alone.
const NOT_OFFERED_WAIT: Duration = Duration::from_secs(10 * 60);

/// A session that lasted this long was a working one: the next retry starts
/// from a second again rather than from where the failures left off.
const WORKED_FOR: Duration = Duration::from_secs(10);

/// How long opening the socket may take.
const OPENING_WITHIN: Duration = Duration::from_secs(30);

/// How often what this desktop said about itself is looked at again, to send
/// what changed.
const LOOK_EVERY: Duration = Duration::from_secs(5);

/// What a typing request is told when there is no typist: the talk key's
/// session is the one that can type, and it is not there now.
const NO_TYPIST: &str = "Nothing on your computer can type just now.";

/// Why a link that is not a web address is not opened.
const NOT_WEB: &str = "Only web addresses can be opened.";

/// Why an application that is not listed is not launched.
const NOT_LISTED: &str = "That application isn't installed.";

/// Whether `url` is an `http` or `https` address and nothing a desktop would
/// take for a command. The desktop's own desk checks this too
/// (`jatayu_app::desk::policy`); a request arriving over the link is held to
/// it here as well, whatever desk answers, because the other end is another
/// computer's assistant and whatever it read.
fn is_web_address(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty()) && !url.trim().chars().any(|c| c.is_control())
}

/// Whether `id` is one of the applications this desktop lists, whole -- or
/// that one without its `.desktop`.
fn is_listed(id: &str, apps: &[jatayu_service::desk::InstalledApp]) -> bool {
    let id = id.trim();
    !id.is_empty()
        && apps
            .iter()
            .any(|a| a.id == id || a.id.strip_suffix(".desktop").is_some_and(|bare| bare == id))
}

/// How a session ended, and so how long to wait before the next.
#[derive(Debug, PartialEq, Eq)]
enum Ended {
    /// The server does not offer this to this device: leave it be.
    NotOffered,
    /// It was open (`accepted`) or never got that far, and ended.
    Dropped { accepted: bool },
}

impl RemoteClient {
    /// Keep this desktop's desk lent to the other end until `stop` turns
    /// true, reconnecting with backoff. A server that does not know `/v1/desk`
    /// (older), or a device not paired as a desk, simply gets no desk: never
    /// an error for the rest of the connection.
    pub fn start_desk_link(
        self: &Arc<Self>,
        offer: DeskOffer,
        mut stop: tokio::sync::watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let client = self.clone();
        tokio::spawn(async move {
            let mut backoff = BACKOFF_FROM;
            loop {
                if *stop.borrow() {
                    return;
                }
                let began = Instant::now();
                let ended = tokio::select! {
                    ended = client.desk_session(&offer) => ended,
                    // Told to stop, or whoever could tell us is gone.
                    _ = stop.wait_for(|stopped| *stopped) => return,
                };
                let wait = match ended {
                    Ended::NotOffered => NOT_OFFERED_WAIT,
                    Ended::Dropped { accepted } => {
                        if accepted && began.elapsed() >= WORKED_FOR {
                            backoff = BACKOFF_FROM;
                        }
                        let wait = backoff;
                        backoff = (backoff * 2).min(BACKOFF_TO);
                        wait
                    }
                };
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = stop.wait_for(|stopped| *stopped) => return,
                }
            }
        })
    }

    /// One connection: open the socket and serve it until it ends.
    async fn desk_session(&self, offer: &DeskOffer) -> Ended {
        let opened = tokio::time::timeout(
            OPENING_WITHIN,
            self.open_socket(path::DESK, None, "that computer did not open a desk", true),
        )
        .await;
        match opened {
            Ok(Ok((frames, out))) => run_session(offer, frames, out).await,
            Ok(Err(e)) => {
                use jatayu_service::error::codes;
                // Not there (an older server), not a desk (a phone's pairing)
                // or no longer paired at all: asking again soon changes
                // nothing, asking in ten minutes costs nothing.
                if matches!(e.code.as_str(), codes::UNSUPPORTED | codes::FORBIDDEN | "unauthorized")
                {
                    tracing::debug!(code = %e.code, "this server takes no desk from this device");
                    Ended::NotOffered
                } else {
                    tracing::debug!(error = %e, "could not open the desk socket");
                    Ended::Dropped { accepted: false }
                }
            }
            Err(_) => Ended::Dropped { accepted: false },
        }
    }
}

/// What the desktop said about itself, to find what changed.
#[derive(Debug, Clone, PartialEq)]
struct Snapshot {
    abilities: Abilities,
    asks_wanted: bool,
    focused_app: Option<String>,
    presence: Option<DeskNow>,
}

impl Snapshot {
    fn take(offer: &DeskOffer) -> Self {
        Snapshot {
            abilities: offer.desk.abilities(),
            asks_wanted: offer.asker.as_ref().is_some_and(|asker| asker.wanted()),
            focused_app: typist_of(offer).and_then(|typist| typist.focused_app()),
            presence: offer.presence.as_ref().map(|presence| presence.desk()),
        }
    }

    fn hello(&self, offer: &DeskOffer) -> DeskClient {
        DeskClient::Hello {
            protocol: jatayu_service::PROTOCOL,
            abilities: self.abilities.clone(),
            typist: offer.typist.is_some(),
            asks_wanted: self.asks_wanted,
            focused_app: self.focused_app.clone(),
            presence: self.presence.clone(),
        }
    }

    /// What differs from `before`, as an update, or `None` for nothing.
    fn since(&self, before: &Snapshot) -> Option<DeskClient> {
        let update = DeskClient::Update {
            abilities: (self.abilities != before.abilities).then(|| self.abilities.clone()),
            asks_wanted: (self.asks_wanted != before.asks_wanted).then_some(self.asks_wanted),
            focused_app: (self.focused_app != before.focused_app).then(|| self.focused_app.clone()),
            presence: if self.presence != before.presence { self.presence.clone() } else { None },
        };
        (self != before).then_some(update)
    }
}

/// The typist the talk key has right now, if there is one.
fn typist_of(offer: &DeskOffer) -> Option<Arc<dyn Typist>> {
    offer.typist.as_ref().and_then(|get| get())
}

/// Serve one open socket: say hello, answer what is asked, tell what changes.
/// Ends when the socket does, or the other end closes it.
async fn run_session(
    offer: &DeskOffer,
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) -> Ended {
    let mut known = Snapshot::take(offer);
    let _ = out.send(text(&known.hello(offer)));

    // The cards on this desktop's panel for the other end. A session that
    // ends -- or is dropped from outside, when the link is told to stop --
    // takes them down and closes the socket, because nobody can answer them
    // any more.
    let asked: Arc<Mutex<HashSet<String>>> = Arc::default();
    let _teardown = Teardown { asked: asked.clone(), asker: offer.asker.clone(), out: out.clone() };
    // What is being done for the other end. Dropped before the teardown, which
    // aborts whatever it was in the middle of.
    let mut working = tokio::task::JoinSet::new();

    let mut look = tokio::time::interval(LOOK_EVERY);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    look.tick().await;

    let mut accepted = false;
    loop {
        tokio::select! {
            frame = frames.recv() => {
                let raw = match frame {
                    Some(Frame::Text(raw)) => raw,
                    Some(Frame::Binary(_)) => continue,
                    Some(Frame::Close) | None => break Ended::Dropped { accepted },
                };
                let message = match serde_json::from_str::<DeskServer>(&raw) {
                    Ok(message) => message,
                    Err(e) => {
                        tracing::debug!(error = %e, "a desk message did not parse");
                        continue;
                    }
                };
                match message {
                    DeskServer::Accepted { .. } => accepted = true,
                    DeskServer::Rejected { code, message } => {
                        tracing::debug!(%code, %message, "the desk was turned away");
                        break if code == jatayu_service::error::codes::FORBIDDEN {
                            Ended::NotOffered
                        } else {
                            Ended::Dropped { accepted }
                        };
                    }
                    DeskServer::Request { id, call } => {
                        let (offer, out) = (offer.clone(), out.clone());
                        working.spawn(async move {
                            let result = answer(&offer, call).await;
                            let _ = out.send(text(&DeskClient::Reply { id, result }));
                        });
                    }
                    DeskServer::Confirm { question } => {
                        let id = question.id.clone();
                        let Some(asker) = wanting(offer) else {
                            let _ = out.send(text(&DeskClient::NotPut { id }));
                            continue;
                        };
                        asked.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
                        let (out, asked) = (out.clone(), asked.clone());
                        working.spawn(async move {
                            let reply = match asker.confirm(question).await {
                                Some(answer) => DeskClient::Answered {
                                    id: id.clone(),
                                    answer: ConfirmWire::from(answer),
                                },
                                None => DeskClient::NotPut { id: id.clone() },
                            };
                            asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                            let _ = out.send(text(&reply));
                        });
                    }
                    DeskServer::Ask { ask } => {
                        let id = ask.id.clone();
                        let Some(asker) = wanting(offer) else {
                            let _ = out.send(text(&DeskClient::NotPut { id }));
                            continue;
                        };
                        asked.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
                        let (out, asked) = (out.clone(), asked.clone());
                        working.spawn(async move {
                            let reply = match asker.ask(ask).await {
                                Some(answer) => DeskClient::AskedAnswer { id: id.clone(), answer },
                                None => DeskClient::NotPut { id: id.clone() },
                            };
                            asked.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                            let _ = out.send(text(&reply));
                        });
                    }
                    DeskServer::Withdraw { id } => {
                        if let Some(asker) = &offer.asker {
                            asker.withdraw(&id);
                        }
                    }
                    DeskServer::Ring { timer } => offer.desk.ring(timer),
                    DeskServer::Close => break Ended::Dropped { accepted },
                }
            }
            _ = look.tick() => {
                let now = Snapshot::take(offer);
                if let Some(update) = now.since(&known) {
                    let _ = out.send(text(&update));
                }
                known = now;
            }
            // Finished work is collected as it goes, so the set does not grow
            // for the life of the connection.
            Some(_) = working.join_next(), if !working.is_empty() => {}
        }
    }
}

/// What a session leaves behind when it ends, however it ends.
struct Teardown {
    asked: Arc<Mutex<HashSet<String>>>,
    asker: Option<Arc<dyn DeskAsker>>,
    out: UnboundedSender<Frame>,
}

impl Drop for Teardown {
    fn drop(&mut self) {
        if let Some(asker) = &self.asker {
            let ids: Vec<String> =
                self.asked.lock().unwrap_or_else(|e| e.into_inner()).drain().collect();
            for id in ids {
                asker.withdraw(&id);
            }
        }
        let _ = self.out.send(Frame::Close);
    }
}

/// The panel, if this desktop wants the assistant's questions on it.
fn wanting(offer: &DeskOffer) -> Option<Arc<dyn DeskAsker>> {
    offer.asker.clone().filter(|asker| asker.wanted())
}

/// Do what was asked with this desktop's own desk or typist, and say how it
/// went.
async fn answer(offer: &DeskOffer, call: DeskCall) -> DeskResult {
    fn nothing(result: Result<(), String>) -> Result<Value, String> {
        result.map(|()| Value::Null)
    }
    fn value<T: serde::Serialize>(result: Result<T, String>) -> Result<Value, String> {
        result.map(|v| serde_json::to_value(v).unwrap_or(Value::Null))
    }

    let desk = &offer.desk;
    let result = match call {
        DeskCall::OpenUrl { url } if !is_web_address(&url) => Err(NOT_WEB.to_string()),
        DeskCall::OpenUrl { url } => nothing(desk.open_url(url).await),
        DeskCall::OpenFile { id } => nothing(desk.open_file(id).await),
        DeskCall::ShowSection { section } => nothing(desk.show_section(section).await),
        DeskCall::Apps => value(desk.apps().await),
        // Only what this desktop itself lists as installed, never a path or a
        // desktop file the other end made up.
        DeskCall::Launch { id } => match desk.apps().await {
            Ok(apps) if is_listed(&id, &apps) => nothing(desk.launch(id).await),
            Ok(_) => Err(NOT_LISTED.to_string()),
            Err(e) => Err(e),
        },
        DeskCall::Media { action } => value(desk.media(action).await),
        DeskCall::Volume { change } => value(desk.volume(change).await),
        DeskCall::Setting { setting, on } => value(desk.setting(setting, on).await),
        DeskCall::LockScreen => nothing(desk.lock_screen().await),
        DeskCall::Copy { text } => nothing(desk.copy(text).await),
        // Looked for now, not when the socket opened: the talk key's session
        // comes and goes, and one that has ended cannot type.
        DeskCall::TypeText { text } => match typist_of(offer) {
            Some(typist) => nothing(typist.type_text(text).await),
            None => Err(NO_TYPIST.to_string()),
        },
        DeskCall::SelectedText => match typist_of(offer) {
            Some(typist) => value(typist.selected_text().await),
            None => Err(NO_TYPIST.to_string()),
        },
    };
    match result {
        Ok(value) => DeskResult::Ok { value },
        Err(message) => DeskResult::Err { message },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::future::BoxFuture;

    #[test]
    fn the_link_opens_only_web_addresses_and_launches_only_listed_apps() {
        assert!(is_web_address("https://example.com"));
        assert!(is_web_address("HTTP://example.com/a"));
        for refused in ["file:///etc/passwd", "https://", "javascript:1", "https://a\nb", ""] {
            assert!(!is_web_address(refused), "{refused:?}");
        }
        let apps = vec![jatayu_service::desk::InstalledApp {
            id: "firefox.desktop".into(),
            name: "Firefox".into(),
            keywords: Vec::new(),
        }];
        assert!(is_listed("firefox.desktop", &apps));
        assert!(is_listed("firefox", &apps));
        for refused in ["", "/tmp/x.desktop", "firefox.desktop --private", "fire"] {
            assert!(!is_listed(refused, &apps), "{refused:?}");
        }
    }

    use jatayu_core::id::FileId;
    use jatayu_service::Service;
    use jatayu_service::agent::ConfirmAnswer;
    use jatayu_service::asking::{DeskAsk, DeskQuestion};
    use jatayu_service::ctx::Caller;
    use jatayu_service::desk::{
        DeskSetting, InstalledApp, MediaAction, NowPlaying, Timer, Volume, VolumeChange,
    };
    use tokio::sync::mpsc::unbounded_channel;

    /// A desk that answers a volume, records what rang, and refuses the rest.
    #[derive(Default)]
    struct StubDesk {
        rang: Mutex<Vec<u32>>,
    }

    fn refused<T: Send + 'static>() -> BoxFuture<'static, Result<T, String>> {
        Box::pin(async { Err("Not here.".to_string()) })
    }

    impl Desk for StubDesk {
        fn abilities(&self) -> Abilities {
            Abilities { volume: true, ..Abilities::default() }
        }
        fn open_url(&self, _: String) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn open_file(&self, _: FileId) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn show_section(&self, _: String) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn apps(&self) -> BoxFuture<'static, Result<Vec<InstalledApp>, String>> {
            refused()
        }
        fn launch(&self, _: String) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn media(&self, _: MediaAction) -> BoxFuture<'static, Result<Option<NowPlaying>, String>> {
            Box::pin(async { Ok(None) })
        }
        fn volume(&self, _: VolumeChange) -> BoxFuture<'static, Result<Volume, String>> {
            Box::pin(async { Ok(Volume { percent: 42, muted: false }) })
        }
        fn setting(
            &self,
            _: DeskSetting,
            _: Option<bool>,
        ) -> BoxFuture<'static, Result<bool, String>> {
            refused()
        }
        fn lock_screen(&self) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn copy(&self, _: String) -> BoxFuture<'static, Result<(), String>> {
            refused()
        }
        fn ring(&self, timer: Timer) {
            self.rang.lock().unwrap().push(timer.id);
        }
    }

    /// A panel that says yes to everything put to it.
    struct YesPanel {
        wanted: bool,
    }

    impl DeskAsker for YesPanel {
        fn confirm(&self, _: DeskQuestion) -> BoxFuture<'static, Option<ConfirmAnswer>> {
            Box::pin(async { Some(ConfirmAnswer::Confirm) })
        }
        fn ask(&self, _: DeskAsk) -> BoxFuture<'static, Option<Option<String>>> {
            Box::pin(async { Some(Some("blue".to_string())) })
        }
        fn withdraw(&self, _: &str) {}
        fn wanted(&self) -> bool {
            self.wanted
        }
    }

    struct Typing;

    impl Typist for Typing {
        fn type_text(&self, _: String) -> BoxFuture<'static, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
        fn selected_text(&self) -> BoxFuture<'static, Result<String, String>> {
            Box::pin(async { Ok("the words".to_string()) })
        }
        fn focused_app(&self) -> Option<String> {
            Some("Slack".to_string())
        }
    }

    fn offer(desk: Arc<StubDesk>, wanted: bool, typing: bool) -> DeskOffer {
        DeskOffer {
            desk,
            asker: Some(Arc::new(YesPanel { wanted })),
            typist: typing.then(|| {
                Arc::new(|| Some(Arc::new(Typing) as Arc<dyn Typist>))
                    as Arc<dyn Fn() -> Option<Arc<dyn Typist>> + Send + Sync>
            }),
            presence: None,
        }
    }

    /// The client's half wired straight to the server's, no socket between.
    async fn wired(
        service: &Arc<Service>,
        offer: DeskOffer,
    ) -> (tokio::task::JoinHandle<Ended>, tokio::task::JoinHandle<()>) {
        let (to_server, server_frames) = unbounded_channel();
        let (to_client, client_frames) = unbounded_channel();
        let server = tokio::spawn(crate::desk::serve(
            service.clone(),
            "laptop".into(),
            server_frames,
            to_client,
        ));
        let client =
            tokio::spawn(async move { run_session(&offer, client_frames, to_server).await });
        (client, server)
    }

    async fn attached(service: &Arc<Service>) {
        tokio::time::timeout(Duration::from_secs(5), async {
            while service.desk_for(&Caller::Desktop("laptop".into())).is_none() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the desk never attached");
    }

    #[tokio::test]
    async fn the_server_works_this_desktops_desk_through_the_link() {
        let service = Arc::new(Service::new());
        let desk = Arc::new(StubDesk::default());
        let (client, server) = wired(&service, offer(desk.clone(), true, true)).await;
        attached(&service).await;
        let who = Caller::Desktop("laptop".into());

        let remote = service.desk_for(&who).unwrap();
        assert!(remote.abilities().volume);
        assert_eq!(remote.volume(VolumeChange::Status).await.unwrap().percent, 42);
        assert_eq!(remote.media(MediaAction::Status).await.unwrap(), None);
        assert_eq!(remote.lock_screen().await.unwrap_err(), "Not here.");

        // The typist is this desktop's, asked at the moment.
        let typist = service.typist_for(&who).expect("a typist was offered");
        assert_eq!(typist.focused_app().as_deref(), Some("Slack"));
        assert_eq!(typist.selected_text().await.unwrap(), "the words");
        typist.type_text("hello".into()).await.unwrap();

        // The panel is, and says yes.
        let asker = service.desk_asker_any().expect("a panel that wants questions");
        let question = DeskQuestion {
            id: "q".into(),
            from: "Research".into(),
            kind: "outward".into(),
            subject: "send".into(),
            can_park: false,
            site: None,
        };
        assert_eq!(asker.confirm(question).await, Some(ConfirmAnswer::Confirm));
        let ask = DeskAsk {
            id: "a".into(),
            from: "Routine".into(),
            question: "Which?".into(),
            choices: vec![],
            conversation: None,
            ends: false,
        };
        assert_eq!(asker.ask(ask).await, Some(Some("blue".to_string())));

        // A ring arrives at this desktop's desk.
        remote.ring(Timer {
            id: 9,
            label: None,
            set: jiff::Timestamp::UNIX_EPOCH,
            ends: jiff::Timestamp::UNIX_EPOCH,
            zone: "UTC".into(),
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while desk.rang.lock().unwrap().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the timer never rang");
        assert_eq!(*desk.rang.lock().unwrap(), vec![9]);

        client.abort();
        let _ = server.await;
    }

    #[tokio::test]
    async fn without_a_typist_or_a_wanting_panel_the_server_is_told_so() {
        let service = Arc::new(Service::new());
        let (client, server) =
            wired(&service, offer(Arc::new(StubDesk::default()), false, false)).await;
        attached(&service).await;
        let who = Caller::Desktop("laptop".into());

        assert!(service.typist_for(&who).is_none(), "no typist was offered");
        // A panel that does not want questions is not asked: with nothing
        // else attached there is no asker at all.
        assert!(service.desk_asker_any().is_none());
        client.abort();
        let _ = server.await;
    }

    #[tokio::test]
    async fn a_typing_request_with_no_typist_at_the_moment_says_so() {
        let desk = Arc::new(StubDesk::default());
        // Offered, but the talk key's session is not there now.
        let mut gone = offer(desk, true, true);
        gone.typist = Some(Arc::new(|| None));
        match answer(&gone, DeskCall::TypeText { text: "x".into() }).await {
            DeskResult::Err { message } => assert_eq!(message, NO_TYPIST),
            other => panic!("{other:?}"),
        }
        match answer(&gone, DeskCall::SelectedText).await {
            DeskResult::Err { message } => assert_eq!(message, NO_TYPIST),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn only_what_changed_is_sent() {
        let desk = Arc::new(StubDesk::default());
        let offer = offer(desk, true, true);
        let before = Snapshot::take(&offer);
        assert_eq!(before.since(&before), None);

        let mut after = before.clone();
        after.focused_app = None;
        after.asks_wanted = false;
        let Some(DeskClient::Update { abilities, asks_wanted, focused_app, presence }) =
            after.since(&before)
        else {
            panic!("a change is an update");
        };
        assert_eq!(abilities, None);
        assert_eq!(asks_wanted, Some(false));
        assert_eq!(focused_app, Some(None), "no focus now is news, not silence");
        assert_eq!(presence, None);
    }

    #[tokio::test]
    async fn a_server_that_closes_ends_the_session_and_a_forbidden_one_is_left_alone() {
        let desk = Arc::new(StubDesk::default());
        let o = offer(desk, true, false);

        let (up, frames) = unbounded_channel();
        let (out, mut down) = unbounded_channel();
        up.send(text(&DeskServer::Accepted { device_id: "d".into() })).unwrap();
        up.send(text(&DeskServer::Close)).unwrap();
        assert_eq!(run_session(&o, frames, out).await, Ended::Dropped { accepted: true });
        // It said hello first, and says goodbye last.
        let Some(Frame::Text(first)) = down.recv().await else { panic!("a hello") };
        assert!(first.contains("\"hello\""), "{first}");

        let (up, frames) = unbounded_channel();
        let (out, _down) = unbounded_channel();
        up.send(text(&DeskServer::Rejected {
            code: "forbidden".into(),
            message: "this device is not paired as a desktop".into(),
        }))
        .unwrap();
        assert_eq!(run_session(&o, frames, out).await, Ended::NotOffered);
    }
}
