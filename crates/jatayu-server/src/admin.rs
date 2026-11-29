//! The administrator's routes on a server holding several people's vaults:
//! the people, their devices, the administrators' tokens, the shared models,
//! the backup, usage -- never anybody's vault.
//!
//! Reached through the administrator's socket (checked by the peer's
//! credentials) or with an administrator's token over the same listener
//! everybody else uses. No route here ever asks a person's own service to do
//! anything; the one thing done to a running person is locking them, and
//! only so that switching them off or removing them is not a promise their
//! open vault could outlive. A test reads this module's source and fails if
//! that ever stops being true.
//!
//! # What the administrator sees
//!
//! Names, sizes, dates and device lists: who is on the server, whether they
//! have joined, whether their vault is open or locked right now, how many
//! devices they have, when they last signed in, how large their folders are
//! on disk and how their last backup went. Never a record, a title, a key, an
//! address or a count of anything inside a vault -- there is no route that
//! could say, because none of them reaches inside one. The shapes are in
//! [`wire`], with a test that pins every field.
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
//! answers nothing at all. A token that is not an administrator's -- a
//! person's device, say -- is turned away the same way an unknown one is, and
//! an address that sends too many wrong ones is turned away for a while.
//!
//! # What goes on the wire
//!
//! The invitation code, once, in the answer to the invitation; nothing else
//! secret, and nothing in a log -- not a code, a token, a password, a key or a
//! name from inside a vault.

pub mod models;
pub mod stats;
pub mod wire;

use crate::host::Host;
use crate::wire::path;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use futures::future::BoxFuture;
use jatayu_core::id::UserId;
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use wire::{AdminDevice, AdminToken, Via};

/// What a socket that checked its peer puts in each request's extensions, so
/// the routes know no token is needed. See the module doc.
#[derive(Debug, Clone, Copy)]
pub struct LocalAdmin;

/// How a request got in, for the routes that care which token it carried.
#[derive(Debug, Clone)]
struct Asker {
    via: Via,
    /// The token's row id; `None` over the socket.
    token_id: Option<String>,
    token_name: String,
}

/// How long an invitation lasts when the administrator does not say.
const DEFAULT_INVITE_DAYS: u32 = 7;

/// The most an administrator's request body may be: settings, a name, a key.
const MAX_BODY_BYTES: usize = 64 * 1024;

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

/// The dates around a person that [`Person`] has no place for: when an
/// invitation lapses and since when somebody has been switched off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonDetail {
    pub id: UserId,
    pub invite_expires_at: Option<jiff::Timestamp>,
    pub disabled_since: Option<jiff::Timestamp>,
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

/// What a backend without the optional half answers.
fn not_offered(what: &str) -> CommandError {
    CommandError::new(codes::UNSUPPORTED, format!("this server does not offer {what}"))
}

/// What the administrator's routes need from the directory and the disk,
/// supplied by the command line next to [`crate::host::UserBackend`] (which
/// hands this out as `admin()`). Plain data and verbs on names: nothing here
/// opens a vault. Everything past the first four is optional -- a backend
/// that has no answer leaves the default, and the route says so.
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

    /// When each invitation lapses and since when each person is off.
    fn details(&self) -> CommandResult<Vec<PersonDetail>> {
        Ok(Vec::new())
    }
    /// A new code for somebody still invited, or whose code lapsed. Refused
    /// as a conflict for somebody who has joined.
    fn reinvite(&self, _handle: &str, _days: u32) -> CommandResult<Invited> {
        Err(not_offered("new invitation codes"))
    }
    /// The server's own vault -- shared models, their keys, the backup's
    /// settings -- and nobody's. `None` before there is one.
    fn system_vault(&self) -> Option<Arc<jatayu_core::Vault>> {
        None
    }
    /// The folder the server keeps everything in, for the room left on its
    /// disk.
    fn data_root(&self) -> Option<PathBuf> {
        None
    }
    /// Where `user`'s vault and files folders are, to measure by size.
    fn storage_dirs(&self, _user: &UserId) -> Option<(PathBuf, PathBuf)> {
        None
    }
    /// The clear-text file the backup writes each person's last outcome to.
    fn backup_status_file(&self) -> Option<PathBuf> {
        None
    }
    /// Each person's month of shared AI, as counts, when this server measures
    /// it; `None` when it does not.
    fn usage(&self, _month: Option<&str>) -> CommandResult<Option<wire::UsageReport>> {
        Ok(None)
    }
    /// The monthly limits on shared AI: the default and each exception.
    fn limits(&self) -> CommandResult<Value> {
        Err(not_offered("limits"))
    }
    /// Set the default limits (`handle` is `None`), or one person's
    /// exception; `None` for `caps` takes an exception away. Answers the new
    /// limits.
    fn set_limits(&self, _handle: Option<&str>, _caps: Option<Value>) -> CommandResult<Value> {
        Err(not_offered("limits"))
    }
    /// Back up `handle` now, or everybody due when `None`.
    fn run_backup(&self, _handle: Option<&str>) -> BoxFuture<'static, CommandResult<()>> {
        Box::pin(async { Err(not_offered("backups")) })
    }
    /// Lay a person's last good backup down in place of their vault. The
    /// route has already stopped their runtime; the old folder is kept by the
    /// backend, never deleted.
    fn restore_user(
        &self,
        _handle: &str,
        _snapshot: Option<String>,
        _use_backup_header: bool,
    ) -> BoxFuture<'static, CommandResult<Value>> {
        Box::pin(async { Err(not_offered("restoring a person's backup")) })
    }
}

