//! Sorting mail on a decision model (`jatayu_service::mail::sort`), end to
//! end against a fake decision server on loopback that speaks either
//! TypeSafe's or OpenAI's shape.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use jatayu_core::account::{Account, MailNotify, Provider};
use jatayu_core::id::{AccountId, MailMessageId, MailboxId, PackId, ThreadId};
use jatayu_core::llm::{DecisionApi, DecisionConfig, ModelSettings, ModelTier};
use jatayu_core::mail::{
    Address, Body, Category, CategorySource, Mailbox, MailboxRole, Message, MessageFlags, SortMark,
};
use jatayu_core::packstore::PackRef;
use jatayu_core::store::mail::IngestMessage;
use jatayu_service::ctx::Ctx;
use jatayu_service::{Change, EventSink, Kind, Notification, Service};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

// ---- a fake decision server -------------------------------------------------

/// One request the fake was sent: its `Authorization` header and body.
#[derive(Debug, Clone)]
struct Seen {
    authorization: Option<String>,
    body: Value,
}

struct FakeDecisions {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

impl FakeDecisions {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

/// The subject a request was about, in either shape.
fn subject_of(api: DecisionApi, body: &Value) -> String {
    match api {
        // A model on this computer is never posted to; TypeSafe's is the
        // shape llama.cpp's own server would take for one.
        DecisionApi::TypeSafe | DecisionApi::Local => {
            body["state"]["subject"].as_str().unwrap_or("").to_string()
        }
        DecisionApi::OpenAi | DecisionApi::Google | DecisionApi::Llm => body["input"]
            .as_str()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("subject: ")))
            .unwrap_or("")
            .to_string(),
    }
}

/// Whether the question offered `option` among its answers, in either shape.
fn offers(body: &Value, option: &str) -> bool {
    body["questions"]["category"]["criteria"].get(option).is_some()
        || body["questions"][0]["choices"]
            .as_array()
            .is_some_and(|c| c.iter().any(|c| c["value"] == option))
}

/// Answers "Receipts" for anything whose subject mentions an order and
/// "People" for everything else, in `api`'s shape -- and, asked whether a
/// stranger is waiting on a reply, "Cold outreach" for a pitch and "Needs
/// your reply" for anything else.
async fn fake_decisions(api: DecisionApi) -> FakeDecisions {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let seen_task = seen.clone();
    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                r = listener.accept() => r,
                _ = rx.changed() => break,
            };
            let Ok((mut socket, _)) = accepted else { break };
            let seen = seen_task.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut raw = Vec::new();
                let mut buf = vec![0u8; 16 * 1024];
                // Headers, then exactly Content-Length bytes of body.
                let (head, body) = loop {
                    let Ok(n) = socket.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let head = String::from_utf8_lossy(&raw[..end]).to_string();
                    let len: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())?
                        })
                        .unwrap_or(0);
                    while raw.len() < end + 4 + len {
                        let Ok(n) = socket.read(&mut buf).await else { return };
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..n]);
                    }
                    break (head, raw[end + 4..].to_vec());
                };
                let authorization = head.lines().find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.eq_ignore_ascii_case("authorization").then(|| v.trim().to_string())
                });
                let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                // A message the model will not take, every time it is asked.
                if subject_of(api, &body).to_lowercase().contains("refuse") {
                    seen.lock().unwrap().push(Seen { authorization, body });
                    let detail = r#"{"detail":[{"msg":"content not accepted"}]}"#;
                    let response = format!(
                        "HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{detail}",
                        detail.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.flush().await;
                    return;
                }
                let subject = subject_of(api, &body).to_lowercase();
                let pick = if offers(&body, "Cold outreach") {
                    if subject.contains("pitch") { "Cold outreach" } else { "Needs your reply" }
                } else if subject.contains("order") {
                    "Receipts"
                } else if subject.contains("sale") && offers(&body, "Promotions") {
                    "Promotions"
                } else if subject.contains("sale") || subject.contains("digest") {
                    "Newsletters"
                } else {
                    "People"
                };
                seen.lock().unwrap().push(Seen { authorization, body });
                let answer = match api {
                    DecisionApi::TypeSafe | DecisionApi::Local | DecisionApi::Google => json!({
                        "model": "jev-latest",
                        "answers": { "category": { "type": "choice", "choice": pick, "confidence": 0.9 } },
                        "usage": { "input_tokens": 100, "output_tokens": 10 },
                    }),
                    DecisionApi::OpenAi | DecisionApi::Llm => json!({
                        "answers": [{ "type": "choice", "name": "category", "choice": pick, "confidence": 0.9 }],
                    }),
                }
                .to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.flush().await;
            });
        }
    });
    let path = match api {
        DecisionApi::TypeSafe | DecisionApi::Local => "/v1/systemone",
        DecisionApi::OpenAi => "/v1/decisions",
        // Google's address is the API's base; `/decisions` is added to it.
        DecisionApi::Google => "/v1beta",
        DecisionApi::Llm => "/v1",
    };
    FakeDecisions { url: format!("http://127.0.0.1:{port}{path}"), seen, _shutdown: tx }
}

