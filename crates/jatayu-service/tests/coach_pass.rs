//! The coach's deep pass and its commands, end to end against a fake model:
//! what the digest says, what the pass is offered, how the day's passes are
//! budgeted, and the commands Settings → Coach calls.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use jatayu_core::coach::prompts::COACH_RUN;
use jatayu_core::routine::Outcome;
use jatayu_core::store::routines::RunQuery;
use jatayu_service::{Ctx, Service};
use serde_json::{Value, json};

/// Holds the tests in this file to one at a time: the idle guard and the
/// scheduler's wake are process-wide.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A model on loopback that calls `tool` once (when named) and then says
/// `then`. `requests` collects each call's body.
struct FakeModel {
    endpoint: String,
    requests: Arc<Mutex<Vec<Value>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

async fn fake_model(tool: Option<(&'static str, &'static str)>, then: &'static str) -> FakeModel {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let requests: Arc<Mutex<Vec<Value>>> = Arc::default();
    tokio::spawn({
        let requests = requests.clone();
        async move {
            loop {
                let accepted = tokio::select! {
                    r = listener.accept() => r,
                    _ = rx.changed() => break,
                };
                let Ok((mut socket, _)) = accepted else { break };
                let requests = requests.clone();
                tokio::spawn(async move {
                    use tokio::io::{AsyncReadExt, AsyncWriteExt};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut chunk = vec![0u8; 64 * 1024];
                    loop {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(at) = find_body(&buf)
                            && buf.len() - at >= content_length(&buf[..at])
                        {
                            break;
                        }
                    }
                    let mut after_tool = false;
                    if let Some(at) = find_body(&buf)
                        && let Ok(json) = serde_json::from_slice::<Value>(&buf[at..])
                    {
                        after_tool = json["messages"]
                            .as_array()
                            .is_some_and(|m| m.iter().any(|m| m["role"] == "tool"));
                        requests.lock().unwrap().push(json);
                    }
                    let body = match tool {
                        Some((name, arguments)) if !after_tool => {
                            reply("", Some((name, arguments)))
                        }
                        _ => reply(then, None),
                    };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.flush().await;
                });
            }
        }
    });
    FakeModel { endpoint: format!("http://127.0.0.1:{port}/v1"), requests, _shutdown: tx }
}

fn content_length(head: &[u8]) -> usize {
    String::from_utf8_lossy(head)
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.trim().eq_ignore_ascii_case("content-length").then(|| value.trim().parse().ok())?
        })
        .unwrap_or(0)
}

fn find_body(raw: &[u8]) -> Option<usize> {
    raw.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn reply(text: &str, call: Option<(&str, &str)>) -> String {
    let mut out = String::new();
    let mut frame = |delta: Value, finish: Option<&str>| {
        let chunk = json!({
            "id": "chatcmpl-test", "object": "chat.completion.chunk", "created": 0,
            "model": "scripted",
            "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
        });
        out.push_str(&format!("data: {chunk}\n\n"));
    };
    match call {
        Some((tool, arguments)) => {
            frame(
                json!({ "role": "assistant", "tool_calls": [{
                    "index": 0, "id": "call_1", "type": "function",
                    "function": { "name": tool, "arguments": arguments },
                }]}),
                None,
            );
            frame(json!({}), Some("tool_calls"));
        }
        None => {
            frame(json!({ "role": "assistant", "content": text }), None);
            frame(json!({}), Some("stop"));
        }
    }
    out.push_str("data: [DONE]\n\n");
    out
}

/// A vault with the assistant pointed at `endpoint` and the coach on, with
/// `max_deep` passes a day and no quick looks.
async fn env(endpoint: &str, max_deep: u32) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let settings = jatayu_core::AgentSettings {
        enabled: true,
        timezone: Some("UTC".into()),
        ..Default::default()
    };
    vault.save_agent_settings(&settings).unwrap();
    let mut models = jatayu_core::llm::ModelSettings::default();
    models.medium.connection.base_url = Some(endpoint.to_string());
    models.large = None;
    models.medium.model.model = "scripted".into();
    vault.save_model_settings(&models).unwrap();

    let mut coach = call(&svc, "coach_view", json!({})).await["settings"].clone();
    coach["on"] = json!(true);
    coach["charter"] = json!("Be blunt with me, and leave my weekends alone.");
    coach["maxDeep"] = json!(max_deep);
    coach["maxChecks"] = json!(4);
    call(&svc, "save_coach_settings", json!({ "settings": coach })).await;
    (svc, dir)
}

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The requests that were a coach pass's, found by the digest in them.
fn coach_requests(model: &FakeModel) -> Vec<Value> {
    model
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.to_string().contains(jatayu_service::coach::digest::DIGEST_MARKER))
        .cloned()
        .collect()
}

