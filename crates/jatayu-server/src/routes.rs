//! The router, served on both transports.
//!
//! Built once and handed to two listeners: TLS over TCP for other machines, and
//! a local socket for processes belonging to the same user. That is not a
//! convenience -- it is what lets a browser extension and the command-line tool
//! reach a vault without either of them holding a token or trusting a
//! certificate, and it is why this file never assumes there is a network under
//! it.
//!
//! # Everything under `/v1`
//!
//! A version in the path as well as [`PROTOCOL`] in a header, because they
//! answer different questions. The path says which shape of API this is; the
//! header says which build of the command table is behind it. A client and a
//! server are the same binary here, so the header is the one that will
//! disagree.
//!
//! # What a request has to carry
//!
//! `Authorization: Bearer <token>` on the TLS transport, and nothing on the
//! socket -- the operating system already said who is on the other end.
//! `X-Jatayu-Protocol` always; a mismatch is refused rather than attempted.
//! `X-Jatayu-Request` on a write, which is what makes a retry safe.
//! `X-Jatayu-Window` from a paired desktop, naming the window of its own the
//! call came from, so that the change is stamped `{device}#{window}` and the
//! device's other windows hear it; read only for a paired device on the
//! network and checked by `wire::headers::window_value`.
//!
//! The two screen-time routes are the exception: a heartbeats token and
//! nothing else, because the collectors that call them are not built from
//! this workspace. See `crate::screentime`.

use axum::extract::{ConnectInfo, FromRequestParts, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, get, post};
use axum::{Json, Router};
use futures::stream::Stream;
use jatayu_core::BlobId;
use jatayu_core::id::{FileId, MailMessageId, StoryId};
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::error::CommandError;
use jatayu_service::{PROTOCOL, Service};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::auth::{Leniency, Registry, bearer};
use crate::host::{Authed, Host, UserRuntime};
use crate::sse::Broadcaster;
use crate::wire::{
    EnrollRequest, Hello, LoginRequest, PairRequest, Paired, headers as wire_headers, path,
};

/// Largest JSON body a command may arrive in.
///
/// Generous -- a board reorder can carry a few hundred tasks, and an imported
/// calendar is a document -- and finite, which is the point. Attachments do not
/// come this way; they have their own route and their own limit.
const MAX_JSON_BYTES: usize = 32 * 1024 * 1024;

/// Most a body may be buffered to before anybody has proved who they are.
///
/// The router used to set its default limit to the attachment ceiling, half a
/// gigabyte, and `call`, `stream` and `put_blob` took `Bytes` -- which axum
/// buffers before a handler runs -- so anybody who could reach the port could
/// make the server hold that much per request without ever showing a token.
/// Those three now take the raw body and read it themselves once the caller
/// is known (see [`read_body`]). The one body still read beforehand is a
/// pairing request: a code, a device name and a scope list -- and, on a
/// server holding several people, a sign-in or a joining, which are no
/// larger.
const UNAUTHENTICATED_BODY_BYTES: usize = 64 * 1024;

/// How many requests one device may have in flight.
///
/// Each one can be holding a blocking thread, so an unbounded client could
/// exhaust the pool and stall every other device. Eight is more parallelism than
/// a window ever needs and less than a runaway loop wants.
const MAX_IN_FLIGHT: usize = 8;

/// The listener's own cap on requests in flight, across everybody. One
/// person's cap under it ([`UserRuntime::in_flight`]) is this much on a
/// personal server, so that it admits exactly what it always did.
pub(crate) const GLOBAL_IN_FLIGHT: usize = MAX_IN_FLIGHT * 4;

pub struct Server {
    /// Whose vaults this answers for: one person's on a personal server, a
    /// directory of them on a shared one. Every handler reaches a vault only
    /// through the runtime a request authenticated as.
    pub host: Arc<Host>,
    /// The host's device list, kept here too so that what has always minted
    /// a pairing code through `server.registry` still does.
    pub registry: Arc<Registry>,
    /// What this vault is called, for the pairing screen.
    pub name: String,
    /// The certificate a client should pin. Empty when TLS is terminated
    /// somewhere else.
    pub fingerprint: String,
    in_flight: Arc<tokio::sync::Semaphore>,
    /// The browsers signed in, for a server answering `Transport::Web`.
    /// `None` everywhere else, where nothing could be signed in.
    sessions: Option<Arc<crate::web::session::Sessions>>,
    /// Set when the listener answering for this server stops (`start`): what
    /// a connection that outlives its request -- a voice session -- watches,
    /// since the listener's graceful shutdown does not reach an upgraded one.
    pub(crate) closing: tokio::sync::watch::Sender<bool>,
}

impl Server {
    pub fn new(
        service: Arc<Service>,
        registry: Arc<Registry>,
        broadcaster: Arc<Broadcaster>,
        name: String,
        fingerprint: String,
        allow_remote_unlock: bool,
    ) -> Arc<Self> {
        let host = Host::personal(service, registry, broadcaster, name);
        if let Some(rt) = host.sole() {
            rt.set_allow_remote_unlock(allow_remote_unlock);
        }
        Self::for_host(host, fingerprint, None)
    }

    /// The server behind web access: the same routes, answering signed-in
    /// browsers from `sessions` instead of paired devices from tokens. No
    /// fingerprint -- a browser pins nothing -- and remote unlock is web
    /// access's own setting, decided at its login, not here.
    pub fn for_web(
        service: Arc<Service>,
        registry: Arc<Registry>,
        broadcaster: Arc<Broadcaster>,
        name: String,
        sessions: Arc<crate::web::session::Sessions>,
    ) -> Arc<Self> {
        let host = Host::personal(service, registry, broadcaster, name);
        Self::for_host(host, String::new(), Some(sessions))
    }

    /// A server answering for `host`, which may hold several people. With
    /// `sessions` it answers browsers, tagged by person, as
    /// [`Server::for_web`] does. A personal host keeps what it always had:
    /// [`Server::new`] and [`Server::for_web`] are this over
    /// [`Host::personal`].
    pub fn for_host(
        host: Arc<Host>,
        fingerprint: String,
        sessions: Option<Arc<crate::web::session::Sessions>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            registry: host.registry(),
            name: host.name.clone(),
            host,
            fingerprint,
            in_flight: Arc::new(tokio::sync::Semaphore::new(GLOBAL_IN_FLIGHT)),
            sessions,
            closing: tokio::sync::watch::channel(false).0,
        })
    }

    /// The service of a personal server's one person. For callers that only
    /// ever have one -- sharing's status, the tests -- and never a shared
    /// server, which has no such thing: every request there reaches its own
    /// person's through [`Authed`].
    ///
    /// # Panics
    ///
    /// On a shared host.
    pub fn service(&self) -> Arc<Service> {
        self.host
            .sole()
            .expect("a server holding several people's vaults has no one service")
            .service
            .clone()
    }

    /// May a client unlock the vault over the wire? A personal server's own
    /// setting; always on for a shared one, where nobody sits at the machine.
    pub fn allow_remote_unlock(&self) -> bool {
        self.host.is_multi() || self.host.sole().is_some_and(|rt| rt.allow_remote_unlock())
    }

    /// Change it, without restarting the server: restarting to flip one
    /// boolean meant rebinding the port, which meant racing the old
    /// listener's shutdown -- and losing that race left sharing switched off
    /// with an "address already in use" behind it. A shared server ignores
    /// it.
    pub fn set_allow_remote_unlock(&self, allow: bool) {
        if let Some(rt) = self.host.sole() {
            rt.set_allow_remote_unlock(allow);
        }
    }
}

/// How a request arrived, which decides how it is authenticated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// TLS over TCP. A token is required.
    Network,
    /// A local socket. The operating system vouched for the peer.
    Socket,
    /// A browser, through web access's gatekeeper -- see
    /// `crate::web::routes`. The session it found is in two headers only
    /// the gatekeeper sets.
    Web,
}

