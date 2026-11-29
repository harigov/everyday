//! The administrator's routes on a server holding several people's vaults:
//! the people, their devices, the server's settings, the shared models, the
//! backup, usage -- never anybody's vault.
//!
//! Reached only through the administrator's socket (checked by the peer's
//! credentials) or with an administrator's token. No route here ever calls
//! a person's `Service::call`.
//!
//! # What the administrator sees
//!
//! Names, sizes, dates and device lists: who is on the server, whether they
//! have joined, whether their vault is open or locked right now, how many
//! devices they have, when they last signed in, how large their vault is on
//! disk and how their last backup went. Never a record, a title, a key, an
//! address or a count of anything inside a vault -- there is no route that
//! could say, because none of them reaches the person's service for anything
//! but to lock it.
//!
//! # Who may ask
//!
//! The router refuses everything unless it was told the peer is the
//! administrator's own: a request carries [`LocalAdmin`] in its extensions
//! only if the socket it arrived on put it there after checking the peer's
//! credentials (see [`admin_socket_router`]); anything else must carry a
//! bearer token whose device row is an administrator's. A client cannot set
//! an extension, and the default is a refusal, so serving this router on a
//! listener nobody checked is closed, not open. On a personal server it
//! answers nothing at all.
//!
//! # What goes on the wire
//!
//! The invitation code, once, in the answer to the invitation; nothing else
//! secret, and nothing in a log -- not a code, a token, a password or a name
//! from inside a vault.

use crate::host::Host;
use crate::wire::path;
use axum::extract::{Path, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use futures::future::BoxFuture;
use jatayu_core::id::UserId;
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

/// What a socket that checked its peer puts in each request's extensions, so
/// the routes know no token is needed. See the module doc.
#[derive(Debug, Clone, Copy)]
pub struct LocalAdmin;

/// How long an invitation lasts when the administrator does not say.
const DEFAULT_INVITE_DAYS: u32 = 7;

/// The most an administrator's request body may be: a name and a handle.
const MAX_BODY_BYTES: usize = 16 * 1024;

/// Where somebody is in joining, as the administrator is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PersonState {
    /// Invited and not yet joined.
    Invited,
    /// Joined; may sign in.
    Active,
    /// Switched off by the administrator.
    Disabled,
}

/// One person, as the directory and the disk know them -- and nothing from
/// inside their vault.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: UserId,
    /// What they sign in as.
    pub handle: String,
    pub display_name: String,
    pub state: PersonState,
    pub is_admin: bool,
    pub created_at: jiff::Timestamp,
    pub last_login: Option<jiff::Timestamp>,
    /// How large their vault directory is on disk, when it has one.
    pub vault_bytes: Option<u64>,
    /// How their last backup went, in a few plain words ("ok, 3 hours ago"),
    /// or `None` when there is none. Never what was in it.
    pub backup: Option<String>,
}

/// What an invitation answers: the code to give the person, shown once, and
/// the link that finds the server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invited {
    pub user: UserId,
    pub code: String,
    pub link: String,
}

/// What the administrator's routes need from the directory and the disk,
/// supplied by the command line next to [`crate::host::UserBackend`] (which
/// hands this out as `admin()`). Plain data and verbs on names: nothing here
/// opens a vault.
pub trait UserAdmin: Send + Sync + 'static {
    /// Everybody in the directory, with the sizes and dates around them.
    fn people(&self) -> CommandResult<Vec<Person>>;
    /// Invite somebody to join as `handle`, for `days`. The link is the
    /// server's own, built where the server's address and certificate are
    /// known.
    fn invite(&self, handle: &str, display_name: &str, days: u32) -> CommandResult<Invited>;
    /// Switch `handle` off (`false`) or on again (`true`); answers who it was.
    fn set_active(&self, handle: &str, active: bool) -> BoxFuture<'static, CommandResult<UserId>>;
    /// Take `handle` out of the directory, and their vault with them;
    /// answers who it was. The route has already stopped their runtime and
    /// ended their devices.
    fn remove(&self, handle: &str) -> BoxFuture<'static, CommandResult<UserId>>;
}

/// The administrator's router. See the module doc for who may use it.
pub fn admin_router(host: Arc<Host>) -> Router {
    use axum::extract::DefaultBodyLimit;
    let routes = Router::new()
        .route("/users", get(list_users))
        .route("/users/invite", post(invite))
        .route("/users/{handle}/disable", post(disable))
        .route("/users/{handle}/enable", post(enable))
        .route("/users/{handle}", delete(remove))
        .route("/users/{handle}/devices", get(devices))
        .route("/devices/{id}", delete(revoke_device))
        .route("/health", get(health));
    Router::new()
        .nest(path::ADMIN, routes)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(axum::middleware::from_fn_with_state(host.clone(), gate))
        .with_state(host)
}

