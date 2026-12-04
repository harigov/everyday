//! What the relay's tests stand on: a connector that writes down what it is
//! asked to do, a model that says whatever it is told to, and a vault with a
//! task in it to be deleted.
//!
//! Rust compiles every file in `tests/` as its own binary, so this is shared
//! by `mod support;` rather than imported, and the declaration carries
//! `#[allow(dead_code)]`: no one binary uses all of it.

use async_trait::async_trait;
use jatayu_chat::connector::{
    ChatError, ChatId, Choice, Connector, Document, Incoming, MessageRef, Question, Shown, Voiced,
};
use jatayu_chat::relay::{self, Timing};
use jatayu_core::chat::{ChatLink, ChatService, MatrixLink};
use jatayu_core::{Conversation, ConversationQuery, Task, Vault};
use jatayu_service::Service;
use jiff::Timestamp;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

// ---- a connector that writes things down ------------------------------------

/// One thing the relay asked the connector to do. A picture is written down
/// as "name type width×height", and a voice message as "name type", not
/// their bytes.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Sent { chat: ChatId, text: String },
    Asked { chat: ChatId, question: Question, reference: MessageRef },
    Typing { chat: ChatId, on: bool },
    Showed { chat: ChatId, shown: String },
    Spoke { chat: ChatId, spoken: String },
}

/// A [`Connector`] that records everything it is asked to do, in order, and
/// delivers whatever a test hands it.
///
/// `listen` forwards what [`FakeConnector::deliver`] is given until it is
/// stopped, which is all a real connector's `listen` is; tests that drive the
/// relay directly skip it and push into the inbox themselves.
pub struct FakeConnector {
    events: Mutex<Vec<Event>>,
    /// The name each message that went out was given, beside its text -- what
    /// a reply to it is sent as a reply to.
    references: Mutex<Vec<(String, MessageRef)>>,
    serial: AtomicUsize,
    send_attempts: AtomicUsize,
    sends_to_fail: Mutex<usize>,
    deliveries: Mutex<Option<mpsc::UnboundedReceiver<Incoming>>>,
    delivering: mpsc::UnboundedSender<Incoming>,
    listen_error: Mutex<Option<ChatError>>,
    home: Mutex<Option<ChatId>>,
}

impl FakeConnector {
    pub fn new() -> Arc<Self> {
        let (delivering, deliveries) = mpsc::unbounded_channel();
        Arc::new(Self {
            events: Mutex::new(Vec::new()),
            references: Mutex::new(Vec::new()),
            serial: AtomicUsize::new(0),
            send_attempts: AtomicUsize::new(0),
            sends_to_fail: Mutex::new(0),
            deliveries: Mutex::new(Some(deliveries)),
            delivering,
            listen_error: Mutex::new(None),
            home: Mutex::new(None),
        })
    }

    /// Say which chat is the owner's private one, for a routine to reach.
    /// Until this is called there is none, as for an owner who has not
    /// joined yet.
    pub fn set_home(&self, chat: ChatId) {
        *self.home.lock().unwrap() = Some(chat);
    }

    /// Hand the connector something the owner "did", for `listen` to pass on.
    pub fn deliver(&self, incoming: Incoming) {
        self.delivering.send(incoming).expect("the fake connector is still listening");
    }

    /// Make the next `n` sends fail, as a server that is briefly unreachable
    /// would.
    pub fn fail_next_sends(&self, n: usize) {
        *self.sends_to_fail.lock().unwrap() = n;
    }

    /// Make `listen` fail at once, as a connection that dropped would.
    pub fn fail_listening_with(&self, error: ChatError) {
        *self.listen_error.lock().unwrap() = Some(error);
    }

    pub fn events(&self) -> Vec<Event> {
        self.events.lock().unwrap().clone()
    }