// ---- fixtures ---------------------------------------------------------------

/// A vault whose decision model is the fake, keyed, and an account that
/// allows sorting and has acknowledged exactly these endpoints.
fn env(api: DecisionApi, url: &str) -> (Arc<Service>, tempfile::TempDir, Account, MailboxId) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let models = ModelSettings {
        decision: Some(DecisionConfig {
            api,
            url: Some(url.to_string()),
            model: api.default_model().into(),
        }),
        ..ModelSettings::default()
    };
    vault.save_model_settings(&models).unwrap();
    vault.set_model_key(jatayu_core::llm::ModelSlot::Decision, "ds-key").unwrap();
    // Follow-ups ask the same model after sorting does, and these tests count
    // what sorting asks; tests/mailfollowup.rs is where those are counted.
    let mut sorting = vault.mail_sorting().unwrap();
    sorting.follow_up.on = false;
    vault.save_mail_sorting(&sorting).unwrap();

    let mut account = Account::new(Provider::Custom, "me@example.com");
    account.services.mail = true;
    account.mail_ai = jatayu_core::account::MailAi {
        categorize: true,
        summaries: false,
        auto_draft: false,
        writing: false,
    };
    account.assistant_provider_acknowledged = Some(models.acknowledgement_name());
    vault.save_account(&account).unwrap();
    let inbox = Mailbox::new(account.id, "INBOX", MailboxRole::Inbox);
    vault.save_mailbox(&inbox).unwrap();
    (svc, dir, account, inbox.id)
}

fn seed(
    svc: &Arc<Service>,
    account: AccountId,
    inbox: MailboxId,
    uid: u32,
    subject: &str,
    age: SignedDuration,
) -> Message {
    let vault = svc.get().unwrap();
    let message = Message {
        id: MailMessageId::new(),
        account_id: account,
        thread_id: ThreadId::new(),
        message_id_header: format!("<{}@example.com>", uuid::Uuid::new_v4()),
        date: Timestamp::now() - age,
        from: Address::bare("someone@example.com"),
        to: vec![Address::bare("me@example.com")],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: subject.into(),
        snippet: format!("About: {subject}"),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 128,
        // What the rules said at ingest. The decision model sorts mail the
        // rules already filed too.
        category: Some(Category::Important),
        category_source: CategorySource::Rules,
        invite: None,
        pack: PackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 1 },
        gmail: None,
        unsubscribe: None,
    };
    vault
        .ingest_mail(account, vec![IngestMessage { message: message.clone(), mailbox: inbox, uid }])
        .unwrap();
    vault
        .save_body(&Body {
            message_id: message.id,
            html_sanitised: String::new(),
            text: format!("Body of {subject}"),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        })
        .unwrap();
    message
}

const DAY: SignedDuration = SignedDuration::from_hours(24);

// ---- the tests ----------------------------------------------------------------