/// [`admin_router`] for the socket that checked its peer: every request is
/// marked [`LocalAdmin`]. Only a listener that has verified the peer's
/// credentials may serve this.
pub fn admin_socket_router(host: Arc<Host>) -> Router {
    admin_router(host).layer(axum::Extension(LocalAdmin))
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "code": code, "message": message }))).into_response()
}

fn failure(e: CommandError) -> Response {
    (crate::routes::status_for(&e.code), Json(e)).into_response()
}

/// Nothing gets past this without being the administrator's own socket or an
/// administrator's token; on a personal server nothing does.
async fn gate(State(host): State<Arc<Host>>, req: Request, next: Next) -> Response {
    if !host.is_multi() {
        return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
    }
    if req.extensions().get::<LocalAdmin>().is_some() {
        return next.run(req).await;
    }
    let Some(token) = crate::auth::bearer(req.headers(), crate::auth::Leniency::Exact) else {
        return refuse(StatusCode::UNAUTHORIZED, "unauthorized", "This request carried no token.");
    };
    // The registry compares in constant time; a person's token, a token with
    // no row and an expired one all read the same.
    match host.registry().authenticate_user(token) {
        Ok(known) if known.admin => next.run(req).await,
        _ => refuse(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "This token is not an administrator's.",
        ),
    }
}

/// What the directory-backed half is, or a refusal if this host has none.
fn admin_of(host: &Host) -> CommandResult<Arc<dyn UserAdmin>> {
    host.backend()
        .and_then(|backend| backend.admin())
        .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "this server has no directory"))
}

/// A handle as the directory writes it: trimmed and lower-case.
fn handle_of(raw: &str) -> String {
    raw.trim().to_lowercase()
}

/// The person who signs in as `handle`, or a plain not-found.
fn person_named(host: &Host, handle: &str) -> CommandResult<crate::host::UserEntry> {
    host.backend()
        .and_then(|backend| backend.by_handle(&handle_of(handle)))
        .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))
}

// ---- people -----------------------------------------------------------------

/// One person as listed: the directory's and the disk's facts, whether their
/// vault is open right now, and how many devices they have.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(flatten)]
    person: Person,
    /// Whether their vault is open on the server at this moment. A vault
    /// nobody has signed in to since the server started is locked.
    unlocked: bool,
    devices: usize,
}

async fn list_users(State(host): State<Arc<Host>>) -> Response {
    let listed = admin_of(&host).and_then(|admin| admin.people()).map(|people| {
        people
            .into_iter()
            .map(|person| {
                let unlocked = host
                    .resolve(&person.id)
                    .is_some_and(|rt| rt.service.get().is_some_and(|v| v.is_unlocked()));
                let devices = host.registry().devices_for(&person.id).len();
                Listed { person, unlocked, devices }
            })
            .collect::<Vec<_>>()
    });
    match listed {
        Ok(users) => Json(json!({ "users": users })).into_response(),
        Err(e) => failure(e),
    }
}

#[derive(Deserialize)]
struct Invitation {
    handle: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    days: Option<u32>,
}

async fn invite(State(host): State<Arc<Host>>, Json(body): Json<Invitation>) -> Response {
    let days = body.days.unwrap_or(DEFAULT_INVITE_DAYS);
    match admin_of(&host).and_then(|admin| admin.invite(&handle_of(&body.handle), &body.name, days))
    {
        Ok(invited) => {
            tracing::info!("an invitation was made");
            Json(json!({ "user": invited.user, "code": invited.code, "link": invited.link }))
                .into_response()
        }
        Err(e) => failure(e),
    }
}

/// Everything that makes a person's running vault stop being reachable: the
/// runtime is taken out of the host (which ends their streams and web
/// sessions), their devices are revoked, and the key is dropped from memory.
/// Their data is not touched.
fn stand_down(host: &Host, user: &UserId) {
    let runtime = host.remove(user);
    let _ = host.registry().revoke_user(user);
    if let Some(rt) = runtime
        && let Some(vault) = rt.service.get()
    {
        vault.lock();
    }
}

async fn disable(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let outcome = async {
        let admin = admin_of(&host)?;
        let id = person_named(&host, &handle)?.id;
        // Stopped before the directory says so, so there is no moment when
        // they are listed as off and still running.
        stand_down(&host, &id);
        admin.set_active(&handle_of(&handle), false).await?;
        Ok::<_, CommandError>(id)
    }
    .await;
    match outcome {
        Ok(user) => Json(json!({ "user": user, "active": false })).into_response(),
        Err(e) => failure(e),
    }
}

async fn enable(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    // Nothing to bring up: their runtime is made when they next sign in.
    let outcome = async {
        let admin = admin_of(&host)?;
        admin.set_active(&handle_of(&handle), true).await
    }
    .await;
    match outcome {
        Ok(user) => Json(json!({ "user": user, "active": true })).into_response(),
        Err(e) => failure(e),
    }
}

