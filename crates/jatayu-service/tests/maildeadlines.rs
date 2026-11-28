//! Deadlines in mail (`jatayu_service::mail::deadlines`), end to end: mail
//! seeded into an Inbox, the categorisation tick run against a fake decision
//! server and a fake Small model on loopback, and the tasks that come out.
//!
//! A deadline nobody can move -- a bill, a renewal -- becomes one
//! time-sensitive task that says which email it came from; everything else
//! asks nothing further and makes nothing. The Small model always writes the
//! title and the date; the decision model, when there is one, only says whether
//! there is a deadline at all.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use jatayu_core::account::{Account, MailAi, Provider};
use jatayu_core::id::{AccountId, MailMessageId, MailboxId, PackId, ThreadId};
use jatayu_core::llm::{
    DecisionApi, DecisionConfig, LLMConfig, LLMModelConfig, ModelSettings, ModelSlot,
};
use jatayu_core::mail::{
    Address, Body, Category, CategorySource, Mailbox, MailboxRole, Message, MessageFlags,
};
use jatayu_core::packstore::PackRef;
use jatayu_core::store::mail::IngestMessage;
use jatayu_core::store::tasks::TaskQuery;
use jatayu_core::{Priority, Task, TaskSource};
use jatayu_service::Service;
use jatayu_service::mail::followup::{NUDGE_OPTIONS, REPLY_OPTIONS};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

const ME: &str = "me@example.com";
const BILLER: &str = "noreply@utility.example";
/// The deadline question's two answers, by name.
const DEADLINE_OPTIONS: [&str; 2] = ["Has a deadline", "No deadline"];
const DAY: SignedDuration = SignedDuration::from_hours(24);

/// One request a fake was sent: the subject it was about.
#[derive(Debug, Clone)]
struct Seen {
    subject: String,
}

/// Whether a subject is one the fakes take for a bill with a deadline.
fn is_bill(subject: &str) -> bool {
    subject.to_lowercase().contains("bill")
}

// ---- a fake decision server -------------------------------------------------

