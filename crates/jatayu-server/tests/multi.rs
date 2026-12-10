//! Several people on one server, through the real router.
//!
//! Not the TLS harness `serve.rs` uses: what is checked here is the order and
//! the routing of a request -- which person's service a token reaches, what a
//! lock or a removal does to everybody else, and what a sign-in gives away --
//! so these drive [`jatayu_server::routes::router`] directly, as the router's
//! own tests do, over a [`Host`] holding two real vaults. The directory the
//! host asks is a stub in this file; the real one is `jatayu-cli`'s.
//!
//! The process's own mode is left alone (personal), because a host's mode is
//! its own: the last test builds a personal server beside the shared one and
//! shows it answering as it always did.

use axum::http::{Request, StatusCode};
use futures::StreamExt;
use jatayu_core::id::UserId;
use jatayu_server::host::{Host, UserBackend, UserEntry, UserRuntime};
use jatayu_server::routes::{Server, Transport, router};
use jatayu_server::{Broadcaster, Registry};
use jatayu_service::Service;
use jatayu_service::ctx::Scope;
use jatayu_service::error::{CommandError, CommandResult};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tower::ServiceExt;

const PROTOCOL: u32 = jatayu_service::PROTOCOL;

/// The directory the host asks: who exists, whether they are switched on,
/// and the runtime each has. Joining always fails here -- the real backend
/// makes vaults, which is not what these tests are about.
struct Directory {
    people: Mutex<Vec<UserEntry>>,
    runtimes: HashMap<UserId, Arc<UserRuntime>>,
    /// How each person asked to be reached while their vault is locked.
    contacts: Mutex<HashMap<UserId, jatayu_vault::users::Contact>>,
}

impl Directory {
    fn switch(&self, handle: &str, active: bool) {
        for person in self.people.lock().unwrap().iter_mut() {
            if person.handle == handle {
                person.active = active;
            }
        }
    }
}

impl UserBackend for Directory {
    fn by_handle(&self, handle: &str) -> Option<UserEntry> {
        self.people.lock().unwrap().iter().find(|p| p.handle == handle).cloned()
    }

    fn by_id(&self, id: &UserId) -> Option<UserEntry> {
        self.people.lock().unwrap().iter().find(|p| p.id == *id).cloned()
    }

    fn list(&self) -> Vec<UserEntry> {
        self.people.lock().unwrap().clone()
    }

    fn enroll(
        &self,
        _code: &str,
        _password: &str,
        _timezone: Option<&str>,
    ) -> futures::future::BoxFuture<'static, CommandResult<(UserId, String)>> {
        Box::pin(async {
            Err::<(UserId, String), CommandError>(CommandError::new(
                "bad_code",
                "that invitation is not valid",
            ))
        })
    }

    fn runtime(
        &self,
        user: &UserId,
    ) -> futures::future::BoxFuture<'static, CommandResult<Arc<UserRuntime>>> {
        let rt = self.runtimes.get(user).cloned();
        Box::pin(async move { rt.ok_or_else(|| CommandError::new("not_found", "no such person")) })
    }

    fn contact(&self, id: &UserId) -> Option<jatayu_vault::users::Contact> {
        self.contacts.lock().unwrap().get(id).cloned()
    }

    fn set_contact(&self, id: &UserId, contact: jatayu_vault::users::Contact) -> CommandResult<()> {
        self.contacts.lock().unwrap().insert(*id, contact);
        Ok(())
    }
}

struct Person {
    id: UserId,
    handle: &'static str,
    password: String,
    journal: String,
    rt: Arc<UserRuntime>,
    token: String,
}

struct World {
    _dir: tempfile::TempDir,
    host: Arc<Host>,
    server: Arc<Server>,
    directory: Arc<Directory>,
    ada: Person,
    bob: Person,
}

