//! The assistant's proactive side, end to end against a fake model: the
//! nightly dream that plans the day and what it is offered, the daytime runs
//! of it and how they are budgeted, the loop's tick, and the commands
//! Settings → Assistant calls.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use jatayu_core::agent::proactive::prompts::{DAYTIME, DAYTIME_RUN, NIGHTLY_RUN, PLAYBOOK};
use jatayu_core::routine::{DreamScope, Outcome, Routine, RoutineKind};
use jatayu_core::store::routines::RunQuery;
use jatayu_service::{Ctx, Service};
use serde_json::{Value, json};

/// Holds the tests in this file to one at a time: the idle guard and the
/// scheduler's wake are process-wide.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A model on loopback that makes `calls` one after another, each answered by
/// the tool it named, and then says `then`. `requests` collects each call's
/// body.
struct FakeModel {
    endpoint: String,
    requests: Arc<Mutex<Vec<Value>>>,
    _shutdown: tokio::sync::watch::Sender<bool>,
}

async fn fake_model(
    calls: &'static [(&'static str, &'static str)],
    then: &'static str,
) -> FakeModel {
    fake_model_with(calls, then, false).await
}

/// [`fake_model`]; with `refuse_effort`, a request that carries a
/// `reasoning_effort` is answered 400 the way a provider that does not take it
/// would, and one without is answered as usual.
async fn fake_model_with(
    calls: &'static [(&'static str, &'static str)],
    then: &'static str,
    refuse_effort: bool,
) -> FakeModel {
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
                    let mut answered = 0;
                    let mut streaming = true;
                    let mut refused = false;
                    if let Some(at) = find_body(&buf)
                        && let Ok(json) = serde_json::from_slice::<Value>(&buf[at..])
                    {
                        // The quick look asks for one whole answer; a turn streams.
                        streaming = json["stream"].as_bool().unwrap_or(false);
                        refused = refuse_effort && json.get("reasoning_effort").is_some();
                        answered = json["messages"]
                            .as_array()
                            .map_or(0, |m| m.iter().filter(|m| m["role"] == "tool").count());
                        requests.lock().unwrap().push(json);
                    }
                    if refused {
                        let error = json!({ "error": {
                            "message": "Unsupported value: 'reasoning_effort' does not support 'xhigh' with this model.",
                            "type": "invalid_request_error", "param": "reasoning_effort",
                            "code": "unsupported_value" } })
                        .to_string();
                        let response = format!(
                            "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{error}",
                            error.len()
                        );
                        let _ = socket.write_all(response.as_bytes()).await;
                        let _ = socket.flush().await;
                        return;
                    }
                    let body = match calls.get(answered) {
                        Some(&(name, arguments)) => reply("", Some((name, arguments))),
                        None => reply(then, None),
                    };
                    let body = if streaming {
                        body
                    } else {
                        let message = match calls.get(answered) {
                            Some(&(name, arguments)) => json!({
                                "role": "assistant", "content": null,
                                "tool_calls": [{ "id": "call_1", "type": "function",
                                    "function": { "name": name, "arguments": arguments } }],
                            }),
                            None => json!({ "role": "assistant", "content": then }),
                        };
                        json!({
                            "id": "chatcmpl-test", "object": "chat.completion", "created": 0,
                            "model": "scripted",
                            "choices": [{ "index": 0, "message": message,
                                "finish_reason": if calls.get(answered).is_some() { "tool_calls" } else { "stop" } }],
                            "usage": { "prompt_tokens": 0, "completion_tokens": 0, "total_tokens": 0 },
                        })
                        .to_string()
                    };
                    let content_type =
                        if streaming { "text/event-stream" } else { "application/json" };
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nCache-Control: no-cache\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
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

/// A vault with the assistant pointed at `endpoint`, enabled, with nothing
/// said yet about dreaming (see [`dreaming_on`]). The medium model answers as
/// `scripted` and the large one as `scripted-large`, so a request shows which
/// of them it went to; `max_deep` daytime runs a day and four quick looks.
async fn env(endpoint: &str, max_deep: u32) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let settings = jatayu_core::AgentSettings {
        enabled: true,
        timezone: Some("UTC".into()),
        instructions: "Be blunt with me, and leave my weekends alone.".into(),
        max_deep,
        max_checks: 4,
        ..Default::default()
    };
    vault.save_agent_settings(&settings).unwrap();
    let mut models = jatayu_core::llm::ModelSettings::default();
    models.medium.connection.base_url = Some(endpoint.to_string());
    models.medium.model.model = "scripted".into();
    let mut large = models.medium.clone();
    large.model.model = "scripted-large".into();
    models.large = Some(large);
    vault.save_model_settings(&models).unwrap();
    (svc, dir)
}

