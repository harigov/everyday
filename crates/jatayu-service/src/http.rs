//! The application's one HTTP client, and the two things every caller of it
//! needs to get right.
//!
//! Six features in Jatayu send an ordinary web request through this
//! module's clients: refreshing a subscribed calendar ([`crate::feeds`]);
//! syncing a calendar an account already has, over Google's or Microsoft's
//! own API rather than CalDAV ([`crate::accountcal::google`],
//! [`crate::accountcal::graph`]); looking up what a book is called
//! ([`crate::websearch`]); fetching a remote image a message asked to load
//! ([`crate::mail::view::remote_image`]); once a call ends, sending a chunk
//! of speech to whichever remote transcriber the person configured
//! ([`crate::speech::transcribe::openai`],
//! [`crate::speech::transcribe::gemini`]); and, when a person asks to leave a
//! mailing list that offers it, the one-click unsubscribe its mail named
//! ([`crate::mail::unsubscribe`]). Sharing the client is not about
//! connection pooling; it is about the settings below being decided once. A
//! second `Client::builder()` elsewhere in the tree would be a second
//! timeout, a second redirect policy and a second chance to forget the size
//! cap, and the only sign of the mistake would be a wedged request some
//! months later.
//!
//! Two other things in this application open a socket on purpose rather than
//! coming through here. [`crate::local::files`] downloads a model archive
//! that can run to hundreds of megabytes over its own client, on its own
//! long timeout, because this one's thirty-second budget would abort a real
//! download before it finished -- see that module's doc for why its caution
//! belongs there and not here. [`crate::llm::client`] talks to whichever
//! model the assistant or the quick tier is configured against, over `rig`'s
//! own client rather than this one, for the streaming and tool-calling shape
//! chat needs; [`crate::accountcal::caldav`] likewise keeps its own
//! WebDAV-verb client. Mail's IMAP and SMTP connections are not HTTP at all
//! and never come near this module.
//!
//! What is *not* shared, among the six that do use these clients, is the
//! prose, or the extra caution one caller needs that the others do not. A
//! 404 means "that subscription link has been revoked" to a calendar and
//! "nothing was found" to a lookup, so each caller maps status codes itself.
//! A remote image and a one-click unsubscribe link are the two addresses
//! among them that a *stranger* chose rather than the person using this
//! application, so each goes through a client that stays on the open
//! internet ([`public_client`], [`unsubscribe_client`]), with its own check
//! of a literal address and a generic `User-Agent` on top, rather than
//! trusting the far end the way a calendar subscription, an account sync or
//! a transcription request is. See [`crate::feeds::fetch`],
//! [`crate::websearch::get`], [`crate::mail::view::remote_image`] and
//! [`crate::mail::unsubscribe`].
//!
//! # What this is allowed to talk to
//!
//! The address the user pasted into a calendar; the calendar API of an
//! account they signed into; the search endpoint behind a button they
//! pressed; an image address a message named -- fetched only once its
//! sender is trusted or the person asks, and only after
//! [`crate::mail::view`]'s own checks; the https address a list's
//! `List-Unsubscribe` header named for a one-click POST, only when the
//! person presses Unsubscribe, carrying nothing but RFC 8058's one fixed
//! line, and never a GET of any page -- and, if they chose a remote
//! transcriber over a local one, that transcriber's endpoint: OpenAI's,
//! Google's, or a base URL the person typed in for a compatible server of
//! their own. What travels there is speech only -- VAD cuts silence out
//! locally before anything is sent, per [`crate::speech::transcribe`]'s own
//! doc -- and never a voiceprint, which this application does not transmit
//! to anybody. Once a phone has turned the web app's notifications on, the
//! push service of that phone's browser -- Apple's, Google's, Mozilla's or
//! Microsoft's, and only those hosts -- is sent a notification sealed for
//! that browser alone ([`crate::push`]). There is no telemetry, no update
//! check, no crash reporter and no analytics anywhere in this application.
//! The webview's own network permissions are unchanged and remain none at
//! all — its content security policy still allows `connect-src 'self' ipc:`
//! — so nothing it renders can cause a request of its own; every request
//! this client makes is one a person, not a webview, chose.

use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::error::{CommandError, CommandResult, codes};

/// Longest a single fetch may take, connection included.
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How many redirects to follow.
///
/// Publishers do redirect: `webcal://` links hand out short URLs, Outlook
/// moves feeds between regional hosts, and every image CDN in the world
/// bounces at least once.
const MAX_REDIRECTS: usize = 5;

