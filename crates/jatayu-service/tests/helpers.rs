//! Services with helpers, end to end against a small Paseo of our own on
//! this computer: listing its agents by their spoken names, passing words
//! on, answering a permission request and a question, following it, and the
//! follow loop turning what it sees into notices -- a new request, the
//! service going down and coming back.
//!
//! The fake speaks MCP over HTTP the way Paseo's `/mcp/agents` does: it says
//! it is `agent-mcp`, lists Paseo's tool names with no annotations, and
//! answers with `structuredContent`. It keeps what it was asked to change, so
//! a test can see exactly what was sent. Nothing here leaves the machine,
//! and no model is asked anything: with none set up, a helper's news is put
//! in plain words.

#[allow(dead_code)]
mod support;

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use jatayu_core::notice::{HelperAsk, Notice, NoticeAnswer, NoticeState, Reply, Urgency};
use jatayu_core::{AgentSettings, JobId, JobQuery, JobStatus};
use jatayu_service::Service;
use jatayu_service::connections::helpers;
use jatayu_service::ctx::Ctx;
use jatayu_service::jobs::follow;
use jiff::Timestamp;
use serde_json::{Value, json};

// ---- the fake Paseo ---------------------------------------------------------

/// The tools Paseo lists to a caller that is not one of its own agents, as
/// far as these tests need them.
const TOOLS: &[&str] = &[
    "list_agents",
    "get_agent_status",
    "get_agent_activity",
    "send_agent_prompt",
    "list_pending_permissions",
    "respond_to_permission",
    "create_agent",
    "list_workspaces",
];

/// What the fake holds, and what it was asked to change.
struct Paseo {
    /// What it says it is.
    name: &'static str,
    agents: Vec<Value>,
    permissions: Vec<Value>,
    activity: String,
    /// Answering nothing but 503, as a daemon that is not there.
    down: bool,
    /// Answering nothing but 401, as a daemon whose password was set since.
    refuse: bool,
    /// Every call that changes something, in order.
    calls: Vec<(String, Value)>,
}

type Shared = Arc<Mutex<Paseo>>;

fn structured(value: Value) -> Value {
    json!({ "content": [], "structuredContent": value, "isError": false })
}

fn failed(text: String) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

impl Paseo {
    fn call(&mut self, name: &str, args: Value) -> Value {
        match name {
            // Paseo's page: the first `limit`, 50 when none is asked for.
            "list_agents" => {
                let limit = args["limit"].as_u64().unwrap_or(50) as usize;
                let page: Vec<Value> = self.agents.iter().take(limit).cloned().collect();
                structured(json!({ "agents": page }))
            }
            "list_pending_permissions" => structured(json!({ "permissions": self.permissions })),
            "get_agent_activity" => structured(json!({
                "agentId": args["agentId"],
                "updateCount": 3,
                "currentModeId": null,
                "content": self.activity,
            })),
            "get_agent_status" => {
                let Some(agent) = self.agents.iter().find(|a| a["id"] == args["agentId"]) else {
                    return failed(format!("Agent {} not found", args["agentId"]));
                };
                let mut snapshot = agent.clone();
                snapshot["workspaceId"] = json!("ws-1");
                structured(json!({ "status": agent["status"], "snapshot": snapshot }))
            }
            "send_agent_prompt" => {
                self.calls.push((name.into(), args));
                structured(
                    json!({ "success": true, "disposition": "steered", "status": "running" }),
                )
            }
            "create_agent" => {
                self.calls.push((name.into(), args));
                structured(json!({ "agentId": "agent-new", "status": "running", "cwd": "/w" }))
            }
            "respond_to_permission" => {
                self.calls.push((name.into(), args.clone()));
                let id = args["requestId"].clone();
                match self.permissions.iter().position(|p| p["request"]["id"] == id) {
                    Some(at) => {
                        self.permissions.remove(at);
                        structured(json!({ "success": true }))
                    }
                    None => failed(format!("No pending permission request with id {id}")),
                }
            }
            other => failed(format!("no tool called {other}")),
        }
    }
}