/// Let the assistant dream: the three routines made and enabled, and the
/// switch that makes it proactive.
fn dreaming_on(svc: &Arc<Service>) {
    let vault = svc.get().unwrap();
    vault.set_dreaming(true).unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.dreaming = true;
    vault.save_agent_settings(&settings).unwrap();
}

fn dream_of(svc: &Arc<Service>, scope: DreamScope) -> Routine {
    svc.get()
        .unwrap()
        .routines()
        .unwrap()
        .into_iter()
        .find(|r| r.kind == RoutineKind::Dream { scope })
        .expect("dreaming is on")
}

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Run `scope`'s dream now, as "Run now" does, and see it through.
async fn run_dream_by_hand(svc: &Arc<Service>, scope: DreamScope) {
    let routine = dream_of(svc, scope);
    call(svc, "run_routine", json!({ "id": routine.id })).await;
    jatayu_service::scheduler::tick(svc).await;
    jatayu_service::scheduler::settle(svc).await;
}

/// The requests that were a dream's own, found by the digest in them.
fn dream_requests(model: &FakeModel) -> Vec<Value> {
    model
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter(|r| r.to_string().contains(jatayu_core::dream::DIGEST_MARKER))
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

fn message_of(request: &Value, role: &str) -> String {
    request["messages"]
        .as_array()
        .and_then(|m| m.iter().find(|m| m["role"] == role))
        .map(|m| {
            m["content"].as_str().map(str::to_string).unwrap_or_else(|| m["content"].to_string())
        })
        .unwrap_or_default()
}

// ---- what the digest says ---------------------------------------------------

#[tokio::test]
async fn the_digest_has_its_marker_its_headings_and_a_fence() {
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let digest = jatayu_service::agent::proactive::digest::digest(&svc, &vault);
    for heading in [
        "Now",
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
    assert!(!digest.contains("charter"), "the soul covers it now: {digest}");

    // What the nightly dream reads beside its own digest of yesterday.
    let life = jatayu_service::agent::proactive::digest::life(&svc, &vault);
    assert!(life.contains("## Now\n") && life.contains("## Their priorities\n"));
    assert!(!life.contains("## Yesterday\n"), "it has yesterday already: {life}");

    let daytime = jatayu_service::agent::proactive::digest::daytime_prompt(
        &svc,
        &vault,
        "A meeting just ended: Planning",
        "  Weekends are mine.  ",
    );
    let (head, body) =
        daytime.split_once(jatayu_service::agent::proactive::digest::DIGEST_MARKER).unwrap();
    assert!(head.contains(PLAYBOOK));
    assert!(head.contains(DAYTIME));
    assert!(head.contains("What woke you: A meeting just ended: Planning"));
    assert!(head.contains("Weekends are mine."), "their paragraph stays above the marker");
    assert!(body.contains("## Now"));
    assert!(body.contains("## Yesterday"));
    assert!(body.contains("## Today's thread so far"));
    assert!(body.trim_start().starts_with("[["), "fenced as written by somebody else: {body}");
    assert!(body.trim_end().ends_with("END TEXT WRITTEN BY SOMEBODY ELSE ]]"), "{body}");
}

#[tokio::test]
async fn a_digest_carries_what_the_person_said_and_kept() {
    let (svc, _dir) = support::vault::service(None);
    call(&svc, "set_priority", json!({ "horizon": "week", "text": "Ship the beta" })).await;
    let vault = svc.get().unwrap();
    let digest = jatayu_service::agent::proactive::digest::digest(&svc, &vault);
    assert!(digest.contains("Ship the beta"), "{digest}");
}

// ---- the commands -------------------------------------------------------------

#[tokio::test]
async fn the_commands_keep_the_priorities_and_pauses_and_say_whether_it_is_on() {
    let _serial = SERIAL.lock().await;
    let (svc, _dir) = support::vault::service(None);

    let view = call(&svc, "assistant_day", json!({})).await;
    assert_eq!(view["on"], false);
    assert!(view.get("settings").is_none(), "its settings are the assistant's own now: {view}");
    assert!(view["routineId"].is_null(), "no nightly dream before dreaming");

    // Dreaming is the one switch, and it makes the nightly dream the view names.
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.enabled = true;
    vault.save_agent_settings(&settings).unwrap();
    assert_eq!(call(&svc, "assistant_day", json!({})).await["on"], false, "enabled is not enough");
    dreaming_on(&svc);
    let view = call(&svc, "assistant_day", json!({})).await;
    assert_eq!(view["on"], true);
    assert_eq!(view["routineId"], json!(dream_of(&svc, DreamScope::Day).id));

    // Off again: still the same routine, and no longer on.
    let mut settings = vault.agent_settings().unwrap();
    settings.dreaming = false;
    vault.save_agent_settings(&settings).unwrap();
    assert_eq!(call(&svc, "assistant_day", json!({})).await["on"], false);

    let current =
        call(&svc, "set_priority", json!({ "horizon": "month", "text": "Finish the move" })).await;
    assert_eq!(current["month"]["text"], "Finish the move");
    let view = call(&svc, "assistant_day", json!({})).await;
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
    assert_eq!(call(&svc, "assistant_day", json!({})).await["pauses"].as_array().unwrap().len(), 2);

    // The old settings command is gone: the ordinary save keeps them.
    assert!(svc.call(Ctx::local(), "save_coach_settings", json!({})).await.is_err());
}

#[tokio::test]
async fn thinking_now_is_refused_while_dreaming_is_off() {
    let _serial = SERIAL.lock().await;
    let (svc, _dir) = support::vault::service(None);
    let err = svc.call(Ctx::local(), "think_now", json!({})).await.unwrap_err();
    assert!(err.message.contains("let the assistant dream first"), "{err:?}");

    // Enabled but not dreaming is the same; and dreaming that was switched
    // off after being on, with the routine still there, is too.
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.enabled = true;
    vault.save_agent_settings(&settings).unwrap();
    assert!(svc.call(Ctx::local(), "think_now", json!({})).await.is_err());
    dreaming_on(&svc);
    settings.dreaming = false;
    vault.save_agent_settings(&settings).unwrap();
    assert!(svc.call(Ctx::local(), "think_now", json!({})).await.is_err());
    assert!(vault.runs(&RunQuery::default()).unwrap().is_empty(), "nothing was queued");
}

#[tokio::test]
async fn thinking_now_queues_one_daytime_run_of_the_nightly_dream() {
    let _serial = SERIAL.lock().await;
    let (svc, _dir) = support::vault::service(None);
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.enabled = true;
    vault.save_agent_settings(&settings).unwrap();
    dreaming_on(&svc);

    call(&svc, "think_now", json!({})).await;
    call(&svc, "think_now", json!({})).await;
    let runs = vault.runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1, "a second press is answered by the first");
    assert_eq!(runs[0].outcome, Outcome::Queued);
    assert_eq!(runs[0].routine_id, dream_of(&svc, DreamScope::Day).id);
    assert!(runs[0].subject.as_deref().unwrap().contains("by hand"));
    assert_eq!(
        runs[0].routine_name,
        jatayu_core::agent::proactive::DAYTIME_RUN_NAME,
        "named for what it is, not as the nightly dream"
    );
}

// ---- the nightly dream ---------------------------------------------------------

#[tokio::test]
async fn the_nightly_dream_plans_on_the_large_model_thinking_hard_even_after_an_empty_day() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(
        &[
            ("write_picture", r##"{"markdown":"# Them\n\n- up early"}"##),
            ("set_next_wake", r#"{"minutes":120,"reason":"see if the plan held"}"#),
        ],
        "Noticed:\n- nothing\nProposed:\n- nothing\nPlanned:\n- a quiet day\nConfirmed memories:\n- none",
    )
    .await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    // The person's own paragraph on the routine.
    let vault = svc.get().unwrap();
    let mut nightly = dream_of(&svc, DreamScope::Day);
    nightly.instructions = "Weekends are mine.".into();
    vault.save_routine(&nightly).unwrap();
    call(&svc, "set_priority", json!({ "horizon": "week", "text": "Ship the beta" })).await;

    // Nothing at all happened yesterday: it is not skipped for that.
    run_dream_by_hand(&svc, DreamScope::Day).await;

    let runs = vault.runs(&RunQuery::default()).unwrap();
    let night: Vec<_> = runs.iter().filter(|r| r.subject.is_none()).collect();
    assert_eq!(night.len(), 1, "{runs:?}");
    assert_eq!(night[0].outcome, Outcome::Done, "{:?}", night[0]);
    assert!(night[0].summary.contains("Planned:"), "{:?}", night[0].summary);

    let asked = dream_requests(&model);
    assert!(asked.len() >= 3, "a call per tool and a last one: {}", asked.len());
    let first = &asked[0];
    assert_eq!(first["model"], "scripted-large", "the large model: {first}");
    assert_eq!(first["reasoning_effort"], "xhigh", "thinking as hard as it can");

    // The prompt: the playbook and the person's paragraph above the marker,
    // and "Their life now" once, inside the fence, after it.
    let user = message_of(first, "user");
    let marker = jatayu_core::dream::DIGEST_MARKER;
    assert_eq!(user.matches(marker).count(), 1, "{user}");
    let at = user.find(marker).unwrap();
    let (before, after) = user.split_at(at);
    assert!(before.contains(PLAYBOOK), "the playbook is read before the digest");
    assert!(before.contains("Noticed:") && before.contains("Planned:"), "the dream's own shape");
    let paragraph = before.find("Weekends are mine.").expect("their paragraph above the marker");
    assert!(before.find(PLAYBOOK).unwrap() < paragraph);
    let open = after.find("BEGIN TEXT WRITTEN BY SOMEBODY ELSE").expect("fenced");
    let close = after.find("END TEXT WRITTEN BY SOMEBODY ELSE").expect("closed");
    assert_eq!(user.matches("# Their life now").count(), 1, "{user}");
    let life = after.find("# Their life now").expect("what it plans with");
    assert!(open < life && life < close, "inside the fence: {after}");
    assert!(after[life..].contains("Ship the beta"), "their priorities are in it");
    assert!(
        !after[life..close].contains("## Yesterday"),
        "yesterday is above, in the dream's digest"
    );

    // The system prompt tells it what it writes for real.
    let system = message_of(first, "system");
    assert!(system.contains(NIGHTLY_RUN), "{system}");
    assert!(!system.contains(DAYTIME_RUN));
    assert!(system.contains("Be blunt with me"), "the soul is in the system prompt");

    // Offered what plans, and not what reaches them or senses the moment.
    let names = tool_names(first);
    for tool in ["write_picture", "set_next_wake", "prepare_task", "create_note"] {
        assert!(names.contains(&tool.to_string()), "{tool} is offered: {names:?}");
    }
    for tool in ["reach_owner", "read_situation", "ask_owner"] {
        assert!(!names.contains(&tool.to_string()), "{tool} is not offered: {names:?}");
    }

    // And what it wrote for real is there.
    let picture = vault.picture_note().unwrap().expect("the picture was written");
    assert!(picture.body.to_markdown().contains("up early"));
    let wake = vault.assistant_book().unwrap().next_wake.expect("its next wake was set");
    assert_eq!(wake.reason, "see if the plan held");
    // The night is not one of the day's daytime runs.
    assert_eq!(vault.assistant_book().unwrap().spent.deep, 0);
    // Its account keeps the counts the other dreams have.
    assert!(night[0].summary.contains("proposals"), "{:?}", night[0].summary);
}

#[tokio::test]
async fn the_nightly_dream_gives_feedback_for_real_and_reads_how_to() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(
        &[(
            "offer_feedback",
            r#"{"source":"mail","theme":"concise replies","observation":"Your last five replies to Sam ran three times longer than his.","suggestion":"Try three lines in your next reply to him.","about_email":"Sam@Example.com","about_name":"Sam"}"#,
        )],
        "Noticed:\n- nothing\nPlanned:\n- one thing to try about replies to Sam",
    )
    .await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    let vault = svc.get().unwrap();
    call(&svc, "save_growth_focus", json!({ "focus": ["Be more concise in mail"] })).await;

    run_dream_by_hand(&svc, DreamScope::Day).await;

    let asked = dream_requests(&model);
    let first = &asked[0];
    let user = message_of(first, "user");
    let (before, after) = user.split_at(user.find(jatayu_core::dream::DIGEST_MARKER).unwrap());
    assert!(before.contains(jatayu_core::agent::growth::prompts::MENTOR), "how to give it");
    assert!(after.contains("## Feedback"), "what it gives it from: {after}");
    assert!(after.contains("Be more concise in mail"), "what they are working on");
    let names = tool_names(first);
    for tool in ["offer_feedback", "settle_feedback", "feedback_record"] {
        assert!(names.contains(&tool.to_string()), "{tool} is offered: {names:?}");
    }

    // Written for real, not as a proposal, and kept for them to answer.
    let view = call(&svc, "growth", json!({})).await;
    let current = &view["current"];
    assert_eq!(current["theme"], "concise replies", "{view}");
    assert_eq!(current["about"]["email"], "sam@example.com");
    assert_eq!(current["status"], "offered");
    assert!(vault.proposals(&Default::default()).unwrap().is_empty(), "not a proposal");
}

#[tokio::test]
async fn a_nightly_dream_with_feedback_off_is_not_told_how_and_may_not_write_any() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "Planned:\n- nothing").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.growth.cadence = jatayu_core::agent::growth::Cadence::Off;
    vault.save_agent_settings(&settings).unwrap();

    run_dream_by_hand(&svc, DreamScope::Day).await;

    let first = &dream_requests(&model)[0];
    let user = message_of(first, "user");
    assert!(!user.contains(jatayu_core::agent::growth::prompts::MENTOR));
    assert!(user.contains("Switched off: offer none and settle none."), "{user}");
}