/// Who this application says it is, on every request that names itself:
/// the shared clients here, a model download, a bank's API, a feed. One
/// spelling, so a publisher's logs see one product rather than five.
///
/// Not every request sends this. A page fetched to be read sends
/// [`BROWSER_USER_AGENT`]; a backup target, an MCP server's OAuth endpoints
/// and a stranger's remote image each send their own, on purpose -- see
/// those call sites.
pub const USER_AGENT: &str =
    concat!("Jatayu/", env!("CARGO_PKG_VERSION"), " (+", env!("CARGO_PKG_REPOSITORY"), ")");

/// The browser-shaped agent a page is fetched under to be read: many sites
/// refuse a bare product name before they serve anything at all. Still says
/// who is asking, inside the parentheses.
pub const BROWSER_USER_AGENT: &str = concat!(
    "Mozilla/5.0 (compatible; Jatayu/",
    env!("CARGO_PKG_VERSION"),
    "; +",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);

/// The code for a request that failed in transport: [`codes::UNREACHABLE`]
/// when it never reached the server -- no connection, or no answer in time --
/// and [`codes::NETWORK`] for anything else that went wrong on the way.
pub fn transport_code(e: &reqwest::Error) -> &'static str {
    if e.is_connect() || e.is_timeout() { codes::UNREACHABLE } else { codes::NETWORK }
}

/// The shared client.
///
/// Built once, on first use. Default features give rustls, HTTP/2 and the
/// platform's own proxy settings, which is the right set: a work calendar
/// behind a corporate proxy is the common case rather than the exotic one.
///
/// On a server holding several people it is not that client. Every caller
/// of this function sends to an address somebody other than the
/// administrator may have named -- an endpoint typed into a model's
/// settings, a calendar server, a model list -- and the server's network is
/// everybody's, so it is the same client [`public_client`] is: public
/// addresses only, no proxy, redirects held to the same rule. (It keeps this
/// client's own user agent, which [`public_client`] does not send.) The few
/// callers that really do mean the server's own network, because the
/// administrator is the one who configured them, ask for [`host_client`].
pub fn client() -> CommandResult<&'static reqwest::Client> {
    if jatayu_core::host::is_multi_user() {
        static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
        return CLIENT
            .get_or_init(|| {
                reqwest::Client::builder()
                    .timeout(FETCH_TIMEOUT)
                    .connect_timeout(CONNECT_TIMEOUT)
                    .no_proxy()
                    .dns_resolver(Arc::new(PublicOnly))
                    .redirect(public_redirect_policy(MAX_REDIRECTS, RedirectSchemes::HttpOrHttps))
                    .user_agent(USER_AGENT)
                    .build()
                    .map_err(|e| e.to_string())
            })
            .as_ref()
            .map_err(|e| {
                CommandError::new(codes::NETWORK, format!("could not start the fetcher: {e}"))
            });
    }
    host_client()
}

/// The client for a model service at `endpoint`: a person's own, or one the
/// server's administrator set up.
///
/// [`client`], except that an endpoint on this computer itself (`localhost`,
/// `127.0.0.1`: Ollama, a speech or image engine run next to the server) is
/// reached over [`host_client`] on a server holding several people, since
/// the engines an administrator runs are there. That exemption is a
/// trade-off, not a proof: nothing here can tell an engine the administrator
/// started from another loopback service a person typed a port for, so
/// narrowing it to administrator-configured engines is left to the settings
/// that may write an endpoint (owner-only). An address elsewhere on the
/// server's network, a LAN or a tailnet, stays out of reach -- including one
/// written as a number, which the resolver filter in [`client`] never sees
/// and which is refused here before any request is built.
pub fn model_client(endpoint: &str) -> CommandResult<&'static reqwest::Client> {
    if jatayu_core::llm::is_loopback(endpoint) {
        return host_client();
    }
    if jatayu_core::host::is_multi_user() {
        let with_scheme;
        let text = if endpoint.contains("://") {
            endpoint
        } else {
            with_scheme = format!("http://{endpoint}");
            &with_scheme
        };
        if let Some(host) =
            reqwest::Url::parse(text).ok().and_then(|u| u.host_str().map(String::from))
        {
            refuse_private_host(&host)?;
        }
    }
    client()
}

/// The shared client with no address filter: the one that reaches the
/// computer's own network and honours its proxy settings, whatever the
/// host's mode. [`client`] is this on a personal installation.
///
/// For the few requests that go where the *administrator* sent them and no
/// one else could change: an ntfy server on the tailnet
/// (`jatayu-server`'s wake notices), or an engine the administrator runs on
/// loopback. Never for an address a person typed.
pub fn host_client() -> CommandResult<&'static reqwest::Client> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(FETCH_TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .redirect(reqwest::redirect::Policy::limited(MAX_REDIRECTS))
                // Saying who we are is the polite thing to appear in
                // somebody's logs, and several publishers vary the document
                // by user agent more often than you would hope.
                .user_agent(USER_AGENT)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| CommandError::new(codes::NETWORK, format!("could not start the fetcher: {e}")))
}