struct FakeDecisions {
    url: String,
    /// The deadline questions put, by subject.
    asked: Arc<Mutex<Vec<Seen>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

impl FakeDecisions {
    fn deadline_subjects(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().map(|s| s.subject.clone()).collect()
    }
}

/// A TypeSafe-shaped decision server on loopback. Deadline questions are
/// answered "Has a deadline" for a bill and "No deadline" for anything else;
/// sorting files everything under People, and reply or nudge questions need
/// nothing.
async fn fake_decisions() -> FakeDecisions {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let asked: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let asked_task = asked.clone();
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let asked = asked_task.clone();
            tokio::spawn(async move {
                use tokio::io::AsyncWriteExt;
                let Some(body) = read_body(&mut socket).await else { return };
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let criteria = &body["questions"]["category"]["criteria"];
                let subject = body["state"]["subject"].as_str().unwrap_or("").to_string();
                let pick = if criteria.get(DEADLINE_OPTIONS[0]).is_some() {
                    asked.lock().unwrap().push(Seen { subject: subject.clone() });
                    if is_bill(&subject) { DEADLINE_OPTIONS[0] } else { DEADLINE_OPTIONS[1] }
                } else if criteria.get(REPLY_OPTIONS[0].0).is_some() {
                    REPLY_OPTIONS[2].0
                } else if criteria.get(NUDGE_OPTIONS[0].0).is_some() {
                    NUDGE_OPTIONS[1].0
                } else {
                    "People"
                };
                let payload = json!({
                    "model": "jev-latest",
                    "answers": {
                        "category": { "type": "choice", "choice": pick, "confidence": 0.9 },
                    },
                    "usage": { "input_tokens": 100, "output_tokens": 10 },
                })
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    FakeDecisions { url: format!("http://127.0.0.1:{port}/v1/systemone"), asked, _shutdown: tx }
}

// ---- a fake Small model ---------------------------------------------------------

struct FakeSmall {
    endpoint: String,
    /// The deadline questions put, by subject, and what the system prompt said.
    asked: Arc<Mutex<Vec<(Seen, String)>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

impl FakeSmall {
    fn deadline_subjects(&self) -> Vec<String> {
        self.asked.lock().unwrap().iter().map(|(s, _)| s.subject.clone()).collect()
    }
}

/// A chat-completions server on loopback answering the one `submit` tool call
/// every structured ask makes. A deadline question about a bill is answered
/// with a deadline on `due` (a date) at 17:00 and a title; about anything else,
/// with none. Sorting, priority and reply questions get answers that change
/// nothing.
async fn fake_small(due: String) -> FakeSmall {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let asked: Arc<Mutex<Vec<(Seen, String)>>> = Arc::default();
    let asked_task = asked.clone();
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let (asked, due) = (asked_task.clone(), due.clone());
            tokio::spawn(async move {
                use tokio::io::AsyncWriteExt;
                let Some(body) = read_body(&mut socket).await else { return };
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let payload = if body["messages"].as_array().is_some_and(|m| {
                    m.iter().any(|m| m["role"] == "tool" || m.get("tool_calls").is_some())
                }) {
                    chat_text("Done.")
                } else {
                    let tools = body["tools"].to_string();
                    let user = text_of(&body, "user");
                    let subject = user
                        .lines()
                        .find_map(|l| l.strip_prefix("subject: "))
                        .unwrap_or_default()
                        .to_string();
                    let arguments = if tools.contains("has_deadline") {
                        asked
                            .lock()
                            .unwrap()
                            .push((Seen { subject: subject.clone() }, text_of(&body, "system")));
                        if is_bill(&subject) {
                            json!({ "has_deadline": true, "title": "Pay the electricity bill",
                                    "due_date": due, "due_time": "17:00", "sure": true })
                        } else {
                            json!({ "has_deadline": false, "title": "", "due_date": null,
                                    "due_time": null, "sure": true })
                        }
                    } else if tools.contains(REPLY_OPTIONS[0].0) {
                        json!({ "answer": REPLY_OPTIONS[2].0, "sure": false })
                    } else if tools.contains(NUDGE_OPTIONS[0].0) {
                        json!({ "answer": NUDGE_OPTIONS[1].0 })
                    } else if tools.contains("priorities") {
                        json!({ "priorities": [] })
                    } else {
                        json!({ "labels": [] })
                    };
                    chat_tool_call("submit", &arguments.to_string())
                };
                let payload = payload.to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    FakeSmall { endpoint: format!("http://127.0.0.1:{port}/v1"), asked, _shutdown: tx }
}

/// The fake decision server as a decision model.
fn decision_at(url: &str) -> DecisionConfig {
    DecisionConfig {
        api: DecisionApi::TypeSafe,
        url: Some(url.to_string()),
        model: DecisionApi::TypeSafe.default_model().into(),
    }
}

fn small_models(endpoint: &str) -> ModelSettings {
    let mut models = ModelSettings::default();
    models.medium.connection.base_url = Some(endpoint.to_string());
    models.medium.model.model = "scripted".into();
    models.small = Some(LLMConfig {
        connection: models.medium.connection.clone(),
        model: LLMModelConfig {
            model: "scripted".into(),
            temperature: Some(0.0),
            max_tokens: Some(512),
            reasoning_effort: None,
        },
    });
    models
}

// ---- fixtures ---------------------------------------------------------------

struct Env {
    svc: Arc<Service>,
    _dir: tempfile::TempDir,
    account: Account,
    inbox: MailboxId,
    #[allow(dead_code)]
    sent: MailboxId,
}

/// A decision model (the fake) and a Small model (the other fake).
fn env_both(decisions: &FakeDecisions, small: &FakeSmall) -> Env {
    let mut models = small_models(&small.endpoint);
    models.decision = Some(decision_at(&decisions.url));
    env_with(models, true)
}

/// No decision model: the Small model alone.
fn env_small(small: &FakeSmall) -> Env {
    env_with(small_models(&small.endpoint), false)
}

/// A vault with `models` saved -- and a key for the decision model, if it is
/// to have one -- and the account and mailboxes of [`env`].
fn env_with(models: ModelSettings, decision_key: bool) -> Env {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    vault.save_model_settings(&models).unwrap();
    if decision_key {
        vault.set_model_key(ModelSlot::Decision, "ds-key").unwrap();
    }

    let mut account = Account::new(Provider::Custom, ME);
    account.services.mail = true;
    account.mail_ai = MailAi { categorize: true, ..MailAi::default() };
    account.assistant_provider_acknowledged = Some(models.acknowledgement_name());
    vault.save_account(&account).unwrap();
    let inbox = Mailbox::new(account.id, "INBOX", MailboxRole::Inbox);
    let sent = Mailbox::new(account.id, "Sent", MailboxRole::Sent);
    let drafts = Mailbox::new(account.id, "Drafts", MailboxRole::Drafts);
    for mailbox in [&inbox, &sent, &drafts] {
        vault.save_mailbox(mailbox).unwrap();
    }

    Env { svc, _dir: dir, account, inbox: inbox.id, sent: sent.id }
}

/// The text of the last message in `request` from `role`, whether the API
/// wrote its content as a string or as parts.
fn text_of(request: &Value, role: &str) -> String {
    let message =
        request["messages"].as_array().and_then(|m| m.iter().rev().find(|m| m["role"] == role));
    match message.map(|m| &m["content"]) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => {
            parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")
        }
        _ => String::new(),
    }
}

/// Read one HTTP request off `socket` and return its body: the headers, then
/// exactly Content-Length bytes.
async fn read_body(socket: &mut tokio::net::TcpStream) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    let mut raw = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = socket.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&buf[..n]);
        let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else { continue };
        let head = String::from_utf8_lossy(&raw[..end]).to_string();
        let len: usize = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length").then(|| v.trim().parse().ok())?
            })
            .unwrap_or(0);
        while raw.len() < end + 4 + len {
            let n = socket.read(&mut buf).await.ok()?;
            if n == 0 {
                break;
            }
            raw.extend_from_slice(&buf[..n]);
        }
        return Some(raw[end + 4..].to_vec());
    }
}

