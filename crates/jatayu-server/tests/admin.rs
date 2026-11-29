//! The administrator's routes, through the real router.
//!
//! Driven with `oneshot` over a [`Host`] whose directory is a stand-in held in
//! memory: what is checked is who may ask, what each answer says and does not
//! say, and what a change does to the registry -- not the directory's own file,
//! which is `jatayu-cli`'s and tested there.

use axum::http::{Request, StatusCode};
use futures::future::BoxFuture;
use jatayu_core::Vault;
use jatayu_core::crypto::KdfParams;
use jatayu_core::id::UserId;
use jatayu_server::admin::{
    Invited, Person, PersonDetail, PersonState, UserAdmin, admin_router, admin_socket_router,
};
use jatayu_server::host::{Host, UserBackend, UserEntry, UserRuntime};
use jatayu_server::routes::{Server, Transport, router};
use jatayu_server::{Broadcaster, Registry};
use jatayu_service::Service;
use jatayu_service::ctx::Scope;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

struct Row {
    id: UserId,
    handle: String,
    display_name: String,
    active: bool,
    is_admin: bool,
    invited: bool,
}

/// The directory and the disk, in memory.
struct Shared {
    rows: Mutex<Vec<Row>>,
    storage: Mutex<HashMap<UserId, (PathBuf, PathBuf)>>,
    system: Option<Arc<Vault>>,
    status_file: Mutex<Option<PathBuf>>,
}

impl UserAdmin for Shared {
    fn people(&self) -> CommandResult<Vec<Person>> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .map(|r| Person {
                id: r.id,
                handle: r.handle.clone(),
                display_name: r.display_name.clone(),
                state: if r.invited {
                    PersonState::Invited
                } else if r.active {
                    PersonState::Active
                } else {
                    PersonState::Disabled
                },
                is_admin: r.is_admin,
                created_at: "2026-11-01T00:00:00Z".parse().unwrap(),
                last_login: None,
                vault_bytes: None,
                backup: None,
            })
            .collect())
    }

    fn invite(&self, handle: &str, display_name: &str, _days: u32) -> CommandResult<Invited> {
        let mut rows = self.rows.lock().unwrap();
        if rows.iter().any(|r| r.handle == handle) {
            return Err(CommandError::new(codes::CONFLICT, "that name is taken"));
        }
        let id = UserId::new();
        rows.push(Row {
            id,
            handle: handle.into(),
            display_name: display_name.into(),
            active: false,
            is_admin: false,
            invited: true,
        });
        Ok(Invited { user: id, code: "CODE-1234".into(), link: "jatayu://enroll?x".into() })
    }

    fn set_active(&self, handle: &str, active: bool) -> BoxFuture<'static, CommandResult<UserId>> {
        let found = {
            let mut rows = self.rows.lock().unwrap();
            rows.iter_mut().find(|r| r.handle == handle).map(|r| {
                r.active = active;
                r.id
            })
        };
        Box::pin(async move {
            found.ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))
        })
    }

    fn remove(&self, handle: &str) -> BoxFuture<'static, CommandResult<UserId>> {
        let found = {
            let mut rows = self.rows.lock().unwrap();
            let at = rows.iter().position(|r| r.handle == handle);
            at.map(|at| rows.remove(at).id)
        };
        Box::pin(async move {
            found.ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))
        })
    }

    fn details(&self) -> CommandResult<Vec<PersonDetail>> {
        Ok(self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.invited)
            .map(|r| PersonDetail {
                id: r.id,
                invite_expires_at: Some("2026-12-01T00:00:00Z".parse().unwrap()),
                disabled_since: None,
            })
            .collect())
    }

    fn reinvite(&self, handle: &str, _days: u32) -> CommandResult<Invited> {
        let rows = self.rows.lock().unwrap();
        let Some(row) = rows.iter().find(|r| r.handle == handle) else {
            return Err(CommandError::new(codes::NOT_FOUND, "nobody signs in as that"));
        };
        if !row.invited {
            return Err(CommandError::new(codes::CONFLICT, "they have already joined"));
        }
        Ok(Invited { user: row.id, code: "CODE-5678".into(), link: "jatayu://enroll?y".into() })
    }

    fn system_vault(&self) -> Option<Arc<Vault>> {
        self.system.clone()
    }

    fn storage_dirs(&self, user: &UserId) -> Option<(PathBuf, PathBuf)> {
        self.storage.lock().unwrap().get(user).cloned()
    }

    fn backup_status_file(&self) -> Option<PathBuf> {
        self.status_file.lock().unwrap().clone()
    }
}