async fn remove(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let outcome = async {
        let admin = admin_of(&host)?;
        let id = person_named(&host, &handle)?.id;
        stand_down(&host, &id);
        admin.remove(&handle_of(&handle)).await?;
        Ok::<_, CommandError>(id)
    }
    .await;
    match outcome {
        Ok(user) => Json(json!({ "user": user, "removed": true })).into_response(),
        Err(e) => failure(e),
    }
}

// ---- devices ----------------------------------------------------------------

async fn devices(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    match person_named(&host, &handle) {
        Ok(person) => {
            Json(json!({ "devices": host.registry().devices_for(&person.id) })).into_response()
        }
        Err(e) => failure(e),
    }
}

/// Take one device off a person. Only a person's own devices: an
/// administrator's token is not listed here and is not revoked here, so that
/// this route cannot be used to lock the administrator out.
async fn revoke_device(State(host): State<Arc<Host>>, Path(id): Path<String>) -> Response {
    let revocable = host.registry().device(&id).is_some_and(|d| d.user.is_some() && !d.admin);
    if !revocable {
        return failure(CommandError::new(codes::NOT_FOUND, "no such device"));
    }
    match host.registry().revoke(&id) {
        Ok(removed) => Json(json!({ "revoked": removed })).into_response(),
        Err(e) => failure(e),
    }
}

// ---- the server ---------------------------------------------------------------

/// How the server is doing, in counts: how many people, in which state, how
/// many vaults are open and how many devices there are. Nothing of anybody's.
async fn health(State(host): State<Arc<Host>>) -> Response {
    let people = match admin_of(&host).and_then(|admin| admin.people()) {
        Ok(people) => people,
        Err(e) => return failure(e),
    };
    let count = |state: PersonState| people.iter().filter(|p| p.state == state).count();
    let open = host
        .runtimes()
        .iter()
        .filter(|rt| rt.service.get().is_some_and(|v| v.is_unlocked()))
        .count();
    let devices: usize = people.iter().map(|p| host.registry().devices_for(&p.id).len()).sum();
    Json(json!({
        "people": people.len(),
        "active": count(PersonState::Active),
        "invited": count(PersonState::Invited),
        "disabled": count(PersonState::Disabled),
        "open": open,
        "devices": devices,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(state: PersonState) -> Person {
        Person {
            id: UserId(uuid::Uuid::from_u128(1)),
            handle: "asha".into(),
            display_name: "Asha".into(),
            state,
            is_admin: false,
            created_at: "2026-11-01T00:00:00Z".parse().unwrap(),
            last_login: None,
            vault_bytes: Some(4096),
            backup: None,
        }
    }

    #[test]
    fn a_handle_is_read_as_the_directory_writes_it() {
        assert_eq!(handle_of("  Asha "), "asha");
        assert_eq!(handle_of("asha"), "asha");
    }

    #[test]
    fn a_listed_person_carries_the_facts_around_a_vault_and_nothing_in_it() {
        let listed = Listed { person: person(PersonState::Active), unlocked: true, devices: 2 };
        let json = serde_json::to_value(&listed).unwrap();
        let mut keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "backup",
                "createdAt",
                "devices",
                "displayName",
                "handle",
                "id",
                "isAdmin",
                "lastLogin",
                "state",
                "unlocked",
                "vaultBytes"
            ]
        );
        assert_eq!(json["state"], "active");
        assert_eq!(json["devices"], 2);
    }

    #[test]
    fn states_are_spelled_plainly() {
        for (state, word) in [
            (PersonState::Invited, "invited"),
            (PersonState::Active, "active"),
            (PersonState::Disabled, "disabled"),
        ] {
            assert_eq!(serde_json::to_value(state).unwrap(), json!(word));
        }
    }

    #[test]
    fn an_invitation_with_no_length_lasts_the_default() {
        let body: Invitation = serde_json::from_value(json!({ "handle": "asha" })).unwrap();
        assert_eq!(body.days.unwrap_or(DEFAULT_INVITE_DAYS), DEFAULT_INVITE_DAYS);
        assert!(body.name.is_empty());
        let body: Invitation =
            serde_json::from_value(json!({ "handle": "asha", "name": "Asha", "days": 3 })).unwrap();
        assert_eq!(body.days, Some(3));
    }

    #[test]
    fn what_an_invitation_answers_names_the_code_once_and_the_link() {
        let invited = Invited {
            user: UserId(uuid::Uuid::from_u128(1)),
            code: "ABCDE-FGHJK".into(),
            link: "jatayu://pair?host=x".into(),
        };
        let json = serde_json::to_value(&invited).unwrap();
        assert_eq!(json["code"], "ABCDE-FGHJK");
        assert_eq!(json["link"], "jatayu://pair?host=x");
    }
}