pub fn router(server: Arc<Server>, transport: Transport) -> Router {
    use axum::extract::DefaultBodyLimit;
    let mut router = Router::new();
    // A browser does not pair, has its own handshake (`/web/hello`) and its
    // own event stream (`/web/events`, which ends with the session), and is
    // not a screen-time collector. Everything else is the same for it.
    if transport != Transport::Web {
        router = router
            .route(path::HELLO, get(hello))
            // Its own limit, not only the router's below, so that widening the
            // default for some later route can never widen what a stranger with
            // no token may make this server buffer.
            .route(path::PAIR, post(pair).layer(DefaultBodyLimit::max(UNAUTHENTICATED_BODY_BYTES)))
            .route(path::EVENTS, get(events))
            // The two routes collectors speak to, for a machine with no copy of
            // this application running: a heartbeats token, no protocol header,
            // and a body that must name its device. Their handlers are shared
            // with the shell's loopback listener -- see `crate::screentime`.
            .route(path::SCREENTIME_HELLO, get(crate::screentime::shared_hello))
            .route(path::SCREENTIME_HEARTBEATS, post(crate::screentime::shared_heartbeats))
            // The browser extension's three, on the same terms with a
            // scope of their own each -- see `crate::extension`.
            .route(path::EXTENSION_LINK, post(crate::extension::shared_link))
            .route(path::EXTENSION_NOTE, post(crate::extension::shared_note))
            .route(path::EXTENSION_ASK, post(crate::extension::shared_ask));
        // Only a server holding several people has a way in by name, a way
        // to join, and (below, for every transport) a callback for the providers
        // that send somebody back:
        // on a personal one none of them is a route at all, so it answers
        // what it always did. Their bodies are held to the same limit as a
        // pairing's, for the same reason.
        if server.host.is_multi() {
            router = router
                .route(
                    path::LOGIN,
                    post(login).layer(DefaultBodyLimit::max(UNAUTHENTICATED_BODY_BYTES)),
                )
                .route(
                    path::ENROLL,
                    post(enroll).layer(DefaultBodyLimit::max(UNAUTHENTICATED_BODY_BYTES)),
                );
        }
    }
    // The provider sends the person's browser back to wherever the redirect
    // was set -- web access's address on a server that has it -- so the
    // callback is a route there too. It needs no session: `state` is the only
    // thing that authenticates it, and the gatekeeper passes a request with no
    // cookie through unmarked.
    if server.host.is_multi() {
        router = router.route(path::OAUTH_CALLBACK, get(oauth_callback));
    }
    let router = router
        // The phone's Health Auto Export pushes, on every transport -- web
        // access is the one a phone can reach. Bearer-token authenticated
        // even there; see `crate::health`.
        .route(path::HEALTH_PUSH_ROUTE, post(crate::health::push))
        .route(path::CALL_ROUTE, over_the_wire(post(call), transport))
        .route(path::STREAM_ROUTE, post(stream))
        // Talking to the assistant from another device: see `crate::voice`.
        .route(path::VOICE, get(voice))
        // Dictating into, and listening on, a desktop connected from another
        // computer: its microphone and speakers, this computer's models.
        .route(path::DICTATION, get(dictation))
        .route(path::LISTEN, get(listen))
        // Listen in a browser, as an audio file still being made, and where
        // each of its sentences begins: see `crate::listen_stream`.
        .route(path::LISTEN_AUDIO, get(listen_audio))
        .route(path::LISTEN_TIMELINE, get(listen_timeline))
        // A paired desktop lending its desk. Only one paired as a desk gets
        // past the handler; see `desk_socket`.
        .route(path::DESK, get(desk_socket))
        .route(path::BLOB, post(put_blob))
        .route(path::BLOB_ROUTE, get(get_blob))
        .route(path::MAIL_BODY_ROUTE, over_the_wire(get(get_mail_body), transport))
        .route(path::MAIL_PART_ROUTE, get(get_mail_part))
        .route(path::MAIL_IMAGE_ROUTE, get(get_mail_image))
        // The image address's first shape, with the message id in a query
        // parameter instead of the path -- kept so a body sanitised before
        // `jatayu-mail::sanitize` started writing the new shape still
        // resolves. See `get_mail_image_legacy`'s own docs.
        .route(path::MAIL_IMAGE_LEGACY_ROUTE, get(get_mail_image_legacy))
        .route(path::NEWS_BODY_ROUTE, over_the_wire(get(get_news_body), transport))
        .route(path::NEWS_IMAGE_ROUTE, get(get_news_image))
        // A file in the files catalog, with ranges, and one chunk of an upload
        // to it. The chunk's body is raw bytes read by the handler after
        // `authenticate`, like `put_blob`'s, so no default limit governs it.
        .route(path::FILE_ROUTE, get(get_file))
        .route(path::UPLOAD_ROUTE, post(upload_file_chunk))
        // What an extractor that buffers -- `Json`, `Bytes` -- may take when a
        // route says nothing. It does not govern a raw `Body`, which is why
        // `call`, `stream` and `put_blob` can still take up to their own
        // limits: they read through `read_body`, after `authenticate`.
        .layer(DefaultBodyLimit::max(UNAUTHENTICATED_BODY_BYTES))
        .with_state((server.clone(), transport));
    // The administrator's routes ride the same listener as everybody's, but
    // only on a server holding several people and only over the network: the
    // socket and the browser's gatekeeper never reach them, and on a
    // personal server `/v1/admin` is a plain 404 as it always was. They carry
    // their own gate -- an administrator's token or the admin socket.
    if transport == Transport::Network && server.host.is_multi() {
        router.merge(crate::admin::admin_router(server.host.clone()))
    } else {
        router
    }
}

type Ctxt = State<(Arc<Server>, Transport)>;

/// `route`, its answers compressed for a client on another machine: a
/// command's JSON or a rendered body is five to ten times smaller, which is
/// felt over a relayed tailnet or a phone's connection. Not over the socket,
/// where the client is this machine and the work would buy nothing; and only
/// on routes that answer whole -- never a turn's stream or the events, which
/// compressing would hold back, nor media, already as small as it gets.
fn over_the_wire(
    route: MethodRouter<(Arc<Server>, Transport)>,
    transport: Transport,
) -> MethodRouter<(Arc<Server>, Transport)> {
    match transport {
        Transport::Socket => route,
        Transport::Network | Transport::Web => {
            route.layer(axum::middleware::from_fn_with_state(QUICKLY, compress))
        }
    }
}

/// How [`compress`] packs an answer.
#[derive(Clone)]
pub(crate) struct Packing {
    /// gzip's level, 0 to 9.
    pub(crate) level: u32,
    /// Where an answer whose address names its bytes for good -- `immutable`,
    /// as the interface's built files are -- is kept once packed, so it is
    /// packed once rather than once for every browser that asks.
    pub(crate) keep: Option<Arc<Packed>>,
}

/// How hard [`compress`] works on a command's answer: the quickest, since one
/// is made for every call and most of the saving comes at the first level.
const QUICKLY: Packing = Packing { level: 1, keep: None };

/// The least worth compressing: under it, the header costs what is saved.
const COMPRESS_FROM: usize = 1024;

/// Most bytes [`Packed`] holds: the interface is about one megabyte packed,
/// so this is room for a few builds of it; past it nothing more is kept.
const PACKED_BYTES: usize = 16 * 1024 * 1024;

/// Answers already packed, by path. See [`Packing::keep`].
#[derive(Default)]
pub(crate) struct Packed(Mutex<(HashMap<String, axum::body::Bytes>, usize)>);

impl Packed {
    fn get(&self, path: &str) -> Option<axum::body::Bytes> {
        self.0.lock().unwrap().0.get(path).cloned()
    }

    fn put(&self, path: String, packed: axum::body::Bytes) {
        let mut held = self.0.lock().unwrap();
        if held.1 + packed.len() > PACKED_BYTES || held.0.contains_key(&path) {
            return;
        }
        held.1 += packed.len();
        held.0.insert(path, packed);
    }
}

/// Compress, with gzip, an answer that is text, whole and worth it, for a
/// client that said it reads gzip. Only on routes that answer whole -- the
/// body is read into memory first -- so never the stream or the events.
pub(crate) async fn compress(
    State(how): State<Packing>,
    request: Request,
    next: axum::middleware::Next,
) -> Response {
    let accepted = accepts_gzip(request.headers());
    let path = how.keep.as_ref().map(|_| request.uri().path().to_string());
    let response = next.run(request).await;
    if !accepted
        || !text(response.status(), response.headers())
        || response.headers().contains_key(header::CONTENT_ENCODING)
    {
        return response;
    }
    // Named for good by its address, so packed once and kept.
    let lasting = how.keep.zip(path).filter(|_| {
        response
            .headers()
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("immutable"))
    });
    let (mut parts, body) = response.into_parts();
    let known = lasting.as_ref().and_then(|(keep, path)| keep.get(path));
    let packed = match known {
        Some(packed) => packed,
        None => {
            let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            };
            if bytes.len() < COMPRESS_FROM {
                return Response::from_parts(parts, axum::body::Body::from(bytes));
            }
            // A command's answer is usually small enough to pack where it is;
            // the interface's scripts are megabytes, and go to the blocking
            // pool.
            let level = how.level;
            let packed = if bytes.len() < 64 * 1024 {
                jatayu_service::mail::view::gzip(&bytes, level)
            } else {
                let whole = bytes.clone();
                tokio::task::spawn_blocking(move || jatayu_service::mail::view::gzip(&whole, level))
                    .await
                    .ok()
                    .flatten()
            };
            let Some(packed) = packed else {
                return Response::from_parts(parts, axum::body::Body::from(bytes));
            };
            let packed = axum::body::Bytes::from(packed);
            if let Some((keep, path)) = lasting {
                keep.put(path, packed.clone());
            }
            packed
        }
    };
    parts.headers.insert(header::CONTENT_ENCODING, header::HeaderValue::from_static("gzip"));
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.append(header::VARY, header::HeaderValue::from_static("accept-encoding"));
    Response::from_parts(parts, axum::body::Body::from(packed))
}

/// Does a request's `Accept-Encoding` take gzip? Named (or `*`), and not
/// with `q=0`, which is a refusal.
fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|coding| {
            let mut parts = coding.split(';');
            let name = parts.next().unwrap_or("").trim();
            let refused = parts.any(|p| {
                p.trim()
                    .strip_prefix("q=")
                    .and_then(|q| q.trim().parse::<f32>().ok())
                    .is_some_and(|q| q <= 0.0)
            });
            !refused && (name.eq_ignore_ascii_case("gzip") || name == "*")
        })
}

/// Text worth compressing, and whole: a part of something (a `206`) is left
/// as it is, and so is everything that is not one of these types.
fn text(status: StatusCode, headers: &HeaderMap) -> bool {
    if status == StatusCode::PARTIAL_CONTENT || headers.contains_key(header::CONTENT_RANGE) {
        return false;
    }
    let kind = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let base = kind.split(';').next().unwrap_or("").trim();
    matches!(
        base,
        "application/json"
            | "text/html"
            | "text/css"
            | "text/javascript"
            | "application/javascript"
            | "text/plain"
            | "image/svg+xml"
            | "application/manifest+json"
    )
}

// ---- errors --------------------------------------------------------------

/// A command error, as a response.
///
/// The status is derived from the code rather than chosen at each call site, so
/// a new error code cannot accidentally arrive as a 200 with a body nobody
/// checks. The body is the same `{ code, message }` the interface already knows
/// how to route on, which is what lets a remote client hand the window the
/// error the server raised rather than flattening everything into "network".
struct Failure(CommandError);

impl From<CommandError> for Failure {
    fn from(e: CommandError) -> Self {
        Failure(e)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (status_for(&self.0.code), Json(self.0)).into_response()
    }
}

