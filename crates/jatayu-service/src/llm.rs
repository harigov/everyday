//! One place that turns a vault's stored connection into a client rig can
//! drive.
//!
//! [`crate::agent`] and [`crate::quick`] each open a connection to the model
//! a person configured, and until this existed each did it by hand: both
//! called `openai::CompletionsClient::builder()` directly without ever
//! reading [`Provider`], both wrote out the same `if let` dance to apply a
//! model's temperature and token ceiling, and both wrote out the same
//! empty-bearer trick for a local endpoint that needs no credential. Naming
//! the two steps here is what makes the day a second [`Provider`] arrives a
//! matter of one arm in [`client`], rather than two builders in two files
//! that have to be found and changed together.

use bytes::Bytes;
use futures::StreamExt;
use jatayu_core::llm::{LLMModelConfig, LLMProviderConfig, ModelAccess, Provider, ReasoningEffort};
use jatayu_core::usage::{Counts, Meter, QuotaReached};
use rig_agent::AgentBuilder;
use rig_agent::core::http_client::sse::BoxedStream;
use rig_agent::core::http_client::{
    self, HttpClientExt, LazyBody, MultipartForm, Request, Response, StreamingResponse,
};
use rig_agent::core::providers::openai;
use rig_agent::core::wasm_compat::WasmCompatSend;
use serde_json::Value;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// The connection every model request in this crate goes out on.
pub type Client = openai::CompletionsClient<CacheMarks>;

/// Open a connection for `conn`, authenticated with `key` if the provider
/// wants one.
///
/// Returns the builder's own error as text rather than a [`CommandError`],
/// because the two callers give a person two different sentences about the
/// same failure -- "could not start the assistant" against "could not reach
/// the model" -- and which one is right is a fact about the caller, not
/// about the connection.
///
/// [`CommandError`]: crate::error::CommandError
pub fn client(conn: &LLMProviderConfig, key: Option<String>) -> Result<Client, String> {
    open(conn, key, CacheMarks::unmarked(conn.endpoint()))
}

/// Open a connection for a conversation with `access`'s model -- the
/// assistant's turns, a routine's, a research job's -- whose requests repeat
/// one another from the start, and so are worth marking for a provider that
/// caches only what it is told to. See [`CacheMarks`].
///
/// Not for a one-shot request, which is never repeated: a mark on it buys a
/// cache write at a premium that nothing ever reads.
pub fn conversation_client(access: &ModelAccess) -> Result<Client, String> {
    let conn = &access.config.connection;
    let marks = CacheMarks::for_conversation(conn.endpoint(), &access.config.model.model)
        .metered(access.meter.clone());
    open(conn, access.key.clone(), marks)
}

fn open(
    conn: &LLMProviderConfig,
    key: Option<String>,
    marks: CacheMarks,
) -> Result<Client, String> {
    match conn.provider {
        // Chat Completions, not the Responses API. Rig's default OpenAI
        // client speaks the newer Responses API, but the whole point of the
        // base-URL override below is that Ollama, LM Studio, vLLM and
        // OpenRouter can be pointed at -- and what they all implement is
        // `/chat/completions`. Choosing the Responses API here would make the
        // setting that exists for local models work everywhere except local
        // models.
        Provider::OpenAi => openai::CompletionsClient::builder()
            .http_client(marks)
            .base_url(conn.endpoint())
            // A local model needs no credential and is usually configured
            // without one, and the endpoint ignores whatever is sent -- so a
            // keyless configuration sends an empty bearer rather than
            // omitting the step, which would leave the builder's auth type
            // unresolved. See `Provider::needs_key` for when a key is
            // insisted on at all.
            .api_key::<rig_agent::core::client::BearerAuth>(key.unwrap_or_default())
            .build()
            .map_err(|e| e.to_string()),
    }
}

/// Open a connection to the model the vault handed out -- what every caller
/// holding a [`ModelAccess`] wants, which is all of them.
///
/// The access's meter, when the server's shared models are what it hands
/// out, rides on the connection, so that every request counts against the
/// person it was made for. See [`CacheMarks`].
pub fn client_for(access: &ModelAccess) -> Result<Client, String> {
    let conn = &access.config.connection;
    let marks = CacheMarks::unmarked(conn.endpoint()).metered(access.meter.clone());
    open(conn, access.key.clone(), marks)
}

/// rig's HTTP client, writing prompt-cache breakpoints into a conversation's
/// chat requests when its provider wants them.
///
/// Most providers cache on their own, from the start of a request up to the
/// first thing that differs from one they have seen: OpenAI, DeepSeek, Z.ai's
/// GLM, xAI, Moonshot, and Gemini 2.5 and later. All they need is a request
/// that starts the same way each time, which is `system_prompt`'s and
/// `turn_note`'s business, not this one's. Anthropic's Claude, and Qwen on
/// Alibaba, cache nothing unless the request marks where a cacheable part
/// ends -- a `cache_control` on a content block -- and reading a request
/// that does not costs the full price every turn.
///
/// So the marks go where somebody reads them, which is decided once, from
/// the endpoint and the model, when the connection is opened:
///
/// - a Claude model, wherever it is served -- only a gateway that speaks
///   Anthropic's dialect serves one under that name;
/// - anything sent to OpenRouter, which passes them to the providers that
///   want them, translates them for OpenAI's newest models and lets the
///   rest cache as they would have -- except Gemini, which reads only the
///   last mark, the turn's own message, and so would be made to write a
///   cache every turn that the next turn cannot use;
/// - anything sent to Alibaba's own endpoints, which is Qwen.
///
/// Not to OpenAI, DeepSeek or Z.ai directly, whose own APIs have no such
/// field, cache without one, and may refuse a field they do not know -- and
/// not to a model on this machine, which has no cache to fill. Where nothing
/// is marked, a request goes as it came, unread.
///
/// See [`mark_cache_breakpoints`] for where they go.
#[derive(Clone, Debug)]
pub struct CacheMarks {
    /// The client its requests go out on, looked up for each one.
    shared: &'static Shared,
    /// Whether this connection's chat requests are marked.
    on: bool,
    /// Where this connection's chat requests are counted, when it is the
    /// server's shared model a person is using rather than their own.
    ///
    /// Counted here, in the one place every chat request leaves from, and
    /// not in the request's own parameters: those are set once and a second
    /// setting replaces the first, so a tag put there would silently undo
    /// the model's temperature and effort. `None` -- a personal install, or a
    /// person's own key -- leaves requests and answers exactly as they were,
    /// unread.
    meter: Option<Meter>,
    /// Whether this connection goes to Anthropic's own OpenAI-compatible
    /// endpoint, which refuses some of what other servers accept: see
    /// [`speak_to_anthropic`]. Every chat request on it is rewritten, a
    /// one-shot's as much as a conversation's.
    anthropic: bool,
}

impl Default for CacheMarks {
    fn default() -> Self {
        Self { shared: &PLAIN, on: false, meter: None, anthropic: false }
    }
}