/// The client for addresses a stranger chose: a message's remote images.
///
/// A check before the request is not enough on its own, for two reasons this
/// client exists to close. A redirect is a second address the far end picks
/// after the check has passed, and the shared client follows up to
/// [`MAX_REDIRECTS`] of them anywhere. And a name resolved once for the check
/// is resolved again by the connection, so a server answering a public
/// address the first time and `127.0.0.1` the second (DNS rebinding) walks
/// straight past it. So here the filter is *inside* the fetch: every name is
/// resolved by [`PublicOnly`], which drops private answers before a socket
/// can use them, and every redirect hop whose host is a literal address is
/// refused by the redirect policy -- the one case a resolver never sees. No
/// proxy, because a proxy resolves names itself and would be a way around
/// both.
pub fn public_client() -> CommandResult<&'static reqwest::Client> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(FETCH_TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .no_proxy()
                .dns_resolver(Arc::new(PublicOnly))
                .redirect(public_redirect_policy(MAX_REDIRECTS, RedirectSchemes::HttpOrHttps))
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| CommandError::new(codes::NETWORK, format!("could not start the fetcher: {e}")))
}

/// The client for an address a *person* typed: a calendar subscription, a
/// followed feed.
///
/// On a personal installation the machine is the person's own, so their
/// home network is theirs to reach. On a server holding several people it
/// is everybody's network, and an address one of them types must not be a
/// way to knock on its loopback, its LAN or its tailnet and read the answer
/// in an error: resolver and redirect policy stay on the open internet.
/// That is now what [`client`] already does, so this is [`client`]; the name
/// stays for the call sites where the address is a person's, which say so.
pub fn person_client() -> CommandResult<&'static reqwest::Client> {
    client()
}

/// Whether `host`, as a person typed it for a mail or calendar server, names
/// somewhere on this computer or a private network: a numeric address in a
/// private range ([`is_forbidden_address`]) or a name that says so
/// ([`jatayu_core::chat::is_private_network_host`] -- `localhost`, one-label
/// names, `.local`, `.lan`, a tailnet's `.ts.net`). Textual, so a public name
/// pointing inward is not caught here; see [`refuse_private_host`].
pub(crate) fn names_private_host(host: &str) -> bool {
    let host = host.trim();
    literal_ip(host).is_some_and(|ip| is_forbidden_address(ip, false))
        || jatayu_core::chat::is_private_network_host(host)
        || match numeric_ipv4(host) {
            None => false,
            Some(None) => true,
            Some(Some(ip)) => is_forbidden_address(ip.into(), false),
        }
}

/// What a host made only of digits, dots and hex digits after `0x` means as
/// an address, the way `inet_aton` and a browser read it: `127.1`,
/// `0177.0.0.1`, `0x7f.1` and `2130706433` are all loopback, though none is
/// the canonical four-number form [`literal_ip`] parses.
///
/// `None` when the host is not that shape (an ordinary name, or a canonical
/// address, which [`literal_ip`] handles); `Some(None)` when it is that shape
/// but means no address -- a part out of range, a stray digit -- which the
/// caller treats as private rather than guess; `Some(Some(ip))` otherwise.
fn numeric_ipv4(host: &str) -> Option<Option<std::net::Ipv4Addr>> {
    let host = host.trim_end_matches('.');
    let numeric = |part: &str| {
        let hex = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X"));
        !part.is_empty()
            && match hex {
                Some(rest) => rest.chars().all(|c| c.is_ascii_hexdigit()),
                None => part.chars().all(|c| c.is_ascii_digit()),
            }
    };
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 || !parts.iter().all(|p| numeric(p)) {
        return None;
    }
    // A canonical dotted quad is `literal_ip`'s to judge.
    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return None;
    }
    let value = |part: &str| -> Option<u64> {
        if let Some(rest) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
            u64::from_str_radix(if rest.is_empty() { "0" } else { rest }, 16).ok()
        } else if part.len() > 1 && part.starts_with('0') {
            u64::from_str_radix(&part[1..], 8).ok()
        } else {
            part.parse().ok()
        }
    };
    let numbers: Option<Vec<u64>> = parts.iter().map(|p| value(p)).collect();
    let Some(numbers) = numbers else { return Some(None) };
    let (last, leading) = numbers.split_last()?;
    // Every part but the last is one byte; the last fills what is left.
    let room = 8 * (4 - leading.len() as u32);
    if leading.iter().any(|&n| n > 255) || *last >= (1u64 << room) {
        return Some(None);
    }
    let mut address = *last;
    for (i, &n) in leading.iter().enumerate() {
        address |= n << (8 * (3 - i as u32));
    }
    Some(Some(std::net::Ipv4Addr::from(address as u32)))
}