async fn mcp(State(paseo): State<Shared>, Json(body): Json<Value>) -> Response {
    let mut paseo = paseo.lock().unwrap();
    if paseo.down {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if paseo.refuse {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let Some(id) = body.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response();
    };
    let result = match body["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": body["params"]["protocolVersion"],
            "capabilities": { "tools": {} },
            "serverInfo": { "name": paseo.name, "version": "2.0.0" },
        }),
        "tools/list" => json!({
            "tools": TOOLS
                .iter()
                .map(|t| json!({ "name": t, "description": "", "inputSchema": { "type": "object" } }))
                .collect::<Vec<_>>(),
        }),
        "tools/call" => {
            let name = body["params"]["name"].as_str().unwrap_or_default().to_string();
            paseo.call(&name, body["params"]["arguments"].clone())
        }
        other => {
            return Json(json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("no {other}") },
            }))
            .into_response();
        }
    };
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

/// A fake that says it is `name`, listening on loopback. Its address.
async fn start(name: &'static str) -> (Shared, String) {
    let paseo = Arc::new(Mutex::new(Paseo {
        name,
        agents: Vec::new(),
        permissions: Vec::new(),
        activity: String::new(),
        down: false,
        refuse: false,
        calls: Vec::new(),
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let app = Router::new().route("/mcp/agents", post(mcp)).with_state(paseo.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (paseo, format!("http://127.0.0.1:{port}/mcp/agents"))
}

fn agent(id: &str, folder: &str, title: &str, status: &str) -> Value {
    json!({
        "id": id, "shortId": id, "title": title, "provider": "claude", "model": "opus",
        "status": status, "cwd": format!("/home/someone/.paseo/worktrees/x1/{folder}"),
        "createdAt": "2026-12-03T10:00:00Z", "updatedAt": "2026-12-03T10:00:00Z",
        "lastUserMessageAt": null, "requiresAttention": false, "attentionReason": null,
        "attentionTimestamp": null, "labels": {},
    })
}

fn permission(agent: &str, request: &str) -> Value {
    json!({
        "agentId": agent, "status": "running",
        "request": {
            "id": request, "provider": "claude", "name": "Bash", "kind": "tool",
            "title": "Bash", "description": "Run the database migration.",
            "input": { "command": "make migrate" },
        },
    })
}

fn question(agent: &str, request: &str) -> Value {
    json!({
        "agentId": agent, "status": "running",
        "request": {
            "id": request, "provider": "claude", "name": "AskUserQuestion", "kind": "question",
            "input": { "questions": [{
                "header": "Database", "question": "Which database should it use?",
                "options": [{ "label": "Postgres" }, { "label": "SQLite" }],
                "multiSelect": false,
            }]},
        },
    })
}

// ---- fixtures ---------------------------------------------------------------

/// A vault with the assistant switched on, and the fake added as a
/// connection called `name`.
async fn service(name: &str, url: &str) -> (Arc<Service>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let settings =
        AgentSettings { enabled: true, timezone: Some("UTC".into()), ..Default::default() };
    svc.get().unwrap().save_agent_settings(&settings).unwrap();
    connect(&svc, name, url).await;
    (svc, dir)
}

async fn connect(svc: &Arc<Service>, name: &str, url: &str) -> Value {
    let args = json!({
        "name": name,
        "transport": { "type": "http", "url": url, "headers": [] },
        "auth": { "type": "none" },
    });
    svc.call(Ctx::local(), "add_connection", args).await.unwrap()
}

/// List what the connection offers, as Settings' check does.
async fn check(svc: &Arc<Service>, added: &Value) {
    let id = added["connection"]["id"].clone();
    let checked = svc.call(Ctx::local(), "check_connection", json!({ "id": id })).await.unwrap();
    assert_eq!(checked["status"], "ready", "{checked}");
}

fn calls(paseo: &Shared) -> Vec<(String, Value)> {
    paseo.lock().unwrap().calls.clone()
}

fn keyed(svc: &Arc<Service>, key: &str) -> Vec<Notice> {
    svc.notices_now().into_iter().filter(|n| n.key.as_deref() == Some(key)).collect()
}

/// Make the follow job due now, as `look_now` would.
fn due_now(svc: &Arc<Service>, id: JobId) {
    let vault = svc.get().unwrap();
    let mut job = vault.job(id).unwrap();
    job.wake_at = Some(Timestamp::now());
    vault.save_job(&job).unwrap();
}

async fn look(svc: &Arc<Service>, id: JobId) {
    due_now(svc, id);
    follow::pass(svc).await;
}

fn permission_notice(helper: &str, request: &str, ask: HelperAsk, answers: &[&str]) -> Notice {
    let answers = answers.iter().map(|a| NoticeAnswer::new(*a, a.to_lowercase())).collect();
    Notice::new("helpers", "Paseo \u{b7} a helper", "It asks.", Urgency::High, Timestamp::now())
        .with_answers(answers, Some(0))
        .with_reply(Reply::Helper {
            connection: "Paseo".into(),
            helper: helper.into(),
            ask,
            request: Some(request.into()),
        })
}

// ---- listing and telling ------------------------------------------------------

#[tokio::test]
async fn helpers_are_listed_by_their_spoken_names_with_what_they_wait_on() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![
            agent("agent-1", "brave-chipmunk", "Fix the login bug", "running"),
            agent("agent-2", "sordid-pony", "Write the plan", "idle"),
            agent("agent-3", "sordid-pony", "Add the helpers", "running"),
        ];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = support::vault::service(None);
    let added = connect(&svc, "Paseo", &url).await;
    let vault = svc.get().unwrap();
    // Never listed, it is not known to have helpers, and nothing is
    // connected to find out.
    assert!(helpers::list(&svc, &vault).await.unwrap().is_empty());

    check(&svc, &added).await;
    let views = helpers::list(&svc, &vault).await.unwrap();
    let names: Vec<&str> = views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        ["brave chipmunk", "sordid pony (Write the plan)", "sordid pony (Add the helpers)"]
    );
    assert_eq!(views[0].connection, "Paseo");
    assert_eq!(views[0].needs.as_deref(), Some("permission"));
    assert_eq!(views[1].status, "idle");
    assert!(views[1].needs.is_none());

    assert_eq!(helpers::find(&svc, &vault, "the chipmunk").await.unwrap().id, "agent-1");
    assert_eq!(helpers::find(&svc, &vault, "helpers").await.unwrap().id, "agent-3");
    let why = helpers::find(&svc, &vault, "pony").await.unwrap_err();
    assert!(why.contains("More than one"), "{why}");
    assert!(calls(&paseo).is_empty(), "listing changes nothing");
}

#[tokio::test]
async fn words_are_passed_on_unchanged_and_steer_the_running_turn() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();

    let said = helpers::tell(&svc, &vault, "Paseo", "brave chipmunk", "Migrate, keep a backup.")
        .await
        .unwrap();
    assert_eq!(said, "Sent to brave chipmunk.");
    assert_eq!(
        calls(&paseo),
        [(
            "send_agent_prompt".to_string(),
            json!({
                "agentId": "agent-1",
                "prompt": "Migrate, keep a backup.",
                "activeTurnBehavior": "steer",
            })
        )]
    );

    // A tool the person switched off is refused before anything is sent.
    let id = vault.connection_settings().unwrap().find("Paseo").unwrap().id;
    let args = json!({ "id": id, "tool": "send_agent_prompt", "policy": "off" });
    svc.call(Ctx::local(), "set_connection_tool_policy", args).await.unwrap();
    let why = helpers::tell(&svc, &vault, "Paseo", "agent-1", "again").await.unwrap_err();
    assert!(why.contains("switched off"), "{why}");
    assert_eq!(calls(&paseo).len(), 1);
}

// ---- answering ----------------------------------------------------------------

#[tokio::test]
async fn a_permission_is_allowed_once_and_a_second_answer_hears_it_was_answered() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let notice = permission_notice("agent-1", "req-1", HelperAsk::Permission, &["Allow", "Deny"])
        .with_about("brave chipmunk");

    let said = helpers::answer(&svc, &vault, &notice, "Allow").await.unwrap();
    assert_eq!(said, "Allowed brave chipmunk\u{2019}s request.");
    assert_eq!(
        calls(&paseo),
        [(
            "respond_to_permission".to_string(),
            json!({ "agentId": "agent-1", "requestId": "req-1", "response": { "behavior": "allow" } })
        )]
    );

    let why = helpers::answer(&svc, &vault, &notice, "Deny").await.unwrap_err();
    assert_eq!(why, "Somebody already answered that one in Paseo.");
    assert_eq!(calls(&paseo).len(), 1, "nothing is sent for a request that has gone");
}

