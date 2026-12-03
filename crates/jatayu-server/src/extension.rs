//! The three routes the browser extension calls beyond screen time: save a
//! link, save a page as a note, and ask the assistant about a page.
//!
//! ```text
//! POST /v1/extension/link   (scope Clip)  <= 64 KB  -> clip_link
//! POST /v1/extension/note   (scope Clip)  <= 8 MB   -> clip_page
//! POST /v1/extension/ask    (scope Ask)   <= 1 MB   -> send_message, read-only
//! ```
//!
//! They are served by the same two doors as the screen-time routes -- the
//! shell's loopback listener and the sharing server's TLS router -- and this
//! module holds what the doors share: the body caps, how a body becomes a
//! command's arguments, the ask route's stream, and which of the three
//! things a token may do (`hello`'s `can`). Who may call, and the status each
//! refusal gets, are `crate::screentime`'s: see its module doc.
//!
//! # Why the ask route builds its own arguments
//!
//! `send_message` takes much more than the side panel has to say -- pictures,
//! files, what is on screen. A token that may only ask about a page has no
//! business choosing any of that, so the body is read for a prompt, a page and
//! a conversation and nothing else, and `readOnly` is always `true`: whatever
//! the body says, this route never starts a turn that can change something or
//! reach past the vault. (The service holds the same line for a caller with
//! only [`Scope::Ask`]; this is the door agreeing with it, so the sharing
//! server's socket, whose caller holds everything, cannot be talked out of it
//! either.)
//!
//! # What the ask route answers
//!
//! `application/x-ndjson`, as `/v1/stream/send_message` does, with the
//! conversation's id as the first line so the side panel can ask a follow-up
//! in the same thread:
//!
//! ```text
//! {"type":"conversation","id":"..."}
//! {"type":"started",...}   ...every AgentEvent, one a line...
//! {"type":"failed","message":"..."}   only if the turn failed after that
//! ```
//!
//! A turn that fails *before* anything was said -- a locked vault, a refused
//! scope -- is an ordinary refusal with a status, not a stream: the extension
//! has one rule for those (see the screen-time table), and a `200` that
//! carried only an error would be the one place it had to look inside a
//! stream to find out.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use jatayu_core::ConversationId;
use jatayu_service::agent::Sink;
use jatayu_service::error::codes;
use jatayu_service::{Caller, CommandError, CommandResult, Ctx, Scope};
use serde_json::{Value, json};

/// Largest `link` body: an address and a few lines about it.
pub const MAX_LINK_BYTES: usize = 64 * 1024;
/// Largest `note` body: a page's HTML.
pub const MAX_NOTE_BYTES: usize = 8 * 1024 * 1024;
/// Largest `ask` body: a question and the text of a page.
pub const MAX_ASK_BYTES: usize = 1024 * 1024;

/// What the refusal says when a token may not save links and pages.
pub(crate) const CLIP_REFUSAL: &str = "this token may not save links or pages; connect the \
     browser again in Settings → Screen time with \"Save links and pages\" ticked";
/// What the refusal says when a token may not ask the assistant.
pub(crate) const ASK_REFUSAL: &str = "this token may not ask the assistant; connect the browser \
     again in Settings → Screen time with \"Ask the assistant\" ticked";

/// Which of the extension's routes a request is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Link,
    Note,
}

impl Route {
    /// The command it is, in `jatayu_service::domains::clip`.
    pub(crate) fn command(self) -> &'static str {
        match self {
            Route::Link => "clip_link",
            Route::Note => "clip_page",
        }
    }

    fn cap(self) -> usize {
        match self {
            Route::Link => MAX_LINK_BYTES,
            Route::Note => MAX_NOTE_BYTES,
        }
    }
}

/// The scope a route needs, and what a refusal of it says.
pub(crate) fn scope_of(route: Option<Route>) -> (Scope, &'static str) {
    match route {
        Some(_) => (Scope::Clip, CLIP_REFUSAL),
        None => (Scope::Ask, ASK_REFUSAL),
    }
}