#[tokio::test]
async fn recent_mail_is_sorted_into_the_persons_own_categories_over_typesafe() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let order = seed(&svc, account.id, inbox, 1, "Your order has shipped", DAY);
    let lunch = seed(&svc, account.id, inbox, 2, "Lunch on Friday?", DAY * 2);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let vault = svc.get().unwrap();
    let (thread, _) = vault.thread(order.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Notification), "Receipts files under Notifications");
    assert_eq!(thread.sorted_as.as_ref().map(|s| s.category.as_str()), Some("receipts"));
    let (thread, _) = vault.thread(lunch.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Important));
    assert_eq!(thread.sorted_as.as_ref().map(|s| s.category.as_str()), Some("people"));

    let seen = fake.seen();
    assert_eq!(seen.len(), 2, "one request per thread");
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer ds-key"));
    let q = &seen[0].body["questions"]["category"];
    assert_eq!(q["type"], "choice");
    // Every category, by name, with the person's description as criteria.
    for name in [
        "Needs you",
        "People",
        "Newsletters",
        "Promotions",
        "Receipts",
        "Notifications",
        "Pitches",
        "Other",
    ] {
        assert!(q["criteria"][name].is_string(), "{name} offered: {q}");
    }
    assert!(seen[0].body["state"]["excerpt"].as_str().unwrap().starts_with("Body of"));

    // Asked once; a second tick has nothing new to ask about.
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    assert_eq!(fake.seen().len(), 2, "a sorted thread is not asked about again");
}

/// What was announced, and for each `Thread` change, how many notices had
/// gone out before it.
#[derive(Default)]
struct Told(Mutex<Vec<Notification>>, Mutex<Vec<usize>>);

impl EventSink for Told {
    fn notify(&self, notification: Notification) {
        // The account here has no password, so the sync task `unlocked`
        // starts for it asks for a sign-in -- not what these tests are about.
        if notification.key.as_deref().is_some_and(|k| k.starts_with("account:")) {
            return;
        }
        self.0.lock().unwrap().push(notification);
    }

    fn changed(&self, change: Change) {
        if change.kind == Kind::Thread {
            let notices = self.0.lock().unwrap().len();
            self.1.lock().unwrap().push(notices);
        }
    }
}

/// The subject each notification names: its body's first line, the message's
/// first words being the line after.
fn subjects(told: &Told) -> Vec<String> {
    told.0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|n| n.body.as_deref()?.lines().next().map(str::to_string))
        .collect()
}

/// A pass having stored `message` just now, as a sync would have.
fn arrived(svc: &Arc<Service>, message: &Message) {
    svc.mail_statuses().unwrap().note_arrival(&message.id.to_string(), svc.instant());
}

/// With a decision model on, the rules hardly ever say Priority and the small
/// model's pass does not run, so this is the only moment most mail is known to
/// be what somebody asked to hear about. It used to say nothing at all.
#[tokio::test]
async fn sorting_tells_you_about_what_it_files_where_you_asked_to_hear() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let order = seed(&svc, account.id, inbox, 1, "Your order has shipped", DAY);
    let lunch = seed(&svc, account.id, inbox, 2, "Lunch on Friday?", DAY);
    arrived(&svc, &order);
    arrived(&svc, &lunch);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let changes = told.1.lock().unwrap().clone();
    let told = told.0.lock().unwrap();
    assert_eq!(told.len(), 1, "the receipt is not what was asked for");
    // The subject, and the first words of the message under it.
    assert_eq!(told[0].body.as_deref(), Some("Lunch on Friday?\nAbout: Lunch on Friday?"));
    assert!(matches!(told[0].reach, jatayu_service::Reach::User));
    // An open Important tab is told to draw it before the banner names it,
    // not once every account has been sorted.
    assert_eq!(changes.first(), Some(&0), "the list hears first: {changes:?}");
}

/// Switching a model on files whatever is in the window, and an unread message
/// from this morning has been in the list all morning. It was sorted, not
/// delivered, however recent its date.
#[tokio::test]
async fn sorting_does_not_announce_mail_that_arrived_a_while_ago() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    seed(&svc, account.id, inbox, 1, "Lunch on Friday?", SignedDuration::from_mins(5));

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert_eq!(fake.seen().len(), 1, "it was sorted");
    assert!(told.0.lock().unwrap().is_empty(), "and nobody was told");
}