#[tokio::test]
async fn a_question_is_answered_under_its_header() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-2", "sordid-pony", "Write the plan", "running")];
        p.permissions = vec![question("agent-2", "req-q")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let notice =
        permission_notice("agent-2", "req-q", HelperAsk::Question, &["Postgres", "SQLite"])
            .with_about("sordid pony");

    let said = helpers::answer(&svc, &vault, &notice, "sqlite").await.unwrap();
    assert_eq!(said, "Told sordid pony: \u{201c}SQLite\u{201d}.");
    assert_eq!(
        calls(&paseo),
        [(
            "respond_to_permission".to_string(),
            json!({
                "agentId": "agent-2",
                "requestId": "req-q",
                "response": { "behavior": "allow", "updatedInput": { "answers": { "Database": "SQLite" } } },
            })
        )]
    );
}

// ---- following ------------------------------------------------------------------

#[tokio::test]
async fn following_a_connection_makes_one_job_and_one_without_helpers_is_refused() {
    let (_paseo, url) = start("agent-mcp").await;
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();

    // Never listed before: it is listed now, and found to be Paseo.
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    let again = helpers::start_following(&svc, &vault, " paseo ", None).await.unwrap();
    assert_eq!(id, again, "followed once");
    let follows: Vec<_> = vault
        .jobs(&JobQuery::live())
        .unwrap()
        .into_iter()
        .filter(|job| job.kind.followed().is_some())
        .collect();
    assert_eq!(follows.len(), 1);
    assert_eq!(follows[0].status, JobStatus::Waiting);
    assert_eq!(helpers::followed(&vault), ["Paseo"]);

    let (_other, other_url) = start("something-else").await;
    connect(&svc, "Other", &other_url).await;
    let why = helpers::start_following(&svc, &vault, "Other", None).await.unwrap_err();
    assert!(why.contains("does not run helpers"), "{why}");
    let why = helpers::start_following(&svc, &vault, "Nowhere", None).await.unwrap_err();
    assert!(why.contains("no connection called"), "{why}");
}