/// The status a command error's code is answered with.
///
/// Its own function rather than the body of [`Failure`]'s `into_response`
/// so the screen-time ingest routes (see `crate::screentime`) answer every
/// code the way every other route does, and differ only where their
/// contract says so.
pub(crate) fn status_for(code: &str) -> StatusCode {
    use jatayu_service::error::codes;
    match code {
        // This server's own codes, from `auth.rs` and `client.rs` --
        // `bad_password` joins `unauthorized` here because both say the
        // same thing about a credential: it did not check out.
        "unauthorized" | codes::BAD_PASSWORD => StatusCode::UNAUTHORIZED,
        codes::FORBIDDEN => StatusCode::FORBIDDEN,
        // Concurrency limits, not authentication: `busy` is `jatayu-service`'s
        // own transfer-slot ceiling, the same shape as a pairing code's
        // attempt limit. `rate_limited` joins them: the assistant or an
        // MCP client asked for more mail ops than its per-turn or
        // per-minute budget allows, the same "slow down" answer as the
        // other two.
        "too_many_attempts" | codes::BUSY | codes::RATE_LIMITED => StatusCode::TOO_MANY_REQUESTS,
        // Malformed input, whether the shape came from JSON that would
        // not deserialise or from a vault descriptor naming a backend or
        // a cipher this build has never heard of.
        // `invalid_client` joins them: a wrong client id or secret is a
        // malformed request in the same sense a bad backend name is --
        // the fix is the caller's, not a retry.
        "bad_code"
        | codes::INVALID
        | codes::UNKNOWN_BACKEND
        | codes::UNKNOWN_CIPHER
        | codes::INVALID_CLIENT => StatusCode::BAD_REQUEST,
        codes::UNKNOWN_COMMAND | codes::UNKNOWN_TOOL | codes::NOT_FOUND => StatusCode::NOT_FOUND,
        // `already_initialised` is a conflict for the same reason a
        // stale save is: the thing this call assumed did not exist,
        // does. `retry` joins it because the answer is the same one a
        // conflict gets -- ask again, deliberately, with a fresh id.
        codes::CONFLICT | codes::ALREADY_INITIALISED | codes::RETRY => StatusCode::CONFLICT,
        codes::TOO_LARGE => StatusCode::PAYLOAD_TOO_LARGE,
        // A version older or newer than this build understands.
        // `unsupported_version` is a vault's on-disk format saying the
        // same thing `protocol` says about the wire: upgrade the build
        // rather than retry the call.
        "protocol" | codes::UNSUPPORTED_VERSION => StatusCode::UPGRADE_REQUIRED,
        // Understood, but this vault or this input cannot honour it --
        // `not_an_image` is the same shape as `unsupported`: a caller
        // that gave a well-formed request pointed at the wrong thing.
        // `invalid_grant` says the same thing about an account that
        // `locked` says about a vault: understood, cannot be honoured
        // as it stands, and there is a specific known step -- sign in
        // again -- that fixes it.
        // `no_location` says the same thing about `weather` (the
        // command) that `invalid_grant` says about an account: a
        // specific, known step -- adding a location in Settings → About
        // You -- fixes it.
        codes::LOCKED
        | codes::NO_VAULT
        | codes::UNSUPPORTED
        | codes::CONFIRM_REQUIRED
        | codes::NOT_AN_IMAGE
        | codes::NO_LOCATION
        | codes::INVALID_GRANT
        // `no_device_key` and `bad_device_key` are a device's own unlock
        // key not being there or not being right: understood, and the
        // known step -- enter the password -- fixes it. Not a 401, which a
        // client reads as its token being refused and signs out on.
        | codes::NO_DEVICE_KEY
        | codes::BAD_DEVICE_KEY => StatusCode::UNPROCESSABLE_ENTITY,
        // Another copy of this process holds the write claim. Distinct
        // from `conflict`'s optimistic-concurrency meaning -- nothing
        // about the record changed, the vault itself is spoken for --
        // which is what the WebDAV status name actually means.
        codes::VAULT_IN_USE => StatusCode::LOCKED,
        // A request this server could not carry out because something
        // beyond it did not answer, or answered with something that
        // could not be used: the web, or the model behind the assistant
        // and the quick model, whichever endpoint a person configured.
        // `provider` joins them: the OAuth endpoint on the other end of
        // the socket answered with something other than a token or one
        // of the two named failures above, which is exactly the shape
        // of "something beyond this server did not behave".
        codes::NETWORK
        | codes::UNREACHABLE
        | codes::AGENT
        | codes::QUICK
        | codes::UNREADABLE
        | codes::PROVIDER => StatusCode::BAD_GATEWAY,
        // Nobody's browser came back inside the sign-in's own window.
        codes::TIMED_OUT => StatusCode::REQUEST_TIMEOUT,
        // A person's share of the server's AI for the month is used up. Not
        // 429: clients retry that, and retrying cannot help until the month
        // turns. The code is spelled out because it is added to
        // `jatayu-service` beside this change.
        "quota_reached" => StatusCode::PAYMENT_REQUIRED,
        // The flow this call named was withdrawn -- `cancel_oauth_sign_in`
        // -- and, unlike `not_found`, once existed and will not answer
        // again under the same id.
        codes::CANCELLED => StatusCode::GONE,
        // Everything left is this side's own failure to make sense of
        // its own data or finish its own work: `decrypt_failed` is
        // ciphertext that does not check out against the key that
        // opened it, which is a corruption question rather than a
        // caller's mistake; `internal`, `panic`, `io`, `serde` and
        // `backend` are this process failing at something with no
        // caller-facing shape at all.
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

type Answer<T> = Result<T, Failure>;

// ---- the handshake -------------------------------------------------------

/// Where a request came from, when the listener knows: the address of the
/// peer of a TLS connection, which is what throttles are keyed by. `None`
/// over the socket, in a test that calls the router directly, and for
/// anything else that never had one.
struct Source(Option<std::net::IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for Source {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Source(parts.extensions.get::<ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip())))
    }
}

/// What a client asks before it trusts anything.
///
/// Unauthenticated on purpose: it is the call that finds out whether the two
/// builds can talk at all, and refusing it without a token would mean a version
/// mismatch presenting as an authentication failure.
///
/// A server holding several people says nothing about anybody's vault here --
/// nobody has proved who they are -- so it is always `locked`, never open to
/// pairing, and says it is `multi_user`: a client signs in by name instead.
async fn hello(State((server, _)): Ctxt) -> Json<Hello> {
    if server.host.is_multi() {
        return Json(Hello {
            name: server.name.clone(),
            protocol: PROTOCOL,
            fingerprint: server.fingerprint.clone(),
            locked: true,
            pairing: false,
            multi_user: true,
        });
    }
    Json(Hello {
        name: server.name.clone(),
        protocol: PROTOCOL,
        fingerprint: server.fingerprint.clone(),
        locked: !server
            .host
            .sole()
            .is_some_and(|rt| rt.service.get().is_some_and(|v| v.is_unlocked())),
        pairing: server.registry.pairing_open(),
        multi_user: false,
    })
}

async fn pair(
    State((server, transport)): Ctxt,
    Source(source): Source,
    headers: HeaderMap,
    Json(body): Json<PairRequest>,
) -> Answer<Json<Paired>> {
    check_protocol(&headers)?;
    // Pairing over the local socket would be pointless -- a process that can
    // reach the socket already has everything a token would buy -- and it would
    // be a way to mint a token from a machine that never saw the code.
    if transport == Transport::Socket {
        return Err(CommandError::new("forbidden", "pair over the network, not the socket").into());
    }
    // A code is somebody's on a shared server -- minted for one person, so
    // the device it buys is theirs -- and throttled by where it was sent
    // from, so one address guessing cannot lock everybody else out of
    // pairing. A personal server keeps the one global bucket it always had.
    let throttle = if server.host.is_multi() { source } else { None };
    // The code first, taken out while the password is checked: the password
    // is never tried for somebody who has no code, nothing minted meanwhile
    // can replace it, and a mistyped password puts it back -- as does this
    // request being dropped mid-check, which is what the guard is for.
    let mut held = HeldCode {
        registry: &server.registry,
        code: &body.code,
        taken: Some(server.registry.take_code(&body.code, throttle)?),
    };
    let taken = held.taken.expect("just taken");
    if !taken.password_free {
        server.host.confirm_pairing_password(taken.owner, body.password.as_deref(), source).await?;
    }
    held.taken = None;
    if server.host.is_multi() {
        let (token, device_id, owner) =
            server.registry.pair_taken(taken, &body.device_name, body.scopes, throttle)?;
        // A code that belonged to nobody would have bought a device that
        // reaches nothing. Not left on the list.
        let Some(user) = owner else {
            let _ = server.registry.revoke(&device_id);
            return Err(CommandError::new("bad_code", "that pairing code is not valid").into());
        };
        let handle = server.host.backend().and_then(|b| b.by_id(&user)).map(|e| e.handle);
        return Ok(Json(Paired { token, device_id, protocol: PROTOCOL, user: handle }));
    }
    let (token, device_id, _) =
        server.registry.pair_taken(taken, &body.device_name, body.scopes, throttle)?;
    Ok(Json(Paired { token, device_id, protocol: PROTOCOL, user: None }))
}

/// A pairing code taken out while its password is checked, put back when it
/// is dropped still holding it: a wrong password, or a request that went away
/// before the answer.
struct HeldCode<'a> {
    registry: &'a crate::auth::Registry,
    code: &'a str,
    taken: Option<crate::auth::CodeFor>,
}

impl Drop for HeldCode<'_> {
    fn drop(&mut self) {
        if let Some(taken) = self.taken.take() {
            self.registry.put_back(self.code, taken);
        }
    }
}