#[tokio::test]
async fn a_category_of_your_own_can_be_what_you_asked_to_hear_about() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, mut account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    account.mail_notify =
        MailNotify::Categories { tabs: Vec::new(), sorted: vec!["receipts".into()] };
    svc.get().unwrap().save_account(&account).unwrap();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let order = seed(&svc, account.id, inbox, 1, "Your order has shipped", DAY);
    let lunch = seed(&svc, account.id, inbox, 2, "Lunch on Friday?", DAY);
    arrived(&svc, &order);
    arrived(&svc, &lunch);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let told = told.0.lock().unwrap();
    assert_eq!(told.len(), 1);
    assert_eq!(
        told[0].body.as_deref(),
        Some("Your order has shipped\nAbout: Your order has shipped")
    );
}

/// A model that never answers: the tick still ends, the reminder it owes still
/// goes out on the next one, and the passes do not pile up behind the first.
#[tokio::test]
async fn a_slow_model_holds_up_neither_the_tick_nor_the_reminders() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/systemone", listener.local_addr().unwrap());
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counting = accepted.clone();
    // Takes the request and says nothing, for as long as the test runs.
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            held.push(stream);
        }
    });
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &url);
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    seed(&svc, account.id, inbox, 1, "Lunch on Friday?", DAY);

    let tick = std::time::Duration::from_secs(10);
    tokio::time::timeout(tick, jatayu_service::scheduler::tick(&svc))
        .await
        .expect("the tick does not wait for the model");
    for _ in 0..200 {
        if accepted.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 1, "the model was asked");

    // An event coming up, while the model still has not answered.
    let vault = svc.get().unwrap();
    let mut calendar = jatayu_core::calendar::Calendar::subscribed("Work", "https://example.com/w");
    calendar.origin = jatayu_core::calendar::CalendarOrigin::Account {
        account_id: account.id,
        remote_id: "primary".into(),
        remote_name: "Work".into(),
        source: jatayu_core::calendar::AccountCalendarSource::Google,
    };
    vault.save_calendar(&calendar).unwrap();
    let now = Timestamp::now();
    let start = now + SignedDuration::from_mins(5);
    let day = |at: Timestamp| at.to_zoned(jiff::tz::TimeZone::system()).date();
    let event = jatayu_core::calendar::Event {
        id: jatayu_core::id::EventId::new(),
        calendar_id: calendar.id,
        uid: "standup".into(),
        title: "Stand-up".into(),
        description: String::new(),
        location: String::new(),
        start,
        end: start + SignedDuration::from_mins(30),
        local_date: day(start),
        end_date: day(start),
        tz: "UTC".into(),
        all_day: false,
        status: jatayu_core::calendar::EventStatus::Confirmed,
        organizer: String::new(),
        attendees: Vec::new(),
        guests: Vec::new(),
        url: String::new(),
        busy: true,
        series: None,
        own: None,
        alerts: None,
        updated_at: now,
    };
    vault
        .sync_account_calendar(
            calendar.id,
            std::slice::from_ref(&event),
            &[],
            jatayu_core::calendar::AccountSyncCursor::default(),
        )
        .unwrap();

    tokio::time::timeout(tick, jatayu_service::scheduler::tick(&svc))
        .await
        .expect("and neither does the next one");
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    assert_eq!(
        accepted.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the last passes are still going, so no second lot was started"
    );
    let told = told.0.lock().unwrap();
    assert!(told.iter().any(|n| n.title == "Stand-up"), "the reminder went out: {told:?}");
}

#[tokio::test]
async fn the_openai_shape_sorts_the_same_way() {
    let fake = fake_decisions(DecisionApi::OpenAi).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::OpenAi, &fake.url);
    let order = seed(&svc, account.id, inbox, 1, "Order 1234 receipt", DAY);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let (thread, _) = svc.get().unwrap().thread(order.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Notification));
    let seen = fake.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].body["model"], "gpt-6-luna");
    let q = &seen[0].body["questions"][0];
    assert_eq!(q["name"], "category");
    assert_eq!(
        q["choices"].as_array().unwrap().len(),
        8,
        "the starting list has Pitches and Promotions"
    );
}