    /// Every message that went out, in order. A question is not one.
    pub fn sent(&self) -> Vec<String> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Sent { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    /// The name the message that went out as `text` was given. The first, if
    /// the same words went out more than once.
    pub fn reference_of(&self, text: &str) -> MessageRef {
        self.references
            .lock()
            .unwrap()
            .iter()
            .find(|(sent, _)| sent == text)
            .map(|(_, reference)| reference.clone())
            .unwrap_or_else(|| panic!("nothing was sent as {text:?}; sent {:?}", self.sent()))
    }

    /// Every question that was put, with the message it went out as.
    pub fn questions(&self) -> Vec<(Question, MessageRef)> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Asked { question, reference, .. } => Some((question, reference)),
                _ => None,
            })
            .collect()
    }

    /// The typing notice, on and off, in order.
    pub fn typing(&self) -> Vec<bool> {
        self.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::Typing { on, .. } => Some(on),
                _ => None,
            })
            .collect()
    }

    /// How many sends were tried, whether or not they got through.
    pub fn send_attempts(&self) -> usize {
        self.send_attempts.load(Ordering::SeqCst)
    }

    /// Wait until `done` is true of everything recorded so far. Fails the test
    /// rather than hanging it, with what was seen.
    pub async fn until(&self, what: &str, done: impl Fn(&[Event]) -> bool) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            if done(&self.events()) {
                return;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {what}; saw {:#?}",
                self.events()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Wait for the `n`th message to go out.
    pub async fn wait_for_sent(&self, n: usize) {
        self.until(&format!("{n} message(s) to be sent"), |events| {
            events.iter().filter(|e| matches!(e, Event::Sent { .. })).count() >= n
        })
        .await;
    }

    /// Wait for a question to be put, and return the first one.
    pub async fn wait_for_question(&self) -> (Question, MessageRef) {
        self.until("a question to be asked", |events| {
            events.iter().any(|e| matches!(e, Event::Asked { .. }))
        })
        .await;
        self.questions().remove(0)
    }

    fn next_reference(&self, prefix: &str) -> MessageRef {
        MessageRef(format!("{prefix}{}", self.serial.fetch_add(1, Ordering::SeqCst)))
    }

    fn record(&self, event: Event) {
        self.events.lock().unwrap().push(event);
    }
}

/// Resolve once `stop` has been flipped, and never otherwise.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|stop| *stop).await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[async_trait]
impl Connector for FakeConnector {
    async fn listen(
        &self,
        inbox: mpsc::Sender<Incoming>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<(), ChatError> {
        let failure = self.listen_error.lock().unwrap().take();
        if let Some(error) = failure {
            return Err(error);
        }
        let mut deliveries =
            self.deliveries.lock().unwrap().take().expect("a fake connector is listened to once");
        loop {
            tokio::select! {
                () = stopped(&mut stop) => return Ok(()),
                item = deliveries.recv() => match item {
                    Some(item) => {
                        if inbox.send(item).await.is_err() {
                            return Ok(());
                        }
                    }
                    None => return Ok(()),
                },
            }
        }
    }

    async fn send(&self, chat: &ChatId, markdown: &str) -> Result<MessageRef, ChatError> {
        self.send_attempts.fetch_add(1, Ordering::SeqCst);
        let fails = {
            let mut left = self.sends_to_fail.lock().unwrap();
            let fails = *left > 0;
            *left = left.saturating_sub(1);
            fails
        };
        if fails {
            return Err(ChatError::Transient("the server is unreachable".into()));
        }
        self.record(Event::Sent { chat: chat.clone(), text: markdown.to_string() });
        let reference = self.next_reference("$message");
        self.references.lock().unwrap().push((markdown.to_string(), reference.clone()));
        Ok(reference)
    }

    async fn show(&self, chat: &ChatId, picture: &Shown) -> Result<MessageRef, ChatError> {
        assert!(!picture.bytes.is_empty(), "a picture with nothing in it");
        let side = |n: Option<u32>| n.map_or("?".to_string(), |n| n.to_string());
        let shown = format!(
            "{} {} {}\u{d7}{}",
            picture.filename,
            picture.mime,
            side(picture.width),
            side(picture.height)
        );
        self.record(Event::Showed { chat: chat.clone(), shown });
        Ok(self.next_reference("$picture"))
    }

    async fn speak(&self, chat: &ChatId, clip: &Voiced) -> Result<MessageRef, ChatError> {
        assert!(!clip.bytes.is_empty(), "a voice message with nothing in it");
        assert!(!clip.duration.is_zero(), "a voice message that does not play");
        assert!(clip.waveform.iter().all(|bar| (0.0..=1.0).contains(bar)), "{:?}", clip.waveform);
        let spoken = format!("{} {}", clip.filename, clip.mime);
        self.record(Event::Spoke { chat: chat.clone(), spoken });
        Ok(self.next_reference("$voice"))
    }

    async fn ask(&self, chat: &ChatId, question: &Question) -> Result<MessageRef, ChatError> {
        let reference = self.next_reference("$question");
        self.record(Event::Asked {
            chat: chat.clone(),
            question: question.clone(),
            reference: reference.clone(),
        });
        Ok(reference)
    }

    async fn home(&self) -> Option<ChatId> {
        self.home.lock().unwrap().clone()
    }

    async fn typing(&self, chat: &ChatId, on: bool) -> Result<(), ChatError> {
        self.record(Event::Typing { chat: chat.clone(), on });
        Ok(())
    }
}

// ---- a model that says what it is told --------------------------------------

/// What the fake model does when it is asked.
#[derive(Clone)]
pub enum Script {
    /// One reply, no tools.
    Says(String),
    /// Ask for a tool by name with these arguments, then say something.
    Calls { tool: String, arguments: String, then: String },
    /// Accept the connection and never answer. What a wedged provider is, and
    /// what a turn somebody wants to stop looks like from outside.
    Hangs,
}

pub fn says(text: &str) -> Script {
    Script::Says(text.to_string())
}

pub fn calls(tool: &str, arguments: String, then: &str) -> Script {
    Script::Calls { tool: tool.to_string(), arguments, then: then.to_string() }
}

/// Ask to delete `task`, then say `then` -- whatever became of the request.
pub fn deleting(task: &Task, then: &str) -> Script {
    calls("delete_task", serde_json::json!({ "task_id": task.id.to_string() }).to_string(), then)
}

/// A model on loopback. Dropping the handle stops it.
pub struct FakeModel {
    pub endpoint: String,
    _shutdown: watch::Sender<bool>,
}

/// The model every test in `jatayu-service/tests/routines.rs` talks to: a
/// `TcpListener` speaking the Chat Completions shape, which is all the agent
/// harness needs. No key, no network, no bill.
pub async fn fake_model(script: Script) -> FakeModel {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = watch::channel(false);

    tokio::spawn(async move {
        // One reply per connection, and the tool answer is the *second* one:
        // rig asks again with the tool's result, and a model that repeated its
        // request would loop until `max_steps`.
        let mut asked = 0usize;
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let script = script.clone();
            asked += 1;
            let turn = asked;
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = vec![0u8; 64 * 1024];
                let _ = socket.read(&mut buf).await;
                if matches!(script, Script::Hangs) {
                    // Held open, saying nothing, until the test gives up on it.
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    return;
                }
                let body = match &script {
                    Script::Says(text) => reply(text, None),
                    Script::Calls { tool, arguments, then } => {
                        if turn == 1 {
                            reply("", Some((tool, arguments)))
                        } else {
                            reply(then, None)
                        }
                    }
                    Script::Hangs => unreachable!("handled above"),
                };
                // Server-sent events, not a JSON document: the harness
                // streams every turn, so a plain body is refused before it is
                // read. See `reply`.
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });

    FakeModel { endpoint: format!("http://127.0.0.1:{port}/v1"), _shutdown: tx }
}

/// One answer, as a stream of Chat Completions chunks.
///
/// The harness streams every turn, so this has to be `text/event-stream` with
/// `data:` frames rather than one JSON document -- a plain body is refused on
/// its content type before anything reads it.
fn reply(text: &str, call: Option<(&str, &str)>) -> String {
    let mut out = String::new();
    let mut frame = |delta: serde_json::Value, finish: Option<&str>| {
        let chunk = serde_json::json!({
            "id": "chatcmpl-test",
            "object": "chat.completion.chunk",
            "created": 0,
            "model": "scripted",
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        });
        out.push_str(&format!("data: {chunk}\n\n"));
    };

    match call {
        Some((tool, arguments)) => {
            frame(
                serde_json::json!({
                    "role": "assistant",
                    "tool_calls": [{
                        "index": 0,
                        "id": "call_1",
                        "type": "function",
                        "function": { "name": tool, "arguments": arguments },
                    }],
                }),
                None,
            );
            frame(serde_json::json!({}), Some("tool_calls"));
        }
        None => {
            frame(serde_json::json!({ "role": "assistant", "content": text }), None);
            frame(serde_json::json!({}), Some("stop"));
        }
    }
    out.push_str("data: [DONE]\n\n");
    out
}

// ---- a speech model that hears what it is told -------------------------------

/// A speech server on loopback, the shape of OpenAI's `/audio/transcriptions`
/// and `/audio/speech`: whatever it is sent to hear, it hears the words it was
/// made with, and whatever it is asked to say, it says as half a second of a
/// tone. Dropping it stops it.
pub struct FakeSpeech {
    pub endpoint: String,
    heard: Arc<AtomicUsize>,
    /// Whether what it hears is answered yet: see [`fake_speech_held`].
    open: watch::Sender<bool>,
    _shutdown: watch::Sender<bool>,
}

impl FakeSpeech {
    /// How many recordings it was asked to hear, answered or not.
    pub fn times_heard(&self) -> usize {
        self.heard.load(Ordering::SeqCst)
    }

    /// Wait until it has been asked to hear `n` recordings. Fails the test
    /// rather than hanging it.
    pub async fn until_heard(&self, n: usize) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while self.times_heard() < n {
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for {n} recording(s) to be heard; {} were",
                self.times_heard()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Answer what it has been holding, and everything from now on.
    pub fn release(&self) {
        self.open.send_replace(true);
    }
}

pub async fn fake_speech(words: &str) -> FakeSpeech {
    speech_server(&[words], true, None).await
}

/// A speech server that hears `words` but is only `sure` of them, from 0 to
/// 1: sent as Whisper's own `avg_logprob`, as a compatible server sends it.
pub async fn fake_speech_unsure(words: &str, sure: f32) -> FakeSpeech {
    speech_server(&[words], true, Some(sure)).await
}

/// A speech server that hears each recording it is sent as the next of
/// `words` -- the last again once they run out -- and answers none of them
/// until [`FakeSpeech::release`]: a recogniser slow enough for the owner to
/// send something else while it works.
pub async fn fake_speech_held(words: &[&str]) -> FakeSpeech {
    speech_server(words, false, None).await
}

async fn speech_server(words: &[&str], open: bool, sure: Option<f32>) -> FakeSpeech {
    assert!(!words.is_empty(), "a speech server with nothing to hear");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = watch::channel(false);
    let (open, opened) = watch::channel(open);
    let heard = Arc::new(AtomicUsize::new(0));
    let words: Arc<Vec<String>> = Arc::new(words.iter().map(|w| w.to_string()).collect());
    let counted = heard.clone();
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((socket, _)) = accepted else { break };
            tokio::spawn(serve_speech(
                socket,
                words.clone(),
                sure,
                counted.clone(),
                opened.clone(),
            ));
        }
    });
    FakeSpeech { endpoint: format!("http://127.0.0.1:{port}/v1"), heard, open, _shutdown: tx }
}