/// `POST /v1/login`: sign in by name and password. See [`Host::login`], which
/// is where the care is.
async fn login(
    State((server, transport)): Ctxt,
    Source(source): Source,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Answer<Json<Paired>> {
    check_protocol(&headers)?;
    refuse_the_socket(transport)?;
    Ok(Json(server.host.login(body, source).await?))
}

/// `POST /v1/enroll`: join with an invitation. See [`Host::enroll`].
async fn enroll(
    State((server, transport)): Ctxt,
    Source(source): Source,
    headers: HeaderMap,
    Json(body): Json<EnrollRequest>,
) -> Answer<Json<crate::wire::Enrolled>> {
    check_protocol(&headers)?;
    refuse_the_socket(transport)?;
    Ok(Json(server.host.enroll(body, source).await?))
}

/// Signing in and joining are things a client does to a server it reached
/// over the network; a process on the local socket has no use for either.
fn refuse_the_socket(transport: Transport) -> Result<(), Failure> {
    if transport == Transport::Socket {
        return Err(
            CommandError::new("forbidden", "sign in over the network, not the socket").into()
        );
    }
    Ok(())
}

#[derive(Deserialize)]
struct OauthCallback {
    state: Option<String>,
    code: Option<String>,
}

/// `GET /v1/oauth/callback`: a mail provider sent somebody back here after
/// they signed in to it from another device. The `state` names the sign-in
/// that began it, which is one person's service; it is asked, each in turn,
/// and the one that began it finishes.
///
/// Authenticated by nothing but the `state`, which is an unguessable value
/// only the provider and the person's own client were given -- and answered
/// with a page that says only whether it was taken. Nothing the query
/// carried is echoed, so the page can be neither made to say something nor
/// to give a `code` away to whatever it is embedded in.
async fn oauth_callback(State((server, _)): Ctxt, Query(q): Query<OauthCallback>) -> Response {
    let taken = match (q.state.as_deref(), q.code.as_deref()) {
        (Some(state), Some(code)) if state.len() <= 2048 && code.len() <= 4096 => {
            server.host.deliver_oauth(state, code)
        }
        _ => false,
    };
    let (status, heading, line) = if taken {
        (StatusCode::OK, "You can go back to Jatayu", "That account is connected.")
    } else {
        (
            StatusCode::BAD_REQUEST,
            "That sign-in did not finish",
            "This link is not one this server is waiting for. Start the sign-in again from Jatayu.",
        )
    };
    let page = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Jatayu</title></head>\
         <body style=\"font-family: system-ui, sans-serif; max-width: 28rem; margin: 4rem auto; \
         padding: 0 1rem; line-height: 1.5\"><h1>{heading}</h1><p>{line}</p></body></html>"
    );
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        // The `code` is in this page's address: nothing it loads, and nobody
        // it links to, is told so.
        .header("referrer-policy", "no-referrer")
        .header(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'",
        )
        .body(axum::body::Body::from(page))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

// ---- commands ------------------------------------------------------------

async fn call(
    State((server, transport)): Ctxt,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { mut ctx, rt, user } = authenticate(&server, transport, &headers).await?;
    ctx.request_id = request_id(&headers);
    let body = read_body(body, MAX_JSON_BYTES).await?;

    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| CommandError::new("invalid", format!("{name}: {e}")))?
    };

    // How a person is reached while their vault is locked: set, read, rotated
    // and tested here, in the directory, because nothing in a vault can be
    // read when the notice is sent. Only on a shared server; on a personal
    // one these names are not commands, as they never were.
    if let Some(answer) = crate::wake::intercept(&server.host, user, &ctx, &name, &args).await {
        return Ok(Json(answer?).into_response());
    }

    // A device unlocking the person's vault after the server restarted, from
    // a key of its own: the server's half of it lives beside the device's
    // row in the registry, which no service reaches, so it is answered here.
    // Only on a shared server -- a personal one has the keychain, and answers
    // these as it always did, which is not at all.
    if server.host.is_multi()
        && matches!(
            name.as_str(),
            "enable_device_unlock" | "unlock_device" | "disable_device_unlock"
        )
    {
        let answer = device_unlock(&server, &rt, user, ctx, &name, args).await?;
        return Ok(Json(answer).into_response());
    }

    // Deriving a key is the one thing whose *cost* is the attack. Each
    // attempt burns 64 MiB of Argon2 by design, so they run one at a time and
    // a device that keeps guessing is turned away. See `auth`.
    //
    // Every command that does it is here -- see `derives_a_key` for the list
    // and why each is on it. Whatever else they do, each is a guess at the
    // same secret for the same price, so each goes through the same gate and
    // counts against the same lockout. A command that was cheaper to guess
    // through than `unlock` would simply become the way in.
    if derives_a_key(&name) {
        // ...but they are not the same *policy*. `--no-remote-unlock` says a
        // sealed vault is opened at the machine holding it and nowhere else.
        // Applied to `verify_password` as well, it locked people out of a
        // vault that was already open: a remote window whose own screen timed
        // out could never answer for itself again, and there was nothing to do
        // at the host either, because the vault it holds was never locked.
        //
        // So the refusal is `unlock`'s, plus the one case where the others
        // would be a way around it -- a sealed vault, where an answer of "yes,
        // that is the password" is exactly the thing the flag is keeping on
        // the other machine. `change_password` gives that answer too, and
        // replaces the password on a right guess besides. With the vault open
        // there is no such answer to buy: the caller is already holding a
        // token that reads it.
        let sealed = rt.service.get().is_none_or(|v| !v.is_unlocked());
        // On a shared server there is nobody at the machine: the network is
        // the only way in, so the policy is not asked.
        if !(server.host.is_multi() || rt.allow_remote_unlock())
            && transport == Transport::Network
            && (name == "unlock" || sealed)
        {
            return Err(CommandError::new(
                "forbidden",
                "this vault must be unlocked on the machine holding it",
            )
            .into());
        }
        let gate = server.registry.unlock_gate(&ctx.caller).await?;
        let caller = ctx.caller.clone();
        let outcome = rt.service.call(ctx, &name, args).await;
        // `change_password` can fail before it has guessed at anything -- a
        // new password too short to accept, a vault opened read-only -- and
        // somebody who mistyped the *new* password has not guessed at the old
        // one. Only a verdict on `current` counts for or against them.
        let not_a_guess = outcome.as_ref().is_err_and(|e| !is_a_guess(&name, &e.code));
        if !not_a_guess {
            gate.record(outcome.is_ok());
        }
        // A right password from a paired desktop is the proof its later
        // calls carry (`Ctx::proved_at`), which is what lets it change who
        // is trusted. Every command in this branch takes the password, and
        // only one that succeeded is a proof.
        if outcome.is_ok() {
            server.registry.record_proof(&caller);
        }
        return Ok(Json(outcome?).into_response());
    }

    // This person's own cap first, so that one person's runaway client is
    // paid for by them and not by whoever is next in the listener's queue.
    let _own = rt.in_flight().acquire_owned().await.ok();
    let _permit = server.in_flight.clone().acquire_owned().await.ok();
    let value = rt.service.call(ctx, &name, args).await?;
    Ok(Json(value).into_response())
}

/// `enable_device_unlock`, `unlock_device` and `disable_device_unlock`: the
/// server's half of letting a person's own device open their vault after the
/// server restarted, without the server ever holding anything that opens it
/// alone. See `jatayu_core::vault::device_key` for the wrap itself.
///
/// What is kept here is the wrap beside the device's row in the registry --
/// the vault's key under a key only the device has -- and goes when the row
/// goes. Only a device signed in as this person may ask, and never an MCP
/// token or a browser; each one that takes a secret goes through the same
/// unlock gate a password does, and a wrong device key is counted as a wrong
/// guess exactly as a wrong password is.
async fn device_unlock(
    server: &Arc<Server>,
    rt: &Arc<UserRuntime>,
    user: Option<jatayu_core::id::UserId>,
    ctx: Ctx,
    name: &str,
    args: Value,
) -> Result<Value, CommandError> {
    use jatayu_service::domains::vault as vault_domain;
    use jatayu_service::error::codes;

    let device = match &ctx.caller {
        // Not a browser session either: its caller id is the session's, no
        // device row backs it, and a key kept "for the device" would hang
        // off nothing. Refused here, before any Argon2 runs.
        Caller::Device(id) | Caller::Desktop(id)
            if !jatayu_core::agent::tools::is_mcp_device_id(id)
                && !crate::web::session::is_session_id(id) =>
        {
            id.clone()
        }
        _ => {
            return Err(CommandError::new(
                codes::FORBIDDEN,
                "only a device you signed in on may keep a key to your vault",
            ));
        }
    };
    ctx.require(Scope::All)?;
    // `""` on a personal server; the person's id on a shared one. It is in
    // the wrap's authenticated data, so a wrap cannot be moved to another
    // person's row.
    let user = user.map(|u| u.to_string()).unwrap_or_default();
    let invalid = |e: serde_json::Error| CommandError::new(codes::INVALID, format!("{name}: {e}"));

    match name {
        "enable_device_unlock" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Enable {
                password: String,
                device_key: String,
            }
            let Enable { password, device_key } = serde_json::from_value(args).map_err(invalid)?;
            let vault = rt.service.require_unlocked()?;
            if !vault.is_encrypted() {
                return Err(CommandError::new(
                    codes::INVALID,
                    "this vault has no password, so there is nothing for a device to unlock",
                ));
            }
            let gate = server.registry.unlock_gate(&ctx.caller).await?;
            let outcome =
                vault_domain::wrap_device_key(&rt.service, password, device_key, user, device)
                    .await;
            match &outcome {
                Ok(_) => gate.record(true),
                Err(e) if e.code == codes::BAD_PASSWORD => gate.record(false),
                // Not a guess at the password: a key that is the wrong shape.
                Err(_) => {}
            }
            drop(gate);
            let wrap = outcome?;
            let device = ctx.caller.device_id().unwrap_or_default();
            if !server.registry.set_unlock(device, wrap)? {
                return Err(CommandError::new("unauthorized", "this device is not paired"));
            }
            // The right password, just typed on this device: the proof a
            // later change of who is trusted asks for.
            server.registry.record_proof(&ctx.caller);
            Ok(Value::Null)
        }
        "unlock_device" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Key {
                device_key: String,
            }
            let Key { device_key } = serde_json::from_value(args).map_err(invalid)?;
            // Already open -- another device unlocked it first -- is the
            // answer the caller wanted, and costs nothing.
            if rt.service.get().is_some_and(|v| v.is_unlocked()) {
                return rt.service.call(ctx, "status", Value::Null).await;
            }
            let wrap = server.registry.unlock_of(&device).ok_or_else(|| {
                CommandError::new(
                    codes::NO_DEVICE_KEY,
                    "this device has not been set up to unlock your vault; enter your password",
                )
            })?;
            let gate = server.registry.unlock_gate(&ctx.caller).await?;
            let outcome =
                vault_domain::unlock_with_device_wrap(&rt.service, wrap, device_key, user, device)
                    .await;
            match &outcome {
                Ok(_) => gate.record(true),
                // A wrong key is a guess like a wrong password, and counts.
                Err(e) if e.code == codes::BAD_DEVICE_KEY => gate.record(false),
                Err(_) => {}
            }
            drop(gate);
            serde_json::to_value(outcome?)
                .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))
        }
        _ => {
            server.registry.clear_unlock(&device)?;
            Ok(Value::Null)
        }
    }
}

/// The commands that derive a key from a password the caller sent, and so go
/// through [`Registry::unlock_gate`].
///
/// One list, so the gate and the refusal in [`call`] cannot disagree about it.
/// `unlock` opens the vault. `verify_password` opens nothing -- it is what a
/// client asks when its own screen locked and the vault behind it never
/// closed -- but costs the same derivation. `change_password` derives a key
/// from `current` to unwrap the vault's own, whether or not the vault is open,
/// which made it an ungated way to ask "is this the password?" that also
/// replaced the password on a right answer.
///
/// The recovery commands are the same thing under another name:
/// `reset_password_with_recovery` derives from a code a caller sent and
/// replaces the password on a right one -- while the vault is sealed, which
/// is what makes it a way around the unlock policy if it were left off --
/// and `set_recovery_code` and `clear_recovery_code` each check the password
/// with a derivation of their own.
fn derives_a_key(name: &str) -> bool {
    matches!(
        name,
        "unlock"
            | "verify_password"
            | "change_password"
            | "set_recovery_code"
            | "clear_recovery_code"
            | "reset_password_with_recovery"
    )
}