/// The administrator's router. See the module doc for who may use it.
pub fn admin_router(host: Arc<Host>) -> Router {
    use axum::extract::DefaultBodyLimit;
    // Fixed now, so "started" is when the server was, not when somebody
    // first looked.
    let _ = stats::started_at();
    let routes = Router::new()
        .route("/whoami", get(whoami))
        .route("/health", get(health))
        .route("/users", get(list_users).post(invite))
        .route("/users/{handle}/invite", post(reinvite))
        .route("/users/{handle}/disable", post(disable))
        .route("/users/{handle}/enable", post(enable))
        .route("/users/{handle}", delete(remove))
        .route("/users/{handle}/devices", get(devices))
        .route("/users/{handle}/devices/{id}", delete(revoke_device))
        .route("/users/{handle}/restore", post(restore_user))
        .route("/users/{handle}/limits", put(set_person_limits))
        .route("/tokens", get(tokens))
        .route("/tokens/{id}", delete(revoke_token))
        .route("/models", get(get_models).put(save_models))
        .route("/models/key", put(set_model_key))
        .route("/models/key/{tier}", delete(clear_model_key))
        .route("/backups", get(backups))
        .route("/backups/run", post(run_backup))
        .route("/usage", get(usage))
        .route("/limits", get(get_limits).put(set_limits))
        .route("/wake/test", post(wake_test));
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
async fn gate(State(host): State<Arc<Host>>, mut req: Request, next: Next) -> Response {
    if !host.is_multi() {
        return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
    }
    if req.extensions().get::<LocalAdmin>().is_some() {
        req.extensions_mut().insert(Asker {
            via: Via::Socket,
            token_id: None,
            token_name: String::new(),
        });
        return next.run(req).await;
    }
    let source = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    if host.admin_turned_away(source) {
        return refuse(
            StatusCode::TOO_MANY_REQUESTS,
            "too_many_attempts",
            "too many wrong tokens from that address; try again in a few minutes",
        );
    }
    let Some(token) = crate::auth::bearer(req.headers(), crate::auth::Leniency::Exact) else {
        host.admin_failed(source);
        return refuse(StatusCode::UNAUTHORIZED, "unauthorized", "This request carried no token.");
    };
    // The registry compares in constant time; a person's token, a token with
    // no row and an expired one all read the same.
    match host.registry().authenticate_user(token) {
        Ok(known) if known.admin => {
            host.admin_ok(source);
            let id = known.ctx.caller.device_id().map(str::to_string);
            let name = id
                .as_deref()
                .and_then(|id| host.registry().device(id))
                .map(|d| d.name)
                .unwrap_or_default();
            req.extensions_mut().insert(Asker { via: Via::Token, token_id: id, token_name: name });
            next.run(req).await
        }
        _ => {
            host.admin_failed(source);
            refuse(
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "This token is not an administrator's.",
            )
        }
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

/// A handle that is also a plain name, or a refusal.
fn checked_handle(raw: &str) -> CommandResult<String> {
    let handle = handle_of(raw);
    if wire::valid_handle(&handle) {
        Ok(handle)
    } else {
        Err(CommandError::new(codes::INVALID, "that is not a name anybody can sign in as"))
    }
}

/// The person who signs in as `handle`, or a plain not-found.
fn person_named(host: &Host, handle: &str) -> CommandResult<crate::host::UserEntry> {
    host.backend()
        .and_then(|backend| backend.by_handle(&handle_of(handle)))
        .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))
}

fn answer<T: Serialize>(result: CommandResult<T>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(e) => failure(e),
    }
}