/// A person with a vault of their own, sealed under their own password, one
/// journal in it named for them, and the runtime the host would hold.
fn person(dir: &std::path::Path, handle: &'static str) -> (Person, Arc<Service>) {
    let root = dir.join(handle);
    std::fs::create_dir_all(&root).unwrap();
    let password = format!("{handle}'s own password");
    let vault = jatayu_vault::create(
        &root,
        jatayu_core::VaultConfig {
            name: handle.into(),
            backend: "sqlite".into(),
            settings: Default::default(),
            password: Some(password.clone()),
            kdf: Default::default(),
            auto_lock_seconds: 900,
            forget_key_seconds: 0,
        },
    )
    .unwrap();
    let journal = format!("{handle}'s journal");
    vault.save_journal(&jatayu_core::Journal::new(&journal)).unwrap();

    let id = UserId::new();
    let service = Arc::new(Service::new());
    service.set_user(id);
    service.set(vault);
    let rt = UserRuntime::new(id, handle.into(), service.clone());
    service.set_events(rt.event_sink());
    (Person { id, handle, password, journal, rt, token: String::new() }, service)
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
    let (mut ada, _) = person(dir.path(), "ada");
    let (mut bob, _) = person(dir.path(), "bob");

    let directory = Arc::new(Directory {
        people: Mutex::new(
            [&ada, &bob]
                .iter()
                .map(|p| UserEntry {
                    id: p.id,
                    handle: p.handle.to_string(),
                    active: true,
                    is_admin: false,
                })
                .collect(),
        ),
        runtimes: [(ada.id, ada.rt.clone()), (bob.id, bob.rt.clone())].into_iter().collect(),
        contacts: Mutex::default(),
    });
    let host = Host::multi(registry.clone(), directory.clone(), "Shared".into());
    // Ada's runtime is up; Bob's is opened by the backend on his first
    // request, which is how a device that outlived a restart gets in.
    host.insert(ada.rt.clone());

    ada.token = registry.issue_for(&ada.id, "Ada's laptop", vec![Scope::All], false).unwrap().0;
    bob.token = registry.issue_for(&bob.id, "Bob's laptop", vec![Scope::All], false).unwrap().0;
    let server = Server::for_host(host.clone(), String::new(), None);
    World { _dir: dir, host, server, directory, ada, bob }
}

/// One request, as `(status, json, text)`.
async fn send(
    server: &Arc<Server>,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-jatayu-protocol", PROTOCOL.to_string())
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = if body.is_null() {
        axum::body::Body::empty()
    } else {
        axum::body::Body::from(serde_json::to_vec(&body).unwrap())
    };
    let response =
        router(server.clone(), Transport::Network).oneshot(request.body(body).unwrap()).await;
    let response = response.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null), text)
}

async fn call(server: &Arc<Server>, token: &str, name: &str, args: Value) -> (StatusCode, Value) {
    let args = if args.is_null() { json!({}) } else { args };
    let (status, answer, _) =
        send(server, "POST", &format!("/v1/call/{name}"), Some(token), args).await;
    (status, answer)
}

/// A person's event stream, open.
async fn events(server: &Arc<Server>, token: &str) -> axum::body::BodyDataStream {
    let request = Request::builder()
        .method("GET")
        .uri("/v1/events")
        .header("x-jatayu-protocol", PROTOCOL.to_string())
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = router(server.clone(), Transport::Network).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.into_body().into_data_stream()
}

