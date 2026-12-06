//! What a browser can ask for, and the gatekeeper in front of all of it.
//!
//! # The gatekeeper runs first, for everything
//!
//! It wraps the whole router rather than being one of its layers, because
//! it has to rewrite the address of a media request before routing sees it
//! -- and because "everything" has to include the static files: a device
//! that may not use this vault has no business being handed even its login
//! page. In order, it:
//!
//! 1. refuses a request that came through a proxy;
//! 2. asks the [`Gate`] whether this peer may connect at all;
//! 3. refuses a write whose `Origin` is not this server;
//! 4. resolves the session -- from `/m/<media token>/...` for a picture or a
//!    body, from the cookie for anything else -- and tells the routes behind
//!    it through three headers of its own ([`SESSION_HEADER`],
//!    [`ACCESS_HEADER`] and [`USER_HEADER`], whose person is whose password
//!    the session typed), removing any copy a client sent first;
//! 5. adds the headers every answer carries (not HSTS -- see `gatekeeper`).
//!
//! The `/v1` routes are `crate::routes`' own, served with
//! `Transport::Web`, whose `authenticate` reads those headers and
//! nothing else.

use axum::extract::{ConnectInfo, Request, State};
use axum::handler::Handler;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::Deserialize;
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use super::Config;
use super::assets::Assets;
use super::network::{Admitted, Gate};
use super::session::{self, Sessions};
use crate::auth::Registry;
use crate::host::{self, Host, UserRuntime};
use crate::routes::Server;
use crate::wire;

/// Set by the gatekeeper, never believed from a client: the id of the
/// session this request belongs to.
pub(crate) const SESSION_HEADER: &str = "x-jatayu-web-session";
/// Set by the gatekeeper beside [`SESSION_HEADER`]: `full` for a request
/// that carried the cookie, `media` for one that carried the media token.
pub(crate) const ACCESS_HEADER: &str = "x-jatayu-web-access";
/// Set by the gatekeeper beside [`SESSION_HEADER`]: the person the session
/// belongs to -- their `UserId`, as text. Stripped from every request first,
/// as the other two are, so no client can claim somebody else's service.
pub(crate) const USER_HEADER: &str = "x-jatayu-web-user";
/// Sent by the page: which tab of the browser this is. Every tab shares the
/// one cookie, and so the one session; without this, a write made in one
/// tab was stamped with the very origin the other tab's event stream skips
/// as its own, and the other tab never heard about it. Only names an origin
/// -- it grants nothing, so a client that lies about it fools only itself.
pub(crate) const TAB_HEADER: &str = "x-jatayu-tab";

/// The origin a request's writes are stamped with and its event stream
/// skips: the session's id, and the tab's when the page named one.
pub(crate) fn origin_of(session: &str, headers: &HeaderMap) -> String {
    let tab: String = headers
        .get(TAB_HEADER)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(32)
        .collect();
    if tab.is_empty() { session.to_string() } else { format!("{session}.{tab}") }
}