#[tokio::test]
async fn a_new_permission_becomes_a_high_notice_and_its_going_settles_it() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();

    follow::pass(&svc).await;
    let found = keyed(&svc, "helpers:Paseo:agent-1:req-1");
    assert_eq!(found.len(), 1, "{:?}", svc.notices_now());
    let n = &found[0];
    assert_eq!(n.source, "helpers");
    assert_eq!(n.urgency, Urgency::High);
    assert_eq!(n.title, "Paseo \u{b7} brave chipmunk");
    assert_eq!(n.about, "brave chipmunk");
    assert_eq!(n.text, "brave chipmunk asks permission for Bash. Run the database migration.");
    let labels: Vec<&str> = n.answers.iter().map(|a| a.label.as_str()).collect();
    assert_eq!(labels, ["Allow", "Deny"]);
    assert_eq!(n.recommended, Some(0));
    assert_eq!(n.job, Some(id));
    assert_eq!(n.domain.as_deref(), Some("agent"));
    assert_eq!(n.state, NoticeState::Open);
    assert_eq!(
        n.reply,
        Reply::Helper {
            connection: "Paseo".into(),
            helper: "agent-1".into(),
            ask: HelperAsk::Permission,
            request: Some("req-1".into()),
        }
    );
    assert!(calls(&paseo).is_empty(), "a look only reads");

    // The same again is nothing new.
    let before = svc.notices_now().len();
    look(&svc, id).await;
    assert_eq!(svc.notices_now().len(), before);

    // Answered in Paseo itself: the notice is settled.
    paseo.lock().unwrap().permissions.clear();
    look(&svc, id).await;
    let found = keyed(&svc, "helpers:Paseo:agent-1:req-1");
    assert_eq!(found[0].state, NoticeState::Resolved);

    let job = vault.job(id).unwrap();
    assert_eq!(job.status, JobStatus::Waiting);
    let observed = job.observed.unwrap();
    assert!(!observed.fingerprint.is_empty() && observed.checks >= 2, "{observed:?}");
    assert_eq!(observed.failures, 0);
}