/// On a server holding several people, refuse a mail or calendar server a
/// person named that is on the server's own network. Their sync connects from
/// the server, so such an address would be a way to probe it by the errors
/// that come back. Always `Ok` on a personal installation, where the
/// network is the person's. A name that merely *resolves* inward is not
/// caught: the connectors resolve it themselves.
pub(crate) fn refuse_private_host(host: &str) -> CommandResult<()> {
    if jatayu_core::host::is_multi_user() && names_private_host(host) {
        return Err(CommandError::new(
            codes::INVALID,
            "this server is shared, so it cannot connect to an address on its own network; \
             use a server on the internet",
        ));
    }
    Ok(())
}

/// The client for an RFC 8058 one-click unsubscribe: a POST to an address a
/// stranger's mail named, so [`public_client`]'s guards -- [`PublicOnly`],
/// no proxy -- and one more: no redirect is followed at all. RFC 8058 has
/// the sender answer the POST itself, and a redirect after a POST turns into
/// a GET of somewhere else, which is exactly the background fetch of an
/// unsubscribe page this must never make. https only, as a one-click link
/// always is, and no `Referer` (there is no page it came from); no cookie
/// store is built in, so none is kept or sent either. See
/// [`crate::mail::unsubscribe`].
pub fn unsubscribe_client() -> CommandResult<&'static reqwest::Client> {
    static CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::Client::builder()
                .timeout(FETCH_TIMEOUT)
                .connect_timeout(CONNECT_TIMEOUT)
                .no_proxy()
                .dns_resolver(Arc::new(PublicOnly))
                .redirect(reqwest::redirect::Policy::none())
                .https_only(true)
                .referer(false)
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| CommandError::new(codes::NETWORK, format!("could not start the fetcher: {e}")))
}

/// Which schemes a redirect hop may move to, for [`public_redirect_policy`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RedirectSchemes {
    /// `http` or `https` -- [`public_client`]'s rule.
    HttpOrHttps,
    /// `https` only -- an OAuth exchange with a server on the internet.
    HttpsOnly,
}

/// Follow at most `max` hops, only over the schemes `schemes` allows, and
/// never to a literal private address -- the hop a resolver never sees.
///
/// The one redirect rule for every client that must stay on the open
/// internet: [`public_client`]'s, and the MCP connections' OAuth client.
/// The refusals' wording is what `reqwest` reports as the error's source.
pub(crate) fn public_redirect_policy(
    max: usize,
    schemes: RedirectSchemes,
) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max {
            return attempt.error("too many redirects");
        }
        let url = attempt.url();
        match schemes {
            RedirectSchemes::HttpOrHttps if url.scheme() != "http" && url.scheme() != "https" => {
                return attempt.error("a redirect left http");
            }
            RedirectSchemes::HttpsOnly if url.scheme() != "https" => {
                return attempt.error("a redirect left https");
            }
            _ => {}
        }
        if names_forbidden_literal(url) {
            return attempt.error("a redirect pointed at a private network");
        }
        attempt.follow()
    })
}

/// The address `host` names by itself, when it is a numeric one: `127.0.0.1`,
/// `::1` and `[::1]` (as `Url::host_str` spells an IPv6 host) parse; a name
/// does not, and is left to [`PublicOnly`] to resolve.
pub(crate) fn literal_ip(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

/// Whether `url`'s host is a numeric address on this computer or a private
/// network ([`is_forbidden_address`], loopback included) -- the one case a
/// resolver never sees, because nothing is resolved.
pub(crate) fn names_forbidden_literal(url: &reqwest::Url) -> bool {
    url.host_str().and_then(literal_ip).is_some_and(|ip| is_forbidden_address(ip, false))
}

/// A resolver that answers only with addresses on the open internet.
///
/// A name whose every answer is private resolves to an error; a name with a
/// mix has its private answers removed, so the connection cannot fall back
/// to one of them.
///
/// The one such resolver: every client that must stay on the open internet
/// installs this one, with no proxy (a proxy resolves names itself).
pub(crate) struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|addr| !is_forbidden_address(addr.ip(), false))
                .collect();
            if found.is_empty() {
                return Err("that address points at a private network, or at nothing".into());
            }
            let addrs: reqwest::dns::Addrs = Box::new(found.into_iter());
            Ok(addrs)
        })
    }
}