// ---- the server ---------------------------------------------------------------

async fn whoami(State(host): State<Arc<Host>>, Extension(asker): Extension<Asker>) -> Response {
    Json(wire::Whoami {
        token_name: asker.token_name,
        via: asker.via,
        server: stats::server_info(&host),
    })
    .into_response()
}

/// How the server is doing, in counts and facts about the machine. Nothing of
/// anybody's.
async fn health(State(host): State<Arc<Host>>) -> Response {
    answer(stats::health(&host).await)
}

// ---- people -----------------------------------------------------------------

async fn list_users(State(host): State<Arc<Host>>) -> Response {
    answer(stats::users(&host).await.map(|users| json!({ "users": users })))
}

/// What an invitation asks: who, as what, for how long. `name` is what the
/// first version of this route called the display name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Invitation {
    handle: String,
    #[serde(default, alias = "name")]
    display_name: String,
    #[serde(default)]
    days: Option<u32>,
}

/// Days an invitation may be asked to last, or a refusal.
fn checked_days(days: Option<u32>) -> CommandResult<u32> {
    let days = days.unwrap_or(DEFAULT_INVITE_DAYS);
    if days == 0 || days > wire::MAX_INVITE_DAYS {
        return Err(CommandError::new(
            codes::INVALID,
            format!("an invitation lasts 1 to {} days", wire::MAX_INVITE_DAYS),
        ));
    }
    Ok(days)
}

/// What an invitation made by the directory is, as the page is told.
fn invited_answer(handle: String, display_name: String, days: u32, made: Invited) -> wire::Invited {
    wire::Invited {
        handle,
        display_name,
        code: made.code,
        expires_at: jiff::Timestamp::now()
            .checked_add(jiff::SignedDuration::from_hours(i64::from(days) * 24))
            .unwrap_or_else(|_| jiff::Timestamp::now()),
        user: Some(made.user),
        link: Some(made.link),
    }
}

async fn invite(State(host): State<Arc<Host>>, Json(body): Json<Invitation>) -> Response {
    let made = (|| {
        let handle = checked_handle(&body.handle)?;
        let days = checked_days(body.days)?;
        let name = if body.display_name.trim().is_empty() {
            handle.clone()
        } else {
            body.display_name.trim().to_string()
        };
        let made = admin_of(&host)?.invite(&handle, &name, days)?;
        tracing::info!("an invitation was made");
        Ok::<_, CommandError>(invited_answer(handle, name, days, made))
    })();
    // Created: a new way in now exists.
    match made {
        Ok(invited) => (StatusCode::CREATED, Json(invited)).into_response(),
        Err(e) => failure(e),
    }
}

async fn reinvite(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let made = (|| {
        let handle = checked_handle(&handle)?;
        let admin = admin_of(&host)?;
        let name = admin
            .people()?
            .into_iter()
            .find(|p| p.handle == handle)
            .map(|p| p.display_name)
            .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))?;
        let made = admin.reinvite(&handle, DEFAULT_INVITE_DAYS)?;
        tracing::info!("a new invitation code was made");
        Ok::<_, CommandError>(invited_answer(handle, name, DEFAULT_INVITE_DAYS, made))
    })();
    answer(made)
}

/// Everything that makes a person's running vault stop being reachable: the
/// runtime is taken out of the host (which ends their streams and web
/// sessions), their devices are revoked, and the key is dropped from memory.
/// Their data is not touched.
///
/// The service is told it locked, not only the vault: that is what closes
/// the person's web sessions (so an old cookie cannot pass again once they
/// are switched back on) and drops the tokens, transfers and sign-ins held
/// in memory.
async fn stand_down(host: &Host, user: &UserId) {
    let runtime = host.remove(user);
    let _ = host.registry().revoke_user(user);
    if let Some(rt) = runtime
        && let Some(vault) = rt.service.get()
    {
        vault.lock();
        rt.service.locked().await;
    }
}

/// The person as the page lists them, after a change to them.
async fn listed(host: &Arc<Host>, handle: &str) -> CommandResult<wire::AdminUser> {
    stats::users(host)
        .await?
        .into_iter()
        .find(|u| u.handle == handle)
        .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "nobody signs in as that"))
}