/// Headers that say a proxy is in the way. Nothing here is meant to sit
/// behind one, and one that does would make every request look as if it
/// came from the proxy's own address.
const PROXY_HEADERS: &[&str] =
    &["forwarded", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-real-ip", "via"];

/// What the interface's own pages may do. The desktop window's policy
/// (`tauri.conf.json`) with its custom schemes swapped for this origin, and
/// with `frame-ancestors` so no other page can frame this one.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob:; media-src 'self' data: blob:; font-src 'self' data:; \
    connect-src 'self'; frame-src 'self'; worker-src 'self' blob:; \
    object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'";

/// How hard the interface's own files are compressed: harder than a command's
/// answer, since every built file is named after what is in it, and so is
/// packed once and kept for as long as the router (the page itself is small,
/// and asked for fresh).
const ASSET_LEVEL: u32 = 6;

/// What everything under `/v1/` is sent with unless its route said
/// otherwise: the same sandbox the desktop's `jatayu:` responses carry.
/// A blob's type is sniffed from its bytes, and a picture can be an SVG; a
/// person opening one by its address in this browser would otherwise run
/// its script on this origin, where the session cookie goes with every
/// request it makes.
const API_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

pub(crate) struct WebState {
    pub server: Arc<Server>,
    /// Whose services these routes reach: one on a personal server, a
    /// person each on a shared one.
    pub host: Arc<Host>,
    pub sessions: Arc<Sessions>,
    pub gate: Arc<Gate>,
    pub assets: Assets,
    pub registry: Arc<Registry>,
    pub config: Config,
    /// `https://name:port` for every name the certificate carries, for the
    /// `Origin` check. Updated by the supervisor when the names change.
    pub origins: RwLock<Vec<String>>,
}

impl WebState {
    fn origin_ok(&self, origin: &HeaderValue) -> bool {
        let Ok(origin) = origin.to_str() else { return false };
        self.origins.read().unwrap().iter().any(|o| o.eq_ignore_ascii_case(origin))
    }
}

/// The router, with the gatekeeper around it -- ready to serve.
pub(crate) fn app(state: Arc<WebState>) -> Router {
    let api = crate::routes::router(state.server.clone(), crate::routes::Transport::Web);
    let web = Router::new()
        .route("/web/hello", get(hello))
        .route("/web/login", post(login))
        .route("/web/logout", post(logout))
        .route("/web/events", get(events))
        .route("/web/ring", post(ring))
        // The interface's scripts and styles are four megabytes as built and
        // one compressed: seconds, the first time after an update, over a
        // phone's connection. Only here and on the API's own routes that
        // answer whole (see `routes::over_the_wire`) -- never the sign-in,
        // whose answer carries a secret beside what a stranger can choose.
        .fallback(asset.layer(axum::middleware::from_fn_with_state(
            crate::routes::Packing { level: ASSET_LEVEL, keep: Some(Arc::default()) },
            crate::routes::compress,
        )))
        .with_state(state.clone());
    let inner = api.merge(web);
    // Around the whole router, not as one of its layers: see the module doc.
    Router::new()
        .fallback_service(inner)
        .layer(axum::middleware::from_fn_with_state(state, gatekeeper))
}

// ---- the gatekeeper ----------------------------------------------------------

async fn gatekeeper(State(state): State<Arc<WebState>>, mut req: Request, next: Next) -> Response {
    let Some(peer) = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0) else {
        return refuse(StatusCode::FORBIDDEN, "forbidden", "This connection has no address.");
    };
    if PROXY_HEADERS.iter().any(|h| req.headers().contains_key(*h)) {
        return refuse(
            StatusCode::FORBIDDEN,
            "forbidden",
            "This server does not answer requests passed on by a proxy.",
        );
    }
    let admitted = match state.gate.admit(peer).await {
        Ok(admitted) => admitted,
        Err(why) => {
            tracing::info!(%peer, %why, "refused a browser");
            return refuse(
                StatusCode::FORBIDDEN,
                "forbidden",
                "This device may not open this vault.",
            );
        }
    };
    // Who the tailnet says this is, for the sign-in's log line and whatever
    // later wants to hold a person to their own devices.
    req.extensions_mut().insert(admitted);
    if !matches!(*req.method(), Method::GET | Method::HEAD)
        && let Some(origin) = req.headers().get(header::ORIGIN)
        && !state.origin_ok(origin)
    {
        return refuse(
            StatusCode::FORBIDDEN,
            "forbidden",
            "That page may not write to this vault.",
        );
    }

    // A socket: voice mode's, from the page itself. Any page on any site
    // can open a WebSocket to any address, with no preflight -- and a
    // browser cannot add a header to one, so the protocol header that keeps
    // other sites' requests out (see `crate::routes::check_protocol`) is not
    // there to do it. The origin is, and must be this server's.
    if is_websocket(req.headers()) {
        match req.headers().get(header::ORIGIN) {
            Some(origin) if state.origin_ok(origin) => {}
            _ => {
                return refuse(
                    StatusCode::FORBIDDEN,
                    "forbidden",
                    "That page may not open a connection to this vault.",
                );
            }
        }
        socket_query_to_headers(&mut req);
    }

    let ip = peer.ip().to_canonical();
    req.headers_mut().remove(SESSION_HEADER);
    req.headers_mut().remove(ACCESS_HEADER);
    req.headers_mut().remove(USER_HEADER);

    let path = req.uri().path().to_string();
    if let Some(rest) = path.strip_prefix("/m/") {
        let (token, tail) = rest.split_once('/').unwrap_or((rest, ""));
        let tail = format!("/{tail}");
        // Only what a page draws with an `<img>` or a `<video>`: a file's bytes
        // are `/v1/files/file/`, and not `/v1/files/upload/`, which is a POST
        // and goes through the cookie like every other write. Listen in a
        // browser is a `<video>` playing a reading as it is made, and where
        // its sentences begin (`crate::listen_stream`).
        let media = [
            "/v1/blob/",
            "/v1/mail/",
            "/v1/news/",
            "/v1/files/file/",
            "/v1/listen/audio",
            "/v1/listen/timeline",
        ]
        .iter()
        .any(|p| tail.starts_with(p));
        if !matches!(*req.method(), Method::GET | Method::HEAD) || !media {
            return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
        }
        let Some(session) = state.sessions.by_media(token, ip) else {
            return refuse(StatusCode::UNAUTHORIZED, "unauthorized", "Sign in again.");
        };
        let rewritten = match req.uri().query() {
            Some(q) => format!("{tail}?{q}"),
            None => tail,
        };
        match rewritten.parse::<Uri>() {
            Ok(uri) => *req.uri_mut() = uri,
            Err(_) => return refuse(StatusCode::BAD_REQUEST, codes::INVALID, "Not an address."),
        }
        mark(req.headers_mut(), &session, "media");
    } else if let Some(cookie) = session::cookie_from(req.headers())
        && let Some(session) = state.sessions.by_cookie(&cookie, ip)
    {
        mark(req.headers_mut(), &session, "full");
    }

    let api = req.uri().path().starts_with("/v1/");
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    if api && !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(API_POLICY));
    }
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    // No Strict-Transport-Security: it binds the whole host name, every port,
    // and this machine's tailnet name may well serve something else over
    // plain HTTP (a dev server, a dashboard) that it would break for a year.
    // There is no plain-HTTP listener here for it to protect anyway.
    response
}