/// Does a failure with `code` from `name` count as a wrong guess at what it
/// derived a key from?
///
/// Every failure does -- except those that failed before guessing at anything:
/// a new password too short to accept, a vault opened read-only. Only a
/// verdict on the secret itself counts for or against somebody, which for
/// the commands that take a second argument besides it is `bad_password`.
/// A recovery code that is the wrong shape is `invalid` and is not a guess;
/// whatever else a wrong code answers with is, so that no spelling of "wrong"
/// escapes the count.
fn is_a_guess(name: &str, code: &str) -> bool {
    use jatayu_service::error::codes;
    match name {
        "change_password" | "set_recovery_code" | "clear_recovery_code" => {
            code == codes::BAD_PASSWORD
        }
        "reset_password_with_recovery" => code != codes::INVALID,
        _ => true,
    }
}

/// Read a request's body, refusing it once it passes `limit`.
///
/// For the three routes that take a body worth having -- `call`, `stream` and
/// `put_blob` -- and only ever called after [`authenticate`], which is the
/// point: see [`UNAUTHENTICATED_BODY_BYTES`]. They take the raw `Body`, which
/// no `DefaultBodyLimit` governs, so this is the only limit on it.
///
/// Its own loop rather than `axum::body::to_bytes`, whose error says whether
/// the limit was hit or the client went away only through a type from
/// `http-body-util`, which this crate does not depend on -- and the two want
/// different answers.
///
/// Answers a [`CommandError`] rather than a [`Failure`] so the screen-time
/// ingest routes in `crate::screentime`, which answer some codes their own
/// way, read their bodies through this too; `?` turns it into a `Failure`
/// everywhere else.
pub(crate) async fn read_body(
    body: axum::body::Body,
    limit: usize,
) -> Result<Vec<u8>, CommandError> {
    use futures::StreamExt;
    let too_large = || CommandError::new("too_large", "that request is too large");
    // A declared length past the limit is refused without reading a byte.
    let declared = axum::body::HttpBody::size_hint(&body).lower();
    if declared > limit as u64 {
        return Err(too_large());
    }
    let mut out = Vec::with_capacity(declared as usize);
    let mut chunks = body.into_data_stream();
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|e| {
            CommandError::new("invalid", format!("the request did not arrive whole: {e}"))
        })?;
        // ...and an undeclared one at the chunk that would carry it past.
        if out.len() + chunk.len() > limit {
            return Err(too_large());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// A voice session for a paired device: its microphone in, this computer's
/// models and assistant, its speaker out, over one WebSocket. See
/// `crate::voice`.
///
/// The token and the agent scope are checked before the upgrade, so a device
/// that may not talk to the assistant is refused with the same `{ code,
/// message }` as any command, not a socket that opens and then closes.
async fn voice(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    ctx.require(Scope::Agent)?;
    let service = rt.service.clone();
    // A paired desktop is as much a device as a phone is: revoking either
    // ends its session.
    let holder = Holder::of(transport, &ctx, &headers);
    Ok(upgrade.on_upgrade(move |socket| async move {
        let (frames, out) = crate::voice::axum_socket(socket);
        let frames = crate::voice::until(frames, disallowed(server, holder, rt));
        crate::voice::serve(service, ctx, frames, out).await;
    }))
}

/// `GET /v1/dictation`: dictate from another computer. Its microphone is
/// the audio up; the words come back down. Authenticated exactly as
/// [`voice`] is, and ended the same way when the device is revoked.
async fn dictation(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    ctx.require(Scope::Agent)?;
    let service = rt.service.clone();
    let holder = Holder::of(transport, &ctx, &headers);
    Ok(upgrade.on_upgrade(move |socket| async move {
        let (frames, out) = crate::voice::axum_socket(socket);
        let frames = crate::voice::until(frames, disallowed(server, holder, rt));
        crate::dictation::serve(service, ctx, frames, out).await;
    }))
}

/// `GET /v1/listen`: have this computer read something aloud, played on the
/// caller's speakers. What may be read is checked per source inside, against
/// the caller's scopes, so no scope is asked for here.
async fn listen(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    let service = rt.service.clone();
    let holder = Holder::of(transport, &ctx, &headers);
    Ok(upgrade.on_upgrade(move |socket| async move {
        let (frames, out) = crate::voice::axum_socket(socket);
        let frames = crate::voice::until(frames, disallowed(server, holder, rt));
        crate::listen::serve(service, ctx, frames, out).await;
    }))
}

/// `GET /v1/listen/audio`: something read aloud, as an Ogg Opus file sent a
/// sentence at a time as the voice says it, for a browser's media element --
/// which, unlike the page's own audio, a phone goes on playing with its
/// screen locked. A media route: a page's `<audio>` reaches it with the
/// media token. See `crate::listen_stream`.
async fn listen_audio(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    Query(q): Query<crate::listen_stream::AudioQuery>,
) -> Answer<Response> {
    use crate::listen_stream as stream;
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    let source = stream::source_of(&q)?;
    ctx.require(stream::scope_of(&source))?;
    let name = stream::stream_name(q.stream.as_deref()).unwrap_or_else(|| "unnamed".to_string());
    let timeline = stream::timeline_for(&rt.id.to_string(), &name);
    let holder = Holder::of(transport, &ctx, &headers);
    let stop = disallowed(server.clone(), holder, rt.clone());
    let body =
        stream::start(rt.service.clone(), source, q.from.unwrap_or(0), timeline, stop).await?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, jatayu_service::speech::render::Recorder::MIME)
        // Not a file with a length: nothing to ask for a range of, and
        // nothing to keep.
        .header(header::ACCEPT_RANGES, "none")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        .body(axum::body::Body::from_stream(body))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

/// `GET /v1/listen/timeline?stream=…`: where each sentence of a stream begins,
/// its title, and how it is going; told, with `at` and `playing`, where the
/// listener is, which paces the stream. A media route, as the audio is: the
/// report is kept in memory with the stream and writes nothing.
async fn listen_timeline(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    Query(q): Query<crate::listen_stream::TimelineQuery>,
) -> Answer<Response> {
    use crate::listen_stream as stream;
    let Authed { rt, .. } = authenticate_media(&server, transport, &headers).await?;
    let name = stream::stream_name(Some(&q.stream))
        .ok_or_else(|| CommandError::new("invalid", "not a stream's name"))?;
    let line = stream::timeline(&rt.id.to_string(), &name, q.at, q.playing.unwrap_or(0) == 1)
        .ok_or_else(|| CommandError::new("not_found", "no such stream"))?;
    let json =
        serde_json::to_vec(&line).map_err(|e| CommandError::new("internal", e.to_string()))?;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from(json))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

/// `GET /v1/desk`: a desktop paired as a desk lends it to this computer's
/// assistant for as long as the socket is open (see `crate::desk`).
///
/// Refused with a 403 for anything else -- a phone, a browser, the socket --
/// because answering "open this page" or "type this" is what it is to be at
/// a desk, and a paired device only is when the owner said so at pairing.
async fn desk_socket(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    let Caller::Desktop(id) = ctx.caller.clone() else {
        return Err(CommandError::new(
            jatayu_service::error::codes::FORBIDDEN,
            "this device is not paired as a desktop",
        )
        .into());
    };
    let service = rt.service.clone();
    Ok(upgrade.on_upgrade(move |socket| async move {
        let (frames, out) = crate::voice::axum_socket(socket);
        let frames =
            crate::voice::until(frames, disallowed(server, Holder::Device(id.clone()), rt));
        crate::desk::serve(service, id, frames, out).await;
    }))
}

/// Who a long-lived socket belongs to, for [`disallowed`] to keep checking.
enum Holder {
    /// A paired device, by its id: it holds the socket while it is paired.
    Device(String),
    /// A browser on web access, by its session's id: while it is signed in.
    Browser(String),
    /// This computer's own socket: nothing to revoke.
    Local,
}

impl Holder {
    fn of(transport: Transport, ctx: &Ctx, headers: &HeaderMap) -> Self {
        if transport == Transport::Web
            && let Some(id) = header_str(headers, crate::web::routes::SESSION_HEADER)
        {
            return Holder::Browser(id);
        }
        match ctx.caller.device_id() {
            Some(id) => Holder::Device(id.to_string()),
            None => Holder::Local,
        }
    }
}

/// Finishes when a voice session stops being allowed: its device revoked, its
/// browser signed out (or its sign-in run out), sharing switched off, or --
/// on a shared server -- its person switched off or removed (`rt.stop`). The
/// token was looked at once, before the upgrade, and a session lasts as long
/// as somebody keeps talking -- so the device is looked for again every few
/// seconds. A browser's sign-in ends after an hour unused; talking is use,
/// so a session keeps it alive while it runs.
async fn disallowed(server: Arc<Server>, holder: Holder, rt: Arc<UserRuntime>) {
    let mut closing = server.closing.subscribe();
    // Subscribed to while `rt` is held, so the sender outlives the wait: a
    // sender that went away would end the session as if it had been stopped.
    let mut stopped = rt.stop.subscribe();
    let mut signed_out = match (&holder, server.sessions.as_ref()) {
        (Holder::Browser(id), Some(sessions)) => Some(sessions.ended(id)),
        // A browser's socket on a server with no sessions is no session.
        (Holder::Browser(_), None) => return,
        _ => None,
    };
    let mut every = tokio::time::interval(std::time::Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = closing.wait_for(|closing| *closing) => return,
            _ = stopped.wait_for(|stopped| *stopped) => return,
            _ = async {
                match signed_out.as_mut() {
                    Some(ended) => { let _ = ended.wait_for(|ended| *ended).await; }
                    None => std::future::pending::<()>().await,
                }
            } => return,
            _ = every.tick() => match &holder {
                Holder::Device(id) => {
                    if !server.registry.holds(id) {
                        return;
                    }
                }
                Holder::Browser(id) => {
                    if !server.sessions.as_ref().is_some_and(|s| s.keep_alive(id)) {
                        return;
                    }
                }
                Holder::Local => {}
            },
        }
    }
}