fn tool_names(request: &Value) -> Vec<String> {
    request["tools"]
        .as_array()
        .map(|tools| {
            tools
                .iter()
                .filter_map(|t| t["function"]["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn the_digest_has_its_marker_its_headings_and_a_fence() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let digest = jatayu_service::coach::digest::digest(&svc, &vault);
    for heading in [
        "Now",
        "Their charter for you",
        "Their priorities",
        "The picture as it stands",
        "Goals and projects",
        "Habits",
        "Karma",
        "Stuck",
        "Calendar today and tomorrow",
        "Yesterday",
        "Their rhythm",
        "Your contacts",
        "Today's thread so far",
    ] {
        assert!(digest.contains(&format!("## {heading}\n")), "no {heading:?} in {digest}");
    }

    let nightly =
        jatayu_service::coach::digest::prompt(&svc, &vault, None, "  Weekends are mine.  ");
    let (head, body) = nightly.split_once(jatayu_service::coach::digest::DIGEST_MARKER).unwrap();
    assert!(head.contains(jatayu_core::coach::prompts::PLAYBOOK));
    assert!(head.contains(jatayu_core::coach::prompts::NIGHTLY));
    assert!(head.contains("Weekends are mine."), "their paragraph stays above the marker");
    assert!(body.contains("## Now"));
    assert!(body.contains("## Today's thread so far"));
    assert!(body.trim_start().starts_with("[["), "fenced as written by somebody else: {body}");
    assert!(body.trim_end().ends_with("END TEXT WRITTEN BY SOMEBODY ELSE ]]"), "{body}");

    let woke = jatayu_core::coach::Woke::MeetingEnded { title: "Planning".into() };
    let daytime = jatayu_service::coach::digest::prompt(&svc, &vault, Some(&woke), "");
    assert!(daytime.contains(jatayu_core::coach::prompts::DAYTIME));
    assert!(!daytime.contains(jatayu_core::coach::prompts::NIGHTLY));
    assert!(daytime.contains("A meeting just ended: Planning"));
}

#[tokio::test]
async fn a_digest_carries_what_the_person_said_and_kept() {
    let (svc, _dir) = support::vault::service(None);
    call(&svc, "set_priority", json!({ "horizon": "week", "text": "Ship the beta" })).await;
    let vault = svc.get().unwrap();
    let digest = jatayu_service::coach::digest::digest(&svc, &vault);
    assert!(digest.contains("Ship the beta"), "{digest}");
}

#[tokio::test]
async fn the_commands_keep_the_settings_priorities_and_pauses() {
    let _serial = SERIAL.lock().await;
    let (svc, _dir) = support::vault::service(None);

    let view = call(&svc, "coach_view", json!({})).await;
    assert_eq!(view["settings"]["on"], false);
    assert!(view["routineId"].is_null());

    // Switched on: its routine is made and enabled, and the view says where.
    let mut settings = view["settings"].clone();
    settings["on"] = json!(true);
    let stored = call(&svc, "save_coach_settings", json!({ "settings": settings })).await;
    assert_eq!(stored["on"], true);
    let vault = svc.get().unwrap();
    let routine = vault.coach_routine().unwrap().expect("made on first switching on");
    assert!(routine.enabled);
    let view = call(&svc, "coach_view", json!({})).await;
    assert_eq!(view["routineId"], json!(routine.id));

    // Off again: the routine stays, switched off.
    let mut settings = view["settings"].clone();
    settings["on"] = json!(false);
    call(&svc, "save_coach_settings", json!({ "settings": settings })).await;
    assert!(!vault.coach_routine().unwrap().unwrap().enabled);

    let current =
        call(&svc, "set_priority", json!({ "horizon": "month", "text": "Finish the move" })).await;
    assert_eq!(current["month"]["text"], "Finish the move");
    let view = call(&svc, "coach_view", json!({})).await;
    assert_eq!(view["stated"]["month"]["text"], "Finish the move");
    let current = call(&svc, "set_priority", json!({ "horizon": "month", "text": "" })).await;
    assert!(current["month"].is_null());

    let pauses = json!([
        { "from": "2026-12-20", "to": "2026-12-27", "why": "Away" },
        { "from": "2026-12-01", "to": "2026-12-03", "why": "Sick" },
    ]);
    let stored = call(&svc, "save_pauses", json!({ "pauses": pauses })).await;
    assert_eq!(stored[0]["why"], "Sick", "kept in order: {stored}");
    let bad = json!([{ "from": "2026-12-05", "to": "2026-12-01", "why": "" }]);
    assert!(svc.call(Ctx::local(), "save_pauses", json!({ "pauses": bad })).await.is_err());
    assert_eq!(call(&svc, "coach_view", json!({})).await["pauses"].as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn thinking_now_needs_the_coach_on_and_queues_one_pass() {
    let _serial = SERIAL.lock().await;
    let (svc, _dir) = support::vault::service(None);
    let err = svc.call(Ctx::local(), "coach_think_now", json!({})).await.unwrap_err();
    assert!(err.message.contains("switch the coach on first"), "{err:?}");

    let mut settings = call(&svc, "coach_view", json!({})).await["settings"].clone();
    settings["on"] = json!(true);
    call(&svc, "save_coach_settings", json!({ "settings": settings })).await;
    call(&svc, "coach_think_now", json!({})).await;
    call(&svc, "coach_think_now", json!({})).await;
    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1, "a second press is answered by the first");
    assert_eq!(runs[0].outcome, Outcome::Queued);
    assert!(runs[0].subject.as_deref().unwrap().contains("by hand"));
}

#[tokio::test]
async fn a_pass_reads_the_digest_with_the_coachs_tools_and_keeps_its_account() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(Some(("read_situation", "{}")), "Nothing to say today.").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    call(&svc, "coach_think_now", json!({})).await;

    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let vault = svc.get().unwrap();
    let runs = vault.runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Outcome::Done, "{:?}", runs[0]);
    assert_eq!(runs[0].summary, "Nothing to say today.");
    assert!(runs[0].seen, "the account is the app's own record");
    assert!(runs[0].delivered.is_empty());

    let asked = coach_requests(&model);
    assert!(asked.len() >= 2, "a call, and one after the tool's answer");
    let first = &asked[0];
    let names = tool_names(first);
    assert!(names.contains(&"read_situation".to_string()), "{names:?}");
    assert!(names.contains(&"reach_owner".to_string()), "{names:?}");
    assert!(!names.contains(&"ask_owner".to_string()), "nobody to ask: {names:?}");
    let text = first.to_string();
    assert!(text.contains(COACH_RUN), "told it is a coach pass");
    assert!(text.contains("Be blunt with me"), "the charter is in the system prompt");
    assert!(text.contains("They asked you to think now, by hand"), "what woke it");

    // Charged one of the day's passes.
    assert_eq!(vault.coach_book().unwrap().spent.deep, 1);
}

#[tokio::test]
async fn a_pass_past_the_days_budget_is_skipped_with_a_reason() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(None, "Done.").await;
    let (svc, _dir) = env(&model.endpoint, 1).await;

    call(&svc, "coach_think_now", json!({})).await;
    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;
    call(&svc, "coach_think_now", json!({})).await;
    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 2);
    let skipped: Vec<_> = runs.iter().filter(|r| r.outcome == Outcome::Skipped).collect();
    assert_eq!(skipped.len(), 1, "{runs:?}");
    assert!(skipped[0].reason.contains("spent"), "{:?}", skipped[0].reason);
    assert_eq!(coach_requests(&model).len(), 1, "the second pass never reached the model");
}

#[tokio::test]
async fn a_pass_with_the_coach_off_is_skipped() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(None, "should never be said").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    call(&svc, "coach_think_now", json!({})).await;
    // Switched off between the asking and the doing.
    let mut settings = call(&svc, "coach_view", json!({})).await["settings"].clone();
    settings["on"] = json!(false);
    call(&svc, "save_coach_settings", json!({ "settings": settings })).await;

    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs[0].outcome, Outcome::Skipped);
    assert!(runs[0].reason.contains("switched off"), "{:?}", runs[0].reason);
    assert!(coach_requests(&model).is_empty());
}