/// The host of `endpoint`, lower-cased; empty when it is not a URL.
fn host_of_endpoint(endpoint: &str) -> String {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Whether `endpoint` is Anthropic's own API, not a gateway that serves a
/// Claude model.
fn is_anthropic(endpoint: &str) -> bool {
    host_of_endpoint(endpoint) == "api.anthropic.com"
}

/// Make a chat request one Anthropic's OpenAI-compatible endpoint accepts.
///
/// Its documentation lists what it answers with a 400 or ignores: a
/// `temperature` below 1 and a `top_p` on the current models, a
/// `reasoning_effort` (ignored), and a forced tool call -- `tool_choice`
/// `"required"` or a named function -- on the newest models. None of them
/// is something this app needs from Claude: the model is asked for its
/// defaults, and a turn that wanted a tool is left to choose (`"auto"`),
/// where the quick asks already read an answer written out as JSON text.
/// Returns whether anything was changed.
fn speak_to_anthropic(body: &mut Value) -> bool {
    let Some(map) = body.as_object_mut() else { return false };
    let mut changed = false;
    for field in ["temperature", "top_p", "reasoning_effort"] {
        changed |= map.remove(field).is_some();
    }
    let forced = match map.get("tool_choice") {
        Some(Value::String(choice)) => choice == "required",
        Some(Value::Object(choice)) => {
            choice.get("type").and_then(Value::as_str) == Some("function")
        }
        _ => false,
    };
    if forced {
        map.insert("tool_choice".into(), Value::String("auto".into()));
        changed = true;
    }
    changed
}

impl CacheMarks {
    /// The marks for a conversation with `model` at `endpoint`.
    pub fn for_conversation(endpoint: &str, model: &str) -> Self {
        let host = host_of_endpoint(endpoint);
        let on_host = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
        let model = model.to_lowercase();
        // Anthropic's compatibility layer ignores `cache_control`, so a mark
        // there is a field it does not read; a Claude served anywhere else
        // is marked as before.
        let on = !is_anthropic(endpoint)
            && (model.contains("claude")
                || (on_host("openrouter.ai") && !model.contains("gemini"))
                || on_host("aliyuncs.com"));
        Self { shared: shared_for(endpoint), on, meter: None, anthropic: is_anthropic(endpoint) }
    }

    /// A connection that marks nothing, to `endpoint`: what a one-shot
    /// request goes out on.
    fn unmarked(endpoint: &str) -> Self {
        Self {
            shared: shared_for(endpoint),
            on: false,
            meter: None,
            anthropic: is_anthropic(endpoint),
        }
    }

    /// These marks, counting their chat requests against `meter` if there
    /// is one.
    fn metered(mut self, meter: Option<Meter>) -> Self {
        self.meter = meter;
        self
    }

    /// The meter, if this request is one that is counted: a chat request on
    /// a metered connection.
    fn meter_for(&self, path: &str) -> Option<Meter> {
        self.meter.clone().filter(|_| path.ends_with("/chat/completions"))
    }

    /// `req`, with its breakpoints written in if this connection marks and
    /// it is a chat request. Anything else -- or a body that is not JSON --
    /// goes as it came.
    fn marked<T: Into<Bytes>>(&self, req: Request<T>) -> Request<Bytes> {
        let (mut parts, body) = req.into_parts();
        let body: Bytes = body.into();
        if !(self.on || self.anthropic) || !parts.uri.path().ends_with("/chat/completions") {
            return Request::from_parts(parts, body);
        }
        let Ok(mut json) = serde_json::from_slice::<Value>(&body) else {
            return Request::from_parts(parts, body);
        };
        let mut changed = false;
        if self.anthropic {
            changed |= speak_to_anthropic(&mut json);
        }
        if self.on {
            changed |= mark_cache_breakpoints(&mut json);
        }
        if !changed {
            return Request::from_parts(parts, body);
        }
        // The length changed; reqwest works it out again from the body.
        parts.headers.remove(http::header::CONTENT_LENGTH);
        let body = serde_json::to_vec(&json).map(Bytes::from).unwrap_or(body);
        Request::from_parts(parts, body)
    }
}

/// Whether a request to `endpoint` should ignore the environment's proxy.
///
/// `reqwest` honours `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` by default,
/// which is right for a hosted model behind a company's proxy and wrong for
/// the model on this machine: Ollama at `http://localhost:11434` is reached
/// by handing the prompt, and the bearer key, to whatever the proxy is --
/// a corporate gateway that logs bodies, or a debugging proxy somebody left
/// set -- to carry back to the same machine. Nothing about talking to
/// yourself needs a middleman, so a loopback endpoint goes direct.
fn bypasses_proxy(endpoint: &str) -> bool {
    jatayu_core::llm::is_loopback(endpoint)
}

/// The client a connection to `endpoint` sends through: the platform's
/// ordinary one, except that a model on this machine is never reached
/// through a proxy. See [`bypasses_proxy`].
fn shared_for(endpoint: &str) -> &'static Shared {
    if bypasses_proxy(endpoint) { &DIRECT } else { &PLAIN }
}

/// What every connection to a model elsewhere sends on.
static PLAIN: Shared = Shared::new(plain);

/// What every connection to a model on this machine sends on.
static DIRECT: Shared = Shared::new(direct);

/// The client for a model elsewhere. On a server holding several people it
/// is held to the same rule as [`crate::http::client`]: public addresses
/// only, no proxy, redirects the same. A model on the server's own loopback
/// is [`DIRECT`] either way -- see [`crate::http::model_client`].
fn plain() -> reqwest::Client {
    if jatayu_core::host::is_multi_user() {
        return pooled()
            .no_proxy()
            .dns_resolver(std::sync::Arc::new(crate::http::PublicOnly))
            .redirect(crate::http::public_redirect_policy(
                5,
                crate::http::RedirectSchemes::HttpOrHttps,
            ))
            .build()
            .unwrap_or_default();
    }
    pooled().build().unwrap_or_default()
}

fn direct() -> reqwest::Client {
    // If this ever fails to build, the default client would have failed the
    // same way (the TLS backend is the one thing that can), so falling back
    // to it does not quietly bring the proxy back.
    pooled().no_proxy().build().unwrap_or_default()
}

/// The settings both shared clients start from. Idle connections are kept
/// longer than reqwest's 90 seconds, because the gap between two turns of a
/// conversation is often longer than that. A connection that dies under a
/// reply is noticed when its HTTP/2 pings -- HTTP/2 being what a provider
/// speaks -- go unanswered, within 45 seconds, rather than when the system
/// gives up on it a quarter of an hour later; reqwest's own TCP keep-alive
/// (15 seconds) looks after one that sits idle.
fn pooled() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .pool_idle_timeout(Shared::IDLE)
        .http2_keep_alive_interval(Duration::from_secs(30))
        .http2_keep_alive_timeout(Duration::from_secs(15))
}

/// One HTTP client for every connection of a kind, cloned (which shares its
/// connection pool) rather than built per connection: a client is opened
/// for every turn, every `load_tools` step and every quick ask, and a fresh
/// one starts with an empty pool -- a new TLS handshake to the provider each
/// time, and on Linux the system's root certificates read and parsed again.
/// No overall timeout, unlike [`crate::http::client`]: a streamed reply runs
/// for minutes.
///
/// Looked up again for every request, and built again when the one it has
/// can no longer be trusted -- which a client built per turn never had to
/// think about:
///
/// - **After the machine has slept.** The pool times idle connections on the
///   monotonic clock, which stops during a sleep, so a connection the
///   provider (or a router on the way) dropped hours ago looks a minute old,
///   and the first request after waking would be sent down it. The wall
///   clock runs on, so the difference between the two is the sleep.
/// - **After [`Shared::IDLE`] unused**, when the pool has nothing left in it
///   anyway. Building again reads the system's proxy settings again, which
///   on macOS and Windows a client reads once, when it is built: a laptop
///   that went from the office's proxy to none at home sends direct.
/// - **When a request on it broke before any answer came back.** See
///   [`sent_once_more`].
#[derive(Debug)]
struct Shared {
    build: fn() -> reqwest::Client,
    lease: Mutex<Option<Lease>>,
}