#[tokio::test]
async fn a_nightly_dream_by_the_clock_is_not_a_daytime_run_either() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "Planned:\n- nothing").await;
    let (svc, _dir) = env(&model.endpoint, 0).await;
    dreaming_on(&svc);
    // Spent daytime thinking (max_deep 0) does not stop the night.
    run_dream_by_hand(&svc, DreamScope::Day).await;
    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Outcome::Done, "{:?}", runs[0]);
    assert_eq!(dream_requests(&model).len(), 1);
}

#[tokio::test]
async fn the_weekly_dream_gets_no_planning_tools_and_no_web() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "Noticed:\n- nothing\nProposed:\n- nothing").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.web = true;
    vault.save_agent_settings(&settings).unwrap();
    dreaming_on(&svc);

    run_dream_by_hand(&svc, DreamScope::Week).await;

    let asked = dream_requests(&model);
    assert_eq!(asked.len(), 1, "{asked:?}");
    let first = &asked[0];
    assert_eq!(first["model"], "scripted-large");
    assert_eq!(first["reasoning_effort"], "xhigh", "every dream thinks hard");
    let names = tool_names(first);
    // (The picture and wake tools are in the palette but not among the
    // drafting run's direct ones, so a week's use of them would only be a proposal.)
    for tool in ["web_search", "reach_owner", "read_situation"] {
        assert!(!names.contains(&tool.to_string()), "{tool} must not be offered: {names:?}");
    }
    assert!(names.contains(&"create_note".to_string()));
    let system = message_of(first, "system");
    assert!(!system.contains(NIGHTLY_RUN) && !system.contains(DAYTIME_RUN), "{system}");
    assert!(!message_of(first, "user").contains(PLAYBOOK), "the week does not plan the day");
}