/// Whether a request asks to become a WebSocket.
fn is_websocket(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// What a page puts in a socket's address because it cannot send headers --
/// `protocol` and `tab` -- put where every route reads them, in place of any
/// header of the same name. Nothing else in the query is touched.
fn socket_query_to_headers(req: &mut Request) {
    let Some(query) = req.uri().query() else { return };
    let pairs: Vec<(String, String)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    for (key, value) in pairs {
        let name = match key.as_str() {
            "protocol" => wire::headers::PROTOCOL,
            "tab" => TAB_HEADER,
            _ => continue,
        };
        // Digits and letters only: both are a number or an id.
        if value.is_empty() || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
            continue;
        }
        if let Ok(value) = HeaderValue::from_str(&value) {
            req.headers_mut().insert(name, value);
        }
    }
}

fn mark(headers: &mut HeaderMap, session: &session::SessionInfo, access: &'static str) {
    if let (Ok(id), Ok(user)) =
        (HeaderValue::from_str(&session.id), HeaderValue::from_str(&session.user.to_string()))
    {
        headers.insert(SESSION_HEADER, id);
        headers.insert(ACCESS_HEADER, HeaderValue::from_static(access));
        headers.insert(USER_HEADER, user);
    }
}

fn refuse(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({ "code": code, "message": message }))).into_response()
}