/// One request to [`fake_speech`], read whole -- a server that answered
/// before the upload was in would have the client see the connection reset --
/// and answered, once `open` says so.
async fn serve_speech(
    mut socket: tokio::net::TcpStream,
    words: Arc<Vec<String>>,
    sure: Option<f32>,
    heard: Arc<AtomicUsize>,
    mut open: watch::Receiver<bool>,
) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut request = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let head_end = loop {
        let Ok(n) = socket.read(&mut buf).await else { return };
        if n == 0 {
            return;
        }
        request.extend_from_slice(&buf[..n]);
        if let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8_lossy(&request[..head_end]).to_lowercase();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length:"))
        .and_then(|n| n.trim().parse::<usize>().ok());
    let chunked = head.contains("transfer-encoding: chunked");
    loop {
        let body = &request[head_end..];
        let whole = match length {
            Some(length) => body.len() >= length,
            None if chunked => body.ends_with(b"0\r\n\r\n"),
            None => true,
        };
        if whole {
            break;
        }
        let Ok(n) = socket.read(&mut buf).await else { return };
        if n == 0 {
            break;
        }
        request.extend_from_slice(&buf[..n]);
    }
    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
    let (status, kind, body) = if path.ends_with("/audio/transcriptions") {
        let nth = heard.fetch_add(1, Ordering::SeqCst);
        let words = &words[nth.min(words.len() - 1)];
        // A sender gone is a server being dropped: answer and be done.
        let _ = open.wait_for(|open| *open).await;
        let mut segment = serde_json::json!({ "start": 0.0, "end": 1.0, "text": words });
        if let Some(sure) = sure {
            segment["avg_logprob"] = serde_json::json!(sure.ln());
        }
        let answer = serde_json::json!({ "text": words, "segments": [segment] });
        ("200 OK", "application/json", answer.to_string().into_bytes())
    } else if path.ends_with("/audio/speech") {
        let rate = 24_000;
        let tone = sine(rate, 0.5);
        ("200 OK", "audio/wav", jatayu_service::speech::wav::encode(&tone, rate))
    } else {
        ("404 Not Found", "text/plain", b"nothing here".to_vec())
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(head.as_bytes()).await;
    let _ = socket.write_all(&body).await;
    let _ = socket.flush().await;
}

/// `seconds` of a 220 Hz tone at `rate`, loud enough to be heard as speech.
fn sine(rate: u32, seconds: f32) -> Vec<i16> {
    let count = (rate as f32 * seconds) as usize;
    (0..count)
        .map(|i| {
            let t = i as f32 / rate as f32;
            (8000.0 * (2.0 * std::f32::consts::PI * 220.0 * t).sin()) as i16
        })
        .collect()
}

/// A voice note as a phone would send one, but in WAV, which every build
/// can read: a moment's quiet, a second of sound, a moment's quiet.
pub fn voice_note() -> Document {
    let rate = 16_000;
    let quiet = vec![0i16; rate as usize * 3 / 10];
    let mut samples = quiet.clone();
    samples.extend(sine(rate, 1.0));
    samples.extend(quiet);
    Document {
        filename: "Voice message.wav".into(),
        bytes: jatayu_service::speech::wav::encode(&samples, rate),
    }
}

// ---- a vault and a service to run a turn against ----------------------------

/// A vault in a temporary directory with a journal and an assistant pointed at
/// `endpoint` -- named, so that `!help` has a name to use -- inside a
/// [`Service`].
pub struct World {
    pub service: Arc<Service>,
    pub vault: Arc<Vault>,
    pub dir: tempfile::TempDir,
}

pub fn world(endpoint: &str) -> World {
    let dir = tempfile::tempdir().unwrap();
    let config = jatayu_core::VaultConfig {
        name: "Test".into(),
        backend: "sqlite".into(),
        settings: Default::default(),
        password: None,
        kdf: Default::default(),
        auto_lock_seconds: 900,
        forget_key_seconds: 0,
    };
    let vault = jatayu_vault::create(dir.path(), config).unwrap();
    vault.save_journal(&jatayu_core::Journal::new("Journal")).unwrap();

    let settings = jatayu_core::AgentSettings {
        enabled: true,
        name: "Juniper".into(),
        // Everything is reckoned in UTC so the tests are about the relay
        // rather than about where the machine running them is.
        timezone: Some("UTC".into()),
        ..Default::default()
    };
    vault.save_agent_settings(&settings).unwrap();
    let mut models = jatayu_core::llm::ModelSettings::default();
    models.medium.connection.base_url = Some(endpoint.to_string());
    models.medium.model.model = "scripted".into();
    vault.save_model_settings(&models).unwrap();

    let service = Arc::new(Service::new());
    let vault = service.set(vault);
    World { service, vault, dir }
}

/// The chat every test talks in.
pub fn room() -> ChatId {
    ChatId("!room:test".into())
}

/// A switched-on Matrix link with valid ids.
pub fn matrix_link() -> ChatLink {
    let mut link = ChatLink::new_matrix();
    link.service = ChatService::Matrix(MatrixLink {
        homeserver: "http://127.0.0.1:6167".into(),
        user_id: "@bot:test".into(),
        owner: "@me:test".into(),
        trusted_devices: Vec::new(),
    });
    link
}

// ---- the relay, running ------------------------------------------------------

/// A relay running against a fake connector, a fake model and a vault with
/// one task in it, with an inbox to push into.
pub struct Harness {
    pub service: Arc<Service>,
    pub vault: Arc<Vault>,
    pub link: ChatLink,
    pub connector: Arc<FakeConnector>,
    /// The task a script from [`deleting`] asks to delete.
    pub task: Task,
    inbox: Option<mpsc::Sender<Incoming>>,
    stop: watch::Sender<bool>,
    relay: Option<JoinHandle<()>>,
    _dir: tempfile::TempDir,
    _model: FakeModel,
}

impl Harness {
    /// Start a relay whose model follows the script `script` returns for the
    /// vault's one task.
    pub async fn start(script: impl FnOnce(&Task) -> Script, timing: Timing) -> Self {
        let World { service, vault, dir } = world("http://127.0.0.1:1/v1");

        // The task has to exist before the script can name it, and the script
        // before the model can be pointed at.
        let task = Task::new("Book the dentist");
        vault.save_task(&task).unwrap();
        let model = fake_model(script(&task)).await;
        let mut models = vault.model_settings().unwrap();
        models.medium.connection.base_url = Some(model.endpoint.clone());
        vault.save_model_settings(&models).unwrap();

        let link = matrix_link();
        let connector = FakeConnector::new();
        let (inbox, inbox_rx) = mpsc::channel(32);
        let (stop, stop_rx) = watch::channel(false);
        let relay = tokio::spawn(relay::run_with(
            service.clone(),
            vault.clone(),
            link.clone(),
            connector.clone(),
            inbox_rx,
            stop_rx,
            timing,
        ));

        Self {
            service,
            vault,
            link,
            connector,
            task,
            inbox: Some(inbox),
            stop,
            relay: Some(relay),
            _dir: dir,
            _model: model,
        }
    }

    /// The owner types `text`, now.
    pub async fn say(&self, text: &str) {
        self.say_at(text, Timestamp::now()).await;
    }

    /// The owner typed `text` at `at`, and the bot only now hears of it.
    pub async fn say_at(&self, text: &str, at: Timestamp) {
        self.deliver(Incoming::Said { chat: room(), text: text.into(), at, reply_to: None }).await;
    }

    /// The owner types `text` as a reply to the message `to`, now.
    pub async fn say_replying(&self, text: &str, to: &MessageRef) {
        self.deliver(Incoming::Said {
            chat: room(),
            text: text.into(),
            at: Timestamp::now(),
            reply_to: Some(to.clone()),
        })
        .await;
    }

    /// Hear and speak through `speech`: Settings → Models' speech model and
    /// voice, both the fake.
    pub fn hear_through(&self, speech: &FakeSpeech) {
        use jatayu_core::speech::{
            SpeechConfig, SynthesiserConfig, TranscriberConfig, VoiceConfig,
        };
        let mut models = self.vault.model_settings().unwrap();
        models.speech = Some(SpeechConfig::new(TranscriberConfig::Compatible {
            base_url: speech.endpoint.clone(),
            model: "whisper-1".into(),
        }));
        models.voice = Some(VoiceConfig::new(SynthesiserConfig::Compatible {
            base_url: speech.endpoint.clone(),
            model: "tts-1".into(),
            voice: "alloy".into(),
        }));
        self.vault.save_model_settings(&models).unwrap();
    }

    /// The owner records a voice note, now.
    pub async fn speak_note(&self) {
        self.deliver(Incoming::Spoke {
            chat: room(),
            clip: voice_note(),
            duration: Some(Duration::from_millis(1_600)),
            reply_to: None,
            at: Timestamp::now(),
        })
        .await;
    }

    /// The owner taps `choice` on the message `question`.
    pub async fn choose(&self, question: &MessageRef, choice: Choice) {
        self.deliver(Incoming::Chose {
            chat: room(),
            question: question.clone(),
            choice,
            at: Timestamp::now(),
        })
        .await;
    }

    pub async fn deliver(&self, incoming: Incoming) {
        self.inbox
            .as_ref()
            .expect("the inbox is still open")
            .send(incoming)
            .await
            .expect("the relay is still reading its inbox");
    }

    /// Close the inbox and wait for the relay to finish what it has in hand --
    /// the point after which nothing more will happen, so a test can say what
    /// did not.
    pub async fn finish(&mut self) {
        drop(self.inbox.take());
        self.join().await;
    }

    /// Stop the relay, the way the supervisor does, and wait for it to end.
    pub async fn halt(&mut self) {
        self.stop.send_replace(true);
        self.join().await;
    }

    async fn join(&mut self) {
        if let Some(relay) = self.relay.take() {
            tokio::time::timeout(Duration::from_secs(30), relay)
                .await
                .expect("the relay ends")
                .expect("the relay does not panic");
        }
    }

    /// Every conversation in the vault, newest first.
    pub fn conversations(&self) -> Vec<Conversation> {
        self.vault.conversations(&ConversationQuery::default()).unwrap()
    }
}