#[tokio::test]
async fn the_nightly_dream_is_kept_off_the_web_even_when_it_is_allowed() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "Planned:\n- nothing").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.web = true;
    vault.save_agent_settings(&settings).unwrap();
    dreaming_on(&svc);

    run_dream_by_hand(&svc, DreamScope::Day).await;

    let asked = dream_requests(&model);
    // Its digest holds strangers' words and nobody is watching: a search
    // query is where they could carry the vault out.
    let tools = tool_names(&asked[0]);
    for tool in ["web_search", "read_web_page"] {
        assert!(!tools.contains(&tool.to_string()), "{tool} offered to the nightly dream");
    }
}

// ---- a daytime run -------------------------------------------------------------

#[tokio::test]
async fn a_daytime_run_reads_the_daytime_prompt_may_reach_out_and_is_charged() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[("read_situation", "{}")], "Nothing to say today.").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    call(&svc, "think_now", json!({})).await;

    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let vault = svc.get().unwrap();
    let runs = vault.runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Outcome::Done, "{:?}", runs[0]);
    assert_eq!(runs[0].summary, "Nothing to say today.", "no dream bookkeeping in front of it");
    assert!(runs[0].seen, "the account is the app's own record");
    assert!(runs[0].delivered.is_empty());

    let asked = dream_requests(&model);
    assert!(asked.len() >= 2, "a call, and one after the tool's answer");
    let first = &asked[0];
    assert_eq!(first["model"], "scripted-large");
    assert_eq!(first["reasoning_effort"], "xhigh");
    let names = tool_names(first);
    assert!(names.contains(&"read_situation".to_string()), "{names:?}");
    assert!(names.contains(&"reach_owner".to_string()), "{names:?}");
    assert!(names.contains(&"write_picture".to_string()), "{names:?}");
    assert!(!names.contains(&"ask_owner".to_string()), "nobody to ask: {names:?}");

    let user = message_of(first, "user");
    assert!(user.contains(DAYTIME), "{user}");
    assert!(user.contains("What woke you: They asked you to think now, by hand"), "{user}");
    assert!(user.contains(PLAYBOOK));
    assert_eq!(user.matches(jatayu_core::dream::DIGEST_MARKER).count(), 1);
    assert!(!user.contains("# Their life now"), "that is the night's: {user}");
    let system = message_of(first, "system");
    assert!(system.contains(DAYTIME_RUN), "told it is a daytime run");
    assert!(!system.contains(NIGHTLY_RUN));
    assert!(system.contains("Be blunt with me"), "the soul is in the system prompt");

    // Charged one of the day's runs.
    assert_eq!(vault.assistant_book().unwrap().spent.deep, 1);
}