#[tokio::test]
async fn two_helpers_waiting_under_the_same_request_id_are_each_told_and_settled_apart() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![
            agent("agent-1", "brave-chipmunk", "Fix the login bug", "running"),
            agent("agent-2", "sordid-pony", "Write the plan", "running"),
        ];
        p.permissions = vec![permission("agent-1", "req-1"), permission("agent-2", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();

    follow::pass(&svc).await;
    let first = keyed(&svc, "helpers:Paseo:agent-1:req-1");
    let second = keyed(&svc, "helpers:Paseo:agent-2:req-1");
    assert_eq!((first.len(), second.len()), (1, 1), "{:?}", svc.notices_now());
    assert_eq!(second[0].about, "sordid pony");

    // brave chipmunk's answered in Paseo: only that one is settled.
    paseo.lock().unwrap().permissions = vec![permission("agent-2", "req-1")];
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:req-1")[0].state, NoticeState::Resolved);
    let second = keyed(&svc, "helpers:Paseo:agent-2:req-1");
    assert_eq!(second.len(), 1, "not told again: {:?}", svc.notices_now());
    assert_eq!(second[0].state, NoticeState::Open);
}

#[tokio::test]
async fn a_follow_job_saved_with_requests_kept_by_id_alone_tells_nothing_again() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;

    // What a follow job written before requests were known by their helper
    // kept: req-1 told already, by request id alone. Nothing about it is
    // open, so only that memory can keep it from being told again.
    let mut job = vault.job(id).unwrap();
    let mut observed = job.observed.clone().unwrap();
    observed.last =
        r#"{"agents":{"agent-1":{"status":"running"}},"pending":{"req-1":"agent-1"}}"#.into();
    observed.fingerprint = "from before".into();
    job.observed = Some(observed);
    vault.save_job(&job).unwrap();
    paseo.lock().unwrap().permissions = vec![permission("agent-1", "req-1")];

    look(&svc, id).await;
    assert!(keyed(&svc, "helpers:Paseo:agent-1:req-1").is_empty(), "{:?}", svc.notices_now());
    let last = vault.job(id).unwrap().observed.unwrap().last;
    assert!(last.contains(r#""pending":[["agent-1","req-1"]]"#), "written in pairs now: {last}");

    // A second helper's request under the same id is its own, and new.
    {
        let mut p = paseo.lock().unwrap();
        p.agents.push(agent("agent-2", "sordid-pony", "Write the plan", "running"));
        p.permissions.push(permission("agent-2", "req-1"));
    }
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-2:req-1").len(), 1);
    assert!(keyed(&svc, "helpers:Paseo:agent-1:req-1").is_empty());
}

#[tokio::test]
async fn a_request_still_open_is_not_told_again_when_the_last_look_was_not_written_down() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;
    let before_the_request = vault.job(id).unwrap().observed;

    paseo.lock().unwrap().permissions = vec![permission("agent-1", "req-1")];
    look(&svc, id).await;
    let told = keyed(&svc, "helpers:Paseo:agent-1:req-1");
    assert_eq!(told.len(), 1, "{:?}", svc.notices_now());

    // As if writing that look down had failed: the next look compares with
    // the one before the request, and finds it new again.
    let mut job = vault.job(id).unwrap();
    job.observed = before_the_request;
    vault.save_job(&job).unwrap();
    look(&svc, id).await;
    let again = keyed(&svc, "helpers:Paseo:agent-1:req-1");
    assert_eq!(again.len(), 1, "told once: {again:?}");
    assert_eq!(again[0].id, told[0].id);
    assert_eq!(again[0].state, NoticeState::Open);
}

#[tokio::test]
async fn paseo_down_is_told_once_even_when_the_look_that_told_it_was_not_written_down() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;

    paseo.lock().unwrap().down = true;
    look(&svc, id).await;
    let one_failure = vault.job(id).unwrap().observed;
    look(&svc, id).await;
    let told = keyed(&svc, "helpers:Paseo:down");
    assert_eq!(told.len(), 1);

    // As if writing down the second failure had failed: the next look counts
    // it again as the second.
    let mut job = vault.job(id).unwrap();
    job.observed = one_failure;
    vault.save_job(&job).unwrap();
    look(&svc, id).await;
    let again = keyed(&svc, "helpers:Paseo:down");
    assert_eq!(again.len(), 1, "told once: {again:?}");
    assert_eq!((again[0].id, again[0].state), (told[0].id, NoticeState::Open));
}

