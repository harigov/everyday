//! The nightly writing review, end to end against a fake Medium model: what
//! of the person's writing reaches it, what is kept of its answer, that one
//! day gets one review, and that nothing is read while writing is off or
//! there is too little to read.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use std::sync::atomic::{AtomicU32, Ordering};

use jatayu_core::Conversation;
use jatayu_core::account::{Account, MailAi, Provider};
use jatayu_core::agent::Message;
use jatayu_core::agent::growth::WritingKind;
use jatayu_core::id::RoutineRunId;
use jatayu_core::id::{MailMessageId, MailboxId, PackId, ThreadId};
use jatayu_core::mail::{
    Address, Body, Category, CategorySource, Mailbox, MailboxRole, MessageFlags,
};
use jatayu_core::packstore::PackRef;
use jatayu_core::store::mail::IngestMessage;
use jatayu_service::Service;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

// ---- a model that remembers ------------------------------------------------
//
// The same fake as `tests/mailvoicelearn.rs`'s: each file in `tests/` is its
// own binary.

struct FakeModel {
    endpoint: String,
    _shutdown: tokio::sync::watch::Sender<bool>,
    sent: Arc<Mutex<Vec<Value>>>,
}

impl FakeModel {
    /// Requests so far.
    fn asked(&self) -> usize {
        self.sent.lock().unwrap().len()
    }

    /// The system and user messages of the `n`th request.
    fn prompt(&self, n: usize) -> (String, String) {
        let sent = self.sent.lock().unwrap();
        let messages = sent[n]["messages"].as_array().unwrap().clone();
        let of = |role: &str| {
            messages
                .iter()
                .filter(|m| m["role"] == role)
                .map(|m| match &m["content"] {
                    Value::String(s) => s.clone(),
                    Value::Array(parts) => {
                        parts.iter().filter_map(|p| p["text"].as_str()).collect::<String>()
                    }
                    _ => String::new(),
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        (of("system"), of("user"))
    }
}

async fn fake_model(arguments: Value) -> FakeModel {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let sent = Arc::new(Mutex::new(Vec::new()));
    let sent_for_task = sent.clone();
    let reply = json!({
        "id": "chatcmpl-test",
        "object": "chat.completion",
        "created": 0,
        "model": "scripted",
        "choices": [{
            "index": 0,
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": { "name": "submit", "arguments": arguments.to_string() },
                }],
            },
            "finish_reason": "tool_calls",
        }],
        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
    })
    .to_string();

    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let sent = sent_for_task.clone();
            let reply = reply.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = vec![0u8; 64 * 1024];
                loop {
                    let n = socket.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    let Some(head_end) = text.find("\r\n\r\n") else { continue };
                    let length = text[..head_end]
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    if buf.len() >= head_end + 4 + length {
                        let body = &buf[head_end + 4..head_end + 4 + length];
                        sent.lock().unwrap().push(serde_json::from_slice(body).unwrap());
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });

    FakeModel { endpoint: format!("http://127.0.0.1:{port}/v1"), _shutdown: tx, sent }
}

// ---- fixtures --------------------------------------------------------------

fn answer() -> Value {
    json!({
        "patterns": [
            { "kind": "structure", "pattern": "The ask comes last", "count": 3, "of": 6,
              "channels": ["chat"], "examples": ["so, one more thing"],
              "suggestion": "Lead with the ask." },
            { "kind": "tone", "pattern": "Opens by apologising", "count": 2, "of": 6,
              "channels": ["chat"], "examples": ["sorry to bother you"],
              "suggestion": "Drop the apology." },
            { "kind": "grammar", "pattern": "Seen only once", "count": 1, "of": 6,
              "channels": ["chat"], "examples": [], "suggestion": "Nothing." }
        ],
        "promises": [
            { "what": "send Sam the deck", "to": "Sam", "due": "", "sample": "c2" },
            { "what": "ghost", "to": "", "due": "", "sample": "c99" }
        ]
    })
}

/// A vault with the assistant on, dreaming, and the Medium model at `endpoint`.
fn env(endpoint: &str) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let settings = jatayu_core::AgentSettings {
        enabled: true,
        dreaming: true,
        timezone: Some("UTC".into()),
        ..Default::default()
    };
    vault.save_agent_settings(&settings).unwrap();
    let mut models = jatayu_core::llm::ModelSettings::default();
    models.medium.connection.base_url = Some(endpoint.to_string());
    models.medium.model.model = "scripted".into();
    vault.save_model_settings(&models).unwrap();
    (svc, dir)
}

/// A conversation of the person's own, with `n` messages from them.
fn chat(svc: &Arc<Service>, n: usize) {
    let vault = svc.get().unwrap();
    let conversation = Conversation::new();
    vault.save_conversation(&conversation).unwrap();
    let messages: Vec<Message> = (1..=n)
        .map(|i| Message::user(conversation.id, format!("Sorry to bother you, message number {i}")))
        .collect();
    vault.save_messages(&messages).unwrap();
}