struct Backend(Arc<Shared>);

impl UserBackend for Backend {
    fn by_handle(&self, handle: &str) -> Option<UserEntry> {
        self.0.rows.lock().unwrap().iter().find(|r| r.handle == handle).map(entry)
    }
    fn by_id(&self, id: &UserId) -> Option<UserEntry> {
        self.0.rows.lock().unwrap().iter().find(|r| r.id == *id).map(entry)
    }
    fn list(&self) -> Vec<UserEntry> {
        self.0.rows.lock().unwrap().iter().map(entry).collect()
    }
    fn enroll(
        &self,
        _code: &str,
        _password: &str,
        _timezone: Option<&str>,
    ) -> BoxFuture<'static, CommandResult<(UserId, String)>> {
        Box::pin(async { Err(CommandError::new("bad_code", "that invitation is not valid")) })
    }
    fn runtime(&self, _user: &UserId) -> BoxFuture<'static, CommandResult<Arc<UserRuntime>>> {
        Box::pin(async { Err(CommandError::new(codes::NOT_FOUND, "no runtime in this test")) })
    }
    fn admin(&self) -> Option<Arc<dyn UserAdmin>> {
        Some(self.0.clone())
    }
}

fn entry(row: &Row) -> UserEntry {
    UserEntry {
        id: row.id,
        handle: row.handle.clone(),
        active: row.active && !row.invited,
        is_admin: row.is_admin,
    }
}

struct World {
    dir: tempfile::TempDir,
    host: Arc<Host>,
    shared: Arc<Shared>,
    registry: Arc<Registry>,
    admin_token: String,
    admin_id: String,
    asha: UserId,
    ravi: UserId,
    ravi_token: String,
    ravi_device: String,
}

fn world(system: Option<Arc<Vault>>) -> World {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
    let row = |handle: &str, name: &str, active: bool, is_admin: bool, invited: bool| Row {
        id: UserId::new(),
        handle: handle.into(),
        display_name: name.into(),
        active,
        is_admin,
        invited,
    };
    let rows = vec![
        row("asha", "Asha", true, true, false),
        row("ravi", "Ravi", true, false, false),
        row("meera", "Meera", false, false, true),
    ];
    let (asha, ravi) = (rows[0].id, rows[1].id);
    let shared = Arc::new(Shared {
        rows: Mutex::new(rows),
        storage: Mutex::default(),
        system,
        status_file: Mutex::new(None),
    });
    let host = Host::multi(registry.clone(), Arc::new(Backend(shared.clone())), "Shared".into());
    let (admin_token, admin_id) = registry.issue_admin("ops").unwrap();
    let (ravi_token, ravi_device) =
        registry.issue_for(&ravi, "Ravi's phone", vec![Scope::All], false).unwrap();
    World {
        dir,
        host,
        shared,
        registry,
        admin_token,
        admin_id,
        asha,
        ravi,
        ravi_token,
        ravi_device,
    }
}

async fn send_to(
    app: axum::Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value, String) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("x-jatayu-protocol", jatayu_service::PROTOCOL.to_string())
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = if body.is_null() {
        axum::body::Body::empty()
    } else {
        axum::body::Body::from(serde_json::to_vec(&body).unwrap())
    };
    let response = app.oneshot(request.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null), text)
}