#[tokio::test]
async fn a_refused_sign_in_is_told_once_even_when_the_look_that_told_it_was_not_written_down() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;
    let let_in = vault.job(id).unwrap().observed;

    paseo.lock().unwrap().refuse = true;
    look(&svc, id).await;
    let told = keyed(&svc, "helpers:Paseo:sign-in");
    assert_eq!(told.len(), 1);

    // As if writing that look down had failed: nothing says it was told.
    let mut job = vault.job(id).unwrap();
    job.observed = let_in;
    vault.save_job(&job).unwrap();
    look(&svc, id).await;
    let again = keyed(&svc, "helpers:Paseo:sign-in");
    assert_eq!(again.len(), 1, "told once: {again:?}");
    assert_eq!((again[0].id, again[0].state), (told[0].id, NoticeState::Open));
}

#[tokio::test]
async fn paseo_going_down_and_coming_back_offers_to_carry_on_or_start_again() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;
    assert!(svc.notices_now().is_empty(), "nothing to tell: it is working");

    paseo.lock().unwrap().down = true;
    look(&svc, id).await;
    assert!(keyed(&svc, "helpers:Paseo:down").is_empty(), "one failure is a blip");
    look(&svc, id).await;
    let down = keyed(&svc, "helpers:Paseo:down");
    assert_eq!(down.len(), 1);
    assert_eq!(down[0].urgency, Urgency::High);
    assert_eq!(down[0].text, "Paseo stopped answering, so I can't see your agents for now.");
    assert_eq!(vault.job(id).unwrap().observed.unwrap().failures, 2);

    {
        let mut p = paseo.lock().unwrap();
        p.down = false;
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "idle")];
    }
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:down")[0].state, NoticeState::Resolved);
    let recover = keyed(&svc, "helpers:Paseo:recover");
    assert_eq!(recover.len(), 1);
    let recover = recover[0].clone();
    assert_eq!(recover.urgency, Urgency::High);
    assert_eq!(
        recover.text,
        "Paseo is back. brave chipmunk was working and stopped when it went down."
    );
    let values: Vec<&str> = recover.answers.iter().map(|a| a.value.as_str()).collect();
    assert_eq!(values, ["continue", "restart", "leave"]);
    assert_eq!(recover.recommended, Some(0));
    assert_eq!(
        recover.reply,
        Reply::Recover { connection: "Paseo".into(), helpers: vec!["agent-1".into()] }
    );
    assert!(calls(&paseo).is_empty(), "nothing is done without an answer");

    let said = helpers::answer(&svc, &vault, &recover, "Carry on").await.unwrap();
    assert_eq!(said, "Told brave chipmunk to carry on.");
    let (tool, args) = calls(&paseo).pop().unwrap();
    assert_eq!(tool, "send_agent_prompt");
    assert_eq!(
        args,
        json!({ "agentId": "agent-1", "prompt": "continue", "activeTurnBehavior": "steer" })
    );

    let said = helpers::answer(&svc, &vault, &recover, "start again").await.unwrap();
    assert_eq!(said, "Started brave chipmunk again.");
    let (tool, args) = calls(&paseo).pop().unwrap();
    assert_eq!(tool, "create_agent");
    assert_eq!(args["title"], "Add the helpers layer");
    assert_eq!(args["provider"], "claude/opus");
    assert_eq!(args["workspaceId"], "ws-1");
    let prompt = args["initialPrompt"].as_str().unwrap();
    assert!(prompt.contains("stopped when Paseo went down"), "{prompt}");
    assert!(prompt.contains("Add the helpers layer") && prompt.contains("worktree"), "{prompt}");

    let before = calls(&paseo).len();
    let said = helpers::answer(&svc, &vault, &recover, "Leave them").await.unwrap();
    assert_eq!(said, "Left them as they are.");
    assert_eq!(calls(&paseo).len(), before);
}

#[tokio::test]
async fn a_cancelled_follow_job_tells_nothing() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    vault.cancel_job(id, "the person stopped it").unwrap();

    follow::pass(&svc).await;
    assert!(svc.notices_now().is_empty());
    assert_eq!(vault.job(id).unwrap().status, JobStatus::Cancelled);
    assert!(helpers::followed(&vault).is_empty());
}