/// The one command that answers with a stream.
///
/// Newline-delimited JSON rather than server-sent events, and the difference
/// matters: this is the *response to one request*, not a subscription. A client
/// reads lines until the body ends, and the body ending is how it knows the turn
/// is over -- no terminal event to miss, no reconnection to get wrong.
///
/// Kept off `/v1/call` deliberately. A route that sometimes answered with a
/// value and sometimes with a stream would oblige every client to look at the
/// content type before it knew how to read the body.
async fn stream(
    State((server, transport)): Ctxt,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Answer<Response> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    if name != "send_message" {
        return Err(CommandError::new(
            "unknown_command",
            format!("{name} does not answer with a stream"),
        )
        .into());
    }
    // A turn's arguments are a prompt and references -- pictures arrive
    // through `put_blob` first -- so a command's limit is plenty.
    let body = read_body(body, MAX_JSON_BYTES).await?;
    let args: Value = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| CommandError::new("invalid", format!("{name}: {e}")))?
    };

    // A generous buffer, and a lossy one by construction: if a client stops
    // reading, the sender fills up and the turn's own progress is what slows.
    // That is the right way round -- the vault's work should never be dropped
    // to keep a stream tidy.
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let service = rt.service.clone();
    tokio::spawn(async move {
        let sender = tx.clone();
        let sink: jatayu_service::agent::Sink = Arc::new(move |event| {
            let _ = sender.send(serde_json::to_value(event).unwrap_or(Value::Null));
        });
        if let Err(e) = service.send_message(ctx, args, sink).await {
            // The turn failed before the harness could say so itself. The
            // client is drawing a spinner, so the last thing down the pipe has
            // to be terminal whatever happened.
            let _ = tx.send(json!({ "type": "failed", "message": e.message }));
        }
    });

    let lines = futures::stream::unfold(rx, |mut rx| async move {
        let value = rx.recv().await?;
        let mut line = serde_json::to_vec(&value).unwrap_or_default();
        line.push(b'\n');
        Some((Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(line)), rx))
    });

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .body(axum::body::Body::from_stream(lines))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

// ---- attachments ---------------------------------------------------------

async fn put_blob(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Answer<Json<String>> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    let bytes = read_body(body, Service::MAX_ATTACHMENT_BYTES).await?;
    Ok(Json(rt.service.put_blob(&ctx, bytes).await?))
}

#[derive(Deserialize)]
struct BlobQuery {
    /// `?w=`: the picture made this wide, for a slot narrower than it -- one
    /// of the widths on offer, or else the original (see
    /// `jatayu_service::Service::scaled_blob`).
    w: Option<String>,
}

/// Does this caller hold only scopes that never read a record directly --
/// the collectors' and the browser extension's? `Ask` is among them: it
/// reaches the vault only through a read-only assistant turn, never through
/// a route that hands records back.
fn write_only(ctx: &Ctx) -> bool {
    !ctx.scopes.is_empty()
        && ctx.scopes.iter().all(|s| {
            matches!(s, Scope::Heartbeats | Scope::HealthIngest | Scope::Clip | Scope::Ask)
        })
}

/// Turn a write-only caller away from a route that only reads.
fn refuse_write_only(ctx: &Ctx) -> Result<(), Failure> {
    if write_only(ctx) {
        return Err(CommandError::new(
            jatayu_service::error::codes::FORBIDDEN,
            "this token cannot read",
        )
        .into());
    }
    Ok(())
}

/// What `Cache-Control` a response carrying decrypted vault bytes is sent
/// with, given the one `desktop` would use.
///
/// A browser reached over the network or through web access keeps what it is
/// told it may, in a cache on its own disk that outlives the session, the
/// pairing and the vault's lock. A passport scan or a lab report opened on a
/// borrowed laptop would stay there for the year the blob and file routes
/// used to allow, readable by whoever sat down next. So for those two
/// transports nothing the vault decrypted is kept: `no-store`, and no
/// `max-age` or `immutable` beside it, because that is what lets a browser
/// answer without asking again.
///
/// The local socket is the same user's own process -- the command line, not
/// a browser -- and keeps what the route would have said. The desktop's own
/// `jatayu://` handler does not come through here at all.
fn vault_cache_control(transport: Transport, desktop: &'static str) -> &'static str {
    match transport {
        Transport::Network | Transport::Web => "no-store",
        Transport::Socket => desktop,
    }
}

/// Serve part of an attachment, honouring `Range`.
///
/// The same arithmetic the desktop's `jatayu://` handler uses, from the same
/// module, so a video seeks over a network exactly as it seeks off a disk: two
/// chunks decrypted rather than a whole file downloaded.
async fn get_blob(
    State((server, transport)): Ctxt,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<BlobQuery>,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    // A write-only token -- a collector's heartbeats, a phone's health push
    // -- reads nothing, and the blob store holds every sealed file and what
    // a connector sent for a clinical document as well as pictures. It is
    // the token most likely to leak.
    refuse_write_only(&ctx)?;
    // A blob is addressed by its hash and carries no word of whose it is: a
    // sealed file of any part, a clinical document, an attachment. A scoped
    // device that learned an address would read it whatever it holds, so only
    // a whole client (which includes the media token a browser's pictures
    // are fetched with) may ask.
    ctx.require(Scope::All)?;
    let id = BlobId::parse(&id).map_err(|_| CommandError::new("invalid", "not a blob address"))?;

    // A smaller copy is answered whole, whatever range was asked for: it is
    // not the blob, and a range of the blob would not be a range of it.
    if let Some(width) = q.w.as_deref().and_then(jatayu_service::mail::view::width_tier) {
        let vault = rt.service.require()?;
        if let Some(bytes) = rt.service.scaled_blob(&vault, id, width).await {
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, jatayu_core::media::sniff_mime(&bytes))
                .header(header::CONTENT_LENGTH, bytes.len().to_string())
                // Named by the blob and the width, so as lasting as the blob's.
                .header(
                    header::CACHE_CONTROL,
                    vault_cache_control(transport, "private, max-age=31536000, immutable"),
                )
                .body(axum::body::Body::from(bytes.to_vec()))
                .map_err(|e| CommandError::new("internal", e.to_string()).into());
        }
    }

    let total = rt.service.blob_len(id)?;
    let plan =
        jatayu_core::media::plan(total, headers.get(header::RANGE).and_then(|v| v.to_str().ok()));
    let bytes = rt.service.blob_range(id, plan.start, plan.len)?;

    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, jatayu_core::media::sniff_mime(&bytes))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        // Blobs are content-addressed, so the bytes behind a URL can never
        // change and a client on this machine may cache them for ever -- but
        // see `vault_cache_control` for why one that is a browser may not.
        .header(
            header::CACHE_CONTROL,
            vault_cache_control(transport, "private, max-age=31536000, immutable"),
        );
    response = if plan.partial {
        response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, plan.content_range())
    } else {
        response.status(StatusCode::OK)
    };
    response
        .body(axum::body::Body::from(bytes))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

// ---- mail: a rendered body, a part, a remote image -----------------------
//
// The same three things `jatayu-app/src/protocol.rs`'s `jatayu://mail/…`
// routes answer, over HTTP instead -- both transports call straight into
// `jatayu_service::mail::view`, which is where the actual logic (and its
// tests) live. See that module's docs for why none of this is a JSON
// command: a rendered body is bytes, not a result `Service::call` returns.
//
// Unlike `get_blob`, which is content-addressed and open to anything a
// paired device can reach, these three check `Scope::Mail` explicitly: a
// `MailMessageId` is not an opaque hash, and mail is the one domain whose
// contents are written by strangers -- see `ctx::Scope::Mail`'s own docs.