fn failure(e: CommandError) -> Response {
    (crate::routes::status_for(&e.code), Json(e)).into_response()
}

/// The session the gatekeeper found for a request that needs the cookie, and
/// the runtime of the person it belongs to.
///
/// The person is the one the session itself was opened for, never what a
/// header says: [`USER_HEADER`] is for the routes that have no session table
/// of their own to ask.
fn signed_in(
    state: &WebState,
    headers: &HeaderMap,
) -> Option<(session::SessionInfo, Arc<UserRuntime>)> {
    let id = headers.get(SESSION_HEADER)?.to_str().ok()?;
    if headers.get(ACCESS_HEADER).and_then(|v| v.to_str().ok()) != Some("full") {
        return None;
    }
    let info = state.sessions.by_id(id)?;
    let rt = state.host.resolve(&info.user)?;
    // Opened on the vault that is open now, or not at all: see
    // `Sessions::belongs_to`.
    let vault = rt.service.get()?;
    if !state.sessions.belongs_to(&info.user, vault.path()) {
        return None;
    }
    Some((info, rt))
}

// ---- /web/hello ---------------------------------------------------------------

/// What the page asks first: what this vault is called, whether this browser
/// is signed in, and -- when it is -- the vault's status and a media token.
///
/// A browser that is not signed in is told the vault is locked, whatever
/// the machine holding it thinks: from where it stands, it is. The status it
/// is given then carries the name and nothing else of the vault's -- not its
/// path, not its counts.
///
/// On a server holding several people there is no vault to describe before
/// somebody has signed in, and nothing about any of them to give away: the
/// answer is the server's name, that it holds several people, and that this
/// browser is not signed in. The page then asks who.
async fn hello(
    State(state): State<Arc<WebState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let multi = state.host.is_multi();
    let signed = signed_in(&state, &headers);
    if multi && signed.is_none() {
        return Json(json!({
            "name": state.host.name,
            "protocol": jatayu_service::PROTOCOL,
            "multiUser": true,
            "signedIn": false,
            "mediaToken": null,
            "status": null,
            "allowUnlock": state.config.allow_unlock,
        }))
        .into_response();
    }
    // A personal server has the one runtime; a session's own is the person's.
    let rt = match &signed {
        Some((_, rt)) => Some(rt.clone()),
        None => state.host.sole(),
    };
    let vault = rt.as_ref().and_then(|rt| rt.service.get());
    let unlocked = vault.as_ref().is_some_and(|v| v.is_unlocked());
    let media = match signed {
        Some(_) if unlocked => session::cookie_from(&headers)
            .and_then(|cookie| state.sessions.media_token(&cookie, peer.ip().to_canonical())),
        _ => None,
    };
    let status = match (&vault, &media) {
        (Some(v), Some(_)) => serde_json::to_value(v.status()).unwrap_or(Value::Null),
        (Some(v), None) => {
            let full = v.status();
            json!({
                "name": full.name,
                "backend": full.backend,
                "unlocked": false,
                "encrypted": full.encrypted,
                "autoLockSeconds": full.auto_lock_seconds,
                "forgetKeySeconds": 0,
                "path": "",
                "writable": full.writable,
            })
        }
        (None, _) => Value::Null,
    };
    let mut answer = json!({
        // The vault open now, not the one open when the switch was thrown --
        // the desktop can open another underneath a running server.
        "name": vault.as_ref().map(|v| v.name()).unwrap_or_else(|| state.host.name.clone()),
        "protocol": jatayu_service::PROTOCOL,
        "signedIn": media.is_some(),
        "mediaToken": media,
        "status": status,
        "allowUnlock": state.config.allow_unlock,
    });
    if multi && let (Some(rt), Some(object)) = (&rt, answer.as_object_mut()) {
        object.insert("multiUser".into(), Value::Bool(true));
        object.insert("user".into(), Value::String(rt.handle.clone()));
    }
    Json(answer).into_response()
}