#[tokio::test]
async fn a_helper_that_finished_is_told_in_plain_words_and_a_reply_is_passed_on() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Add the tests", "running")];
        p.activity = "Showing 3 of 3 activities\n\n[User] add the tests\n\
                      I added the tests and all 12 pass. Merge when ready.\n[Bash] git status"
            .into();
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;

    let mut finished = agent("agent-1", "brave-chipmunk", "Add the tests", "idle");
    finished["requiresAttention"] = json!(true);
    finished["attentionReason"] = json!("finished");
    finished["attentionTimestamp"] = json!("2026-12-03T11:00:00Z");
    paseo.lock().unwrap().agents = vec![finished];
    look(&svc, id).await;
    let done = keyed(&svc, "helpers:Paseo:agent-1:done");
    assert_eq!(done.len(), 1, "{:?}", svc.notices_now());
    let n = done[0].clone();
    // No model is set up, so the plain line, quoting only its first sentence.
    assert_eq!(n.text, "brave chipmunk finished. It says: I added the tests and all 12 pass.");
    assert_eq!(n.urgency, Urgency::Normal);
    assert!(n.detail.contains("Merge when ready."), "{}", n.detail);
    assert_eq!(
        n.reply,
        Reply::Helper {
            connection: "Paseo".into(),
            helper: "agent-1".into(),
            ask: HelperAsk::Words,
            request: None,
        }
    );

    // The same flag at the next look is not news again.
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:done").len(), 1);

    // A reply goes to that helper, by its id, steering.
    let said = helpers::answer(&svc, &vault, &n, "Merge it.").await.unwrap();
    assert_eq!(said, "Sent to brave chipmunk.");
    assert_eq!(
        calls(&paseo),
        [(
            "send_agent_prompt".to_string(),
            json!({ "agentId": "agent-1", "prompt": "Merge it.", "activeTurnBehavior": "steer" })
        )]
    );

    // Looked at in Paseo itself: settled.
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Add the tests", "running")];
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:done")[0].state, NoticeState::Resolved);
}

#[tokio::test]
async fn a_helper_that_finished_while_paseo_could_not_be_reached_is_told_done_not_stopped() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![
            agent("agent-1", "brave-chipmunk", "Add the tests", "running"),
            agent("agent-2", "sordid-pony", "Write the plan", "running"),
        ];
        p.activity = "Showing 1 of 1 activities\n\nI added the tests and all 12 pass.".into();
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;

    paseo.lock().unwrap().down = true;
    look(&svc, id).await;
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:down").len(), 1);

    // Paseo kept working while Jatayu could not get through: one helper
    // ended its turn and raised a new "finished" flag, the other simply
    // stopped.
    {
        let mut p = paseo.lock().unwrap();
        p.down = false;
        let mut finished = agent("agent-1", "brave-chipmunk", "Add the tests", "idle");
        finished["requiresAttention"] = json!(true);
        finished["attentionReason"] = json!("finished");
        finished["attentionTimestamp"] = json!("2026-12-03T11:00:00Z");
        p.agents = vec![finished, agent("agent-2", "sordid-pony", "Write the plan", "idle")];
    }
    look(&svc, id).await;

    let done = keyed(&svc, "helpers:Paseo:agent-1:done");
    assert_eq!(done.len(), 1, "{:?}", svc.notices_now());
    assert_eq!(
        done[0].text,
        "brave chipmunk finished. It says: I added the tests and all 12 pass."
    );
    let recover = keyed(&svc, "helpers:Paseo:recover");
    assert_eq!(recover.len(), 1);
    assert_eq!(
        recover[0].reply,
        Reply::Recover { connection: "Paseo".into(), helpers: vec!["agent-2".into()] },
        "only the one that stopped is offered carry on"
    );
    assert!(recover[0].text.contains("sordid pony"), "{}", recover[0].text);
    assert!(!recover[0].text.contains("brave chipmunk"), "{}", recover[0].text);
}

#[tokio::test]
async fn stopping_a_follow_job_withdraws_what_it_was_waiting_on() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;
    paseo.lock().unwrap().down = true;
    look(&svc, id).await;
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:req-1")[0].state, NoticeState::Open);
    assert_eq!(keyed(&svc, "helpers:Paseo:down")[0].state, NoticeState::Open);

    vault.cancel_job(id, "the person stopped it").unwrap();
    follow::pass(&svc).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:req-1")[0].state, NoticeState::Withdrawn);
    assert_eq!(keyed(&svc, "helpers:Paseo:down")[0].state, NoticeState::Withdrawn);
    assert!(svc.notices_now().iter().all(|n| !n.is_open()), "{:?}", svc.notices_now());
}