/// May `ctx` use `scope` on these routes? The rule `Registry::authenticate_for`
/// applies: held (by name or by `All`), except that a token minted for an MCP
/// client must name it.
pub(crate) fn may(ctx: &Ctx, scope: Scope) -> bool {
    let minted_for_mcp = matches!(
        &ctx.caller,
        Caller::Device(id) if jatayu_core::agent::tools::is_mcp_device_id(id)
    );
    if minted_for_mcp { ctx.names(scope) } else { ctx.holds(scope) }
}

/// What `hello` says this token can do: always heartbeats (it got this far),
/// and clip / ask when it may.
pub(crate) fn can(ctx: &Ctx) -> Vec<String> {
    let mut can = vec!["heartbeats".to_string()];
    for (scope, name) in [(Scope::Clip, "clip"), (Scope::Ask, "ask")] {
        if may(ctx, scope) {
            can.push(name.to_string());
        }
    }
    can
}

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::new(codes::INVALID, message)
}

/// Read a link's or a page's body, as the command's arguments. Only ever
/// called once the token has checked out.
pub(crate) async fn read_clip(route: Route, body: Body) -> CommandResult<Value> {
    let bytes = crate::routes::read_body(body, route.cap()).await?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) if value.is_object() => Ok(value),
        Ok(_) => Err(invalid("that is not an object")),
        Err(e) => Err(invalid(format!("that is not what the extension sends: {e}"))),
    }
}

/// Read the ask body into the arguments `send_message` gets, and the
/// conversation they name -- minted when the body names none. See the module
/// doc for why only three things are taken.
pub(crate) async fn read_ask(body: Body) -> CommandResult<(ConversationId, Value)> {
    let bytes = crate::routes::read_body(body, MAX_ASK_BYTES).await?;
    let given: Value = serde_json::from_slice(&bytes)
        .map_err(|e| invalid(format!("that is not a question for the assistant: {e}")))?;
    let object = given.as_object().ok_or_else(|| invalid("that is not an object"))?;
    let prompt = object
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|p| !p.trim().is_empty())
        .ok_or_else(|| invalid("a question needs a prompt"))?;
    let conversation = match object.get("conversationId") {
        None | Some(Value::Null) => ConversationId::new(),
        Some(Value::String(id)) => ConversationId::parse(id)
            .map_err(|_| invalid("conversationId is not a conversation's id"))?,
        Some(_) => return Err(invalid("conversationId is not a conversation's id")),
    };
    let mut args = json!({
        "conversationId": conversation,
        "prompt": prompt,
        "readOnly": true,
    });
    match object.get("page") {
        None | Some(Value::Null) => {}
        Some(page) if page.is_object() => args["page"] = page.clone(),
        Some(_) => return Err(invalid("page is not a page")),
    }
    Ok((conversation, args))
}

fn line(value: &Value) -> axum::body::Bytes {
    let mut line = serde_json::to_vec(value).unwrap_or_default();
    line.push(b'\n');
    axum::body::Bytes::from(line)
}

/// One thing a turn sends down the pipe.
enum Item {
    Event(Value),
    Failed(CommandError),
}

/// Run a turn through `run` and answer it: a refusal if it fails before it
/// said anything, otherwise the NDJSON stream described in the module doc.
pub(crate) async fn ask_response<F>(conversation: ConversationId, args: Value, run: F) -> Response
where
    F: FnOnce(Value, Sink) -> futures::future::BoxFuture<'static, CommandResult<()>>
        + Send
        + 'static,
{
    // Unbounded, as `routes.rs`'s stream is: if the client stops reading, the
    // vault's work is not what gets dropped.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Item>();
    let sender = tx.clone();
    let sink: Sink = Arc::new(move |event| {
        let _ = sender.send(Item::Event(serde_json::to_value(event).unwrap_or(Value::Null)));
    });
    let turn = run(args, sink);
    tokio::spawn(async move {
        if let Err(e) = turn.await {
            let _ = tx.send(Item::Failed(e));
        }
    });

    // Wait for the first word: until the turn has said something, failing
    // is still a refusal the extension can read by its status.
    let first = match rx.recv().await {
        Some(Item::Failed(e)) => return crate::screentime::refused(e),
        Some(Item::Event(value)) => Some(value),
        None => None,
    };

    let head = futures::stream::iter(
        std::iter::once(json!({ "type": "conversation", "id": conversation }))
            .chain(first)
            .map(|value| Ok::<_, std::convert::Infallible>(line(&value))),
    );
    let rest = futures::stream::unfold(rx, |mut rx| async move {
        let value = match rx.recv().await? {
            Item::Event(value) => value,
            Item::Failed(e) => json!({ "type": "failed", "message": e.message }),
        };
        Some((Ok::<_, std::convert::Infallible>(line(&value)), rx))
    });

    let mut response = Response::new(Body::from_stream(futures::StreamExt::chain(head, rest)));
    *response.status_mut() = StatusCode::OK;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/x-ndjson"));
    response.into_response()
}