/// The client a [`Shared`] is handing out.
#[derive(Debug)]
struct Lease {
    client: reqwest::Client,
    /// Which client this is, counting from one: what a request that broke
    /// names to have it replaced, so that ten that broke together replace it
    /// once rather than each other's.
    generation: u64,
    /// When it was last handed out.
    used: Stamp,
}

/// A moment, by both clocks.
#[derive(Clone, Copy, Debug)]
struct Stamp {
    mono: Instant,
    wall: SystemTime,
}

impl Stamp {
    fn now() -> Self {
        Self { mono: Instant::now(), wall: SystemTime::now() }
    }

    /// Whether a client last handed out at `self` can still be trusted at
    /// `now`: the machine has not slept since, and its pool may still have
    /// a connection worth finding.
    fn still_good_at(self, now: Stamp) -> bool {
        // The wall clock was set back: start again, which costs a handshake.
        let Ok(wall) = now.wall.duration_since(self.wall) else { return false };
        let awake = now.mono.saturating_duration_since(self.mono);
        wall < Shared::IDLE && wall.saturating_sub(awake) < Shared::SLEPT
    }
}

impl Shared {
    /// How long the pool keeps a connection nobody is using.
    const IDLE: Duration = Duration::from_secs(300);

    /// How far the wall clock may run ahead of the monotonic one before it
    /// counts as a sleep: well past anything a time server steps it by.
    const SLEPT: Duration = Duration::from_secs(30);

    const fn new(build: fn() -> reqwest::Client) -> Self {
        Self { build, lease: Mutex::new(None) }
    }

    /// The client to send on now, and which one it is.
    fn get(&self) -> (reqwest::Client, u64) {
        self.hand_out(|lease, now| lease.used.still_good_at(now))
    }

    /// The client to send again on after a request on client `broke` broke:
    /// a new one, unless another request has replaced it already.
    fn renew(&self, broke: u64) -> (reqwest::Client, u64) {
        self.hand_out(|lease, _| lease.generation != broke)
    }

    fn hand_out(&self, keep: impl FnOnce(&Lease, Stamp) -> bool) -> (reqwest::Client, u64) {
        let now = Stamp::now();
        let mut slot = self.lease.lock().unwrap_or_else(PoisonError::into_inner);
        let lease = match slot.take() {
            Some(lease) if keep(&lease, now) => Lease { used: now, ..lease },
            old => Lease {
                client: (self.build)(),
                generation: old.map_or(1, |old| old.generation + 1),
                used: now,
            },
        };
        let handed = (lease.client.clone(), lease.generation);
        *slot = Some(lease);
        handed
    }
}

/// Send `req` on `shared`'s client, and once more on a new one if it broke
/// before any answer came back.
///
/// A connection that died in the pool -- its far end gone while the machine
/// slept, the network changed under it, a proxy that is no longer there --
/// fails the request sent down it with nothing read back, and nothing in
/// that client is worth keeping: a new one opens a new connection, and reads
/// the proxy settings again. Once, and only for a request that got no
/// answer at all: a reply that broke halfway, or an answer the provider gave
/// -- a 429, a 500 -- is the caller's to judge.
async fn sent_once_more<B, R, F, Fut>(
    shared: &'static Shared,
    req: Request<B>,
    send: F,
) -> http_client::Result<R>
where
    B: Clone,
    F: Fn(reqwest::Client, Request<B>) -> Fut,
    Fut: Future<Output = http_client::Result<R>>,
{
    // The resolver filter never sees an address written as a number, so on a
    // shared server the first hop is checked here: a model endpoint of
    // `http://10.0.0.5/` or `http://169.254.169.254/` is refused before
    // anything is sent. (A model on this machine is `DIRECT`, never this.)
    if std::ptr::eq(shared, &PLAIN)
        && jatayu_core::host::is_multi_user()
        && req.uri().host().is_some_and(crate::http::names_private_host)
    {
        return Err(http_client::Error::Instance(Box::new(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "this server is shared, so it cannot connect to an address on its own network",
        ))));
    }
    let (client, generation) = shared.get();
    match send(client, req.clone()).await {
        Err(error) if broke_before_answering(&error) => {
            tracing::info!("a model request got no answer ({error}); sending it once more");
            let (client, _) = shared.renew(generation);
            send(client, req).await
        }
        sent => sent,
    }
}

/// Whether `error` is a request that provably never reached the provider: a
/// connection that could not be opened -- a route or an address gone stale
/// across a sleep or a network change, which a fresh client resolves again.
///
/// Only that. A connection that broke after the request was written (reset,
/// or cut while the provider was still thinking) may have been received and
/// billed, and sending it again would make the provider do the work twice.
/// A pooled connection found dead before anything was written is already
/// retried by the HTTP client itself.
fn broke_before_answering(error: &http_client::Error) -> bool {
    let http_client::Error::Instance(error) = error else { return false };
    let Some(error) = error.downcast_ref::<reqwest::Error>() else { return false };
    // A connection that could not be opened in time will not be opened any
    // faster a second time.
    error.is_connect() && !error.is_timeout()
}

impl HttpClientExt for CacheMarks {
    fn send<T, U>(
        &self,
        req: Request<T>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody<U>>>> + WasmCompatSend + 'static
    where
        T: Into<Bytes>,
        T: WasmCompatSend,
        U: From<Bytes>,
        U: WasmCompatSend + 'static,
    {
        let shared = self.shared;
        let meter = self.meter_for(req.uri().path());
        let req = self.marked(req);
        async move {
            let Some(meter) = meter else {
                return sent_once_more(shared, req, |client, req| async move {
                    client.send::<Bytes, U>(req).await
                })
                .await;
            };
            let probe = Probe::of(req.body());
            if let Err(refused) = meter.admit(probe.heavy) {
                return Err(quota_error(refused));
            }
            match sent_once_more(shared, req, |client, req| async move {
                client.send::<Bytes, Bytes>(req).await
            })
            .await
            {
                Ok(response) => {
                    let (parts, body) = response.into_parts();
                    let body: LazyBody<U> = Box::pin(async move {
                        let bytes = body.await?;
                        meter.record(&counts_from_body(&bytes, &probe));
                        Ok(U::from(bytes))
                    });
                    Ok(Response::from_parts(parts, body))
                }
                Err(error) => {
                    meter.record(&Counts { requests: 1, ..Counts::default() });
                    Err(error)
                }
            }
        }
    }

    fn send_multipart<U>(
        &self,
        req: Request<MultipartForm>,
    ) -> impl Future<Output = http_client::Result<Response<LazyBody<U>>>> + WasmCompatSend + 'static
    where
        U: From<Bytes>,
        U: WasmCompatSend + 'static,
    {
        sent_once_more(self.shared, req, |client, req| async move {
            client.send_multipart::<U>(req).await
        })
    }

    fn send_streaming<T>(
        &self,
        req: Request<T>,
    ) -> impl Future<Output = http_client::Result<StreamingResponse>> + WasmCompatSend
    where
        T: Into<Bytes> + WasmCompatSend,
    {
        let shared = self.shared;
        let meter = self.meter_for(req.uri().path());
        let req = self.marked(req);
        async move {
            let Some(meter) = meter else {
                return sent_once_more(shared, req, |client, req| async move {
                    client.send_streaming(req).await
                })
                .await;
            };
            let probe = Probe::of(req.body());
            if let Err(refused) = meter.admit(probe.heavy) {
                return Err(quota_error(refused));
            }
            match sent_once_more(shared, req, |client, req| async move {
                client.send_streaming(req).await
            })
            .await
            {
                Ok(response) => {
                    let mut tap = SseTap::new(meter, probe);
                    Ok(response.map(|body| {
                        let counted = body.inspect(move |item| {
                            if let Ok(bytes) = item {
                                tap.feed(bytes);
                            }
                        });
                        let counted: BoxedStream = Box::pin(counted);
                        counted
                    }))
                }
                Err(error) => {
                    meter.record(&Counts { requests: 1, ..Counts::default() });
                    Err(error)
                }
            }
        }
    }
}

/// A refusal to start a request, in the one shape rig lets through: an
/// error from the HTTP client, which it turns into text and puts in the
/// turn's error. The text carries [`jatayu_core::usage::QUOTA_MARK`], which is
/// how [`friendly`] and the scheduler know it for what it is.
fn quota_error(refused: QuotaReached) -> http_client::Error {
    http_client::Error::Instance(Box::new(refused))
}

/// What a chat request says about itself that the meter needs: whether it
/// asks for the most thinking, and a rough size for when the answer does
/// not say how much it cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Probe {
    /// The request's reasoning effort is `xhigh` or `max`: a night's dream,
    /// which the administrator can cap apart from everything else. Read from
    /// the request and not from the model's settings, because a turn raises
    /// its effort after the connection was opened.
    heavy: bool,
    /// The request's body in bytes over four: a token's worth, near enough.
    est_in: u64,
}