/// What the stream says next within `within`: `Err` if nothing, `Ok(None)` if
/// the stream ended.
async fn next_frame(
    stream: &mut axum::body::BodyDataStream,
    within: Duration,
) -> Result<Option<String>, tokio::time::error::Elapsed> {
    let next = tokio::time::timeout(within, stream.next()).await?;
    Ok(next.and_then(|chunk| chunk.ok()).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

#[tokio::test]
async fn a_token_reaches_its_own_persons_vault_and_nobody_elses() {
    let w = world().await;
    for (me, other) in [(&w.ada, &w.bob), (&w.bob, &w.ada)] {
        let (status, answer) = call(&w.server, &me.token, "list_journals", Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let text = answer.to_string();
        assert!(text.contains(&me.journal), "{} did not see their own journal: {text}", me.handle);
        assert!(!text.contains(&other.journal), "{} saw {}'s: {text}", me.handle, other.handle);
    }
}

#[tokio::test]
async fn a_device_that_names_nobody_reaches_nobody() {
    let w = world().await;
    // The kind of row every personal server has: no person. A shared server
    // must not map it onto whoever "nobody" would have been.
    let (orphan, _) = w.host.registry().issue("Left over", vec![Scope::All], false).unwrap();
    let (status, answer) = call(&w.server, &orphan, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");

    // An administrator's token opens the admin routes, not a person's vault.
    let (admin, _) = w.host.registry().issue_admin("Operator").unwrap();
    let (status, answer) = call(&w.server, &admin, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
}

#[tokio::test]
async fn a_person_who_is_switched_off_is_refused_at_once() {
    let w = world().await;
    let (status, _) = call(&w.server, &w.bob.token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    w.directory.switch("bob", false);
    let (status, answer) = call(&w.server, &w.bob.token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");
    // ...and Ada is not.
    let (status, _) = call(&w.server, &w.ada.token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn one_persons_lock_leaves_anothers_stream_and_vault_alone() {
    let w = world().await;
    // Bob's first request brings his runtime up through the backend.
    let (status, _) = call(&w.server, &w.bob.token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let mut ada_stream = events(&w.server, &w.ada.token).await;
    let mut bob_stream = events(&w.server, &w.bob.token).await;

    let (status, answer) = call(&w.server, &w.ada.token, "lock", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    // Ada is told her own vault locked...
    let mut told = String::new();
    while !told.contains("lockState") {
        match next_frame(&mut ada_stream, Duration::from_secs(5)).await {
            Ok(Some(frame)) => told.push_str(&frame),
            other => panic!("Ada's stream did not say her vault locked: {other:?} {told:?}"),
        }
    }
    // ...and Bob is told nothing, and his vault is as it was.
    assert!(
        next_frame(&mut bob_stream, Duration::from_millis(400)).await.is_err(),
        "Bob's stream heard something when Ada locked"
    );
    assert!(w.bob.rt.service.get().unwrap().is_unlocked());
    assert!(!w.ada.rt.service.get().unwrap().is_unlocked());
}

#[tokio::test]
async fn removing_a_person_ends_their_stream_and_not_the_others() {
    let w = world().await;
    let (status, _) = call(&w.server, &w.bob.token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let mut ada_stream = events(&w.server, &w.ada.token).await;
    let mut bob_stream = events(&w.server, &w.bob.token).await;

    w.host.remove(&w.ada.id);

    let ended = next_frame(&mut ada_stream, Duration::from_secs(5)).await;
    assert!(matches!(ended, Ok(None)), "Ada's stream outlived her removal: {ended:?}");
    assert!(next_frame(&mut bob_stream, Duration::from_millis(400)).await.is_err());
}

#[tokio::test]
async fn a_shared_server_says_nothing_of_any_vault_before_somebody_signs_in() {
    let w = world().await;
    let (status, hello, _) = send(&w.server, "GET", "/v1/hello", None, Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        hello,
        json!({"name":"Shared","protocol":PROTOCOL,"fingerprint":"","locked":true,
               "pairing":false,"multiUser":true})
    );
}

#[tokio::test]
async fn a_name_nobody_has_is_answered_exactly_as_a_wrong_password_is() {
    let w = world().await;
    w.directory.switch("bob", false);

    let mut answers = Vec::new();
    for (user, password) in
        [("nobody", "whatever"), ("ada", "not her password"), ("bob", w.bob.password.as_str())]
    {
        let started = Instant::now();
        let (status, answer, _) = send(
            &w.server,
            "POST",
            "/v1/login",
            None,
            json!({"user": user, "password": password, "deviceName": "Laptop"}),
        )
        .await;
        // The same delay, whatever it was: no Argon2 ran for the first and
        // the third, and one did for the second.
        assert!(
            started.elapsed() >= Duration::from_millis(900),
            "{user} was answered in {:?}",
            started.elapsed()
        );
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{user}: {answer}");
        answers.push(answer);
    }
    assert_eq!(answers[0], answers[1], "a missing person and a wrong password differ");
    assert_eq!(answers[0], answers[2], "a switched-off person and a wrong password differ");
    assert_eq!(answers[0]["code"], "bad_password");
}

#[tokio::test]
async fn a_code_for_one_person_adds_their_device_only_with_their_password() {
    let w = world().await;
    // What `jatayu pair --user bob` asks the running server for.
    let code = w.server.registry.new_pairing_code_for(&w.bob.id, false);
    let pair = |password: Option<&str>| json!({"code": code, "deviceName": "Bob's phone", "scopes": [], "password": password});

    let (_, answer, _) = send(&w.server, "POST", "/v1/pair", None, pair(None)).await;
    assert_eq!(answer["code"], "password_required", "{answer}");
    // Somebody else's password is not his, even one that opens a vault here.
    let (_, answer, _) =
        send(&w.server, "POST", "/v1/pair", None, pair(Some(&w.ada.password))).await;
    assert_eq!(answer["code"], "bad_password", "{answer}");
    assert!(w.server.registry.pairing_open_for(&w.bob.id), "a wrong password spent his code");

    let (status, paired, _) =
        send(&w.server, "POST", "/v1/pair", None, pair(Some(&w.bob.password))).await;
    assert_eq!(status, StatusCode::OK, "{paired}");
    assert_eq!(paired["user"], "bob");
    assert!(!w.server.registry.pairing_open_for(&w.bob.id));
}

#[tokio::test]
async fn signing_in_gives_a_token_for_that_person_only() {
    let w = world().await;
    let (status, paired, _) = send(
        &w.server,
        "POST",
        "/v1/login",
        None,
        json!({"user": "ada", "password": w.ada.password, "deviceName": "Ada's phone"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paired}");
    assert_eq!(paired["user"], "ada");
    let token = paired["token"].as_str().unwrap();

    let (status, answer) = call(&w.server, token, "list_journals", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let text = answer.to_string();
    assert!(text.contains(&w.ada.journal) && !text.contains(&w.bob.journal), "{text}");
}

#[tokio::test]
async fn a_wrong_invitation_is_refused_after_the_same_delay_as_a_wrong_password() {
    let w = world().await;
    let started = Instant::now();
    let (status, answer, _) = send(
        &w.server,
        "POST",
        "/v1/enroll",
        None,
        json!({"code": "not a code", "password": "a long enough password", "deviceName": "Phone"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{answer}");
    assert_eq!(answer["code"], "bad_code");
    assert!(started.elapsed() >= Duration::from_millis(900), "{:?}", started.elapsed());
}

#[tokio::test]
async fn the_oauth_callback_takes_nothing_it_did_not_begin_and_echoes_nothing() {
    let w = world().await;
    let (status, _, page) = send(
        &w.server,
        "GET",
        "/v1/oauth/callback?state=sneaky-state&code=sneaky-code",
        None,
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(page.contains("did not finish"));
    assert!(!page.contains("sneaky"), "the page gave back what the query carried");
}

/// The provider sends the browser to web access's address on a server that
/// has it, so the callback has to be a route there, with no session.
#[tokio::test]
async fn the_oauth_callback_is_a_route_on_the_web_transport_too() {
    let w = world().await;
    let request = Request::builder()
        .method("GET")
        .uri("/v1/oauth/callback?state=nobody-began-this&code=x")
        .body(axum::body::Body::empty())
        .unwrap();
    let response = router(w.server.clone(), Transport::Web).oneshot(request).await.unwrap();
    // Answered by the callback (it did not begin this), not by "nothing is here".
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

/// After a restart nobody's runtime is up; a valid collector token must reach
/// the person's (locked) vault and not be told it is unknown.
#[tokio::test]
async fn a_valid_token_is_not_unauthorized_while_the_runtime_is_not_up_yet() {
    let w = world().await;
    let (token, _) = w
        .host
        .registry()
        .issue_for(&w.bob.id, "Collector", vec![Scope::Heartbeats], false)
        .unwrap();
    let (status, answer, _) =
        send(&w.server, "GET", "/v1/screentime/hello", Some(&token), Value::Null).await;
    assert_ne!(status, StatusCode::UNAUTHORIZED, "{answer}");
    // ...and a person switched off is still the 401 an unknown token gets.
    w.directory.switch("bob", false);
    let (status, _, _) =
        send(&w.server, "GET", "/v1/screentime/hello", Some(&token), Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

/// A name nobody has is counted like one somebody has: the lockout comes at
/// the same attempt, so a stranger cannot tell them apart.
#[tokio::test]
async fn a_made_up_name_locks_out_like_a_real_one() {
    let w = world().await;
    let body = |user: &str| json!({"user": user, "password": "wrong", "deviceName": "Phone"});
    for name in ["ada", "nobody-at-all"] {
        let mut codes = Vec::new();
        for _ in 0..6 {
            let (_, answer, _) = send(&w.server, "POST", "/v1/login", None, body(name)).await;
            codes.push(answer["code"].as_str().unwrap_or("").to_string());
        }
        assert_eq!(codes[0], "bad_password", "{name}: {codes:?}");
        assert_eq!(codes[5], "too_many_attempts", "{name}: {codes:?}");
    }
}

/// A device that finds the vault locked after a restart sends its own half
/// and gets back in; the server kept only the wrapped key.
#[tokio::test]
async fn a_device_can_unlock_the_vault_with_its_own_key_until_it_is_taken_away() {
    let w = world().await;
    let key = "ab".repeat(32);
    let token = &w.ada.token;

    // Nothing is set up yet: a locked vault with no key to open it says so.
    let (status, _) = call(&w.server, token, "lock", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let (status, answer) = call(&w.server, token, "unlock_device", json!({"deviceKey": key})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    assert_eq!(answer["code"], "no_device_key");

    // Set up with the password, while it is open.
    let (status, answer) =
        call(&w.server, token, "unlock", json!({"password": w.ada.password})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (status, answer) = call(
        &w.server,
        token,
        "enable_device_unlock",
        json!({"password": w.ada.password, "deviceKey": key}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");

    // A wrong password does not set it up.
    let (status, answer) = call(
        &w.server,
        token,
        "enable_device_unlock",
        json!({"password": "not it", "deviceKey": key}),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");

    // After a lock -- as after a restart -- the key opens it; a wrong one does not.
    call(&w.server, token, "lock", Value::Null).await;
    let wrong = "cd".repeat(32);
    let (status, answer) =
        call(&w.server, token, "unlock_device", json!({"deviceKey": wrong})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    assert_eq!(answer["code"], "bad_device_key");
    assert!(!w.ada.rt.service.get().unwrap().is_unlocked());

    let (status, answer) = call(&w.server, token, "unlock_device", json!({"deviceKey": key})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["unlocked"], true);
    assert!(w.ada.rt.service.get().unwrap().is_unlocked());

    // Taken away, it opens nothing -- even with the right key.
    let (status, _) = call(&w.server, token, "disable_device_unlock", json!({})).await;
    assert_eq!(status, StatusCode::OK);
    call(&w.server, token, "lock", Value::Null).await;
    let (status, answer) = call(&w.server, token, "unlock_device", json!({"deviceKey": key})).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    assert_eq!(answer["code"], "no_device_key");
}

/// The other half of the promise: with a shared server in the process, one
/// vault's server answers what it always did, byte for byte.
#[tokio::test]
async fn a_personal_server_beside_a_shared_one_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
    let server = Server::new(
        Arc::new(Service::new()),
        registry.clone(),
        Arc::new(Broadcaster::new()),
        "Solo".into(),
        String::new(),
        true,
    );

    let (_, hello, _) = send(&server, "GET", "/v1/hello", None, Value::Null).await;
    assert_eq!(
        hello,
        json!({"name":"Solo","protocol":PROTOCOL,"fingerprint":"","locked":true,"pairing":false}),
    );

    let code = registry.new_pairing_code();
    let (status, paired, _) = send(
        &server,
        "POST",
        "/v1/pair",
        None,
        json!({"code": code, "deviceName": "Phone", "scopes": []}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{paired}");
    let mut keys: Vec<&str> = paired.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["deviceId", "protocol", "token"], "a personal pairing names nobody");

    // No way in by name.
    let (status, _, _) = send(&server, "POST", "/v1/login", None, json!({})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_person_sets_and_reads_their_own_contact_and_never_anybody_elses() {
    let w = world().await;
    let (status, view) = call(
        &w.server,
        &w.ada.token,
        "set_wake_contact",
        json!({ "ntfy": true, "email": " ada@example.org " }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let topic = view["ntfyTopic"].as_str().expect("a topic was made").to_string();
    assert!(topic.len() >= 16);
    assert_eq!(view["email"], "ada@example.org");
    // Nothing is set up on this server to send a notice with, and the view
    // says so, so a screen hides what cannot work.
    assert_eq!(
        (view["ntfyAvailable"].clone(), view["emailAvailable"].clone()),
        (json!(false), json!(false))
    );

    // Asking again keeps the topic; rotating makes another and the old is gone.
    let (_, again) = call(&w.server, &w.ada.token, "get_wake_contact", Value::Null).await;
    assert_eq!(again["ntfyTopic"], topic);
    let (status, rotated) = call(&w.server, &w.ada.token, "rotate_wake_topic", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_ne!(rotated["ntfyTopic"], topic);

    // Bob sees none of Ada's, and what he sets is his.
    let (_, bobs) = call(&w.server, &w.bob.token, "get_wake_contact", Value::Null).await;
    assert!(bobs["ntfyTopic"].is_null() && bobs["email"].is_null(), "{bobs}");
    let (status, _) =
        call(&w.server, &w.bob.token, "set_wake_contact", json!({ "ntfy": true })).await;
    assert_eq!(status, StatusCode::OK);
    let (_, adas) = call(&w.server, &w.ada.token, "get_wake_contact", Value::Null).await;
    assert_eq!(adas["ntfyTopic"], rotated["ntfyTopic"]);
    assert_ne!(adas["ntfyTopic"], json!(null));

    // What would do harm further on is refused where it is typed.
    let (status, refused) = call(
        &w.server,
        &w.ada.token,
        "set_wake_contact",
        json!({ "email": "a@b.example,c@d.example" }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    // A test notice has nothing to go out by here.
    let (status, refused) = call(&w.server, &w.ada.token, "test_wake_contact", Value::Null).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{refused}");
}

#[tokio::test]
async fn an_administrators_token_is_no_way_to_set_a_persons_contact() {
    let w = world().await;
    let (admin, _) = w.host.registry().issue_admin("ops").unwrap();
    for name in ["get_wake_contact", "set_wake_contact", "rotate_wake_topic", "test_wake_contact"] {
        let (status, _) = call(&w.server, &admin, name, json!({})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{name}");
    }
}