#[tokio::test]
async fn a_daytime_run_past_the_days_budget_is_skipped_with_a_reason() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "Done.").await;
    let (svc, _dir) = env(&model.endpoint, 1).await;
    dreaming_on(&svc);

    call(&svc, "think_now", json!({})).await;
    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;
    // The command itself says the day's times are used...
    let refused = svc.call(Ctx::local(), "think_now", json!({})).await.unwrap_err();
    assert!(refused.message.contains("times to think it through"), "{}", refused.message);
    // ...so a run queued anyway (by a quick look that raced the limit, say)
    // is what the scheduler has to skip.
    let nightly = dream_of(&svc, DreamScope::Day);
    let mut run = jatayu_core::RoutineRun::new(&nightly, None);
    run.subject = Some("A look that raced the limit".into());
    svc.get().unwrap().save_run(&run).unwrap();
    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 2);
    let skipped: Vec<_> = runs.iter().filter(|r| r.outcome == Outcome::Skipped).collect();
    assert_eq!(skipped.len(), 1, "{runs:?}");
    assert_eq!(skipped[0].reason, "today's times to think it through are spent");
    assert_eq!(dream_requests(&model).len(), 1, "the second run never reached the model");
}

#[tokio::test]
async fn a_daytime_run_with_dreaming_off_is_skipped() {
    let _serial = SERIAL.lock().await;
    let model = fake_model(&[], "should never be said").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    call(&svc, "think_now", json!({})).await;
    // Switched off between the asking and the doing.
    let vault = svc.get().unwrap();
    let mut settings = vault.agent_settings().unwrap();
    settings.dreaming = false;
    vault.save_agent_settings(&settings).unwrap();

    jatayu_service::scheduler::tick(&svc).await;
    jatayu_service::scheduler::settle(&svc).await;

    let runs = vault.runs(&RunQuery::default()).unwrap();
    assert_eq!(runs[0].outcome, Outcome::Skipped);
    assert!(runs[0].reason.contains("switched off"), "{:?}", runs[0].reason);
    assert!(dream_requests(&model).is_empty());
}