impl Probe {
    fn of(body: &[u8]) -> Self {
        #[derive(serde::Deserialize)]
        struct Head {
            #[serde(default)]
            reasoning_effort: Option<String>,
        }
        let heavy = serde_json::from_slice::<Head>(body)
            .ok()
            .and_then(|head| head.reasoning_effort)
            .is_some_and(|effort| matches!(effort.as_str(), "xhigh" | "max"));
        Self { heavy, est_in: body.len() as u64 / 4 }
    }
}

/// What a provider's `usage` object adds up to, for a request that was
/// `probe`.
///
/// Prompt tokens that were read from the provider's cache are counted apart
/// from fresh ones, because they cost a tenth as much; reasoning tokens are
/// already inside the completion count. `cost` is what OpenRouter reports in
/// dollars, kept for the administrator to look at and not capped.
fn counts_from_usage(usage: &Value, probe: &Probe) -> Counts {
    let number = |value: &Value| value.as_u64().unwrap_or(0);
    let prompt = number(&usage["prompt_tokens"]);
    let cached = number(&usage["prompt_tokens_details"]["cached_tokens"]).min(prompt);
    let mut counts = Counts {
        requests: 1,
        input_tokens: prompt - cached,
        cached_tokens: cached,
        output_tokens: number(&usage["completion_tokens"]),
        cost_micros: usage["cost"]
            .as_f64()
            .filter(|cost| cost.is_finite() && *cost > 0.0)
            .map_or(0, |cost| (cost * 1_000_000.0).round() as u64),
        ..Counts::default()
    };
    if probe.heavy {
        counts.heavy_units = counts.chat_units();
    }
    counts
}

/// A request whose answer did not say what it cost -- a compatible server
/// that sends no `usage`, a stream cut off before its last chunk -- counted
/// by its size and by how much came back, and marked as a guess.
fn counts_estimated(probe: &Probe, output: u64) -> Counts {
    let mut counts = Counts {
        requests: 1,
        input_tokens: probe.est_in,
        output_tokens: output,
        estimated: 1,
        ..Counts::default()
    };
    if probe.heavy {
        counts.heavy_units = counts.chat_units();
    }
    counts
}

/// What a whole (not streamed) chat answer adds up to.
fn counts_from_body(body: &[u8], probe: &Probe) -> Counts {
    match serde_json::from_slice::<Value>(body) {
        Ok(json) if json["usage"].is_object() => counts_from_usage(&json["usage"], probe),
        _ => counts_estimated(probe, body.len() as u64 / 4),
    }
}

/// The longest line of a streamed answer the tap reads. A line past it is a
/// chunk this never needed -- a picture, say -- and is skipped rather than
/// held.
const TAP_LINE_LIMIT: usize = 64 * 1024;

/// Watches a streamed chat answer go by, to find the `usage` the provider
/// sends in the last chunk, and counts the request when the stream is
/// dropped -- finished, failed, or abandoned by a person who stopped the
/// turn, which is why it is counted here and not at the end.
struct SseTap {
    meter: Meter,
    probe: Probe,
    /// The line being read, up to [`TAP_LINE_LIMIT`].
    line: Vec<u8>,
    /// The line being read is over the limit and is being skipped.
    skipping: bool,
    /// `data:` lines seen: a token each, near enough, for an estimate.
    data_lines: u64,
    /// The last `usage` object the stream carried.
    usage: Option<Value>,
}

impl SseTap {
    fn new(meter: Meter, probe: Probe) -> Self {
        Self { meter, probe, line: Vec::new(), skipping: false, data_lines: 0, usage: None }
    }

    /// Read a piece of the stream, which may end anywhere in a line.
    fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte == b'\n' {
                self.end_line();
            } else if self.skipping {
                continue;
            } else if self.line.len() >= TAP_LINE_LIMIT {
                self.skipping = true;
                self.line.clear();
            } else {
                self.line.push(byte);
            }
        }
    }

    fn end_line(&mut self) {
        if !self.skipping {
            self.read_line();
        }
        self.line.clear();
        self.skipping = false;
    }

    fn read_line(&mut self) {
        let Ok(line) = std::str::from_utf8(&self.line) else { return };
        let Some(data) = line.strip_prefix("data:") else { return };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            return;
        }
        self.data_lines += 1;
        // Only a chunk that names `usage` is worth parsing; most do not.
        if !data.contains("\"usage\"") {
            return;
        }
        if let Ok(mut json) = serde_json::from_str::<Value>(data)
            && json["usage"].is_object()
        {
            self.usage = Some(json["usage"].take());
        }
    }

    /// What the stream adds up to, as far as it got.
    fn counts(&mut self) -> Counts {
        // A last line the stream ended without a newline for.
        if !self.line.is_empty() && !self.skipping {
            self.read_line();
            self.line.clear();
        }
        match &self.usage {
            Some(usage) => counts_from_usage(usage, &self.probe),
            None => counts_estimated(&self.probe, self.data_lines),
        }
    }
}

impl Drop for SseTap {
    fn drop(&mut self) {
        let counts = self.counts();
        self.meter.record(&counts);
    }
}

/// Mark where the parts of a chat request that the next one will repeat
/// end, for a provider that caches only what it is told to. Whether it
/// marked anything.
///
/// Three marks, of the four Anthropic allows:
///
/// - **The system prompt.** Tool schemas are read ahead of it, so this one
///   covers the twenty thousand tokens or so that are the same in every
///   conversation, and survives the history window moving on.
/// - **The thread so far** -- the message before this turn's own, usually
///   the last reply. The next turn's thread runs on past it, and a provider
///   looks back from a mark for a place it has cached before.
/// - **This turn's message.** Every step of a turn that calls tools repeats
///   everything up to it, so the second step onwards reads it from the
///   cache. The next turn does not: it replays this message without its
///   `turn_note`. So a turn that calls nothing pays the write premium on
///   its own message -- only that, the rest having been read from the mark
///   before it -- for the steps a turn that does call something saves.
///
/// Nothing after this turn's message is marked. rig sends a tool result as
/// a string, which not every provider takes as blocks, and a call made
/// without words would need an empty text block, which Anthropic refuses.
pub fn mark_cache_breakpoints(body: &mut Value) -> bool {
    let Some(messages) = body.get_mut("messages").and_then(Value::as_array_mut) else {
        return false;
    };
    let role = |m: &Value| m["role"].as_str().unwrap_or_default().to_string();
    let system = messages.iter().position(|m| role(m) == "system");
    let this_turn = messages.iter().rposition(|m| role(m) == "user");
    let before = this_turn
        .and_then(|i| i.checked_sub(1))
        .filter(|&i| matches!(role(&messages[i]).as_str(), "user" | "assistant"));
    let mut marked = false;
    for i in [system, before, this_turn].into_iter().flatten() {
        marked |= mark_message(&mut messages[i]);
    }
    marked
}