#[tokio::test]
async fn older_mail_waits_until_somebody_asks() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let recent = seed(&svc, account.id, inbox, 1, "Recent order", DAY * 3);
    let old = seed(&svc, account.id, inbox, 2, "Old order", DAY * 200);

    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let vault = svc.get().unwrap();
    assert!(vault.thread(recent.thread_id).unwrap().0.sorted_as.is_some());
    assert!(
        vault.thread(old.thread_id).unwrap().0.sorted_as.is_none(),
        "mail older than the window is not sorted unasked"
    );
    assert_eq!(fake.seen().len(), 1);

    let view = svc
        .call(Ctx::local(), "sort_older_mail", json!({ "days": 365 }))
        .await
        .expect("sort_older_mail");
    assert_eq!(view["older"].as_array().unwrap().len(), 1, "{view}");

    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let (thread, _) = vault.thread(old.thread_id).unwrap();
    assert_eq!(thread.sorted_as.map(|s| s.category), Some("receipts".to_string()));
    assert_eq!(fake.seen().len(), 2, "the recent thread was not asked again");

    // The sort reached the end of the year and finished.
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let view = svc.call(Ctx::local(), "mail_sorting", json!({})).await.unwrap();
    assert!(view["older"].as_array().unwrap().is_empty(), "{view}");
}

/// What Hari saw: shops' sales sorted as newsletters, because the starting
/// Newsletters category took "marketing and promotions". A list from before
/// Promotions had a category of its own reads with them now, and what the
/// model sorted as Newsletters before then is asked about once more: the sale
/// goes to Promotions, the digest stays, and mail sorted elsewhere -- or as a
/// newsletter since -- is not asked about at all.
#[tokio::test]
async fn newsletters_sorted_before_promotions_are_asked_about_once_more() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let vault = svc.get().unwrap();
    let mut before = vault.mail_sorting().unwrap();
    before.categories.retain(|c| c.id != "promotions");
    let newsletters = before.categories.iter_mut().find(|c| c.id == "newsletters").unwrap();
    newsletters.description = "Mail you subscribed to or were added to a list for: newsletters, \
                               digests, blog posts, announcements, marketing and promotions."
        .into();
    vault.save_mail_sorting(&before).unwrap();
    assert!(vault.mail_sorting().unwrap().by_id("promotions").is_some(), "read with them");

    // Sorted under that list, in November: both as newsletters, the order as
    // a receipt. And a newsletter sorted with Promotions on offer already.
    let november = Timestamp::constant(1_793_500_000, 0);
    let sale = seed(&svc, account.id, inbox, 1, "Spring sale", DAY);
    let digest = seed(&svc, account.id, inbox, 2, "Weekly digest", DAY * 2);
    let order = seed(&svc, account.id, inbox, 3, "Your order has shipped", DAY * 3);
    let since = seed(&svc, account.id, inbox, 4, "Sale digest", DAY * 4);
    for (message, tab, category, at) in [
        (&sale, Category::Newsletter, "newsletters", november),
        (&digest, Category::Newsletter, "newsletters", november),
        (&order, Category::Notification, "receipts", november),
        (&since, Category::Newsletter, "newsletters", Timestamp::now()),
    ] {
        assert!(vault.sort_mail_message(message.id, tab, category).unwrap());
        let mark = SortMark { message_count: 1, at };
        vault.set_thread_ai_sorted(message.thread_id, mark).unwrap();
    }

    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let (thread, _) = vault.thread(sale.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Promotion));
    assert_eq!(thread.sorted_as.map(|s| s.category), Some("promotions".to_string()));
    let (thread, _) = vault.thread(digest.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Newsletter));
    let asked: Vec<String> =
        fake.seen().iter().map(|s| subject_of(DecisionApi::TypeSafe, &s.body)).collect();
    assert_eq!(asked.len(), 2, "only what was sorted as a newsletter before: {asked:?}");
    assert!(asked.iter().all(|s| !s.contains("order") && !s.contains("Sale digest")), "{asked:?}");

    // Asked now, so not again.
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    assert_eq!(fake.seen().len(), 2, "once");
}

#[tokio::test]
async fn a_persons_own_filing_is_left_alone_and_costs_no_request() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let msg = seed(&svc, account.id, inbox, 1, "Order from a friend", DAY);
    let vault = svc.get().unwrap();
    vault.set_thread_priority(msg.thread_id, true).unwrap();

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert_eq!(vault.thread(msg.thread_id).unwrap().0.category, Some(Category::Priority));
    assert!(fake.seen().is_empty(), "nothing to ask: the answer could not be used");
}