/// Read a response body, refusing to grow past `max_bytes`.
///
/// Chunked rather than `.bytes()`, which would allocate whatever the server
/// decided to send. Both the advertised length and the actual arrival are
/// checked, because the first is a claim and the second is a fact.
///
/// `too_large` is called only when the cap is hit, so the caller's message
/// can name the thing that was too big.
pub async fn read_capped(
    mut response: reqwest::Response,
    max_bytes: usize,
    too_large: impl Fn() -> String,
) -> CommandResult<Vec<u8>> {
    if response.content_length().is_some_and(|n| n as usize > max_bytes) {
        return Err(CommandError::new(codes::TOO_LARGE, too_large()));
    }
    let mut body: Vec<u8> = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        if body.len() + chunk.len() > max_bytes {
            return Err(CommandError::new(codes::TOO_LARGE, too_large()));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// A transport failure, with the URL taken out of it.
///
/// Callers with better words for their own situation should use those; this
/// is the floor, and its job is the redaction rather than the phrasing.
pub fn transport(e: &reqwest::Error) -> CommandError {
    CommandError::new(codes::NETWORK, format!("the request failed: {}", strip_url(&e.to_string())))
}

/// The host to name in an error about a request to `base_url` -- never the
/// whole address, which for a compatible server can carry a credential in
/// its path the way a calendar subscription link does. The address as given
/// when it does not parse, which is still more use to somebody checking their
/// own Settings entry than nothing.
pub fn host_of(base_url: &str) -> String {
    reqwest::Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| base_url.to_string())
}

/// A request to a model's `host` that failed on the way, in words that name
/// it.
///
/// [`codes::NETWORK`] whatever went wrong, not [`transport_code`]'s split:
/// meeting notes retry a chunk on `NETWORK` (`meeting::pipeline::retry`), and
/// a transcriber that could not be reached is worth asking again.
pub fn transport_to(host: &str, e: &reqwest::Error) -> CommandError {
    let message = if e.is_timeout() {
        format!("{host} did not answer in time")
    } else if e.is_connect() {
        format!("could not reach {host}")
    } else {
        // Still stripped: a compatible server's base URL can carry a path the
        // person typed, and `reqwest` puts the request URL into most of its
        // own `Display` output.
        format!("the request to {host} failed: {}", strip_url(&e.to_string()))
    };
    CommandError::new(codes::NETWORK, message)
}

/// An answer outside 2xx from a model's `host`, for the statuses that mean
/// the same at every one: a refused key, a rate limit, trouble at their end.
/// `service` is what it does for this app -- "image", "voice",
/// "transcription". Each caller says first what a 404, a 400 or a 413 means
/// for its own request.
///
/// The body is not read: a compatible server is under no obligation to send
/// anything harmless, and what was sent has no business being echoed back.
pub fn status_error(host: &str, status: reqwest::StatusCode, service: &str) -> CommandError {
    match status.as_u16() {
        401 | 403 => CommandError::new(codes::FORBIDDEN, format!("the {service} key was refused")),
        429 => CommandError::new(
            codes::RATE_LIMITED,
            format!("the {service} service is rate limiting this key, or its quota is used up"),
        ),
        500..=599 => CommandError::new(
            codes::NETWORK,
            format!("{host} is having {service} trouble ({status})"),
        ),
        _ => CommandError::new(codes::NETWORK, format!("{host} answered {status}")),
    }
}

/// Remove anything that looks like a URL from an error message.
///
/// `reqwest` interpolates the request URL into most of its `Display` output,
/// and a calendar subscription URL is a bearer token — anyone holding one
/// can read that calendar until it is revoked. It must not end up in
/// `last_error`, which the interface shows and which is stored in the vault
/// beside (but separately from) the sealed copy of the URL itself.
///
/// It applies to search requests too, for a smaller reason that is still a
/// reason: a query is something the person typed, and their notes about what
/// they are reading do not belong in a log file.
pub fn strip_url(message: &str) -> String {
    message
        .split_whitespace()
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            if lower.contains("http://") || lower.contains("https://") {
                "(the address)"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Loopback, link-local, unspecified, broadcast, RFC 1918 private, and
/// carrier-grade NAT (RFC 6598) addresses -- everything a residential or
/// office network hands out to something that is not meant to be reached
/// from the open internet, plus the addresses that mean "this machine"
/// rather than any of those. Written against raw octets and segments rather
/// than the standard library's own `is_private`/`is_unique_local` family:
/// several of those stabilised well after this application's minimum
/// supported Rust version (`docs/`'s own note that local `rustc` lags CI),
/// and the ranges themselves are fixed by the RFCs regardless of which
/// release of the standard library happens to name them.
///
/// Also refuses the address ranges that exist specifically to disguise a
/// private or reserved address as something this filter would not
/// recognise on sight: `0.0.0.0/8` ("this network"), `192.0.0.0/24` and
/// `198.18.0.0/15` (both reserved by IANA for protocol testing and
/// benchmarking, never a real host), the `224.0.0.0/4` multicast range up
/// through `240.0.0.0/4` ("reserved for future use" -- neither is a unicast
/// address a single server could answer from, so nothing legitimate is ever
/// lost by refusing both), and three IPv6 shapes that carry an IPv4 address
/// inside an IPv6 one: the deprecated "IPv4-compatible" form (`::a.b.c.d`,
/// distinct from [`ipv4_mapped`]'s `::ffff:a.b.c.d` -- `::127.0.0.1` is
/// this, not that), NAT64's well-known prefix (`64:ff9b::/96`,
/// [RFC 6052](https://www.rfc-editor.org/rfc/rfc6052)), and 6to4
/// (`2002::/16`, [RFC 3056](https://www.rfc-editor.org/rfc/rfc3056)). Each of
/// the three is decoded to the `Ipv4Addr` it names and recursed into, the
/// same as `ipv4_mapped` already did, rather than blocked outright -- a
/// NAT64 gateway naming a public address must still be reachable, only the
/// address it actually names has to be checked, the same as any other one.
pub(crate) fn is_forbidden_address(ip: IpAddr, allow_loopback: bool) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            let loopback = o[0] == 127;
            if allow_loopback && loopback {
                return false;
            }
            loopback
                || o[0] == 0
                || o == [255, 255, 255, 255]
                || o[0] == 10
                || (o[0] == 172 && (16..=31).contains(&o[1]))
                || (o[0] == 192 && o[1] == 168)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 169 && o[1] == 254)
                || (o[0] == 100 && (64..=127).contains(&o[1]))
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || o[0] >= 224
        }
        IpAddr::V6(v6) => {
            let segments = v6.segments();
            let loopback = segments == [0, 0, 0, 0, 0, 0, 0, 1];
            if allow_loopback && loopback {
                return false;
            }
            if loopback || segments == [0; 8] {
                return true;
            }
            if let Some(mapped) = ipv4_mapped(&segments) {
                return is_forbidden_address(IpAddr::V4(mapped), allow_loopback);
            }
            if let Some(embedded) = ipv4_compatible(&segments) {
                return is_forbidden_address(IpAddr::V4(embedded), allow_loopback);
            }
            if let Some(embedded) = nat64_embedded(&segments) {
                return is_forbidden_address(IpAddr::V4(embedded), allow_loopback);
            }
            if let Some(embedded) = six_to_four_embedded(&segments) {
                return is_forbidden_address(IpAddr::V4(embedded), allow_loopback);
            }
            // `fe80::/10`, link-local, and `fc00::/7`, unique local -- the
            // IPv6 counterparts of `169.254.0.0/16` and the RFC 1918 ranges
            // above -- and the three that are easy to forget because nothing
            // ordinary lives there: `fec0::/10`, the deprecated site-local
            // range some stacks still route inside a site; `ff00::/8`,
            // multicast, which is never one server's address (the IPv4
            // `224.0.0.0/4` refusal above, said again); and `64:ff9b:1::/48`,
            // NAT64's *local-use* prefix (RFC 8215), which unlike the
            // well-known `64:ff9b::/96` is a site's own and carries no
            // promise that the low 32 bits are a public address, so it is
            // refused whole rather than decoded.
            let seg0 = segments[0];
            (seg0 & 0xffc0 == 0xfe80)
                || (seg0 & 0xfe00 == 0xfc00)
                || (seg0 & 0xffc0 == 0xfec0)
                || (seg0 & 0xff00 == 0xff00)
                || (seg0 == 0x0064 && segments[1] == 0xff9b && segments[2] == 0x0001)
        }
    }
}