#[tokio::test]
async fn a_connection_that_is_gone_ends_following_and_says_so_once() {
    let (paseo, url) = start("agent-mcp").await;
    {
        let mut p = paseo.lock().unwrap();
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Fix the login bug", "running")];
        p.permissions = vec![permission("agent-1", "req-1")];
    }
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:req-1")[0].state, NoticeState::Open);

    let connection = vault.connection_settings().unwrap().find("Paseo").unwrap().id;
    svc.call(Ctx::local(), "remove_connection", json!({ "id": connection })).await.unwrap();
    look(&svc, id).await;

    assert_eq!(vault.job(id).unwrap().status, JobStatus::Failed);
    assert_eq!(keyed(&svc, "helpers:Paseo:agent-1:req-1")[0].state, NoticeState::Withdrawn);
    let stopped = keyed(&svc, "helpers:Paseo:stopped");
    assert_eq!(stopped.len(), 1, "{:?}", svc.notices_now());
    assert_eq!(stopped[0].state, NoticeState::Open);
    assert_eq!(stopped[0].job, None);
    assert!(stopped[0].text.starts_with("I've stopped following"), "{}", stopped[0].text);

    // The next pass, with the job no longer live, leaves that news alone.
    follow::pass(&svc).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:stopped")[0].state, NoticeState::Open);
}

#[tokio::test]
async fn a_refused_password_is_told_as_such_once_and_not_as_paseo_being_down() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents =
        vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "running")];
    let (svc, _dir) = service("Paseo", &url).await;
    let vault = svc.get().unwrap();
    let id = helpers::start_following(&svc, &vault, "Paseo", None).await.unwrap();
    follow::pass(&svc).await;

    paseo.lock().unwrap().refuse = true;
    look(&svc, id).await;
    look(&svc, id).await;
    look(&svc, id).await;
    let refused = keyed(&svc, "helpers:Paseo:sign-in");
    assert_eq!(refused.len(), 1, "told once: {:?}", svc.notices_now());
    assert_eq!(refused[0].state, NoticeState::Open);
    assert!(refused[0].text.contains("refused my sign-in"), "{}", refused[0].text);
    assert!(refused[0].text.contains("Settings \u{2192} Connections"), "{}", refused[0].text);
    assert!(keyed(&svc, "helpers:Paseo:down").is_empty(), "not down");
    assert_eq!(vault.job(id).unwrap().observed.unwrap().failures, 0);

    // Let in again, after the agent finished meanwhile: settled, and no
    // "stopped when it went down".
    {
        let mut p = paseo.lock().unwrap();
        p.refuse = false;
        p.agents = vec![agent("agent-1", "brave-chipmunk", "Add the helpers layer", "idle")];
    }
    look(&svc, id).await;
    assert_eq!(keyed(&svc, "helpers:Paseo:sign-in")[0].state, NoticeState::Resolved);
    assert!(keyed(&svc, "helpers:Paseo:recover").is_empty());
    assert!(vault.job(id).unwrap().observed.unwrap().trouble.is_empty());
}

#[tokio::test]
async fn a_helper_past_the_first_page_is_still_found_and_told() {
    let (paseo, url) = start("agent-mcp").await;
    paseo.lock().unwrap().agents = (0..30)
        .map(|i| agent(&format!("agent-{i:02}"), &format!("folder-{i:02}"), "Old work", "idle"))
        .collect();
    let (svc, _dir) = support::vault::service(None);
    let added = connect(&svc, "Paseo", &url).await;
    check(&svc, &added).await;
    let vault = svc.get().unwrap();

    assert_eq!(helpers::list(&svc, &vault).await.unwrap().len(), 25, "a look is one page");
    assert_eq!(helpers::find(&svc, &vault, "folder 29").await.unwrap().id, "agent-29");
    let said =
        helpers::tell(&svc, &vault, "Paseo", "agent-29", "Pick this up again.").await.unwrap();
    assert_eq!(said, "Sent to folder 29.");
    assert_eq!(calls(&paseo)[0].1["agentId"], "agent-29");
    let why = helpers::find(&svc, &vault, "walrus").await.unwrap_err();
    assert!(why.contains("No helper is called") && why.contains("more"), "{why}");
}