#[tokio::test]
async fn a_decision_model_with_no_key_sorts_nothing_rather_than_falling_back() {
    // The fake stands in for the small model here: anything posted to it
    // means sorting fell back to Small.
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let vault = svc.get().unwrap();
    let mut models = vault.model_settings().unwrap();
    models.decision = Some(DecisionConfig {
        api: DecisionApi::TypeSafe,
        url: Some("https://decisions.example.invalid/v1/systemone".into()),
        model: "jev-latest".into(),
    });
    let small_url = fake.url.trim_end_matches("/v1/systemone").to_string() + "/v1";
    models.small = Some(jatayu_core::llm::LLMConfig {
        connection: jatayu_core::llm::LLMProviderConfig {
            base_url: Some(small_url),
            ..Default::default()
        },
        model: jatayu_core::llm::LLMModelConfig::quick(),
    });
    vault.save_model_settings(&models).unwrap();
    let mut account = vault.account(account.id).unwrap();
    account.assistant_provider_acknowledged = Some(models.acknowledgement_name());
    vault.save_account(&account).unwrap();
    assert!(vault.decision_access().is_err(), "a remote decision model needs a key");
    assert!(vault.model_access(ModelTier::Small).is_ok(), "the small model could be asked");
    let msg = seed(&svc, account.id, inbox, 1, "Your order", DAY);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert!(fake.seen().is_empty(), "the small model was not asked instead");
    let (thread, _) = vault.thread(msg.thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Important), "left as the rules filed it");
}

#[tokio::test]
async fn the_categories_are_saved_and_checked() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, _account, _inbox) = env(DecisionApi::TypeSafe, &fake.url);

    let view = svc.call(Ctx::local(), "mail_sorting", json!({})).await.unwrap();
    assert_eq!(view["sorting"]["windowDays"], 30);
    assert!(view["decisionModel"].as_str().unwrap().starts_with("jev-latest at http://127.0.0.1"));

    let mut sorting = view["sorting"].clone();
    sorting["categories"][1]["name"] = json!("Needs you");
    let err = svc
        .call(Ctx::local(), "save_mail_sorting", json!({ "sorting": sorting }))
        .await
        .unwrap_err();
    assert!(err.message.contains("two categories"), "{}", err.message);

    let mine = json!({
        "categories": [
            { "id": "travel", "name": "Travel", "description": "Flights and hotels.", "treatAs": "important" },
            { "id": "rest", "name": "Everything else", "treatAs": "other" },
        ],
        "windowDays": 7,
    });
    let view =
        svc.call(Ctx::local(), "save_mail_sorting", json!({ "sorting": mine })).await.unwrap();
    assert_eq!(view["sorting"]["categories"][0]["name"], "Travel");
    assert_eq!(view["sorting"]["windowDays"], 7);
}

#[tokio::test]
async fn a_message_the_model_will_not_take_is_passed_not_retried_forever() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let bad = seed(&svc, account.id, inbox, 1, "Please refuse me", DAY);
    let good = seed(&svc, account.id, inbox, 2, "Your order", DAY * 2);

    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let vault = svc.get().unwrap();
    assert!(vault.thread(good.thread_id).unwrap().0.sorted_as.is_some());
    let (thread, _) = vault.thread(bad.thread_id).unwrap();
    assert!(thread.sorted_as.is_none());
    assert!(thread.ai_sorted.is_some(), "marked asked, so it is not asked again");
    assert_eq!(fake.seen().len(), 2);

    jatayu_service::mail::ai::categorize_tick(&svc).await;
    assert_eq!(fake.seen().len(), 2, "the refused message costs no second request");

    // Nor does it stop an older sort getting past it.
    svc.call(Ctx::local(), "sort_older_mail", json!({ "days": 365, "again": true })).await.unwrap();
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let view = svc.call(Ctx::local(), "mail_sorting", json!({})).await.unwrap();
    assert!(view["older"].as_array().unwrap().is_empty(), "the re-sort finished: {view}");
    assert_eq!(fake.seen().len(), 4, "each asked once more by the re-sort, then done");
}