// ---- /web/login -----------------------------------------------------------------

#[derive(Deserialize)]
struct Login {
    /// Who is signing in, on a server holding several people. Ignored on a
    /// personal one, where the vault is the one there is.
    #[serde(default)]
    user: Option<String>,
    password: String,
}

/// The least a failed sign-in takes on a server holding several people, from
/// the request's arrival, whoever it failed for: long enough that a wrong
/// password for somebody who exists, which has run a key derivation, takes no
/// less than a name that does not exist, which has not.
const FAILURE_FLOOR: Duration = Duration::from_millis(1200);
/// Up to this much more, at random, so the floor is not itself a signature.
const FAILURE_JITTER_MS: u16 = 400;

/// What every failed sign-in on a server holding several people says: the
/// same words for a name nobody has, a wrong password, and a vault that may
/// not be unlocked from here, so that none of them tells a stranger which.
fn not_right() -> CommandError {
    CommandError::new(codes::BAD_PASSWORD, "That name or password is not right.")
}

/// Wait out [`FAILURE_FLOOR`] (and a little jitter), counted from `started`.
async fn pad_failure(started: Instant) {
    let wait =
        FAILURE_FLOOR + Duration::from_millis(u64::from(rand::random::<u16>() % FAILURE_JITTER_MS));
    tokio::time::sleep(wait.saturating_sub(started.elapsed())).await;
}

/// The password, once: unlock a locked vault, or check it against an open
/// one, and either way open a session.
///
/// Every attempt goes through the same gate a paired device's `unlock` does
/// -- one Argon2 derivation at a time, server-wide, and a lockout per
/// address after five wrong guesses -- because a browser is not a cheaper
/// way to guess than a paired device is.
///
/// On a server holding several people the body names who. The attempt is
/// counted against that person from this address, and every way it can fail
/// -- no such person, a switched-off one, a wrong password -- answers the same
/// words after the same wait, with no key derivation spent on a name nobody
/// has.
async fn login(
    State(state): State<Arc<WebState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    axum::Extension(admitted): axum::Extension<Admitted>,
    headers: HeaderMap,
    Json(body): Json<Login>,
) -> Response {
    let started = Instant::now();
    // A header no form and no cross-site script can add without a preflight,
    // which nothing here answers.
    if headers.get(wire::headers::WEB).is_none() {
        return refuse(
            StatusCode::FORBIDDEN,
            "forbidden",
            "This request did not come from the page.",
        );
    }
    let ip = peer.ip().to_canonical();
    let guesser = Caller::Device(format!("web-peer:{ip}"));
    let device = admitted.device;

    if state.host.is_multi() {
        return match login_multi(&state, body, ip).await {
            Ok((opened, status, handle)) => {
                tracing::info!(%peer, %device, user = %handle, session = %opened.id, "a browser signed in");
                signed_in_response(opened, status, Some(&handle))
            }
            Err(e) => {
                // Every failure waits, so none is quicker than another. A
                // lockout is the one answer given at once: it is the same
                // for a name nobody has as for one somebody does.
                if e.code != "too_many_attempts" {
                    pad_failure(started).await;
                }
                failure(e)
            }
        };
    }

    let Some(rt) = state.host.sole() else {
        return failure(CommandError::new(codes::NO_VAULT, "No vault is open on that computer."));
    };
    let Some(vault) = rt.service.get() else {
        return failure(CommandError::new(codes::NO_VAULT, "No vault is open on that computer."));
    };
    if !vault.is_encrypted() {
        return failure(CommandError::new(
            codes::FORBIDDEN,
            "This vault has no password, so it cannot be opened from a browser. Give it one in \
             Settings -> Vault on the computer that holds it.",
        ));
    }
    let unlocked = vault.is_unlocked();
    if !unlocked && !state.config.allow_unlock {
        return failure(CommandError::new(
            codes::FORBIDDEN,
            "This vault is locked, and may only be unlocked on the computer that holds it.",
        ));
    }

    let gate = match state.registry.unlock_gate(&guesser).await {
        Ok(gate) => gate,
        Err(e) => return failure(e),
    };
    let ctx = Ctx {
        caller: guesser,
        scopes: vec![Scope::All],
        proved_at: None,
        request_id: None,
        window: None,
        user: None,
    };
    let name = if unlocked { "verify_password" } else { "unlock" };
    let outcome = rt.service.call(ctx, name, json!({ "password": body.password })).await;
    gate.record(outcome.is_ok());
    drop(gate);
    if let Err(e) = outcome {
        return failure(e);
    }

    let opened = state.sessions.open(&rt.id, ip, vault.path());
    tracing::info!(%peer, session = %opened.id, "a browser signed in");
    let status = serde_json::to_value(vault.status()).unwrap_or(Value::Null);
    signed_in_response(opened, status, None)
}