/// Run `work` to the end even if the HTTP request that asked for it goes
/// away. Axum drops a handler's future when the client disconnects (a proxy
/// timeout, a closed tab); a wind-down or a restore dropped part way would
/// leave a stopped runtime cached and a restore hold standing. The handler
/// awaits the task, so the answer is unchanged when the client stays.
async fn detached<T, F>(work: F) -> CommandResult<T>
where
    T: Send + 'static,
    F: std::future::Future<Output = CommandResult<T>> + Send + 'static,
{
    match tokio::spawn(work).await {
        Ok(outcome) => outcome,
        Err(_) => Err(CommandError::new(codes::INTERNAL, "that was interrupted on the server")),
    }
}

async fn disable(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let outcome = detached(async move {
        let handle = checked_handle(&handle)?;
        let admin = admin_of(&host)?;
        let id = person_named(&host, &handle)?.id;
        // Stopped before the directory says so, so there is no moment when
        // they are listed as off and still running.
        stand_down(&host, &id).await;
        admin.set_active(&handle, false).await?;
        listed(&host, &handle).await
    })
    .await;
    answer(outcome)
}

async fn enable(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    // Nothing to bring up: their runtime is made when they next sign in.
    let outcome = async {
        let handle = checked_handle(&handle)?;
        admin_of(&host)?.set_active(&handle, true).await?;
        listed(&host, &handle).await
    }
    .await;
    answer(outcome)
}

async fn remove(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let outcome = detached(async move {
        let handle = checked_handle(&handle)?;
        let admin = admin_of(&host)?;
        let id = person_named(&host, &handle)?.id;
        stand_down(&host, &id).await;
        admin.remove(&handle).await?;
        // Their files stay where they are; this says where, for the
        // sentence that tells the administrator to delete them by hand.
        Ok::<_, CommandError>(json!({ "handle": handle, "folder": format!("users/{id}") }))
    })
    .await;
    answer(outcome)
}

// ---- devices ----------------------------------------------------------------

async fn devices(State(host): State<Arc<Host>>, Path(handle): Path<String>) -> Response {
    let listing = checked_handle(&handle).and_then(|handle| {
        let person = person_named(&host, &handle)?;
        let registry = host.registry();
        let devices: Vec<AdminDevice> = registry
            .devices_for(&person.id)
            .into_iter()
            .map(|d| AdminDevice {
                unlock: registry.unlock_of(&d.id).is_some(),
                id: d.id,
                name: d.name,
                desktop: d.desktop,
                created: d.created,
                last_seen: d.last_seen,
                expired: d.expired,
            })
            .collect();
        Ok(json!({ "devices": devices }))
    });
    answer(listing)
}

/// Take one device off a person -- one of theirs and nobody else's, so a
/// device id that belongs to another person, or to an administrator, reads as
/// no such device. Its unlock key goes with its row.
async fn revoke_device(
    State(host): State<Arc<Host>>,
    Path((handle, id)): Path<(String, String)>,
) -> Response {
    let outcome = checked_handle(&handle).and_then(|handle| {
        let person = person_named(&host, &handle)?;
        if !wire::valid_id(&id) || !host.registry().revoke_for(&person.id, &id)? {
            return Err(CommandError::new(codes::NOT_FOUND, "no such device"));
        }
        Ok(json!({ "ok": true }))
    });
    answer(outcome)
}

// ---- administrators' tokens ---------------------------------------------------

async fn tokens(State(host): State<Arc<Host>>, Extension(asker): Extension<Asker>) -> Response {
    let listed: Vec<AdminToken> = host
        .registry()
        .admin_tokens()
        .into_iter()
        .map(|d| AdminToken {
            current: asker.token_id.as_deref() == Some(d.id.as_str()),
            id: d.id,
            name: d.name,
            created: d.created,
            last_seen: d.last_seen,
        })
        .collect();
    Json(json!({ "tokens": listed })).into_response()
}

#[derive(Deserialize, Default)]
struct Force {
    #[serde(default)]
    force: bool,
}

/// Revoke an administrator's token. The one the request carries needs
/// `?force=true`, so the page cannot do it by accident; a person's device is
/// not one of these and reads as no such token.
async fn revoke_token(
    State(host): State<Arc<Host>>,
    Extension(asker): Extension<Asker>,
    Path(id): Path<String>,
    Query(Force { force }): Query<Force>,
) -> Response {
    let outcome = (|| {
        let is_admin_token =
            wire::valid_id(&id) && host.registry().device(&id).is_some_and(|d| d.admin);
        if !is_admin_token {
            return Err(CommandError::new(codes::NOT_FOUND, "no such token"));
        }
        if asker.token_id.as_deref() == Some(id.as_str()) && !force {
            return Err(CommandError::new(
                codes::CONFLICT,
                "that is the token this request carries; revoking it ends this access",
            ));
        }
        host.registry().revoke(&id)?;
        Ok(json!({ "ok": true }))
    })();
    answer(outcome)
}