#[tokio::test]
async fn a_thread_the_small_model_already_looked_at_is_still_sorted() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let msg = seed(&svc, account.id, inbox, 1, "Your order", DAY);
    let vault = svc.get().unwrap();
    // What months of sorting on Small leave behind.
    vault.set_thread_ai_categorize_asked(msg.thread_id, 1).unwrap();

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert_eq!(fake.seen().len(), 1);
    assert!(vault.thread(msg.thread_id).unwrap().0.sorted_as.is_some());
}

#[tokio::test]
async fn a_stopped_or_restarted_sort_is_not_written_back_over() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, _inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.call(Ctx::local(), "sort_older_mail", json!({ "days": 365 })).await.unwrap();
    let first = svc.mail_older_sort(account.id).unwrap();

    // Restarted -- with `again` this time -- while a tick holds the first.
    svc.call(Ctx::local(), "sort_older_mail", json!({ "again": true })).await.unwrap();
    svc.update_mail_older_sort(account.id, first.run, |s| {
        s.asked += 40;
        true
    });
    let now = svc.mail_older_sort(account.id).unwrap();
    assert!(now.again && now.since.is_none() && now.asked == 0, "the new run stands: {now:?}");

    // Stopped while a tick holds it: it stays stopped.
    svc.call(Ctx::local(), "stop_sorting_older_mail", json!({})).await.unwrap();
    svc.update_mail_older_sort(account.id, now.run, |_| true);
    assert!(svc.mail_older_sort(account.id).is_none());
}

#[tokio::test]
async fn switching_the_decision_model_off_ends_a_sort_of_older_mail() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, _inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.call(Ctx::local(), "sort_older_mail", json!({})).await.unwrap();
    assert!(svc.mail_older_sort(account.id).is_some());

    let vault = svc.get().unwrap();
    let mut models = vault.model_settings().unwrap();
    models.decision = None;
    vault.save_model_settings(&models).unwrap();
    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert!(svc.mail_older_sort(account.id).is_none(), "not shown as running any more");
}

// ---- strangers, and new mail sorted first --------------------------------------

/// A message in `like`'s thread from the account itself, a day before it: what
/// makes a thread one you have written in.
fn seed_own_reply_before(svc: &Arc<Service>, inbox: MailboxId, like: &Message) {
    let vault = svc.get().unwrap();
    let mut own = like.clone();
    own.id = MailMessageId::new();
    own.message_id_header = format!("<{}@example.com>", uuid::Uuid::new_v4());
    own.from = Address::bare("me@example.com");
    own.to = vec![like.from.clone()];
    own.date = like.date - DAY;
    own.subject = format!("Re: {}", like.subject);
    vault
        .ingest_mail(like.account_id, vec![IngestMessage { message: own, mailbox: inbox, uid: 99 }])
        .unwrap();
}

/// A stranger the model files under People is asked about once more -- are
/// they waiting on you, or reaching out cold? -- and only a real question is
/// announced. Both are still sorted.
#[tokio::test]
async fn a_stranger_is_announced_only_when_the_model_says_they_are_waiting_on_you() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let pitch = seed(&svc, account.id, inbox, 1, "A quick pitch for your team", DAY);
    let question = seed(&svc, account.id, inbox, 2, "Could you review the draft?", DAY);
    arrived(&svc, &pitch);
    arrived(&svc, &question);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let bodies = subjects(&told);
    assert_eq!(bodies, ["Could you review the draft?"]);
    let vault = svc.get().unwrap();
    let (thread, _) = vault.thread(pitch.thread_id).unwrap();
    assert_eq!(thread.sorted_as.as_ref().map(|s| s.category.as_str()), Some("people"));
    let asked: Vec<bool> = fake.seen().iter().map(|s| offers(&s.body, "Cold outreach")).collect();
    assert_eq!(asked.iter().filter(|a| **a).count(), 2, "each stranger asked once more: {asked:?}");
}