/// What a sign-in answers: the media token and the vault's status, and the
/// cookie that is the session.
fn signed_in_response(opened: session::Opened, status: Value, user: Option<&str>) -> Response {
    let mut answer = json!({ "mediaToken": opened.media, "status": status });
    if let (Some(user), Some(object)) = (user, answer.as_object_mut()) {
        object.insert("user".into(), Value::String(user.to_string()));
    }
    let mut response = Json(answer).into_response();
    if let Ok(cookie) = HeaderValue::from_str(&session::set_cookie(&opened.cookie)) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

/// The sign-in on a server holding several people: the session opened, the
/// vault's status, and the person's name -- or [`not_right`], whatever went
/// wrong, bar a lockout.
async fn login_multi(
    state: &Arc<WebState>,
    body: Login,
    ip: std::net::IpAddr,
) -> CommandResult<(session::Opened, Value, String)> {
    let handle = body.user.as_deref().map(|u| u.trim().to_lowercase()).unwrap_or_default();
    if handle.is_empty() {
        return Err(CommandError::new(codes::INVALID, "Say who is signing in."));
    }
    let host = &state.host;
    let entry =
        host.backend().and_then(|backend| backend.by_handle(&handle)).filter(|entry| entry.active);
    let counted_as = entry.as_ref().map(|e| e.id).unwrap_or_else(|| host::stand_in(&handle));
    // The same caller `/v1/login` counts under, so a guesser has one
    // allowance between the two routes, not one each -- and an IPv6 client
    // is its whole /64 (see `host::source_label`).
    let guesser = host::login_caller(&counted_as, Some(ip));
    // Past a number of wrong guesses at this person from anywhere, each
    // attempt waits first -- before the gate, so nobody queues behind it.
    let backoff = host.person_backoff(&counted_as);
    if !backoff.is_zero() {
        tokio::time::sleep(backoff).await;
    }
    let gate = state.registry.unlock_gate(&guesser).await?;
    // Every counted failure takes as long as real sign-ins have lately
    // taken, counted from the gate being taken (see `Host::sign_in_pad`).
    let section = Instant::now();
    let pad = host.sign_in_pad();
    let Some(entry) = entry else {
        // Nobody by that name: the attempt still counts, so a guesser runs
        // out of them as quickly as against somebody who is there.
        host.record_guess(&gate, &counted_as, false);
        drop(gate);
        host.pad_sign_in(section, pad).await;
        return Err(not_right());
    };
    let result = login_known(state, &entry, body, ip, guesser, gate, section).await;
    if result.is_err() {
        host.pad_sign_in(section, pad).await;
    }
    result
}

/// [`login_multi`] for a name the directory knows. Takes the gate so it is
/// let go the moment the password is judged.
async fn login_known(
    state: &Arc<WebState>,
    entry: &host::UserEntry,
    body: Login,
    ip: std::net::IpAddr,
    guesser: Caller,
    gate: crate::auth::UnlockGuard<'_>,
    section: Instant,
) -> CommandResult<(session::Opened, Value, String)> {
    let host = &state.host;
    // Through the host, which refuses a runtime that was stopped while it
    // opened and never replaces a live one with it.
    let rt = match host.runtime_for(&entry.id).await {
        Ok(rt) => rt,
        // Not a guess, as on `/v1/login`: the person is real and active, so
        // this is their vault being restored, stopped or unable to open, and
        // counting their retries would lock them out of their own sign-in.
        Err(e) => return Err(e),
    };
    let Some(vault) = rt.service.get() else {
        // A runtime with no vault yet is the same, not the password's.
        return Err(not_right());
    };
    let unlocked = vault.is_unlocked();
    if !unlocked && !state.config.allow_unlock {
        // Not told apart from a wrong password: that this person's vault is
        // locked is theirs to know, not a stranger's.
        host.record_guess(&gate, &entry.id, false);
        return Err(not_right());
    }
    let ctx = Ctx {
        caller: guesser,
        scopes: vec![Scope::All],
        proved_at: None,
        request_id: None,
        window: None,
        user: Some(rt.id),
    };
    let name = if unlocked { "verify_password" } else { "unlock" };
    let outcome = rt.service.call(ctx, name, json!({ "password": body.password })).await;
    // Counted only when the password was judged, as `/v1/login` does.
    match &outcome {
        Ok(_) => host.record_guess(&gate, &entry.id, true),
        Err(e) if e.code == codes::BAD_PASSWORD => host.record_guess(&gate, &entry.id, false),
        Err(_) => {}
    }
    host.observe_sign_in(section.elapsed());
    drop(gate);
    match outcome {
        Ok(_) => {}
        // A password that does not check out reads as every other failure.
        Err(e) if e.code == codes::BAD_PASSWORD => return Err(not_right()),
        Err(e) => return Err(e),
    }
    let opened = state.sessions.open(&rt.id, ip, vault.path());
    let status = serde_json::to_value(vault.status()).unwrap_or(Value::Null);
    Ok((opened, status, rt.handle.clone()))
}

// ---- /web/logout ----------------------------------------------------------------

/// End this browser's session. The vault stays as it is.
async fn logout(headers: HeaderMap, State(state): State<Arc<WebState>>) -> Response {
    if headers.get(wire::headers::WEB).is_none() {
        return refuse(
            StatusCode::FORBIDDEN,
            "forbidden",
            "This request did not come from the page.",
        );
    }
    if let Some(cookie) = session::cookie_from(&headers) {
        state.sessions.close(&cookie);
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    if let Ok(cookie) = HeaderValue::from_str(&session::clear_cookie()) {
        response.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    response
}

// ---- /web/ring ------------------------------------------------------------------

#[derive(Deserialize)]
struct RingAsk {
    call: String,
    token: String,
    action: String,
}

/// What a call's notification asks of it -- "Decline", or "the page is
/// opening on it" -- from the service worker or a page that may not be
/// signed in yet. Proved by the token only that call's sealed push carried,
/// and good for nothing else: answering still needs a signed-in page (see
/// `jatayu_service::push::calls`). Answered the same whether or not there
/// was such a call, so it tells a guesser nothing.
async fn ring(
    headers: HeaderMap,
    State(state): State<Arc<WebState>>,
    Json(ask): Json<RingAsk>,
) -> Response {
    if headers.get(wire::headers::WEB).is_none() {
        return refuse(
            StatusCode::FORBIDDEN,
            "forbidden",
            "This request did not come from the page.",
        );
    }
    let action = match ask.action.as_str() {
        "opening" => jatayu_service::push::RingAction::Opening,
        "decline" => jatayu_service::push::RingAction::Decline,
        _ => return refuse(StatusCode::BAD_REQUEST, codes::INVALID, "Not something a call does."),
    };
    if ask.call.len() > 64 || ask.token.len() > 128 {
        return StatusCode::NO_CONTENT.into_response();
    }
    for rt in state.host.runtimes() {
        if rt.service.ring_from_notification(&ask.call, &ask.token, action) {
            break;
        }
    }
    StatusCode::NO_CONTENT.into_response()
}

// ---- /web/events ----------------------------------------------------------------

/// Everything the service says, for as long as this session lasts.
///
/// `crate::routes`' own `/v1/events` with one difference that matters: the
/// stream ends when the session does -- the vault locking, the browser
/// signing out -- rather than carrying on telling a signed-out page what
/// changed. On a shared server it is the signed-in person's own broadcaster
/// it listens to, and nobody else's.
async fn events(State(state): State<Arc<WebState>>, headers: HeaderMap) -> Response {
    let Some((session, rt)) = signed_in(&state, &headers) else {
        return refuse(StatusCode::UNAUTHORIZED, "unauthorized", "Sign in again.");
    };
    if headers.get(wire::headers::PROTOCOL).and_then(|v| v.to_str().ok())
        != Some(jatayu_service::PROTOCOL.to_string().as_str())
    {
        return refuse(
            StatusCode::UPGRADE_REQUIRED,
            "protocol",
            "This page is older than the server. Reload it.",
        );
    }
    let ended = state.sessions.ended(&session.id);
    // A browser's session holds everything, as `crate::routes::web_session`
    // says; its stream is filtered by that and so hears all there is.
    rt.broadcaster
        .stream_until(origin_of(&session.id, &headers), vec![Scope::All], ended)
        .into_response()
}

// ---- the interface's own files -------------------------------------------------

async fn asset(State(state): State<Arc<WebState>>, method: Method, uri: Uri) -> Response {
    if !matches!(method, Method::GET | Method::HEAD) {
        return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
    }
    let path = uri.path().trim_start_matches('/');
    // An address under one of the API's own prefixes that no route matched
    // is a mistake, not a page of the interface.
    if path.starts_with("v1/") || path.starts_with("web/") || path.starts_with("m/") {
        return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
    }
    let path = if path.is_empty() { "index.html" } else { path };
    let found = state.assets.get(path).map(|a| (path, a));
    // The interface is one page; any other address without a file extension
    // is a place in it, and gets the page.
    let found = found.or_else(|| {
        let last = path.rsplit('/').next().unwrap_or(path);
        (!last.contains('.')).then(|| state.assets.get("index.html").map(|a| ("index.html", a)))?
    });
    let Some((served, asset)) = found else {
        // Every browser asks for this whether the page names one or not. The
        // interface ships one, but a folder built without it answers empty
        // rather than with an error in the console of every page load.
        if path == "favicon.ico" {
            return StatusCode::NO_CONTENT.into_response();
        }
        return refuse(StatusCode::NOT_FOUND, codes::NOT_FOUND, "Nothing is here.");
    };
    let html = asset.mime.starts_with("text/html");
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, asset.mime.as_str())
        .header(
            header::CACHE_CONTROL,
            // Vite names every built file after its contents, so anything
            // under `assets/` can be kept for ever; the page itself is asked
            // for fresh, so an upgrade is picked up on the next load.
            if served.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache"
            },
        );
    if html {
        response = response.header(header::CONTENT_SECURITY_POLICY, CSP);
    }
    response
        .body(axum::body::Body::from(asset.bytes.into_owned()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The gatekeeper, the login and the session rules, driven through the real
/// router with [`tower::ServiceExt::oneshot`]. The one thing not real is
/// who-is: [`Gate::skip_whois`] admits any address in Tailscale's range
/// without asking a tailscaled this machine may not run. The range check
/// itself still applies -- that is what the first test is about.
#[cfg(test)]
mod tests;