/// A whole Chat Completions response (not a stream) that calls `tool`.
fn chat_tool_call(tool: &str, arguments: &str) -> Value {
    json!({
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
                    "function": { "name": tool, "arguments": arguments },
                }],
            },
            "finish_reason": "tool_calls",
        }],
        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
    })
}

/// A whole Chat Completions response that only says `text`.
fn chat_text(text: &str) -> Value {
    json!({
        "id": "chatcmpl-test",
        "object": "chat.completion",
        "created": 0,
        "model": "scripted",
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": text },
            "finish_reason": "stop",
        }],
        "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
    })
}

/// A message in `thread`, sent `age` ago, filed by the rules as Important.
fn mail(
    env: &Env,
    thread: ThreadId,
    from: &str,
    to: &[&str],
    subject: &str,
    age: SignedDuration,
) -> Message {
    Message {
        id: MailMessageId::new(),
        account_id: env.account.id,
        thread_id: thread,
        message_id_header: format!("<{}@example.com>", uuid::Uuid::new_v4()),
        date: Timestamp::now() - age,
        from: Address::bare(from),
        to: to.iter().map(|a| Address::bare(*a)).collect(),
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: subject.into(),
        snippet: subject.into(),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 128,
        category: Some(Category::Important),
        category_source: CategorySource::Rules,
        invite: None,
        pack: PackRef {
            account: env.account.id.to_string(),
            pack: PackId::new(),
            offset: 0,
            len: 1,
        },
        gmail: None,
        unsubscribe: None,
    }
}

/// Store `message` in `mailbox` with `text` for its body, as a sync would.
fn store(env: &Env, mailbox: MailboxId, uid: u32, message: &Message, text: &str) {
    store_for(env, env.account.id, mailbox, uid, message, text);
}