/// Somebody in a thread you have written in is not a stranger: announced as
/// soon as it is sorted, with no second question.
#[tokio::test]
async fn a_reply_in_your_own_thread_needs_no_second_question() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let reply = seed(&svc, account.id, inbox, 1, "A quick pitch, as you asked", DAY);
    seed_own_reply_before(&svc, inbox, &reply);
    arrived(&svc, &reply);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let bodies = subjects(&told);
    assert_eq!(bodies, ["A quick pitch, as you asked"]);
    assert!(fake.seen().iter().all(|s| !offers(&s.body, "Cold outreach")));
}

/// The new-mail lane sorts exactly the threads it is handed, even when older
/// unsorted mail is waiting above the share a tick would take, and announces
/// each as its answer comes in.
#[tokio::test]
async fn new_mail_is_sorted_on_its_own_ahead_of_the_backlog() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    for uid in 1..=5 {
        seed(&svc, account.id, inbox, uid, &format!("Backlog {uid}"), DAY * 2);
    }
    let new = seed(&svc, account.id, inbox, 10, "Your order has shipped", SignedDuration::ZERO);
    arrived(&svc, &new);
    let mut account = account;
    account.mail_notify =
        MailNotify::Categories { tabs: vec![Category::Notification], sorted: Vec::new() };
    svc.get().unwrap().save_account(&account).unwrap();

    jatayu_service::mail::ai::sort_new_mail(&svc, account.id, vec![new.id]).await;

    assert_eq!(fake.seen().len(), 1, "only the new thread was asked about");
    assert_eq!(subject_of(DecisionApi::TypeSafe, &fake.seen()[0].body), "Your order has shipped");
    let bodies = subjects(&told);
    assert_eq!(bodies, ["Your order has shipped"]);

    // Asked once: the minute's sorting finds it done and takes the backlog.
    jatayu_service::mail::ai::categorize_tick(&svc).await;
    let subjects: Vec<String> =
        fake.seen().iter().map(|s| subject_of(DecisionApi::TypeSafe, &s.body)).collect();
    assert_eq!(subjects.iter().filter(|s| s.as_str() == "Your order has shipped").count(), 1);
    assert_eq!(subjects.len(), 6, "{subjects:?}");
}

/// With follow-ups on, the answer that let a stranger's mail be announced is
/// the thread's follow-up too: the top of the Inbox says what the notification
/// said, and the follow-up pass that runs next does not ask again.
#[tokio::test]
async fn a_strangers_answer_is_their_follow_up_and_is_not_asked_twice() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    let vault = svc.get().unwrap();
    let mut sorting = vault.mail_sorting().unwrap();
    sorting.follow_up.on = true;
    vault.save_mail_sorting(&sorting).unwrap();
    svc.unlocked();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let question = seed(&svc, account.id, inbox, 1, "Could you review the draft?", DAY);
    arrived(&svc, &question);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    assert_eq!(told.0.lock().unwrap().len(), 1);
    let (thread, _) = vault.thread(question.thread_id).unwrap();
    assert_eq!(
        thread.follow_up.map(|f| f.kind),
        Some(jatayu_core::mail::FollowUpKind::Reply),
        "waiting on your reply, at the top of the Inbox"
    );
    let asked = fake.seen().iter().filter(|s| offers(&s.body, "Cold outreach")).count();
    assert_eq!(asked, 1, "asked once, by the notification, not again by the follow-up pass");
}

/// "Categories I choose" means what was ticked: a stranger filed under one is
/// announced as the person asked, with no second question.
#[tokio::test]
async fn a_category_you_ticked_is_announced_for_strangers_too() {
    let fake = fake_decisions(DecisionApi::TypeSafe).await;
    let (svc, _dir, mut account, inbox) = env(DecisionApi::TypeSafe, &fake.url);
    svc.unlocked();
    account.mail_notify =
        MailNotify::Categories { tabs: Vec::new(), sorted: vec!["people".into()] };
    svc.get().unwrap().save_account(&account).unwrap();
    let told = Arc::new(Told::default());
    svc.set_events(told.clone());
    let pitch = seed(&svc, account.id, inbox, 1, "A quick pitch for your team", DAY);
    arrived(&svc, &pitch);

    jatayu_service::mail::ai::categorize_tick(&svc).await;

    let bodies = subjects(&told);
    assert_eq!(bodies, ["A quick pitch for your team"]);
    assert!(fake.seen().iter().all(|s| !offers(&s.body, "Cold outreach")));
}