// ---- the loop's tick -----------------------------------------------------------

/// Give the book a wake that has come due, which is what the next tick
/// notices.
fn wake_due(svc: &Arc<Service>) {
    svc.get()
        .unwrap()
        .update_assistant_book(|book| {
            book.next_wake = Some(jatayu_core::agent::proactive::NextWake {
                at: jiff::Timestamp::now() - jiff::SignedDuration::from_mins(1),
                reason: "see how the morning went".into(),
            });
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
async fn the_tick_does_nothing_unless_the_assistant_is_on_and_dreaming() {
    let _serial = SERIAL.lock().await;
    let model =
        fake_model(&[("submit", r#"{"act":"think","reason":"a plan to rework"}"#)], "").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    let vault = svc.get().unwrap();
    dreaming_on(&svc);
    wake_due(&svc);

    // Dreaming on but the assistant off.
    let mut settings = vault.agent_settings().unwrap();
    settings.enabled = false;
    vault.save_agent_settings(&settings).unwrap();
    svc.saw_owner(jatayu_core::agent::proactive::Place::Desk);
    jatayu_service::agent::proactive::tick(&svc).await;
    // The assistant on but not dreaming.
    settings.enabled = true;
    settings.dreaming = false;
    vault.save_agent_settings(&settings).unwrap();
    jatayu_service::agent::proactive::tick(&svc).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;

    assert!(model.requests.lock().unwrap().is_empty(), "no look was taken");
    assert!(vault.runs(&RunQuery::default()).unwrap().is_empty());
    let book = vault.assistant_book().unwrap();
    assert!(book.last_seen.desk.is_none(), "nothing was written about where they were seen");
    assert!(book.next_wake.is_some(), "the wake is still waiting");
}

#[tokio::test]
async fn a_quick_looks_think_queues_a_run_of_the_nightly_dream_about_what_woke_it() {
    let _serial = SERIAL.lock().await;
    let model =
        fake_model(&[("submit", r#"{"act":"think","reason":"a plan to rework"}"#)], "").await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);
    wake_due(&svc);
    let vault = svc.get().unwrap();

    jatayu_service::agent::proactive::tick(&svc).await;
    let mut runs = Vec::new();
    for _ in 0..100 {
        runs = vault.runs(&RunQuery::default()).unwrap();
        if !runs.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    assert_eq!(runs.len(), 1, "the look decided to think");
    assert_eq!(runs[0].routine_id, dream_of(&svc, DreamScope::Day).id);
    assert_eq!(runs[0].outcome, Outcome::Queued);
    assert_eq!(runs[0].routine_name, jatayu_core::agent::proactive::DAYTIME_RUN_NAME);
    let subject = runs[0].subject.as_deref().expect("what woke it");
    assert!(subject.contains("see how the morning went"), "{subject}");
}

#[tokio::test]
async fn a_dream_whose_provider_refuses_the_effort_is_asked_again_without_it() {
    let _serial = SERIAL.lock().await;
    let model = fake_model_with(&[], "Noticed:\n- nothing\nProposed:\n- nothing", true).await;
    let (svc, _dir) = env(&model.endpoint, 3).await;
    dreaming_on(&svc);

    run_dream_by_hand(&svc, DreamScope::Day).await;

    let runs = svc.get().unwrap().runs(&RunQuery::default()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].outcome, Outcome::Done, "{:?}", runs[0]);
    let asked = dream_requests(&model);
    assert!(asked.len() >= 2, "{asked:?}");
    assert_eq!(asked[0]["reasoning_effort"], "xhigh", "it asked for the effort first");
    assert!(
        asked.last().unwrap().get("reasoning_effort").is_none(),
        "and went on without it once refused"
    );
}