async fn get_mail_body(
    State((server, transport)): Ctxt,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    ctx.require(Scope::Mail)?;
    let id =
        MailMessageId::parse(&id).map_err(|_| CommandError::new("invalid", "not a message id"))?;

    let vault = rt.service.require()?;
    let one_off = rt.service.remote_images_allowed_once(id);
    let allow_remote = jatayu_service::mail::view::remote_images_allowed(&vault, id, one_off)?;
    let doc = jatayu_service::mail::view::body_document(&vault, id, allow_remote)?;

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        // A rendered body is decided fresh every time -- whether images are
        // hidden can change between two requests for the same id -- so it
        // must never be believed from a cache. See `protocol.rs`'s own
        // `mail/body` route for the identical header.
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        // Read by the interface's `fetch()` of this address -- never by
        // anything inside the sandboxed frame itself -- to show "images
        // hidden" without parsing the document. See
        // `ui/src/lib/mailview.ts`.
        .header("x-mail-images-hidden", doc.images_hidden.to_string())
        .body(axum::body::Body::from(doc.html))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

async fn get_mail_part(
    State((server, transport)): Ctxt,
    Path((message_id, identifier)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    ctx.require(Scope::Mail)?;
    let message_id = MailMessageId::parse(&message_id)
        .map_err(|_| CommandError::new("invalid", "not a message id"))?;

    let vault = rt.service.require()?;
    let served = jatayu_service::mail::view::part(&vault, message_id, &identifier)?;
    mail_bytes_response(
        served,
        vault_cache_control(transport, "private, max-age=31536000, immutable"),
    )
}

/// `/v1/mail/img/{message_id}/{token}` -- the shape
/// `jatayu-mail::sanitize::sanitize` writes into a message's HTML today.
/// The message id comes first, matching `/v1/mail/part/{message_id}/{identifier}`'s
/// own order, so both routes share one shape.
async fn get_mail_image(
    State((server, transport)): Ctxt,
    Path((message_id, token)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer<Response> {
    mail_image_response(&server, transport, &headers, &message_id, &token).await
}

#[derive(Deserialize)]
struct MailImageQuery {
    /// The message this image belongs to -- `jatayu://mail/img/{token}?m={msg}`'s
    /// own query parameter, named to match.
    m: String,
}

/// `/v1/mail/img/{token}?m={message_id}` -- the image address's first
/// shape, with the message id in a query parameter rather than the path.
/// Still answered, and will be for as long as a vault might hold a body
/// sanitised before `sanitize::sanitize` started writing the message id
/// into the path: a stored body is sealed at sync time and never
/// re-sanitised to migrate it to the new shape, so a route that stopped
/// understanding the old one would break every remote image in a message
/// synced before this change. See `crates/jatayu-app/src/protocol.rs`'s
/// identical fallback for the desktop transport.
async fn get_mail_image_legacy(
    State((server, transport)): Ctxt,
    Path(token): Path<String>,
    headers: HeaderMap,
    Query(q): Query<MailImageQuery>,
) -> Answer<Response> {
    mail_image_response(&server, transport, &headers, &q.m, &token).await
}

/// What both `get_mail_image` and `get_mail_image_legacy` do once they have
/// a message id and a token, whichever shape of address it arrived in.
async fn mail_image_response(
    server: &Arc<Server>,
    transport: Transport,
    headers: &HeaderMap,
    message_id: &str,
    token: &str,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(server, transport, headers).await?;
    ctx.require(Scope::Mail)?;
    let message_id = MailMessageId::parse(message_id)
        .map_err(|_| CommandError::new("invalid", "not a message id"))?;

    let vault = rt.service.require()?;
    let one_off = rt.service.remote_images_allowed_once(message_id);
    let client = jatayu_service::http::public_client()?;
    let served = rt.service.remote_image(&vault, client, message_id, token, one_off).await?;
    // Never cached: a placeholder answered before permission was granted
    // must not shadow the real picture once it is.
    mail_bytes_response(served, "no-store")
}

fn mail_bytes_response(
    served: jatayu_service::mail::view::PartResponse,
    cache_control: &str,
) -> Answer<Response> {
    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, served.content_type)
        .header(header::CACHE_CONTROL, cache_control)
        .header("x-content-type-options", "nosniff");
    if served.attachment {
        let filename = served.filename.as_deref().unwrap_or("attachment");
        response = response.header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", filename.replace('"', "'")),
        );
    }
    response
        .body(axum::body::Body::from(served.bytes))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

// ---- news: a rendered story, a picture ------------------------------------
//
// The twins of `jatayu-app/src/protocol.rs`'s `jatayu://news/…` routes,
// over HTTP, calling straight into `jatayu_service::news::view`. Like
// mail's they check their scope explicitly rather than relying on a command
// table, because they are not commands: a story's body is written by a
// stranger, and the pictures inside it are fetched on a client's behalf.

#[derive(Deserialize)]
struct NewsPart {
    /// `?part=notes|transcript|summary`: which of the story's documents a
    /// pane's tab draws. Absent, or a word this does not know, is the whole
    /// body -- see [`jatayu_service::news::view::BodyPart`].
    part: Option<String>,
}

async fn get_news_body(
    State((server, transport)): Ctxt,
    Path(story): Path<String>,
    headers: HeaderMap,
    Query(q): Query<NewsPart>,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    ctx.require(Scope::News)?;
    let story =
        StoryId::parse(&story).map_err(|_| CommandError::new("invalid", "not a story id"))?;
    let part = jatayu_service::news::view::BodyPart::parse(q.part.as_deref().unwrap_or(""));

    let vault = rt.service.require()?;
    // A newsletter's body is a message's, drawn by mail, and what is kept of it
    // in Files -- its summary -- is made from that message. A client that may
    // read the Feed is not for that reason one that may read mail.
    let newsletter = {
        let vault = vault.clone();
        jatayu_service::blocking(move || Ok(vault.story(story)?.mail_message)).await?
    };
    if newsletter.is_some() {
        ctx.require(Scope::Mail)?;
    }
    let doc = jatayu_service::blocking(move || {
        jatayu_service::news::view::body_document(&vault, story, part)
    })
    .await?;

    let mut response = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        // Decided fresh every time, as mail's is: whether pictures are hidden
        // changes when a person switches them on.
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-content-type-options", "nosniff")
        // Read by the interface's `fetch()` of this address, never by anything
        // inside the sandboxed frame. See `protocol.rs`'s `respond_news_body`.
        .header("x-news-images-hidden", if doc.images_hidden { "1" } else { "0" });
    // A newsletter's pictures are its message's -- `mail/img/{message}/..`
    // addresses -- so a remote client that kept them while they were shown
    // learns which message's to forget now that they are not.
    if let Some(message) = newsletter.filter(|_| doc.images_hidden) {
        response = response.header("x-news-message", message.to_string());
    }
    response
        .body(axum::body::Body::from(doc.html))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

/// `/v1/news/img/{story}/{token}`: a picture from a story's body, from the
/// vault when it was fetched before and from the public internet when it was
/// not -- never from a private address.
async fn get_news_image(
    State((server, transport)): Ctxt,
    Path((story, token)): Path<(String, String)>,
    headers: HeaderMap,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    ctx.require(Scope::News)?;
    let story =
        StoryId::parse(&story).map_err(|_| CommandError::new("invalid", "not a story id"))?;

    let vault = rt.service.require()?;
    let client = jatayu_service::http::public_client()?;
    let served = rt.service.story_image(&vault, client, story, &token).await?;
    // Never cached, for the reason `get_mail_image` gives.
    mail_bytes_response(served, "no-store")
}

// ---- files: a file's bytes, one chunk of an upload -------------------------
//
// The twins of `jatayu-app/src/protocol.rs`'s `jatayu://files/file/{id}`
// and of the shell's `upload_chunk` command, over HTTP. Unlike a blob, a file
// is not content-addressed: its bytes can change under the same id, and its
// type is the catalog's word for it rather than anything sniffed from the
// bytes -- so what comes out of here is held to a stricter rule than a blob.

/// Most one chunk of an upload may carry. The shells send four megabytes; twice
/// that leaves room for a client that rounds up and keeps a chunk from being a
/// way to make the server hold a great deal before it has read a byte of it.
const MAX_UPLOAD_CHUNK_BYTES: usize = 8 * 1024 * 1024;

/// The largest file answered whole when nothing asked for a part of it.
///
/// [`jatayu_core::media::plan`] answers a request with no `Range` -- an
/// `<img>`, a `fetch()` -- with the first eight megabytes and a `206`, which a
/// film's player asks for and goes back for the rest of, but which a picture
/// does not: it draws what it was sent. A twenty-five megabyte photograph would
/// show as the top third of one. So up to this size the answer is the file; past
/// it, which only a film or an archive is, the planner decides. Not larger,
/// because a response is a buffer in memory, here and in the shell.
pub const WHOLE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// What a file is answered with when it is opened as a document rather than
/// drawn: the policy `jatayu-app/src/protocol.rs` sends every `jatayu:`
/// response with. A catalogued file is whatever bytes somebody put in the
/// folder -- an HTML page a person saved, a mail attachment -- and the type it
/// is served as is the catalog's, so one that is `text/html` would, opened at
/// this address, run its script as part of the page that served it. `sandbox`
/// gives it an opaque origin and no script; as an `<img>` or a `<video>`, which
/// is all the interface asks for, the policy does nothing at all.
const FILE_DOCUMENT_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

/// What to send for a file of `total` bytes and an optional `Range`: the
/// whole of it when it is small enough and nothing asked for less (see
/// [`WHOLE_FILE_BYTES`]), and what [`jatayu_core::media::plan`] says
/// otherwise. One function for the server and the desktop shell, so a range
/// means the same thing in both.
pub fn file_plan(total: u64, range: Option<&str>) -> jatayu_core::media::ResponsePlan {
    let asked = range.is_some_and(|r| jatayu_core::media::parse_range(r, total).is_some());
    if !asked && total <= WHOLE_FILE_BYTES {
        return jatayu_core::media::ResponsePlan { start: 0, len: total, total, partial: false };
    }
    jatayu_core::media::plan(total, range)
}

/// A file's type as its response header, from the catalog's word for it: kept
/// if it is a plausible header value, `application/octet-stream` if not. The
/// catalog is not sniffed, but nor is it trusted to hold nothing that would
/// make a response unbuildable.
pub fn file_content_type(mime: &str) -> &str {
    if !mime.is_empty() && mime.bytes().all(|b| (0x20..0x7f).contains(&b)) {
        mime
    } else {
        "application/octet-stream"
    }
}

/// How long a webview may keep a file's bytes. A year for an address whose
/// `?v=` is the version the file has right now
/// ([`jatayu_core::Vault::file_version_is_current`]) -- so a changed file
/// has another address -- and never otherwise, because a file's bytes can
/// change under the same id, and under the same `?v=` until the catalog
/// catches up. Never `immutable`, as a blob's are.
pub fn file_cache_control(current: bool) -> &'static str {
    if current { "private, max-age=31536000" } else { "no-cache" }
}

/// What a request for a file asked for, read: the bytes, and what a response
/// made from them needs to say.
pub struct FileSlice {
    /// The catalog's type for the file.
    pub mime: String,
    pub plan: jatayu_core::media::ResponsePlan,
    pub bytes: Vec<u8>,
    /// The request named the version the file has now, so the answer may be
    /// kept ([`file_cache_control`]).
    pub current: bool,
}

/// Read what a request for a file asked for. Blocking; callers run it off the
/// async runtime.
///
/// The length comes from the disk and the type from the catalog, and the bytes
/// are read after both, so a file that changed in between answers an error to
/// try again rather than a body that disagrees with its own headers.
pub fn read_file_slice(
    vault: &jatayu_core::Vault,
    id: FileId,
    range: Option<&str>,
    version: Option<&str>,
) -> Result<FileSlice, CommandError> {
    let mime = vault.file(id)?.mime;
    let current = match version.filter(|v| !v.is_empty()) {
        Some(v) => vault.file_version_is_current(id, v)?,
        None => false,
    };
    let total = vault.file_len(id)?;
    let plan = file_plan(total, range);
    let bytes = vault.read_file_range(id, plan.start, plan.len)?;
    if bytes.len() as u64 != plan.len {
        return Err(CommandError::new("io", "that file changed while it was being read"));
    }
    Ok(FileSlice { mime, plan, bytes, current })
}

#[derive(Deserialize)]
struct FileVersion {
    /// `?v=`: what the interface versions an address by. Cached only when it
    /// is the version the file has now -- see [`file_cache_control`].
    v: Option<String>,
}

/// Serve part of a file, honouring `Range`.
///
/// The scope is checked here, not left to a command table, because this is not
/// a command: a paired device holding no `Files` scope may not read the folder
/// through the one route that does not go through [`call`].
async fn get_file(
    State((server, transport)): Ctxt,
    Path(id): Path<String>,
    headers: HeaderMap,
    Query(q): Query<FileVersion>,
) -> Answer<Response> {
    let Authed { ctx, rt, .. } = authenticate_media(&server, transport, &headers).await?;
    ctx.require(Scope::Files)?;
    let id = FileId::parse(&id).map_err(|_| CommandError::new("invalid", "not a file address"))?;

    let vault = rt.service.require_unlocked()?;
    // One made by another part -- a clinical document's page or a meal's
    // photograph (Health), a mail attachment (Mail), a picture from a journal
    // entry (Journals) -- is that part's to show as much as Files': a device
    // holding only `Files` reads the folder, not somebody's lab reports.
    let origin = {
        let vault = vault.clone();
        jatayu_service::blocking(move || Ok(vault.file(id)?.origin)).await?
    };
    if !jatayu_service::domains::files::sees_origin(&ctx, origin) {
        return Err(CommandError::new(
            jatayu_service::error::codes::FORBIDDEN,
            "that file belongs to another part of Jatayu, which this connection is not \
             allowed to reach",
        )
        .into());
    }
    let range = header_str(&headers, "range");
    let version = q.v;
    let FileSlice { mime, plan, bytes, current } = jatayu_service::blocking(move || {
        read_file_slice(&vault, id, range.as_deref(), version.as_deref())
    })
    .await?;

    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, file_content_type(&mime))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, bytes.len().to_string())
        .header(header::CACHE_CONTROL, vault_cache_control(transport, file_cache_control(current)))
        .header("x-content-type-options", "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, FILE_DOCUMENT_POLICY);
    response = if plan.partial {
        response
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, plan.content_range())
    } else {
        response.status(StatusCode::OK)
    };
    response
        .body(axum::body::Body::from(bytes))
        .map_err(|e| CommandError::new("internal", e.to_string()).into())
}

#[derive(Deserialize)]
struct UploadOffset {
    /// Where in the file this chunk begins. Read as text and parsed after
    /// authentication, so a caller with no token is refused as such rather
    /// than told what is wrong with its query.
    offset: Option<String>,
}

/// One chunk of an upload begun with the `begin_upload` command, as raw bytes,
/// at `?offset=`. Answers the bytes received so far.
///
/// The same door the desktop shell's `upload_chunk` command is: both call
/// `domains::files::upload_chunk`, which decides what an offset that is not
/// where the upload has got to means. Bytes, not JSON, so it is not a command.
async fn upload_file_chunk(
    State((server, transport)): Ctxt,
    Path(upload): Path<String>,
    Query(q): Query<UploadOffset>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Answer<Json<u64>> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    ctx.require(Scope::Files)?;
    let offset = q
        .offset
        .as_deref()
        .and_then(|o| o.parse::<u64>().ok())
        .ok_or_else(|| CommandError::new("invalid", "an upload chunk needs an ?offset="))?;
    let bytes = read_body(body, MAX_UPLOAD_CHUNK_BYTES).await?;
    let received = jatayu_service::domains::files::upload_chunk(
        rt.service.clone(),
        ctx,
        upload,
        offset,
        bytes,
    )
    .await?;
    Ok(Json(received))
}

// ---- events --------------------------------------------------------------

/// Everything the service says, as it says it.
///
/// One stream per connected client. A client is told about writes it did not
/// make -- the origin is compared here rather than in the interface, so a
/// window never reloads under its own cursor.
///
/// And only about what it may read. A new-mail notice carries a sender, a
/// subject and the first words of the message; a reminder names a medicine; a
/// meeting offer carries a join link. A token that holds only
/// [`Scope::Heartbeats`] or [`Scope::HealthIngest`] is documented as one that
/// "can read nothing", and sits in a browser profile or an app on a phone, so
/// it is refused the stream outright -- the same refusal [`get_blob`] gives it
/// -- and any other token's stream is filtered by its scopes (see
/// `crate::sse::is_for`).
async fn events(
    State((server, transport)): Ctxt,
    headers: HeaderMap,
) -> Answer<Sse<impl Stream<Item = Result<Event, std::convert::Infallible>> + use<>>> {
    check_protocol(&headers)?;
    let Authed { ctx, rt, .. } = authenticate(&server, transport, &headers).await?;
    refuse_write_only(&ctx)?;
    let me = ctx.caller.origin().unwrap_or("").to_string();
    Ok(rt.broadcaster.stream_until(me, ctx.scopes, rt.stop.subscribe()))
}

// ---- the parts every route shares ----------------------------------------

fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_string)
}