// ---- tests -----------------------------------------------------------------

#[tokio::test]
async fn a_review_is_made_and_kept_once_a_day() {
    let model = fake_model(answer()).await;
    let (svc, _dir) = env(&model.endpoint);
    chat(&svc, 6);
    let vault = svc.get().unwrap();

    let review = jatayu_service::agent::growth::writing::review(&svc, &vault)
        .await
        .expect("six messages are enough to read");
    assert_eq!(review.samples.chat, 6);
    assert_eq!(review.patterns.len(), 2, "the pattern seen once is not kept");
    assert_eq!(review.patterns[0].kind, WritingKind::Structure);
    assert_eq!(review.promises.len(), 1, "the promise citing an unknown sample is dropped");
    assert_eq!(review.promises[0].what, "send Sam the deck");
    let stored = vault.assistant_book().unwrap().growth.writing.expect("kept in the book");
    assert_eq!(stored, review);

    // What the model was told: their words under keys, fenced as written by
    // somebody else.
    let (system, user) = model.prompt(0);
    assert!(system.contains("Patterns."), "{system}");
    assert!(user.contains("[c1] written to their assistant"), "{user}");
    assert!(user.contains("message number 6"), "{user}");
    assert!(user.contains("END TEXT WRITTEN BY SOMEBODY ELSE"), "{user}");

    // The same day again: nothing is asked.
    let asked = model.asked();
    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
    assert_eq!(model.asked(), asked);
}

#[tokio::test]
async fn nothing_is_read_while_writing_is_off() {
    let model = fake_model(answer()).await;
    let (svc, _dir) = env(&model.endpoint);
    chat(&svc, 6);
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.growth.sources.writing = false;
    settings.growth.sources.follow_through = false;
    vault.save_agent_settings(&settings).unwrap();

    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
    assert_eq!(model.asked(), 0);
    assert!(vault.assistant_book().unwrap().growth.writing.is_none());
}

#[tokio::test]
async fn too_little_writing_and_a_routines_own_transcript_are_not_read() {
    let model = fake_model(answer()).await;
    let (svc, _dir) = env(&model.endpoint);
    let vault = svc.get().unwrap();
    chat(&svc, 4);
    // A routine's transcript: what it was told is not what they wrote.
    let run = Conversation { run_id: Some(RoutineRunId::new()), ..Conversation::new() };
    vault.save_conversation(&run).unwrap();
    let messages: Vec<Message> =
        (0..10).map(|i| Message::user(run.id, format!("Run prompt {i}"))).collect();
    vault.save_messages(&messages).unwrap();

    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
    assert_eq!(model.asked(), 0, "four of their own messages are too few to read");
}

#[tokio::test]
async fn what_they_said_aloud_is_not_read_as_writing() {
    let model = fake_model(answer()).await;
    let (svc, _dir) = env(&model.endpoint);
    let vault = svc.get().unwrap();
    chat(&svc, 4);
    // Six turns of a voice session in a chat of their own: what a recogniser
    // heard, so not counted -- four typed messages are too few to read.
    let voice = Conversation::new();
    vault.save_conversation(&voice).unwrap();
    let spoken: Vec<Message> = (0..6)
        .map(|i| Message { spoken: true, ..Message::user(voice.id, format!("said aloud {i}")) })
        .collect();
    vault.save_messages(&spoken).unwrap();
    assert!(vault.messages(voice.id).unwrap().iter().all(|m| m.spoken), "kept as spoken");

    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
    assert_eq!(model.asked(), 0, "spoken turns are not writing");
}

#[tokio::test]
async fn follow_through_alone_reads_for_promises_and_drops_the_patterns() {
    let model = fake_model(answer()).await;
    let (svc, _dir) = env(&model.endpoint);
    chat(&svc, 6);
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.growth.sources.writing = false;
    settings.growth.sources.follow_through = true;
    vault.save_agent_settings(&settings).unwrap();

    let review = jatayu_service::agent::growth::writing::review(&svc, &vault)
        .await
        .expect("promises are follow-through's, so it reads");
    assert!(review.patterns.is_empty(), "the model's patterns are dropped: {review:?}");
    assert_eq!(review.promises.len(), 1);
    let (system, _) = model.prompt(0);
    assert!(system.contains("return no patterns at all"), "{system}");

    // Neither on: nothing.
    let (svc, _dir) = env(&model.endpoint);
    chat(&svc, 6);
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.growth.sources.writing = false;
    settings.growth.sources.follow_through = false;
    vault.save_agent_settings(&settings).unwrap();
    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
}