// ---- the loopback listener's door -------------------------------------------

use crate::routes::{Server, Transport};
use crate::screentime::{Listener, answer, authenticate_for, refused, shared_caller};
use axum::extract::State;

/// `POST /v1/extension/link` on loopback: through the shell's vault.
pub(crate) async fn loopback_link(
    State(listener): State<Arc<Listener>>,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    loopback_clip(&listener, Route::Link, &headers, body).await
}

/// `POST /v1/extension/note` on loopback.
pub(crate) async fn loopback_note(
    State(listener): State<Arc<Listener>>,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    loopback_clip(&listener, Route::Note, &headers, body).await
}

async fn loopback_clip(
    listener: &Listener,
    route: Route,
    headers: &axum::http::HeaderMap,
    body: Body,
) -> Response {
    let outcome = async {
        let (scope, refusal) = scope_of(Some(route));
        let ctx = authenticate_for(&listener.registry, headers, scope, refusal)?;
        let args = read_clip(route, body).await?;
        listener.forward.call(ctx, route.command(), args).await
    };
    answer(outcome.await)
}

/// `POST /v1/extension/ask` on loopback.
pub(crate) async fn loopback_ask(
    State(listener): State<Arc<Listener>>,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    let (scope, refusal) = scope_of(None);
    let prepared = async {
        let ctx = authenticate_for(&listener.registry, &headers, scope, refusal)?;
        let (conversation, args) = read_ask(body).await?;
        Ok::<_, CommandError>((ctx, conversation, args))
    };
    match prepared.await {
        Err(e) => refused(e),
        Ok((ctx, conversation, args)) => {
            let forward = listener.forward.clone();
            ask_response(conversation, args, move |args, sink| forward.ask(ctx, args, sink)).await
        }
    }
}

// ---- the sharing server's door ----------------------------------------------

type Shared = State<(Arc<Server>, Transport)>;

/// `POST /v1/extension/link` on the sharing server.
pub(crate) async fn shared_link(
    State((server, transport)): Shared,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    shared_clip(&server, transport, Route::Link, &headers, body).await
}

/// `POST /v1/extension/note` on the sharing server.
pub(crate) async fn shared_note(
    State((server, transport)): Shared,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    shared_clip(&server, transport, Route::Note, &headers, body).await
}

async fn shared_clip(
    server: &Arc<Server>,
    transport: Transport,
    route: Route,
    headers: &axum::http::HeaderMap,
    body: Body,
) -> Response {
    let outcome = async {
        let (scope, refusal) = scope_of(Some(route));
        let (ctx, rt) = shared_caller(server, transport, headers, scope, refusal).await?;
        let args = read_clip(route, body).await?;
        rt.service.call(ctx, route.command(), args).await
    };
    answer(outcome.await)
}

/// `POST /v1/extension/ask` on the sharing server.
pub(crate) async fn shared_ask(
    State((server, transport)): Shared,
    headers: axum::http::HeaderMap,
    body: Body,
) -> Response {
    let (scope, refusal) = scope_of(None);
    let prepared = async {
        let (ctx, rt) = shared_caller(&server, transport, &headers, scope, refusal).await?;
        let (conversation, args) = read_ask(body).await?;
        Ok::<_, CommandError>((ctx, rt, conversation, args))
    };
    match prepared.await {
        Err(e) => refused(e),
        Ok((ctx, rt, conversation, args)) => {
            let service = rt.service.clone();
            ask_response(conversation, args, move |args, sink| {
                Box::pin(async move { service.send_message(ctx, args, sink).await })
            })
            .await
        }
    }
}