// ---- the shared models ----------------------------------------------------------

async fn get_models(State(host): State<Arc<Host>>) -> Response {
    answer(models::get(&host).await)
}

async fn save_models(
    State(host): State<Arc<Host>>,
    Json(body): Json<models::SaveBody>,
) -> Response {
    answer(models::save(&host, body).await)
}

async fn set_model_key(
    State(host): State<Arc<Host>>,
    Json(body): Json<models::KeyBody>,
) -> Response {
    answer(models::set_key(&host, body).await)
}

async fn clear_model_key(State(host): State<Arc<Host>>, Path(tier): Path<String>) -> Response {
    let outcome = async {
        let slot = models::slot_from_segment(&tier)?;
        models::clear_key(&host, slot).await
    }
    .await;
    answer(outcome)
}

// ---- backups, usage and limits ---------------------------------------------------

async fn backups(State(host): State<Arc<Host>>) -> Response {
    answer(stats::backups(&host).await)
}

#[derive(Deserialize, Default)]
struct RunBackup {
    #[serde(default)]
    handle: Option<String>,
}

/// Back somebody up now, or everybody who is due.
async fn run_backup(State(host): State<Arc<Host>>, body: Option<Json<RunBackup>>) -> Response {
    let outcome = async {
        let handle = match body.and_then(|Json(b)| b.handle) {
            Some(raw) => {
                let handle = checked_handle(&raw)?;
                person_named(&host, &handle)?;
                Some(handle)
            }
            None => None,
        };
        admin_of(&host)?.run_backup(handle.as_deref()).await?;
        Ok::<_, CommandError>(json!({ "ok": true }))
    }
    .await;
    answer(outcome)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Restore {
    #[serde(default)]
    snapshot: Option<String>,
    #[serde(default)]
    use_backup_header: bool,
}

/// Lay a person's backup down over their vault. Their runtime is stopped
/// first and their vault locked, so nothing holds the folder that is about to
/// be swapped; their devices are left as they are, because the vault's key
/// does not change and a device's own unlock key still opens it.
async fn restore_user(
    State(host): State<Arc<Host>>,
    Path(handle): Path<String>,
    body: Option<Json<Restore>>,
) -> Response {
    let outcome = detached(async move {
        let handle = checked_handle(&handle)?;
        let admin = admin_of(&host)?;
        let id = person_named(&host, &handle)?.id;
        let Restore { snapshot, use_backup_header } = body.map(|Json(b)| b).unwrap_or_default();
        if let Some(rt) = host.retire(&id)
            && let Some(vault) = rt.service.get()
        {
            vault.lock();
            // As a disable does: sessions and in-memory secrets go with the key.
            rt.service.locked().await;
        }
        admin.restore_user(&handle, snapshot, use_backup_header).await
    })
    .await;
    answer(outcome)
}

#[derive(Deserialize, Default)]
struct MonthQuery {
    #[serde(default)]
    month: Option<String>,
}

/// A month as `2026-11`, or a refusal -- it ends up in a file name.
fn checked_month(month: Option<&str>) -> CommandResult<Option<&str>> {
    match month {
        None => Ok(None),
        Some(m)
            if m.len() == 7
                && m.as_bytes()[4] == b'-'
                && m.bytes().enumerate().all(|(i, b)| i == 4 || b.is_ascii_digit()) =>
        {
            Ok(Some(m))
        }
        Some(_) => Err(CommandError::new(codes::INVALID, "a month is written like 2026-11")),
    }
}

async fn usage(State(host): State<Arc<Host>>, Query(q): Query<MonthQuery>) -> Response {
    let outcome =
        checked_month(q.month.as_deref()).and_then(|month| stats::usage(&admin_of(&host)?, month));
    answer(outcome)
}

async fn get_limits(State(host): State<Arc<Host>>) -> Response {
    answer(admin_of(&host).and_then(|admin| admin.limits()))
}

/// Replace the default limits.
async fn set_limits(State(host): State<Arc<Host>>, Json(caps): Json<Value>) -> Response {
    answer(admin_of(&host).and_then(|admin| admin.set_limits(None, Some(caps))))
}

/// Replace one person's limits, or -- with `null` -- take their exception
/// away so the default applies again.
async fn set_person_limits(
    State(host): State<Arc<Host>>,
    Path(handle): Path<String>,
    Json(caps): Json<Value>,
) -> Response {
    let outcome = checked_handle(&handle).and_then(|handle| {
        person_named(&host, &handle)?;
        let caps = if caps.is_null() { None } else { Some(caps) };
        admin_of(&host)?.set_limits(Some(&handle), caps)
    });
    answer(outcome)
}

// ---- notices -----------------------------------------------------------------------

#[derive(Deserialize)]
struct WakeTest {
    handle: String,
}

/// Send the content-free restart notice to somebody now, to see that it
/// arrives. Reads nothing of theirs.
async fn wake_test(State(host): State<Arc<Host>>, Json(body): Json<WakeTest>) -> Response {
    let outcome = async {
        let handle = checked_handle(&body.handle)?;
        let id = person_named(&host, &handle)?.id;
        let Some(notifier) = host.notifier() else {
            return Err(CommandError::new(
                codes::UNSUPPORTED,
                "this server has no notice settings; see server/notify.json",
            ));
        };
        let outcomes = notifier.wake(&id, crate::wake::WakeKind::Test).await;
        Ok(json!({ "outcomes": outcomes }))
    }
    .await;
    answer(outcome)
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
        assert_eq!(checked_handle("  Asha ").unwrap(), "asha");
        assert_eq!(checked_handle("../x").unwrap_err().code, codes::INVALID);
        assert_eq!(checked_handle("").unwrap_err().code, codes::INVALID);
    }

    #[test]
    fn the_directorys_person_carries_the_facts_around_a_vault_and_nothing_in_it() {
        let json = serde_json::to_value(person(PersonState::Active)).unwrap();
        let mut keys: Vec<&str> = json.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "backup",
                "createdAt",
                "displayName",
                "handle",
                "id",
                "isAdmin",
                "lastLogin",
                "state",
                "vaultBytes"
            ]
        );
        assert_eq!(json["state"], "active");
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
    fn an_invitation_with_no_length_lasts_the_default_and_takes_either_name_for_a_name() {
        let body: Invitation = serde_json::from_value(json!({ "handle": "asha" })).unwrap();
        assert_eq!(checked_days(body.days).unwrap(), DEFAULT_INVITE_DAYS);
        assert!(body.display_name.is_empty());
        let body: Invitation =
            serde_json::from_value(json!({ "handle": "asha", "displayName": "Asha", "days": 3 }))
                .unwrap();
        assert_eq!((body.display_name.as_str(), body.days), ("Asha", Some(3)));
        let old: Invitation =
            serde_json::from_value(json!({ "handle": "asha", "name": "Asha" })).unwrap();
        assert_eq!(old.display_name, "Asha");
    }

    #[test]
    fn an_invitation_lasts_between_one_day_and_the_most() {
        assert!(checked_days(Some(0)).is_err());
        assert!(checked_days(Some(wire::MAX_INVITE_DAYS + 1)).is_err());
        assert_eq!(checked_days(Some(1)).unwrap(), 1);
        assert_eq!(checked_days(Some(wire::MAX_INVITE_DAYS)).unwrap(), wire::MAX_INVITE_DAYS);
    }

    #[test]
    fn what_an_invitation_answers_names_the_code_once_and_when_it_lapses() {
        let made = Invited {
            user: UserId(uuid::Uuid::from_u128(1)),
            code: "ABCDE-FGHJK".into(),
            link: "jatayu://enroll?host=x".into(),
        };
        let before = jiff::Timestamp::now();
        let answer = invited_answer("asha".into(), "Asha".into(), 3, made);
        let json = serde_json::to_value(&answer).unwrap();
        assert_eq!(json["code"], "ABCDE-FGHJK");
        assert_eq!(json["handle"], "asha");
        assert_eq!(json["link"], "jatayu://enroll?host=x");
        let span = answer.expires_at.as_second() - before.as_second();
        assert!((3 * 86400 - 5..=3 * 86400 + 5).contains(&span), "{span}");
    }

    #[test]
    fn a_month_is_checked_before_it_is_used() {
        assert_eq!(checked_month(None).unwrap(), None);
        assert_eq!(checked_month(Some("2026-11")).unwrap(), Some("2026-11"));
        for bad in ["", "2026-1", "2026/11", "../../etc", "2026-111", "abcd-ef"] {
            assert!(checked_month(Some(bad)).is_err(), "{bad}");
        }
    }
}