/// `::ffff:a.b.c.d` unpacked to the `Ipv4Addr` it maps, without
/// `Ipv6Addr::to_ipv4_mapped` -- see [`is_forbidden_address`]'s docs on
/// avoiding methods this crate's minimum Rust version might not have yet.
fn ipv4_mapped(segments: &[u16; 8]) -> Option<std::net::Ipv4Addr> {
    if segments[0..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff {
        let a = (segments[6] >> 8) as u8;
        let b = (segments[6] & 0xff) as u8;
        let c = (segments[7] >> 8) as u8;
        let d = (segments[7] & 0xff) as u8;
        Some(std::net::Ipv4Addr::new(a, b, c, d))
    } else {
        None
    }
}

/// `::a.b.c.d`, the deprecated "IPv4-compatible IPv6 address": the top 96
/// bits are zero and the low 32 carry the address outright, with no `0xffff`
/// marker segment the way [`ipv4_mapped`]'s shape has one. `::1` (IPv6's own
/// loopback) and `::` (unspecified) both also have a zero top, but
/// [`is_forbidden_address`] checks and returns for both before this ever
/// runs, so this needs no special case for either.
fn ipv4_compatible(segments: &[u16; 8]) -> Option<std::net::Ipv4Addr> {
    if segments[0..6] == [0, 0, 0, 0, 0, 0] {
        let a = (segments[6] >> 8) as u8;
        let b = (segments[6] & 0xff) as u8;
        let c = (segments[7] >> 8) as u8;
        let d = (segments[7] & 0xff) as u8;
        Some(std::net::Ipv4Addr::new(a, b, c, d))
    } else {
        None
    }
}

/// `64:ff9b::/96`, NAT64's well-known prefix: the last 32 bits are the IPv4
/// address a translating gateway is standing in for. See
/// [`is_forbidden_address`]'s docs on why this is decoded and recursed into
/// rather than the whole prefix simply being refused.
fn nat64_embedded(segments: &[u16; 8]) -> Option<std::net::Ipv4Addr> {
    if segments[0] == 0x0064 && segments[1] == 0xff9b && segments[2..6] == [0, 0, 0, 0] {
        let a = (segments[6] >> 8) as u8;
        let b = (segments[6] & 0xff) as u8;
        let c = (segments[7] >> 8) as u8;
        let d = (segments[7] & 0xff) as u8;
        Some(std::net::Ipv4Addr::new(a, b, c, d))
    } else {
        None
    }
}

/// `2002::/16`, 6to4: the 32 bits right after the `2002` prefix are the IPv4
/// address being tunnelled. See [`is_forbidden_address`]'s docs on why this
/// is decoded and recursed into rather than the whole prefix simply being
/// refused.
fn six_to_four_embedded(segments: &[u16; 8]) -> Option<std::net::Ipv4Addr> {
    if segments[0] == 0x2002 {
        let a = (segments[1] >> 8) as u8;
        let b = (segments[1] & 0xff) as u8;
        let c = (segments[2] >> 8) as u8;
        let d = (segments[2] & 0xff) as u8;
        Some(std::net::Ipv4Addr::new(a, b, c, d))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server on this machine, answering anything with a redirect to
    /// `location`, or with a one-byte body when `location` is empty.
    async fn local_server(location: &'static str) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let reply = if location.is_empty() {
                    "HTTP/1.1 200 OK\r\ncontent-length: 1\r\n\r\nx".to_string()
                } else {
                    format!(
                        "HTTP/1.1 302 Found\r\nlocation: {location}\r\ncontent-length: 0\r\n\r\n"
                    )
                };
                let _ = socket.write_all(reply.as_bytes()).await;
            }
        });
        port
    }

    #[tokio::test]
    async fn a_name_that_resolves_to_this_machine_is_never_connected_to() {
        let port = local_server("").await;
        let client = public_client().unwrap();
        let err = client.get(format!("http://localhost:{port}/")).send().await;
        assert!(err.is_err(), "localhost must not resolve through the public client");
    }

    #[tokio::test]
    async fn the_unsubscribe_client_never_posts_over_plain_http() {
        // Answers 200 to anything, so only the client itself can refuse.
        let port = local_server("").await;
        let client = unsubscribe_client().unwrap();
        let sent = client.post(format!("http://127.0.0.1:{port}/")).body("x").send().await;
        assert!(sent.is_err(), "a one-click POST is https only");
    }

    #[tokio::test]
    async fn a_redirect_to_a_private_address_is_not_followed() {
        // The first hop is a literal loopback address the caller's own check
        // would have refused; here the point is the second hop, which only
        // the redirect policy sees.
        let port = local_server("http://10.0.0.1/secret").await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(public_redirect_policy(MAX_REDIRECTS, RedirectSchemes::HttpOrHttps))
            .build()
            .unwrap();
        let err = client.get(format!("http://127.0.0.1:{port}/")).send().await.unwrap_err();
        assert!(err.is_redirect(), "expected the redirect to be refused, got {err}");
    }

    #[test]
    fn an_error_message_never_carries_the_address() {
        // The bug this exists to prevent: a subscription token, which is a
        // bearer credential, ending up in `last_error` -- a field the
        // interface displays and the logs record.
        let leaky = "error sending request for url \
             (https://calendar.example.com/private/secrettoken/basic.ics): timed out";
        let cleaned = strip_url(leaky);
        assert!(!cleaned.contains("secrettoken"), "got {cleaned:?}");
        assert!(!cleaned.contains("calendar.example.com"), "got {cleaned:?}");
        assert!(cleaned.contains("timed out"), "the useful half must survive: {cleaned:?}");
    }

    #[test]
    fn a_search_query_is_redacted_the_same_way() {
        let leaky = "error sending request for url \
             (https://html.duckduckgo.com/html/?q=my%20divorce%20lawyer): timed out";
        assert!(!strip_url(leaky).contains("divorce"));
    }

    // ---- finding 9: SSRF filter gaps ---------------------------------------

    #[test]
    fn the_newly_added_ipv4_ranges_are_forbidden() {
        let forbidden = [
            "0.0.0.0",
            "0.1.2.3",
            "192.0.0.1",
            "198.18.0.1",
            "198.19.255.255",
            "224.0.0.1", // multicast
            "240.0.0.1", // reserved
            "255.255.255.255",
        ];
        for addr in forbidden {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(is_forbidden_address(ip, false), "{addr} should be forbidden");
        }
        // 198.18.0.0/15's neighbours must not be caught by an off-by-one.
        assert!(!is_forbidden_address("198.17.255.255".parse().unwrap(), false));
        assert!(!is_forbidden_address("198.20.0.0".parse().unwrap(), false));
    }

    #[test]
    fn an_ipv4_compatible_ipv6_loopback_is_forbidden() {
        // `::127.0.0.1` -- distinct from `::ffff:127.0.0.1` (`ipv4_mapped`'s
        // own shape) in that it carries no `0xffff` marker segment at all.
        let ip: IpAddr = "::127.0.0.1".parse().unwrap();
        assert!(is_forbidden_address(ip, false));
    }

    #[test]
    fn an_ipv4_compatible_ipv6_public_address_is_not_forbidden() {
        // The embedded address is decoded and checked on its own merits,
        // not blocked just for being an IPv4-compatible IPv6 address.
        let ip: IpAddr = "::93.184.216.34".parse().unwrap();
        assert!(!is_forbidden_address(ip, false));
    }

    #[test]
    fn a_nat64_embedded_private_address_is_forbidden() {
        // `64:ff9b::7f00:1` -- NAT64's well-known prefix wrapping
        // `127.0.0.1`.
        let ip: IpAddr = "64:ff9b::7f00:1".parse().unwrap();
        assert!(is_forbidden_address(ip, false));
    }

    #[test]
    fn a_nat64_embedded_public_address_is_not_forbidden() {
        // `93.184.216.34` == `5db8:d822`.
        let ip: IpAddr = "64:ff9b::5db8:d822".parse().unwrap();
        assert!(!is_forbidden_address(ip, false));
    }

    #[test]
    fn a_6to4_embedded_private_address_is_forbidden() {
        // `2002:0a00:0001::` embeds `10.0.0.1`.
        let ip: IpAddr = "2002:a00:1::".parse().unwrap();
        assert!(is_forbidden_address(ip, false));
    }

    #[test]
    fn ipv6_multicast_site_local_and_local_use_nat64_are_forbidden() {
        for addr in [
            "ff02::1",
            "ff00::",
            "ffff::1",
            "fec0::1",
            "feff::1",
            "64:ff9b:1::1",
            "64:ff9b:1:ffff::5db8:d822",
        ] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(is_forbidden_address(ip, false), "{addr} should be forbidden");
            assert!(is_forbidden_address(ip, true), "{addr} stays forbidden with loopback allowed");
        }
        // Neighbours of each range stay reachable: global unicast just below
        // multicast, and the well-known NAT64 prefix, which is decoded.
        for addr in ["fbff::1", "64:ff9b:2::1", "64:ff9a:1::1", "2606:4700::1111"] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(!is_forbidden_address(ip, false), "{addr} should be allowed");
        }
    }

    #[test]
    fn a_6to4_embedded_public_address_is_not_forbidden() {
        // `2002:5db8:d822::` embeds `93.184.216.34`.
        let ip: IpAddr = "2002:5db8:d822::".parse().unwrap();
        assert!(!is_forbidden_address(ip, false));
    }

    #[test]
    fn a_typed_mail_host_on_a_private_network_is_named_as_one() {
        for inward in [
            "127.0.0.1",
            "localhost",
            "10.1.2.3",
            "100.100.1.1",
            "fd7a:115c:a1e0::1",
            "nas",
            "box.local",
        ] {
            assert!(names_private_host(inward), "{inward}");
        }
        for outward in ["imap.gmail.com", "93.184.216.34", "mail.example.org"] {
            assert!(!names_private_host(outward), "{outward}");
        }
    }

    #[test]
    fn a_personal_install_may_name_its_own_network() {
        assert!(!jatayu_core::host::is_multi_user());
        assert!(refuse_private_host("192.168.1.5").is_ok());
        // Spellings a resolver reads as an address though no parser of the
        // canonical form does.
        for inward in ["127.1", "0177.0.0.1", "0x7f.1", "2130706433", "10.1", "0xc0a80001", "08.1"]
        {
            assert!(names_private_host(inward), "{inward}");
        }
        for outward in ["8.8.8.8", "134744072", "example.com", "1.example.com"] {
            assert!(!names_private_host(outward), "{outward}");
        }
    }
}