async fn admin(w: &World, method: &str, path: &str, body: Value) -> (StatusCode, Value, String) {
    send_to(admin_router(w.host.clone()), method, path, Some(&w.admin_token), body).await
}

fn key_set(value: &Value) -> Vec<String> {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

#[tokio::test]
async fn only_an_administrators_token_or_the_checked_socket_gets_in() {
    let w = world(None);
    let app = || admin_router(w.host.clone());
    let (status, _, _) = send_to(app(), "GET", "/v1/admin/users", None, Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // A person's own device is not an administrator, and reads like a token
    // nobody issued.
    let (status, _, _) =
        send_to(app(), "GET", "/v1/admin/users", Some(&w.ravi_token), Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _, _) =
        send_to(app(), "GET", "/v1/admin/users", Some("not a token"), Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body, _) = admin(&w, "GET", "/v1/admin/users", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["users"].as_array().unwrap().len(), 3);

    // The socket's router has no token to check: the listener checked the peer.
    let (status, body, _) =
        send_to(admin_socket_router(w.host.clone()), "GET", "/v1/admin/whoami", None, Value::Null)
            .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["via"], "socket");
}

#[tokio::test]
async fn an_administrators_token_opens_nothing_but_the_administrators_routes() {
    let w = world(None);
    let server = Server::for_host(w.host.clone(), String::new(), None);
    // On the listener everybody uses, the admin routes are there ...
    let (status, body, _) = send_to(
        router(server.clone(), Transport::Network),
        "GET",
        "/v1/admin/whoami",
        Some(&w.admin_token),
        Value::Null,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["via"], "token");
    assert_eq!(body["tokenName"], "ops");
    // ... and the same token is no way into a vault.
    let (status, _, _) = send_to(
        router(server, Transport::Network),
        "POST",
        "/v1/call/status",
        Some(&w.admin_token),
        json!({}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_personal_host_answers_nothing_here() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
    let host = Host::personal(
        Arc::new(Service::new()),
        registry.clone(),
        Arc::new(Broadcaster::new()),
        "Mine".into(),
    );
    for path in ["/v1/admin/users", "/v1/admin/health", "/v1/admin/models", "/v1/admin/whoami"] {
        let (status, _, _) =
            send_to(admin_router(host.clone()), "GET", path, None, Value::Null).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn what_the_administrator_is_shown_has_exactly_the_fields_decided_on() {
    let w = world(None);
    let (_, body, text) = admin(&w, "GET", "/v1/admin/users", Value::Null).await;
    let users = body["users"].as_array().unwrap();
    for user in users {
        assert_eq!(
            key_set(user),
            [
                "createdAt",
                "deviceUnlock",
                "devices",
                "disabledSince",
                "displayName",
                "handle",
                "inviteExpiresAt",
                "isAdmin",
                "lastLogin",
                "lastSeen",
                "open",
                "state",
                "storage"
            ]
        );
    }
    let ravi = users.iter().find(|u| u["handle"] == "ravi").unwrap();
    assert_eq!((ravi["devices"].as_u64(), ravi["state"].as_str()), (Some(1), Some("active")));
    assert_eq!(ravi["open"], false);
    assert!(ravi["lastSeen"].is_string());
    let meera = users.iter().find(|u| u["handle"] == "meera").unwrap();
    assert_eq!(meera["state"], "invited");
    assert!(meera["inviteExpiresAt"].is_string());
    assert!(!text.contains("codeHash") && !text.contains("code_hash"), "{text}");

    let (_, body, _) = admin(&w, "GET", "/v1/admin/users/ravi/devices", Value::Null).await;
    let device = &body["devices"][0];
    assert_eq!(
        key_set(device),
        ["created", "desktop", "expired", "id", "lastSeen", "name", "unlock"]
    );
    assert_eq!(device["unlock"], false);

    let (_, health, _) = admin(&w, "GET", "/v1/admin/health", Value::Null).await;
    assert_eq!(key_set(&health), ["backup", "people", "server", "sharedModels", "systemVault"]);
    assert_eq!(health["people"]["total"], 3);
    assert_eq!(health["people"]["invited"], 1);
    assert_eq!(health["systemVault"]["unlocked"], false);
}

#[tokio::test]
async fn switching_somebody_off_ends_their_devices_and_switching_on_does_not_bring_them_back() {
    let w = world(None);
    assert_eq!(w.registry.devices_for(&w.ravi).len(), 1);
    let (status, body, _) = admin(&w, "POST", "/v1/admin/users/ravi/disable", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "disabled");
    assert!(w.registry.devices_for(&w.ravi).is_empty());
    assert!(w.registry.authenticate_user(&w.ravi_token).is_err());

    let (status, body, _) = admin(&w, "POST", "/v1/admin/users/ravi/enable", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "active");
    assert!(w.registry.devices_for(&w.ravi).is_empty(), "a switched-off device came back");

    let (status, _, _) = admin(&w, "POST", "/v1/admin/users/nobody/disable", Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = admin(&w, "POST", "/v1/admin/users/..%2Fx/disable", Value::Null).await;
    assert_ne!(status, StatusCode::OK);
}

#[tokio::test]
async fn removing_somebody_says_where_their_files_stay_and_never_claims_to_delete_them() {
    let w = world(None);
    let (status, body, _) = admin(&w, "DELETE", "/v1/admin/users/ravi", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(key_set(&body), ["folder", "handle"]);
    assert_eq!(body["folder"], format!("users/{}", w.ravi));
    assert!(w.registry.devices_for(&w.ravi).is_empty());
}

#[tokio::test]
async fn an_invitation_shows_its_code_once_and_a_bad_one_is_refused() {
    let w = world(None);
    let (status, body, _) = admin(
        &w,
        "POST",
        "/v1/admin/users",
        json!({ "handle": "neha", "displayName": "Neha", "days": 3 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!((body["code"].as_str(), body["handle"].as_str()), (Some("CODE-1234"), Some("neha")));
    assert_eq!(body["displayName"], "Neha");
    assert!(body["expiresAt"].is_string());
    // The listing never carries a code.
    let (_, _, text) = admin(&w, "GET", "/v1/admin/users", Value::Null).await;
    assert!(!text.contains("CODE-1234"));

    for bad in [
        json!({ "handle": "../x" }),
        json!({ "handle": "Neha Two" }),
        json!({ "handle": "ok", "days": 0 }),
        json!({ "handle": "ok", "days": 91 }),
    ] {
        let (status, _, _) = admin(&w, "POST", "/v1/admin/users", bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    // The name taken is a conflict.
    let (status, _, _) = admin(&w, "POST", "/v1/admin/users", json!({ "handle": "ravi" })).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // A new code for somebody still invited; a conflict for somebody who joined.
    let (status, body, _) = admin(&w, "POST", "/v1/admin/users/meera/invite", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["code"], "CODE-5678");
    let (status, _, _) = admin(&w, "POST", "/v1/admin/users/ravi/invite", Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_device_is_revoked_only_through_its_own_person() {
    let w = world(None);
    let path = |handle: &str| format!("/v1/admin/users/{handle}/devices/{}", w.ravi_device);
    // Asha is not Ravi: his device is not hers to lose.
    let (status, _, _) = admin(&w, "DELETE", &path("asha"), Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(w.registry.authenticate_user(&w.ravi_token).is_ok());
    // An administrator's token is not a device of anybody.
    let (status, _, _) =
        admin(&w, "DELETE", &format!("/v1/admin/users/ravi/devices/{}", w.admin_id), Value::Null)
            .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body, _) = admin(&w, "DELETE", &path("ravi"), Value::Null).await;
    assert_eq!((status, &body["ok"]), (StatusCode::OK, &json!(true)));
    assert!(w.registry.authenticate_user(&w.ravi_token).is_err());
    let _ = w.asha;
}

#[tokio::test]
async fn sizes_are_measured_from_file_lengths_while_the_vault_is_shut() {
    let w = world(None);
    let vault = w.dir.path().join("ravi-vault");
    let files = w.dir.path().join("ravi-files");
    std::fs::create_dir_all(vault.join("store")).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(vault.join("vault.json"), vec![0u8; 1000]).unwrap();
    std::fs::write(vault.join("store/db"), vec![0u8; 2000]).unwrap();
    std::fs::write(files.join("a"), vec![0u8; 500]).unwrap();
    w.shared.storage.lock().unwrap().insert(w.ravi, (vault, files));

    let (_, body, _) = admin(&w, "GET", "/v1/admin/users", Value::Null).await;
    let ravi = body["users"].as_array().unwrap().iter().find(|u| u["handle"] == "ravi").unwrap();
    assert_eq!(ravi["storage"]["vaultBytes"], 3000);
    assert_eq!(ravi["storage"]["filesBytes"], 500);
    assert_eq!(key_set(&ravi["storage"]), ["filesBytes", "measuredAt", "vaultBytes"]);
    // Somebody with nowhere measured has no size, not a made-up one.
    let asha = body["users"].as_array().unwrap().iter().find(|u| u["handle"] == "asha").unwrap();
    assert!(asha["storage"].is_null());
}

#[tokio::test]
async fn the_current_token_is_marked_and_revoking_it_needs_force() {
    let w = world(None);
    let (status, body, text) = admin(&w, "GET", "/v1/admin/tokens", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let tokens = body["tokens"].as_array().unwrap();
    assert_eq!(tokens.len(), 1, "{text}");
    assert_eq!(key_set(&tokens[0]), ["created", "current", "id", "lastSeen", "name"]);
    assert_eq!(tokens[0]["current"], true);
    assert!(!text.contains(&w.admin_token), "the token itself was listed");

    // A person's device is not one of these.
    let (status, _, _) =
        admin(&w, "DELETE", &format!("/v1/admin/tokens/{}", w.ravi_device), Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let path = format!("/v1/admin/tokens/{}", w.admin_id);
    let (status, _, _) = admin(&w, "DELETE", &path, Value::Null).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _, _) = admin(&w, "DELETE", &format!("{path}?force=true"), Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = admin(&w, "GET", "/v1/admin/whoami", Value::Null).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_address_that_sends_too_many_wrong_tokens_is_turned_away_for_a_while() {
    let w = world(None);
    for _ in 0..10 {
        let (status, _, _) = send_to(
            admin_router(w.host.clone()),
            "GET",
            "/v1/admin/users",
            Some("wrong"),
            Value::Null,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, body, _) = admin(&w, "GET", "/v1/admin/users", Value::Null).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "too_many_attempts");
}

fn system_vault(dir: &std::path::Path) -> SystemVault {
    let layout = ServerLayout::new(dir.join("server-root"), None);
    SystemVault::create_with(&layout, "an administrator's passphrase", KdfParams::insecure_fast())
        .unwrap()
}

#[tokio::test]
async fn a_key_goes_in_and_never_comes_back_out() {
    let scratch = tempfile::tempdir().unwrap();
    let system = system_vault(scratch.path());
    let w = world(Some(system.vault.clone()));

    let (status, body, text) = admin(&w, "GET", "/v1/admin/models", Value::Null).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(body["keyed"], json!([]));

    let (status, _, text) = admin(
        &w,
        "PUT",
        "/v1/admin/models/key",
        json!({ "tier": "medium", "key": "sk-SECRET-VALUE" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert!(!text.contains("sk-SECRET-VALUE"), "the answer to a save carried the key");
    let (_, body, text) = admin(&w, "GET", "/v1/admin/models", Value::Null).await;
    assert!(!text.contains("sk-SECRET-VALUE"), "a read carried the key");
    assert_eq!(body["keyed"].as_array().unwrap().len(), 1);

    // A blank one is refused; clearing takes it away.
    let (status, _, _) =
        admin(&w, "PUT", "/v1/admin/models/key", json!({ "tier": "medium", "key": "  " })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body, _) = admin(&w, "DELETE", "/v1/admin/models/key/medium", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["keyed"], json!([]));
    let (status, _, _) = admin(&w, "DELETE", "/v1/admin/models/key/huge", Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The settings are saved whole and answered back.
    let (_, current, _) = admin(&w, "GET", "/v1/admin/models", Value::Null).await;
    let mut settings = current["settings"].clone();
    settings["medium"]["model"] = json!("a-model-the-administrator-chose");
    let (status, saved, text) =
        admin(&w, "PUT", "/v1/admin/models", json!({ "settings": settings })).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    assert_eq!(saved["settings"]["medium"]["model"], "a-model-the-administrator-chose");
}

#[tokio::test]
async fn a_locked_system_vault_says_so_in_a_sentence_and_a_missing_one_says_that() {
    let scratch = tempfile::tempdir().unwrap();
    let system = system_vault(scratch.path());
    system.vault.lock();
    let w = world(Some(system.vault.clone()));
    let (status, body, _) = admin(&w, "GET", "/v1/admin/models", Value::Null).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "locked");
    assert!(body["message"].as_str().unwrap().contains("jatayu admin unlock"));
    let (status, _, _) =
        admin(&w, "PUT", "/v1/admin/models/key", json!({ "tier": "medium", "key": "sk-whatever" }))
            .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let none = world(None);
    let (status, body, _) = admin(&none, "GET", "/v1/admin/models", Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
}

#[tokio::test]
async fn backups_are_read_from_the_status_file_and_never_from_a_vault() {
    let w = world(None);
    let file = w.dir.path().join("backup-status.json");
    std::fs::write(
        &file,
        json!({
            "version": 1,
            "users": {
                w.ravi.to_string(): {
                    "lastAttempt": "2026-11-02T10:00:00Z",
                    "lastSuccess": "2026-11-01T10:00:00Z",
                    "lastError": "the disk is full",
                    "failingSince": "2026-11-02T10:00:00Z"
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    *w.shared.status_file.lock().unwrap() = Some(file);

    let (status, body, _) = admin(&w, "GET", "/v1/admin/backups", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["configured"], false);
    let lines = body["people"].as_array().unwrap();
    // Somebody who has not joined has no backups to show.
    assert_eq!(lines.len(), 2);
    let ravi = lines.iter().find(|l| l["handle"] == "ravi").unwrap();
    assert_eq!(
        key_set(ravi),
        ["failingSince", "handle", "lastAttempt", "lastError", "lastSuccess", "open"]
    );
    assert_eq!(ravi["lastError"], "the disk is full");
    assert_eq!(ravi["open"], false);

    let (_, health, _) = admin(&w, "GET", "/v1/admin/health", Value::Null).await;
    assert_eq!(health["backup"]["failing"], 1);
}

#[tokio::test]
async fn usage_says_it_is_not_measured_until_something_measures_it() {
    let w = world(None);
    let (status, body, _) = admin(&w, "GET", "/v1/admin/usage", Value::Null).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["available"], false);
    assert_eq!(body["people"], json!([]));
    assert_eq!(body["month"].as_str().unwrap().len(), 7);
    let (status, _, _) = admin(&w, "GET", "/v1/admin/usage?month=../../x", Value::Null).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A backend with no limits says it does not offer them.
    let (status, body, _) = admin(&w, "GET", "/v1/admin/limits", Value::Null).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "unsupported");
}

#[tokio::test]
async fn a_notice_cannot_be_tested_where_none_is_set_up() {
    let w = world(None);
    let (status, body, _) =
        admin(&w, "POST", "/v1/admin/wake/test", json!({ "handle": "ravi" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["code"], "unsupported");
    let (status, _, _) =
        admin(&w, "POST", "/v1/admin/wake/test", json!({ "handle": "nobody" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