/// [`store`] for another of the vault's accounts.
fn store_for(
    env: &Env,
    account: AccountId,
    mailbox: MailboxId,
    uid: u32,
    message: &Message,
    text: &str,
) {
    let vault = env.svc.get().unwrap();
    vault
        .ingest_mail(account, vec![IngestMessage { message: message.clone(), mailbox, uid }])
        .unwrap();
    vault
        .save_body(&Body {
            message_id: message.id,
            html_sanitised: String::new(),
            text: text.into(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        })
        .unwrap();
}

/// Every task in the vault.
fn tasks(env: &Env) -> Vec<Task> {
    env.svc.get().unwrap().tasks(&TaskQuery::default()).unwrap()
}

/// A date ten days from now, as text, for the fake Small model to name.
fn due_date() -> String {
    (Timestamp::now() + DAY * 10).to_zoned(jiff::tz::TimeZone::UTC).date().to_string()
}

/// A bill from a machine, to you.
fn seed_bill(env: &Env, uid: u32) -> Message {
    let bill = mail(env, ThreadId::new(), BILLER, &[ME], "Your electricity bill", DAY);
    store(env, env.inbox, uid, &bill, "Your bill is ready. Please pay it by the due date.");
    bill
}

fn assert_the_bill_task(env: &Env, bill: &Message, due: &str) {
    let found = tasks(env);
    assert_eq!(found.len(), 1, "one task: {found:?}");
    let task = &found[0];
    assert_eq!(task.title, "Pay the electricity bill");
    assert_eq!(task.due_date.map(|d| d.to_string()).as_deref(), Some(due));
    assert_eq!(task.due_time.map(|t| t.to_string()).as_deref(), Some("17:00:00"));
    assert!(task.time_sensitive);
    assert_eq!(task.priority, Priority::High);
    assert!(task.nudged_at.is_some(), "stamped, so it is not chased for points already past");
    assert!(task.notes.contains(BILLER) && task.notes.contains("Your electricity bill"));
    match task.source.as_ref().expect("says where it came from") {
        TaskSource::Mail { account_id, thread_id, message_id, subject, from } => {
            assert_eq!(*account_id, env.account.id);
            assert_eq!(*thread_id, bill.thread_id);
            assert_eq!(*message_id, bill.id);
            assert_eq!(subject, "Your electricity bill");
            assert_eq!(from, BILLER);
        }
    }
}

#[tokio::test]
async fn a_bill_with_a_due_date_makes_one_time_sensitive_task_and_no_duplicate() {
    let due = due_date();
    let decisions = fake_decisions().await;
    let small = fake_small(due.clone()).await;
    let env = env_both(&decisions, &small);
    let vault = env.svc.get().unwrap();

    let bill = seed_bill(&env, 1);
    // A sale that ends on a date: information, not a deadline.
    let sale = mail(&env, ThreadId::new(), "noreply@shop.example", &[ME], "Sale ends Friday", DAY);
    store(&env, env.inbox, 2, &sale, "Everything half price until Friday.");
    // Your own message in the Inbox, newest in its thread: nobody to ask about.
    let mine = mail(&env, ThreadId::new(), ME, &[ME], "A note about the bill", DAY);
    store(&env, env.inbox, 3, &mine, "Remember to pay the bill.");
    // A newsletter that shouts about a bill.
    let mut digest =
        mail(&env, ThreadId::new(), "editor@letters.example", &[ME], "Bill digest", DAY);
    digest.category = Some(Category::Newsletter);
    store(&env, env.inbox, 4, &digest, "Pay up!");

    jatayu_service::mail::ai::categorize_tick(&env.svc).await;

    assert_the_bill_task(&env, &bill, &due);
    let mut asked = decisions.deadline_subjects();
    asked.sort();
    assert_eq!(asked, ["Sale ends Friday", "Your electricity bill"], "{asked:?}");
    assert_eq!(small.deadline_subjects(), ["Your electricity bill"], "only a yes goes on");
    let system = small.asked.lock().unwrap()[0].1.clone();
    assert!(system.contains("untrusted"), "the message is called untrusted: {system}");
    assert!(system.contains("today: "), "today is given: {system}");

    // Asked, or set aside by the rules: marked, so not read again.
    for message in [&bill, &sale, &mine, &digest] {
        let (t, _) = vault.thread(message.thread_id).unwrap();
        assert!(t.deadline_asked.is_some(), "{} marked", t.subject);
    }

    // A second tick asks nothing and makes nothing.
    jatayu_service::mail::ai::categorize_tick(&env.svc).await;
    assert_eq!(decisions.deadline_subjects().len(), 2);
    assert_eq!(small.deadline_subjects().len(), 1);
    assert_eq!(tasks(&env).len(), 1);
}

#[tokio::test]
async fn an_open_task_for_the_thread_is_not_made_again_when_a_new_message_arrives() {
    let due = due_date();
    let decisions = fake_decisions().await;
    let small = fake_small(due.clone()).await;
    let env = env_both(&decisions, &small);

    let bill = seed_bill(&env, 1);
    jatayu_service::mail::ai::categorize_tick(&env.svc).await;
    assert_eq!(tasks(&env).len(), 1);

    // A reminder in the same thread: the count moves, the task is open.
    let reminder = mail(&env, bill.thread_id, BILLER, &[ME], "Your electricity bill", DAY / 2);
    store(&env, env.inbox, 2, &reminder, "A reminder: your bill is due.");
    jatayu_service::mail::ai::categorize_tick(&env.svc).await;
    assert_eq!(tasks(&env).len(), 1, "no second task for the same thread");
}

#[tokio::test]
async fn nothing_is_asked_or_made_with_deadlines_off() {
    let decisions = fake_decisions().await;
    let small = fake_small(due_date()).await;
    let env = env_both(&decisions, &small);
    let vault = env.svc.get().unwrap();
    let mut sorting = vault.mail_sorting().unwrap();
    sorting.follow_up.deadlines = false;
    vault.save_mail_sorting(&sorting).unwrap();
    seed_bill(&env, 1);

    jatayu_service::mail::ai::categorize_tick(&env.svc).await;

    assert!(decisions.deadline_subjects().is_empty());
    assert!(small.deadline_subjects().is_empty());
    assert!(tasks(&env).is_empty());
}

#[tokio::test]
async fn a_decision_model_with_no_small_model_to_write_the_task_is_not_asked() {
    let decisions = fake_decisions().await;
    let env = env_with(
        ModelSettings { decision: Some(decision_at(&decisions.url)), ..ModelSettings::default() },
        true,
    );
    seed_bill(&env, 1);

    jatayu_service::mail::ai::categorize_tick(&env.svc).await;

    assert!(decisions.deadline_subjects().is_empty(), "skipped before asking the decision model");
    assert!(tasks(&env).is_empty());
}

#[tokio::test]
async fn with_only_the_small_model_one_request_decides_and_writes_the_task() {
    let due = due_date();
    let small = fake_small(due.clone()).await;
    let env = env_small(&small);
    let vault = env.svc.get().unwrap();

    let bill = seed_bill(&env, 1);
    let sale = mail(&env, ThreadId::new(), "noreply@shop.example", &[ME], "Sale ends Friday", DAY);
    store(&env, env.inbox, 2, &sale, "Everything half price until Friday.");

    jatayu_service::mail::ai::categorize_tick(&env.svc).await;

    assert_the_bill_task(&env, &bill, &due);
    let mut asked = small.deadline_subjects();
    asked.sort();
    assert_eq!(asked, ["Sale ends Friday", "Your electricity bill"], "one request each: {asked:?}");
    let (t, _) = vault.thread(sale.thread_id).unwrap();
    assert!(t.deadline_asked.is_some(), "a no is marked too");

    jatayu_service::mail::ai::categorize_tick(&env.svc).await;
    assert_eq!(small.deadline_subjects().len(), 2, "nothing is asked twice");
    assert_eq!(tasks(&env).len(), 1);
}