// ---- mail ------------------------------------------------------------------

const OWN: &str = "hari@example.com";
static UID: AtomicU32 = AtomicU32::new(1);

fn ago(hours: i64) -> Timestamp {
    Timestamp::now() - SignedDuration::from_hours(hours)
}

/// An account that agrees to the Medium model, with Inbox and Sent.
fn mail_env(endpoint: &str) -> (Arc<Service>, tempfile::TempDir, Account, MailboxId, MailboxId) {
    let (svc, dir) = env(endpoint);
    let vault = svc.get().unwrap();
    let models = vault.model_settings().unwrap();
    let mut account = Account::new(Provider::Custom, OWN);
    account.services.mail = true;
    account.mail_ai = MailAi { writing: true, ..Default::default() };
    account.assistant_provider_acknowledged = Some(models.acknowledgement_name());
    vault.save_account(&account).unwrap();
    let mailbox = |name: &str, role| {
        let m = Mailbox::new(account.id, name, role);
        vault.save_mailbox(&m).unwrap();
        m.id
    };
    let (inbox, sent) = (mailbox("Inbox", MailboxRole::Inbox), mailbox("Sent", MailboxRole::Sent));
    (svc, dir, account, inbox, sent)
}

/// One message in `(mailbox, thread)`.
fn put(
    svc: &Arc<Service>,
    account: &Account,
    (mailbox, thread): (MailboxId, ThreadId),
    from: &str,
    to: &str,
    hours: i64,
    text: &str,
) {
    let vault = svc.get().unwrap();
    let message = jatayu_core::mail::Message {
        id: MailMessageId::new(),
        account_id: account.id,
        thread_id: thread,
        message_id_header: format!("<{}@example.com>", uuid::Uuid::new_v4()),
        date: ago(hours),
        from: Address::bare(from),
        to: vec![Address::bare(to)],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: "Hello".into(),
        snippet: String::new(),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 64,
        category: Some(Category::Important),
        category_source: CategorySource::Rules,
        invite: None,
        pack: PackRef { account: account.id.to_string(), pack: PackId::new(), offset: 0, len: 1 },
        gmail: None,
        unsubscribe: None,
    };
    let uid = UID.fetch_add(1, Ordering::Relaxed);
    vault
        .ingest_mail(account.id, vec![IngestMessage { message: message.clone(), mailbox, uid }])
        .unwrap();
    vault
        .save_body(&Body {
            message_id: message.id,
            html_sanitised: format!("<p>{text}</p>"),
            text: text.to_string(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        })
        .unwrap();
}

fn fill_mail(svc: &Arc<Service>, account: &Account, inbox: MailboxId, sent: MailboxId) {
    for i in 0..4 {
        let thread = ThreadId::new();
        put(svc, account, (inbox, thread), "dana@example.com", OWN, 30 + i, "Can you send it?");
        put(svc, account, (sent, thread), OWN, "dana@example.com", 29 + i, &format!("Reply {i}."));
    }
    // One they started: a promise could be made in it.
    put(
        svc,
        account,
        (sent, ThreadId::new()),
        OWN,
        "team@example.com",
        6,
        "I'll send the plan on Friday.",
    );
}

#[tokio::test]
async fn mail_they_started_is_read_with_their_replies_and_follows_the_mail_switch() {
    let model = fake_model(json!({
        "patterns": [],
        "promises": [{ "what": "send the plan", "to": "team", "due": "", "sample": "m1" }]
    }))
    .await;
    let (svc, _dir, account, inbox, sent) = mail_env(&model.endpoint);
    fill_mail(&svc, &account, inbox, sent);
    let vault = svc.get().unwrap();

    // Mail off: it is not read, and with nothing else there is nothing to read.
    let mut settings = vault.agent_settings().unwrap();
    settings.growth.sources.mail = false;
    vault.save_agent_settings(&settings).unwrap();
    assert!(jatayu_service::agent::growth::writing::review(&svc, &vault).await.is_none());
    assert_eq!(model.asked(), 0);

    settings.growth.sources.mail = true;
    vault.save_agent_settings(&settings).unwrap();
    let review = jatayu_service::agent::growth::writing::review(&svc, &vault)
        .await
        .expect("five pieces of mail");
    assert_eq!(review.samples.mail, 5);
    let (_, user) = model.prompt(0);
    assert!(user.contains("I'll send the plan on Friday."), "{user}");
    assert!(user.contains("Reply 0."), "{user}");
    // Newest first: the thread they started is m1, and the promise points at
    // its thread and account.
    assert_eq!(review.promises.len(), 1);
    assert!(review.promises[0].thread.is_some());
    assert_eq!(review.promises[0].account, Some(account.id));
    assert_eq!(review.mail_accounts, vec![account.id]);
}