/// Put a breakpoint on the last block of `message`, turning text sent as a
/// plain string into the one block it stands for. Nothing to mark -- no
/// content, or an empty string -- is left alone.
fn mark_message(message: &mut Value) -> bool {
    let breakpoint = serde_json::json!({ "type": "ephemeral" });
    match message.get_mut("content") {
        Some(Value::String(text)) if !text.is_empty() => {
            let text = std::mem::take(text);
            message["content"] = serde_json::json!([
                { "type": "text", "text": text, "cache_control": breakpoint }
            ]);
            true
        }
        Some(Value::Array(blocks)) => match blocks.last_mut().and_then(Value::as_object_mut) {
            Some(block) => {
                block.insert("cache_control".into(), breakpoint);
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// Apply a model's temperature, token ceiling and reasoning effort to a
/// builder.
///
/// Generic over rig's tool-registration typestate so this can run whichever
/// side of tool registration a caller is on; every caller today runs it
/// before, which is why the builder's typestate note travels with them
/// rather than with this. `None` on any field leaves the provider's own
/// default alone rather than forcing one.
///
/// Every request to a model goes through here -- the assistant's turns, a
/// research job's, the quick asks and the mail features through
/// [`crate::quick::run_prompt`], a meeting's summary -- so this is the one
/// place a tier's settings reach the wire.
pub fn configure<T>(mut builder: AgentBuilder<T>, model: &LLMModelConfig) -> AgentBuilder<T> {
    // A model told to reason is not also sent a temperature. OpenAI's
    // reasoning models take one only at effort `none` and refuse the request
    // otherwise -- and the Small model's temperature of nought is a default
    // the models pane does not show, so somebody who picked Low there would
    // have no way to find what broke. A model that reasons picks its own
    // sampling anyway.
    let reasons = model.reasoning_effort.is_some_and(|e| e != ReasoningEffort::None);
    if let Some(temperature) = model.temperature
        && !reasons
    {
        builder = builder.temperature(temperature);
    }
    if let Some(max_tokens) = model.max_tokens {
        builder = builder.max_tokens(u64::from(max_tokens));
    }
    // Rig has no field of its own for this on chat completions, so it rides
    // in the additional parameters, which are flattened into the request
    // body. Nothing else here sets them; a second `additional_params` call
    // would replace this one rather than merge with it.
    if let Some(effort) = model.reasoning_effort {
        builder = builder.additional_params(serde_json::json!({ "reasoning_effort": effort }));
    }
    builder
}

/// Turn a provider's error into something worth showing a person.
///
/// The raw text is a transport error or a JSON body, and the three failures
/// that actually happen -- a wrong key, a wrong model name, nothing
/// listening -- all have an answer the person can act on. Shared by the
/// assistant and the quick model, which reach the same providers and fail
/// the same ways. Where the model that failed is at hand, use
/// [`friendly_for`], which can also say when its reasoning effort was refused.
pub fn friendly(raw: &str) -> String {
    // First: the sentence for a month's share used up is already written for
    // a person, and says nothing that the cases below would mistake for a
    // wrong key or a missing model.
    if let Some(sentence) = jatayu_core::usage::plain_from_text(raw) {
        return sentence.to_string();
    }
    let lower = raw.to_lowercase();
    if lower.contains("401") || lower.contains("unauthorized") || lower.contains("invalid_api_key")
    {
        return "The API key was refused. Check it in Settings.".into();
    }
    if lower.contains("404") || lower.contains("model_not_found") {
        return "That endpoint does not know the model you have configured. \
                Check the model name in Settings."
            .into();
    }
    if lower.contains("connection refused") || lower.contains("dns") || lower.contains("connect") {
        return "Could not reach the model. If it runs on this machine, check it is started; \
                otherwise check the base URL in Settings."
            .into();
    }
    if lower.contains("429") || lower.contains("rate limit") {
        return "The provider is rate limiting this key. Try again shortly.".into();
    }
    raw.to_string()
}

/// [`friendly`], for an error from asking `model` -- which can also tell a
/// refused reasoning effort from the rest.
pub fn friendly_for(raw: &str, model: &LLMModelConfig) -> String {
    refused_effort(raw, model).unwrap_or_else(|| friendly(raw))
}

/// The sentence for a provider refusing `model`'s reasoning effort, if that
/// is what `raw` is.
///
/// Only when an effort was sent: an error that merely mentions the parameter
/// -- a model whose own default effort clashes with something else -- must
/// not send somebody to change a setting they never touched. Checked ahead
/// of [`friendly`]'s cases because the refusal is a 400 that can name the
/// model too, and "check the model name" would send them to the wrong field.
/// OpenAI and OpenRouter name the parameter; Ollama says the model cannot
/// think, or that the level is not one it knows.
pub fn refused_effort(raw: &str, model: &LLMModelConfig) -> Option<String> {
    model.reasoning_effort?;
    refuses_effort(raw).then(|| {
        "That model does not take the reasoning effort you have set. \
         Choose another, or the provider's default, in Settings → Models."
            .into()
    })
}

/// Whether `raw`, a provider's own words, refuses a reasoning effort: OpenAI
/// and OpenRouter name the parameter; Ollama says the model cannot think, or
/// that the level is not one it knows. Read by [`refused_effort`], and by a
/// turn that asked for more thinking than its tier sets, which then asks
/// again at the tier's own (see `agent::stream`).
pub fn refuses_effort(raw: &str) -> bool {
    let lower = raw.to_lowercase();
    [
        "reasoning_effort",
        "reasoning.effort",
        "does not support thinking",
        "invalid reasoning",
        "invalid think value",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

/// The sentence for a provider refusing the pictures a turn sent `model`, if
/// that is what `raw` is.
///
/// Only asked about a turn that did send one, so an error that merely
/// mentions images cannot send somebody looking for a setting that is fine.
/// Every provider words it differently: OpenAI says `image_url` is only for
/// certain models, OpenRouter that no endpoint takes image input, LM Studio
/// and Ollama that the model does not support images, vLLM that it is not a
/// multimodal model.
///
/// Some local servers say nothing at all and drop the picture, and the
/// model then answers as though it had not been sent. Nothing here can
/// tell that apart from an answer.
pub fn refused_pictures(raw: &str, model: &LLMModelConfig) -> Option<String> {
    let lower = raw.to_lowercase();
    let refused = [
        "image_url",
        "image input",
        "support image",
        "supports image",
        "multimodal",
        "multi-modal",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
        // A whole word only: "provisioned throughput exceeded" holds "vision".
        || lower.split(|c: char| !c.is_alphanumeric()).any(|word| word == "vision");
    refused.then(|| {
        format!(
            "The model the assistant runs on ({}) cannot look at pictures. Choose one that can \
             for Medium in Settings → Models, or send the message without them.",
            model.model
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- what the meter reads ---------------------------------------------

    /// Counts what it is told, and refuses when asked to.
    #[derive(Default)]
    struct Tally {
        seen: Mutex<Counts>,
        refuse: bool,
    }

    impl jatayu_core::usage::UsageSink for Tally {
        fn admit(
            &self,
            _: &jatayu_core::id::UserId,
            kind: jatayu_core::usage::Kind,
            _: bool,
        ) -> Result<(), QuotaReached> {
            if self.refuse {
                return Err(QuotaReached {
                    kind,
                    metric: jatayu_core::usage::Metric::Units,
                    used: 1,
                    cap: 1,
                    resets_at: "2026-12-01T00:00:00Z".into(),
                });
            }
            Ok(())
        }
        fn record(&self, _: &jatayu_core::id::UserId, _: jatayu_core::usage::Kind, c: &Counts) {
            self.seen.lock().unwrap().add(c);
        }
        fn summary(&self, _: &jatayu_core::id::UserId) -> jatayu_core::usage::UsageSummary {
            Default::default()
        }
    }

    fn meter(tally: &std::sync::Arc<Tally>) -> Meter {
        Meter::new(tally.clone(), jatayu_core::id::UserId::new(), jatayu_core::usage::Kind::Medium)
    }

    fn probe(heavy: bool) -> Probe {
        Probe { heavy, est_in: 100 }
    }

    #[test]
    fn a_request_is_heavy_only_at_the_two_highest_efforts() {
        let at = |effort: &str| {
            Probe::of(format!(r#"{{"model":"m","reasoning_effort":"{effort}"}}"#).as_bytes())
        };
        assert!(at("xhigh").heavy);
        assert!(at("max").heavy);
        assert!(!at("high").heavy);
        assert!(!Probe::of(br#"{"model":"m"}"#).heavy);
        assert!(!Probe::of(b"not json").heavy);
        assert_eq!(Probe::of(&[b' '; 400]).est_in, 100);
    }

    #[test]
    fn usage_is_read_with_the_cached_part_apart() {
        let body = serde_json::json!({
            "usage": { "prompt_tokens": 1000, "completion_tokens": 50,
                       "prompt_tokens_details": { "cached_tokens": 600 }, "cost": 0.0123 }
        });
        let counts = counts_from_body(body.to_string().as_bytes(), &probe(false));
        assert_eq!(counts.requests, 1);
        assert_eq!(counts.input_tokens, 400);
        assert_eq!(counts.cached_tokens, 600);
        assert_eq!(counts.output_tokens, 50);
        assert_eq!(counts.cost_micros, 12_300);
        assert_eq!(counts.heavy_units, 0);
        assert_eq!(counts.estimated, 0);
        let heavy = counts_from_body(body.to_string().as_bytes(), &probe(true));
        assert_eq!(heavy.heavy_units, heavy.chat_units());
        assert_eq!(heavy.heavy_units, 400 + 50 + 60);
    }

    #[test]
    fn an_answer_with_no_usage_is_counted_as_a_guess() {
        let counts = counts_from_body(br#"{"choices":[]}"#, &probe(false));
        assert_eq!((counts.requests, counts.estimated, counts.input_tokens), (1, 1, 100));
        let broken = counts_from_body(&[b'x'; 40], &probe(false));
        assert_eq!((broken.estimated, broken.output_tokens), (1, 10));
        // More cached than prompt cannot make the input negative.
        let odd = serde_json::json!({ "usage": { "prompt_tokens": 5,
            "prompt_tokens_details": { "cached_tokens": 9 } } });
        assert_eq!(counts_from_body(odd.to_string().as_bytes(), &probe(false)).input_tokens, 0);
    }

    fn sse(chunks: &[&str]) -> String {
        chunks.iter().map(|c| format!("data: {c}\n\n")).collect()
    }

    #[test]
    fn a_stream_is_counted_from_its_last_chunk_wherever_the_bytes_were_cut() {
        let tally = std::sync::Arc::new(Tally::default());
        let stream = sse(&[
            r#"{"choices":[{"delta":{"content":"Hi"}}],"usage":null}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":30,"completion_tokens":7}}"#,
            "[DONE]",
        ]);
        {
            let mut tap = SseTap::new(meter(&tally), probe(false));
            for piece in stream.as_bytes().chunks(7) {
                tap.feed(piece);
            }
        }
        let seen = *tally.seen.lock().unwrap();
        assert_eq!((seen.requests, seen.input_tokens, seen.output_tokens), (1, 30, 7));
        assert_eq!(seen.estimated, 0);
    }

    #[test]
    fn a_stream_cut_short_is_counted_when_it_is_dropped_and_marked_as_a_guess() {
        let tally = std::sync::Arc::new(Tally::default());
        {
            let mut tap = SseTap::new(meter(&tally), probe(true));
            tap.feed(sse(&[r#"{"choices":[{"delta":{"content":"a"}}]}"#, r#"{"x":1}"#]).as_bytes());
        }
        let seen = *tally.seen.lock().unwrap();
        assert_eq!((seen.requests, seen.estimated), (1, 1));
        assert_eq!((seen.input_tokens, seen.output_tokens), (100, 2));
        assert_eq!(seen.heavy_units, 102, "a heavy request is heavy even when guessed");
    }

    #[test]
    fn a_line_too_long_to_hold_is_skipped_and_the_next_is_read() {
        let tally = std::sync::Arc::new(Tally::default());
        {
            let mut tap = SseTap::new(meter(&tally), probe(false));
            tap.feed(format!("data: {}\n", "x".repeat(TAP_LINE_LIMIT + 10)).as_bytes());
            tap.feed(sse(&[r#"{"usage":{"prompt_tokens":3,"completion_tokens":1}}"#]).as_bytes());
        }
        let seen = *tally.seen.lock().unwrap();
        assert_eq!((seen.input_tokens, seen.output_tokens, seen.estimated), (3, 1, 0));
    }

    #[test]
    fn a_refusal_carries_the_mark_through_rig_and_reads_plainly() {
        let tally = std::sync::Arc::new(Tally { refuse: true, ..Tally::default() });
        let refused = meter(&tally).admit(false).unwrap_err();
        let text = format!("CompletionError: {}", quota_error(refused));
        assert!(jatayu_core::usage::is_quota_text(&text), "{text}");
        let said = friendly(&text);
        assert!(said.starts_with("Your share of the server's"), "{said}");
        assert!(!said.contains("quota_reached"), "{said}");
    }

    #[test]
    fn only_a_chat_request_on_a_metered_connection_is_counted() {
        let tally = std::sync::Arc::new(Tally::default());
        let plain = CacheMarks::default();
        assert!(plain.meter_for("/v1/chat/completions").is_none());
        let metered = CacheMarks::default().metered(Some(meter(&tally)));
        assert!(metered.meter_for("/v1/chat/completions").is_some());
        assert!(metered.meter_for("/v1/models").is_none());
    }

    fn thinking(effort: Option<ReasoningEffort>) -> LLMModelConfig {
        LLMModelConfig { reasoning_effort: effort, ..LLMModelConfig::assistant() }
    }

    fn chat(model: &str, messages: Value) -> Value {
        serde_json::json!({ "model": model, "messages": messages, "stream": true })
    }

    fn sent(marks: &CacheMarks, body: &Value) -> Value {
        let req = Request::builder()
            .method("POST")
            .uri("https://example.org/api/v1/chat/completions")
            .header(http::header::CONTENT_LENGTH, "1")
            .body(serde_json::to_vec(body).unwrap())
            .unwrap();
        let req = marks.marked(req);
        if req.headers().contains_key(http::header::CONTENT_LENGTH) {
            assert_eq!(req.body().as_ref(), serde_json::to_vec(body).unwrap(), "untouched");
        }
        serde_json::from_slice(req.body()).unwrap()
    }

    fn marked_at(body: &Value) -> Vec<usize> {
        let messages = body["messages"].as_array().unwrap();
        (0..messages.len()).filter(|&i| messages[i].to_string().contains("cache_control")).collect()
    }

    #[test]
    fn the_system_prompt_the_thread_so_far_and_this_turn_are_marked() {
        let mut body = chat(
            "anthropic/claude-sonnet-4.5",
            serde_json::json!([
                { "role": "system", "content": "You are the assistant." },
                { "role": "user", "content": "one" },
                { "role": "assistant", "content": "Noted." },
                { "role": "user", "content": [
                    { "type": "text", "text": "<application_note>…</application_note> two" },
                    { "type": "image_url", "image_url": { "url": "data:image/png;base64,AA" } },
                ] },
                { "role": "assistant", "content": null, "tool_calls": [] },
                { "role": "tool", "tool_call_id": "call_1", "content": "{}" },
            ]),
        );
        assert!(mark_cache_breakpoints(&mut body));
        assert_eq!(marked_at(&body), [0, 2, 3]);
        let system = &body["messages"][0]["content"][0];
        assert_eq!(system["text"], "You are the assistant.", "a string becomes its one block");
        assert_eq!(system["cache_control"]["type"], "ephemeral");
        let this_turn = body["messages"][3]["content"].as_array().unwrap();
        assert!(this_turn[0].get("cache_control").is_none(), "only the last block");
        assert_eq!(this_turn[1]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["messages"][5]["content"], "{}", "a tool result goes as it came");
    }

    #[test]
    fn a_first_turn_marks_the_system_prompt_and_its_own_message_once_each() {
        let mut body = chat(
            "claude",
            serde_json::json!([
                { "role": "system", "content": "rules" },
                { "role": "user", "content": "hello" },
            ]),
        );
        assert!(mark_cache_breakpoints(&mut body));
        assert_eq!(marked_at(&body), [0, 1]);
        assert_eq!(body.to_string().matches("cache_control").count(), 2);

        let mut empty = chat("claude", serde_json::json!([]));
        assert!(!mark_cache_breakpoints(&mut empty));
    }

    #[test]
    fn marks_go_to_openrouter_and_to_claude_and_nowhere_else() {
        let messages = serde_json::json!([
            { "role": "system", "content": "rules" },
            { "role": "user", "content": "hello" },
        ]);
        let marks = CacheMarks::for_conversation;
        for model in ["deepseek/deepseek-v3.2", "z-ai/glm-4.6", "anthropic/claude-opus-4.1"] {
            let openrouter = marks("https://openrouter.ai/api/v1", model);
            assert_eq!(marked_at(&sent(&openrouter, &chat(model, messages.clone()))), [0, 1]);
        }
        let qwen = marks("https://dashscope-intl.aliyuncs.com/compatible-mode/v1", "qwen-max");
        assert_eq!(marked_at(&sent(&qwen, &chat("qwen-max", messages.clone()))), [0, 1]);

        // DeepSeek, Z.ai and OpenAI cache by themselves, and have no field
        // for a mark.
        for (endpoint, model) in [
            ("https://api.deepseek.com/v1", "deepseek-chat"),
            ("https://api.z.ai/api/paas/v4", "glm-4.6"),
            ("https://api.openai.com/v1", "gpt-5.1"),
            ("http://127.0.0.1:11434/v1", "qwen3:32b"),
            // Gemini reads only the last mark, which never repeats.
            ("https://openrouter.ai/api/v1", "google/gemini-2.5-pro"),
            ("https://notopenrouter.ai/v1", "deepseek-chat"),
            // Anthropic's own compatibility layer ignores cache_control.
            ("https://api.anthropic.com/v1", "claude-sonnet-5-5"),
        ] {
            let body = chat(model, messages.clone());
            assert_eq!(sent(&marks(endpoint, model), &body), body, "{endpoint} {model}");
        }

        // A gateway serving Claude by that name speaks Anthropic's dialect.
        let gateway = marks("https://llm.example.org/v1", "claude-sonnet-4-5");
        assert_eq!(
            marked_at(&sent(&gateway, &chat("claude-sonnet-4-5", messages.clone()))),
            [0, 1]
        );

        // And a one-shot request is never marked, wherever it goes.
        let one_shot = CacheMarks::default();
        let body = chat("anthropic/claude-opus-4.1", messages);
        assert_eq!(sent(&one_shot, &body), body);
    }

    #[test]
    fn what_anthropic_s_compatible_endpoint_refuses_is_taken_out_of_every_chat_request() {
        let body = serde_json::json!({
            "model": "claude-sonnet-5-5",
            "temperature": 0.2,
            "top_p": 0.9,
            "reasoning_effort": "high",
            "tool_choice": "required",
            "messages": [{ "role": "user", "content": "hi" }],
        });
        let expected = serde_json::json!({
            "model": "claude-sonnet-5-5",
            "tool_choice": "auto",
            "messages": [{ "role": "user", "content": "hi" }],
        });
        // A conversation and a one-shot are rewritten alike.
        let conversation = CacheMarks::for_conversation("https://api.anthropic.com/v1", "claude");
        assert_eq!(sent(&conversation, &body), expected);
        let one_shot = CacheMarks::unmarked("https://api.anthropic.com/v1");
        assert_eq!(sent(&one_shot, &body), expected);

        let named = serde_json::json!({ "tool_choice": { "type": "function", "function": { "name": "answer" } } });
        let mut named = named;
        assert!(speak_to_anthropic(&mut named));
        assert_eq!(named["tool_choice"], "auto");
        let mut auto = serde_json::json!({ "tool_choice": "auto", "temperature": 1 });
        assert!(speak_to_anthropic(&mut auto));
        assert_eq!(auto, serde_json::json!({ "tool_choice": "auto" }));
        let mut plain = serde_json::json!({ "tool_choice": "none" });
        assert!(!speak_to_anthropic(&mut plain));

        // Anyone else keeps what was asked, forced tools included.
        let elsewhere = CacheMarks::unmarked("https://api.openai.com/v1");
        assert_eq!(sent(&elsewhere, &body), body);
    }

    #[test]
    fn a_model_on_this_machine_is_never_reached_through_a_proxy() {
        for local in [
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234/v1",
            "http://[::1]:8080/v1",
            "http://LocalHost:11434",
        ] {
            assert!(bypasses_proxy(local), "{local}");
        }
        for remote in [
            "https://api.openai.com/v1",
            "https://openrouter.ai/api/v1",
            "https://llm.example.org/v1",
            "http://192.168.1.5:11434/v1",
        ] {
            assert!(!bypasses_proxy(remote), "{remote}");
        }
        assert!(std::ptr::eq(shared_for("http://localhost:11434/v1"), &DIRECT));
        assert!(std::ptr::eq(shared_for("https://api.openai.com/v1"), &PLAIN));
    }

    /// A model server on this machine that counts the connections it took,
    /// answers every request "ok", and -- when `dies` -- reads the second
    /// request on its first connection and hangs up without a word, as a
    /// provider that dropped the connection while this machine slept would.
    async fn model_server(dies: bool) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let accepted = Arc::new(AtomicUsize::new(0));
        tokio::spawn({
            let accepted = accepted.clone();
            async move {
                while let Ok((mut socket, _)) = listener.accept().await {
                    let first = accepted.fetch_add(1, Ordering::SeqCst) == 0;
                    tokio::spawn(async move {
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        let mut answered = 0;
                        loop {
                            let n = socket.read(&mut chunk).await.unwrap_or(0);
                            if n == 0 {
                                return;
                            }
                            buf.extend_from_slice(&chunk[..n]);
                            while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                buf.drain(..end + 4);
                                if dies && first && answered == 1 {
                                    return;
                                }
                                let ok = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
                                if socket.write_all(ok).await.is_err() {
                                    return;
                                }
                                answered += 1;
                            }
                        }
                    });
                }
            }
        });
        (endpoint, accepted)
    }

    /// Every turn opens a connection of its own, and every one of them sends
    /// on a clone of the same client: the second finds the first one's
    /// socket still open rather than connecting (and, to a provider, shaking
    /// hands over TLS) again.
    #[tokio::test]
    async fn one_turn_finds_the_last_ones_connection_still_open() {
        use std::sync::atomic::Ordering;
        // Its own, so that no other test's broken request renews it midway.
        static OURS: Shared = Shared::new(direct);
        let (endpoint, accepted) = model_server(false).await;

        for _ in 0..2 {
            let (client, _) = OURS.get();
            let sent = client.get(format!("{endpoint}/models")).send().await.unwrap();
            assert_eq!(sent.text().await.unwrap(), "ok");
            // The finished connection goes back to the pool a moment after
            // its answer has been read.
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(accepted.load(Ordering::SeqCst), 1, "connected once");
    }

    /// A request whose connection breaks after it was written -- the provider
    /// may have it, and be working on it -- is not sent a second time: the
    /// failure is handed back rather than paid for twice. (A connection that
    /// went stale across a sleep is never used: the client is built afresh
    /// after one, see `a_client_is_built_again_after_a_sleep_or_a_long_wait`.)
    /// A connection that cannot be opened at all is tried once more, on a
    /// client built afresh.
    #[tokio::test]
    async fn a_request_cut_off_after_it_was_sent_is_not_sent_again() {
        use std::sync::atomic::Ordering;
        static OURS: Shared = Shared::new(direct);
        let (endpoint, accepted) = model_server(true).await;
        let marks = CacheMarks { shared: &OURS, on: false, meter: None, anthropic: false };
        let within = |what| tokio::time::timeout(Duration::from_secs(20), what);
        let ask = || {
            Request::builder()
                .method("POST")
                .uri(format!("{endpoint}/chat/completions"))
                .body(Bytes::from_static(b"{}"))
                .unwrap()
        };

        let sent = within(marks.send::<Bytes, Bytes>(ask())).await.unwrap().expect("answered");
        assert_eq!(sent.into_body().await.unwrap(), "ok");
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The server reads this one whole, then hangs up without answering.
        assert!(within(marks.send::<Bytes, Bytes>(ask())).await.unwrap().is_err());
        assert_eq!(accepted.load(Ordering::SeqCst), 1, "not sent again on a new connection");

        // Nobody there at all: tried twice, and the failure handed back.
        let (_, before) = OURS.get();
        let gone = {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            listener.local_addr().unwrap()
        };
        let req = Request::builder().uri(format!("http://{gone}/v1/models")).body(Bytes::new());
        assert!(within(marks.send::<Bytes, Bytes>(req.unwrap())).await.unwrap().is_err());
        assert_eq!(OURS.get().1, before + 1, "the second try on a client built afresh");
    }

    /// A client is trusted for as long as its pool could hold a connection
    /// worth finding, and not across a sleep, which only the wall clock sees.
    #[test]
    fn a_client_is_built_again_after_a_sleep_or_a_long_wait() {
        let then = Stamp::now();
        let later = |awake: u64, wall: u64| Stamp {
            mono: then.mono + Duration::from_secs(awake),
            wall: then.wall + Duration::from_secs(wall),
        };
        assert!(then.still_good_at(later(10, 10)), "between two turns");
        assert!(then.still_good_at(later(299, 299)), "a long think");
        assert!(!then.still_good_at(later(300, 300)), "the pool has let go");
        assert!(!then.still_good_at(later(5, 3 * 3600)), "a night with the lid shut");
        assert!(!then.still_good_at(later(5, 40)), "a short nap");
        assert!(then.still_good_at(later(5, 20)), "a clock a time server stepped");
        let set_back = Stamp { mono: then.mono, wall: then.wall - Duration::from_secs(60) };
        assert!(!then.still_good_at(set_back), "a clock set back");
    }

    /// Ten requests that broke on the same client replace it once, rather
    /// than each throwing away the new one the last of them built.
    #[test]
    fn requests_that_broke_together_replace_the_client_once() {
        static OURS: Shared = Shared::new(direct);
        let (_, first) = OURS.get();
        assert_eq!(OURS.get().1, first, "kept while it is good");
        let (_, second) = OURS.renew(first);
        assert_eq!(second, first + 1);
        for _ in 0..9 {
            assert_eq!(OURS.renew(first).1, second, "already replaced");
        }
        assert_eq!(OURS.get().1, second);
    }

    #[test]
    fn a_request_that_is_not_a_chat_goes_as_it_came() {
        let marks = CacheMarks::for_conversation("https://openrouter.ai/api/v1", "z-ai/glm-4.6");
        let req = Request::builder()
            .uri("https://openrouter.ai/api/v1/embeddings")
            .body(b"{\"messages\":[{\"role\":\"user\",\"content\":\"x\"}]}".to_vec())
            .unwrap();
        let body = marks.marked(req).into_body();
        assert!(!String::from_utf8_lossy(&body).contains("cache_control"));
    }

    #[test]
    fn a_refused_effort_points_at_the_effort_not_the_model_name() {
        let set = thinking(Some(ReasoningEffort::High));
        for raw in [
            // OpenAI, on a level the model does not take.
            "CompletionError: ProviderError: 400 Unsupported value: 'reasoning_effort' does \
             not support 'none' with this model. Supported values are: 'low', 'medium', and \
             'high'.",
            // Ollama, on a model without thinking.
            r#"400 {"error":"\"llama3:latest\" does not support thinking"}"#,
            // Ollama, on a level it does not know.
            r#"400 {"error":"invalid reasoning value: 'max'"}"#,
        ] {
            let said = friendly_for(raw, &set);
            assert!(said.contains("reasoning effort"), "{raw} -> {said}");
        }
        assert!(friendly_for("404 model_not_found", &set).contains("model name"));
    }

    #[test]
    fn a_model_that_cannot_see_is_named_when_it_refuses_a_picture() {
        let model = LLMModelConfig { model: "llama3:8b".into(), ..LLMModelConfig::assistant() };
        for raw in [
            // OpenAI, on a model without vision.
            "CompletionError: ProviderError: 400 Invalid content type. image_url is only \
             supported by certain models.",
            // OpenRouter, with no endpoint for the model that takes pictures.
            r#"404 {"error":{"message":"No endpoints found that support image input"}}"#,
            // LM Studio.
            r#"400 {"error":"Model does not support images. Please use a model that does."}"#,
            // vLLM.
            "400 llama3 is not a multimodal model",
        ] {
            let said = refused_pictures(raw, &model).unwrap_or_else(|| panic!("{raw}"));
            assert!(said.contains("llama3:8b") && said.contains("pictures"), "{said}");
        }
        assert_eq!(refused_pictures("401 invalid_api_key", &model), None);
        // "vision" inside another word is not a refusal.
        assert_eq!(refused_pictures("429 provisioned throughput exceeded", &model), None);
        assert!(refused_pictures("400 this model has no vision.", &model).is_some());
    }

    #[test]
    fn an_effort_nobody_set_is_never_blamed() {
        let raw = "400 Unsupported parameter: 'temperature' is not supported with \
                   reasoning_effort 'medium' on this model.";
        assert_eq!(friendly_for(raw, &thinking(None)), raw, "passed through as it came");
        assert!(friendly_for(raw, &thinking(Some(ReasoningEffort::Low))).contains("Settings"));
    }
}