/// A write's id, which is what makes a retry safe.
fn request_id(headers: &HeaderMap) -> Option<String> {
    header_str(headers, wire_headers::REQUEST)
}

/// Refuse a client built against a different command table.
///
/// Named, not guessed: the message carries both numbers, because "update the
/// app" is only useful advice if it says which side is behind.
fn check_protocol(headers: &HeaderMap) -> Result<(), Failure> {
    let Some(raw) = header_str(headers, wire_headers::PROTOCOL) else {
        return Err(CommandError::new(
            "protocol",
            format!(
                "this request did not say which protocol it speaks; this server speaks {PROTOCOL}"
            ),
        )
        .into());
    };
    match raw.parse::<u32>() {
        Ok(n) if n == PROTOCOL => Ok(()),
        Ok(n) => Err(CommandError::new(
            "protocol",
            format!(
                "that copy of Jatayu speaks protocol {n} and this one speaks {PROTOCOL}; \
                 update the older of the two"
            ),
        )
        .into()),
        Err(_) => Err(CommandError::new("protocol", "the protocol header was not a number").into()),
    }
}

/// Who is calling.
///
/// Over the socket, nobody had to prove anything: the peer is a process
/// belonging to this user, which is a stronger statement than any token. Over
/// the network, a bearer token is required and is what carries the scopes.
///
/// # Not an MCP token
///
/// An MCP client's token is a row in the same device list a paired phone's
/// is -- one list, so revoking either is the same act -- but it is a key to
/// the MCP endpoint and nothing else. That endpoint is where its limits live:
/// the switch for destructive tools, each account's own MCP access, a tool
/// catalogue filtered to match. Accepted here, the same token reached the
/// whole command table with none of them. So it is refused by kind, from the
/// identity [`Registry::authenticate`] stamped on it, not from anything the
/// request says about itself. A device paired before rows were marked counts
/// as MCP too -- see `auth::Device::mcp` -- and pairs again, hence the message.
async fn authenticate(
    server: &Arc<Server>,
    transport: Transport,
    headers: &HeaderMap,
) -> Result<Authed, Failure> {
    match transport {
        Transport::Socket => {
            // On a shared server the socket is the administrator's, with a
            // router of its own that never reaches a person's service (see
            // `crate::serve_admin_socket`): nothing here may be answered
            // from it, whatever the peer's credentials.
            if server.host.is_multi() {
                return Err(CommandError::new(
                    "forbidden",
                    "the local socket is not a way into anybody's vault on a shared server",
                )
                .into());
            }
            let rt = server
                .host
                .sole()
                .ok_or_else(|| CommandError::new("internal", "this server has nobody's vault"))?;
            Ok(Authed {
                user: None,
                ctx: Ctx {
                    caller: Caller::Socket,
                    scopes: vec![Scope::All],
                    proved_at: None,
                    request_id: None,
                    window: None,
                    user: None,
                },
                rt,
            })
        }
        Transport::Network => {
            let token = bearer(headers, Leniency::Exact).ok_or_else(|| {
                CommandError::new("unauthorized", "this request carried no device token")
            })?;
            let mut authed = server.host.authenticate(token).await?;
            if let Caller::Device(id) = &authed.ctx.caller
                && jatayu_core::agent::tools::is_mcp_device_id(id)
            {
                return Err(CommandError::new(
                    "forbidden",
                    "this token was issued for an MCP client, and those only work on the MCP \
                     endpoint. If this is a device you paired, pair it again.",
                )
                .into());
            }
            // Which window of the device this is, for the origin its changes
            // are stamped with -- never an identity. Only a paired device
            // gets one (the MCP tokens were refused above, the socket and a
            // browser are not read here), and a value a window could not
            // have sent is ignored.
            authed.ctx.window = headers
                .get(wire_headers::WINDOW)
                .and_then(|v| v.to_str().ok())
                .and_then(wire_headers::window_value)
                .map(str::to_string);
            // Not counted as the owner being here: a window left open on a
            // phone refetches on its own, overnight included. The assistant
            // counts the `touch` a real keystroke or tap sends instead.
            Ok(authed)
        }
        Transport::Web => web_session(server, headers, false),
    }
}

/// [`authenticate`], for the routes that answer media -- an attachment, a
/// message body, a picture inside one, a story.
///
/// The same for a paired device or the socket. A browser may reach these
/// with the media token instead of the cookie (see `crate::web::session`
/// for why the token exists), and without the protocol header, which an
/// `<img>` cannot send. These routes only read.
async fn authenticate_media(
    server: &Arc<Server>,
    transport: Transport,
    headers: &HeaderMap,
) -> Result<Authed, Failure> {
    if transport == Transport::Web {
        return web_session(server, headers, true);
    }
    check_protocol(headers)?;
    authenticate(server, transport, headers).await
}

/// The session web access's gatekeeper found for this request.
///
/// Only ever from the two headers the gatekeeper sets -- it removes any copy
/// a client sent before it looks. `media` says whether the media token is
/// enough, or the cookie is needed.
///
/// A vault that is no longer unlocked ends every session here too, not only
/// through `crate::web::WebSink`: a lock that some path forgot to announce
/// must not leave a browser holding a session into the next unlock.
///
/// On a shared server the session says whose it is, and that person's
/// runtime answers; the lock that ends sessions ends only theirs. On a
/// personal one the runtime is the only one there is, and every session is
/// its.
fn web_session(server: &Arc<Server>, headers: &HeaderMap, media: bool) -> Result<Authed, Failure> {
    use crate::web::routes::{ACCESS_HEADER, SESSION_HEADER};
    let sessions = server
        .sessions
        .as_ref()
        .ok_or_else(|| CommandError::new("internal", "this server has no browser sessions"))?;
    let signed_out = || CommandError::new("unauthorized", "this browser is not signed in");
    let id = header_str(headers, SESSION_HEADER).ok_or_else(signed_out)?;
    let access = header_str(headers, ACCESS_HEADER).unwrap_or_default();
    if access != "full" && !(media && access == "media") {
        return Err(signed_out().into());
    }
    let (rt, session) = if server.host.is_multi() {
        let session = sessions.by_id(&id).ok_or_else(signed_out)?;
        let rt = server.host.resolve(&session.user).ok_or_else(signed_out)?;
        let Some(vault) = rt.service.get().filter(|v| v.is_unlocked()) else {
            sessions.close_user(&session.user);
            return Err(signed_out().into());
        };
        if !sessions.belongs_to(&rt.id, vault.path()) {
            return Err(signed_out().into());
        }
        (rt, session)
    } else {
        let rt = server
            .host
            .sole()
            .ok_or_else(|| CommandError::new("internal", "this server has nobody's vault"))?;
        let Some(vault) = rt.service.get().filter(|v| v.is_unlocked()) else {
            sessions.close_all();
            return Err(signed_out().into());
        };
        // A session opened on the vault that was open before this one -- the
        // desktop opening or creating another underneath a running server --
        // is no key to this one. `belongs_to` ends every such session.
        if !sessions.belongs_to(&rt.id, vault.path()) {
            return Err(signed_out().into());
        }
        let session = sessions.by_id(&id).ok_or_else(signed_out)?;
        (rt, session)
    };
    let user = server.host.is_multi().then_some(rt.id);
    Ok(Authed {
        user,
        ctx: Ctx {
            caller: Caller::Device(crate::web::routes::origin_of(&session.id, headers)),
            scopes: vec![Scope::All],
            proved_at: Some(session.proved_at),
            request_id: None,
            window: None,
            user,
        },
        rt,
    })
}

#[cfg(test)]
mod tests;
