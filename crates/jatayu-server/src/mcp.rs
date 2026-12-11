//! Letting somebody else's model reach this vault's tools, over HTTP.
//!
//! `jatayu-mcp` translates one JSON-RPC message into one [`jatayu_mcp::Outcome`]
//! and knows nothing about a vault. This module is the other half: a
//! [`Config`], a [`VaultHost`] that answers [`jatayu_mcp::Host`] by calling
//! [`Service::call`], and a `POST /mcp` route -- on its own listener, on its
//! own port, deliberately not folded into the `/v1` router in `routes.rs`.
//! That router is for another copy of this application; this one is for
//! somebody else's, and the two have different shapes of client, different
//! headers, and a different set of things worth checking before a request is
//! allowed to run.
//!
//! # Calls go through `Service::call`, not `tools::dispatch`
//!
//! `jatayu_service::domains::meta::run_tool` already filters against what
//! this vault can actually offer and already refuses a destructive tool
//! without confirmation. Reaching past it into `tools::dispatch` would skip
//! two things `docs/plans/mcp.md` calls out by name: the scope check on the
//! caller's [`Ctx`], and -- for mail specifically, see
//! `jatayu_service::domains::meta::mail_tool_change` -- the change-event
//! fan-out that lets a mail write an external agent makes appear in an open
//! window immediately. (That second one is `run_tool`'s own doing, not
//! `Service::call`'s: unlike every other row in `command::COMMANDS`,
//! `run_tool`'s actual effect depends on which tool it named, so it raises
//! its own `Change` rather than leaning on the table-driven mechanism
//! `Command::invoke` uses for a fixed row. A tool outside mail run this way
//! still raises nothing yet -- narrower than this doc used to claim.)
//! [`VaultHost`] is built precisely so that every call from this route is a
//! [`Service::call`] and nothing else.
//!
//! # What a retry is not
//!
//! The plan claimed a third thing -- idempotency -- and it is not true here,
//! so it is written down rather than left to be discovered. A [`Ctx`] built
//! from a bearer token carries no `request_id`, and
//! [`Service::call`](Service::call) only records a write when it has one. A
//! `tools/call` that creates a task and is retried therefore creates two.
//!
//! That is not an oversight to fix later; MCP gives us nothing to key on. A
//! JSON-RPC id is unique only within a connection, the modern era has no
//! connection to speak of -- every request is self-contained -- and the
//! specification's own retry mechanism requires the id to *change* between an
//! attempt and its retry. There is no stable key in the protocol, and
//! inventing one from the arguments would make two deliberate identical calls
//! into one. A model that wants to know whether its write landed should read
//! it back, which is what the catalogue's listing tools are for.
//!
//! # Destructive tools are absent, not refused
//!
//! `run_tool` answers a destructive call with `confirm_required` and a
//! message explaining how to get past it -- which is the right answer to a
//! script and the wrong one to a model, because a model reads that message
//! and simply calls again with the flag set. So [`VaultHost`] never takes
//! `confirmDestructive` from the wire. It sets it from `allow_destructive`,
//! which is this server's own configuration, and when that configuration
//! says no, the tool is filtered out of `tools/list` entirely rather than
//! listed and then refused. A gate whose refusal explains how to get past it
//! is not a gate.
//!
//! # Money, Screen time and Files need asking for by name
//!
//! A token is issued with [`Scope::All`] unless its owner narrows it, and
//! most were minted before Money existed. What somebody earns and spends is
//! not something a token minted for a coding agent should start reading one
//! release later, so the money tools are offered -- listed and callable --
//! only to a token whose scopes name `money` itself. `All` still covers
//! every other domain, as it always has, and still covers Money for the
//! owner's own window, CLI and paired copies of this application; it is
//! only somebody else's model, here, that has to be given it explicitly.
//! See [`Ctx::names`].
//!
//! Screen time is the second domain held to that, for the same reason
//! from the other direction: which apps and sites somebody spent each day
//! on is their browsing history, and a token minted for a coding agent
//! before Screen time existed must not wake up able to read it. The tools
//! are offered only to a token that names `screentime`.
//!
//! Files is the third: what is in somebody's files folder -- documents,
//! photographs of everyone they know -- is as private as anything in the
//! vault, and a token minted for a coding agent must not wake up able to
//! read it. Its tools are offered only to a token that names `files`, and
//! then only while the person has let the assistant look through their files
//! (Settings → Files): over MCP there is no conversation to have handed a
//! file in, so with that switch off the file tools are not listed at all.
//!
//! Health is the fourth, for Money's reason: what somebody's body measured,
//! the medicines they take and the diagnoses on their papers are not for a
//! token minted before Health existed to wake up able to read. Its tools are
//! offered only to a token that names `health`; the write-only
//! `healthIngest` scope the phone's push is issued opens none of them.
//! [`PRIVATE_DOMAINS`], which [`by_name`] reads, is the one list of such
//! domains, so a fifth is one line there.
//!
//! # What makes the assistant act on its own is not offered at all
//!
//! The scopes above say which *records* a token reaches. They say nothing
//! about the assistant itself, and it is the one thing in this vault that
//! reaches all of them: a routine is a prompt the assistant runs later as the
//! vault's owner with every tool, and `list_runs` gives back what it said. A
//! token with the Assistant scope that could write one -- or start a research
//! job, or `remember` something, or save a skill, or leave a note in the
//! assistant's own journal, or accept a proposal -- would have a way round
//! every rule in the section above, and a way to put words in the assistant's
//! mouth that it repeats to the person afterwards.
//!
//! So [`kept_for_the_app`] names them -- the list is
//! [`jatayu_core::agent::tools::NOT_OVER_MCP`], kept beside the tools so
//! that `tools::dispatch` can refuse the same ones for any other door -- and
//! they are absent from `tools/list` and refused by name in `tools/call`,
//! with an answer that says to set it up in the app. Reading what they made
//! is still allowed: `list_routines`, `list_memories`, `list_proposals`. What
//! a routine run, a job, a conversation or a proposal *said* is left out for
//! a token that has not named every domain the assistant could have quoted --
//! see `ToolContext::withheld`.
//!
//! # Outward tools over MCP
//!
//! `send_draft` -- the one tool in the catalogue with
//! [`Effect::Outward`](jatayu_core::agent::tools::Effect::Outward) -- is
//! not covered by `allow_destructive` at all, because it is not the same
//! risk. A destructive call is refused for *every* MCP client until this
//! server's own switch says otherwise; a send is refused for a given
//! *account* until that account's own `mcp_access.send` switch says so, in
//! Settings → Accounts, one at a time. [`VaultHost::tools`] already leaves
//! `send_draft` out of the list unless some account has turned that switch
//! on, and [`VaultHost::call`] is refused per account by the tool itself
//! (`agent::tools::mail`'s `require_permission`) regardless of what either
//! switch says here.
//!
//! What is genuinely different about MCP is that there is no confirmation
//! card to show. The chat assistant stops and asks a person in the window;
//! an MCP client has no such window, and a server that blocked every send
//! behind a question nobody could ever answer would simply have never
//! implemented the switch at all. So a send permitted by the account's own
//! `mcp_access.send` proceeds straight to
//! [`jatayu_core::vault::Vault::queue_draft_send`], which is not the same
//! as proceeding straight to the network: it still queues through the undo
//! window (`not_before`, a few seconds to half a minute out) every send
//! goes through, person or agent, and `send_draft`'s own result says as
//! much when the caller was MCP. The person who turned that switch on
//! turned it on knowing what it does; the undo window is what still stands
//! between that and a send with genuinely no way back -- and, since
//! `jatayu_service::domains::meta::mail_tool_change`, that window is one
//! an open client actually learns about the moment it opens: `run_tool`
//! raises the same `Draft`/`Updated` [`Change`](jatayu_service::Change) a
//! person's own `send_draft` command would, so a window watching this
//! draft redraws immediately rather than the person finding out only once
//! the send has already left.
//!
//! # A locked vault offers nothing
//!
//! [`VaultHost::tools`] answers `Ok(vec![])` -- not an error -- for a vault
//! that is locked or has never been opened. That is the accurate statement
//! of what this server can do right now, and `jatayu-mcp`'s baseline
//! instructions already tell a calling model as much, so the empty list does
//! not read as a broken connection.
//!
//! # Telling a stream the vault opened
//!
//! [`Server`] is an [`EventSink`]; its `lock_state` pushes onto a broadcast
//! channel every open stream is reading from. Nothing in this module wires
//! it into the application's own event fan-out -- that is
//! [`Running::sink`]'s job to make possible and phase 4's job to actually
//! do, the same way `jatayu_server::fanout` folds the TLS server's
//! broadcaster in today.
//!
//! # Several people on one server
//!
//! The server is backed by a [`Host`]. A personal one has the single runtime
//! it always had and every token reaches it, as before. On a server holding
//! several people each token belongs to a person -- the device row says whose
//! -- and the request is answered from that person's service and nobody
//! else's; a token with no person, or an administrator's, opens nothing here,
//! and a person switched off has no runtime to answer. Each person has their
//! own "the vault opened" notifier, so one signing in does not tell another's
//! streams to ask again; [`Server::sink_for`] is the part of their event
//! sink that sends it. There is no `mcp.json` for them: [`issue_token`]
//! writes the one personal token and only a personal install calls it.
//!
//! # Loopback by default, and `Origin` is checked
//!
//! [`Config::default`] listens on `127.0.0.1`, not `0.0.0.0`: sharing
//! defaults the other way because sharing is *for* other machines, and an
//! MCP server is for an agent on this desk. Either way, a present-but-invalid
//! `Origin` header is refused with `403` -- a plain HTTP server on a loopback
//! port is reachable by any web page the person has open, via DNS rebinding,
//! and this is the one control that stops it. There is no TLS here at all:
//! a pinned certificate is right for this application talking to itself and
//! wrong for an MCP client, which has no pinning story and will simply
//! refuse to connect to one.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use futures::stream::Stream;
use jatayu_core::agent::tools::{Domain, Effect, PRIVATE_DOMAINS};
use jatayu_mcp::{HostError, Outcome, ToolDef};
use jatayu_service::{CommandError, CommandResult, Ctx, EventSink, Scope, Service};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::auth::{Leniency, Registry, bearer};
use crate::host::{Host, UserRuntime};
use crate::sse::Broadcaster;
use jatayu_core::id::UserId;
use std::collections::HashMap;
use std::sync::Mutex;

/// The port an MCP listener binds by default.
///
/// One along from [`crate::DEFAULT_PORT`] and, like it, unassigned by IANA.
/// A different port from sharing's on purpose: the two listeners answer
/// different protocols to different audiences and can be on or off
/// independently, so they must never be able to collide.
pub const DEFAULT_MCP_PORT: u16 = 7398;

/// The file this configuration is written to, beside `server.json` in the
/// application's own configuration directory -- not the vault, for the same
/// reason `server.json` is not: `jatayu backup` copies the vault, and a
/// bearer token kept there would end up in every backup ever made.
pub const CONFIG_FILE: &str = "mcp.json";

/// How an MCP listener is set up, and what it remembers between runs.
///
/// # Why the token is plaintext, and why that is all right
///
/// Every other credential this application keeps is hashed -- [`Registry`]
/// stores only a `token_hash` for this device, exactly as it does for every
/// paired phone. This file is the one deliberate exception, and it is worth
/// justifying rather than assuming.
///
/// `jatayu mcp` (phase 3) has to send this exact token on every request it
/// forwards, and it has no keychain of its own to ask -- it is a pipe
/// between stdin/stdout and this route, spawned fresh by whatever client
/// launched it, with no session to remember anything in. The alternative to
/// a plaintext file is a person copying the token from wherever it was shown
/// once into a second place by hand, which is both a worse security property
/// -- it sits in shell history, a clipboard manager, a text editor's swap
/// file -- and worse for no compensating benefit, since a hash cannot be
/// turned back into the token that produced it and so buys nothing here that
/// plaintext does not already have to concede.
///
/// Two things mitigate it. [`Config::save`] writes this file `0600` on
/// unix -- created that way, not restricted after the token is already in
/// it -- so only this user's own processes can read it. And revoking
/// access is deleting the device from [`Registry`] -- which is the one list
/// "what can reach this vault" has ever had -- and that invalidates the
/// token regardless of what this file still says, because
/// [`Registry::authenticate`] is what a request is actually checked
/// against, never this file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// Where to listen. Loopback by default -- see the module doc's
    /// "Loopback by default, and `Origin` is checked".
    pub listen: SocketAddr,
    /// Whether the listener is started. Persisted, so a machine that had
    /// this on has it on again after a restart.
    pub enabled: bool,
    /// May a destructive tool be offered at all? Off by default; see the
    /// module doc's "Destructive tools are absent, not refused".
    pub allow_destructive: bool,
    /// The bearer token an MCP client authenticates with, in plaintext.
    /// See this struct's own doc for why that is the deliberate choice.
    pub token: Option<String>,
    /// The [`Registry`] device id this token was issued as, so the settings
    /// panel can show "issued" without holding the token itself and so
    /// revoking the right row is unambiguous.
    pub device_id: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([127, 0, 0, 1], DEFAULT_MCP_PORT)),
            enabled: false,
            allow_destructive: false,
            token: None,
            device_id: None,
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(CONFIG_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Write this file, readable by nobody but this user from the moment it
    /// exists -- see [`Config`]'s own doc for why it holds plaintext at all.
    /// A save that cannot be made private fails rather than landing anyway.
    pub fn save(&self, dir: &Path) -> CommandResult<()> {
        jatayu_core::fsutil::create_private_dir(dir)
            .map_err(|e| CommandError::new("io", e.to_string()))?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        let path = dir.join(CONFIG_FILE);
        jatayu_core::fsutil::write_atomic_private(
            &path,
            text.as_bytes(),
            &jatayu_core::fsutil::unique_tag(),
        )
        .map_err(|e| CommandError::new("io", e.to_string()))
    }
}

/// The name a token minted by [`issue_token`] is recorded under.
///
/// A generic name rather than a client's own: this function is called
/// before any client has connected to say what it is, unlike
/// [`Registry::pair`], where the device names itself as part of the
/// exchange. A panel built on top of this in phase 4 is free to ask the
/// person what to call it and pass that name straight to [`Registry::issue`]
/// instead of going through here.
const DEVICE_NAME: &str = "MCP client";

/// Mint a token for an MCP client, and remember it.
///
/// The minting half of the token a settings panel shows once, with a copy
/// button. Wraps [`Registry::issue`] -- so an MCP client becomes a row in
/// the same device list as a paired phone, not a second parallel notion of
/// who may reach this vault -- and then writes the token and device id into
/// `mcp.json` so `jatayu mcp` can authenticate without a person pasting it
/// into two places. See [`Config`]'s doc for what that costs and why it is
/// accepted.
pub fn issue_token(registry: &Registry, dir: &Path, scopes: Vec<Scope>) -> CommandResult<String> {
    // `mcp: true` -- the one call site in this application that mints a
    // device row `Registry::authenticate` must always answer for as MCP, no
    // matter what a request built with the resulting token later claims
    // about itself. See `auth::Device::mcp`'s own doc.
    let (token, device_id) = registry.issue(DEVICE_NAME, scopes, true)?;
    let mut config = Config::load(dir);
    config.token = Some(token.clone());
    config.device_id = Some(device_id);
    config.save(dir)?;
    Ok(token)
}

// ---- the host --------------------------------------------------------

/// One field of `list_tools`'s answer, as it comes back over the wire.
///
/// Not `jatayu_service::domains::meta::ToolInfo` itself -- that type
/// derives `Serialize` only, for the same reason every command's result
/// type does: it crosses the JSON boundary in one direction, out of the
/// service. Deserialising `Service::call`'s own `Value` back into a
/// matching shape here is cheaper than adding a derive to a crate this one
/// otherwise has no reason to change, and it costs nothing: this struct and
/// `ToolInfo` are kept in step by the same JSON both sides already agree on
/// the shape of.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireTool {
    name: String,
    title: String,
    description: String,
    effect: String,
    schema: Value,
}

fn host_error(e: CommandError) -> HostError {
    HostError { code: e.code, message: e.message }
}

/// [`jatayu_mcp::Host`] over a vault, for one caller.
///
/// Built fresh per request rather than once per server, because the
/// [`Ctx`] it carries is the calling device's own -- built by
/// [`Registry::authenticate`] from that request's bearer token -- and two
/// requests from two different tokens must never share one.
pub struct VaultHost {
    service: Arc<Service>,
    ctx: Ctx,
    allow_destructive: bool,
}

impl VaultHost {
    pub fn new(service: Arc<Service>, ctx: Ctx, allow_destructive: bool) -> Self {
        Self { service, ctx, allow_destructive }
    }
}

impl jatayu_mcp::Host for VaultHost {
    fn server_info(&self) -> jatayu_mcp::Implementation {
        jatayu_mcp::Implementation {
            name: "Jatayu".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
        }
    }

    /// Who the vault belongs to and what time zone its dates are in -- the two
    /// things an outside assistant gets wrong without being told: it calls the
    /// owner "the user", and it reads "tomorrow" in its own server's zone.
    /// Nothing while the vault is locked, when there is no vault to describe.
    fn instructions(&self) -> Option<String> {
        let vault = self.service.require().ok()?;
        let first = vault.profile().map(|p| p.first_name.trim().to_string()).unwrap_or_default();
        let zone = vault.person_tz();
        let mut said = String::new();
        if !first.is_empty() {
            said.push_str(&format!("The owner is {first}. "));
        }
        said.push_str(&format!(
            "Their time zone is {zone}: every date and time the tools take or give is in it."
        ));
        Some(said)
    }

    fn tools(&self) -> impl std::future::Future<Output = Result<Vec<ToolDef>, HostError>> + Send {
        let service = self.service.clone();
        let ctx = self.ctx.clone();
        let allow_destructive = self.allow_destructive;
        async move {
            // `list_tools` itself only asks that a vault be open, not that
            // it be unlocked -- most of its other callers are the window
            // about to draw the unlock screen, which needs that distinction.
            // This caller does not, so the check is made here rather than
            // leaning on a service command that answers a different
            // question. See the module doc's "A locked vault offers
            // nothing".
            let unlocked = service.get().is_some_and(|vault| vault.is_unlocked());
            if !unlocked {
                return Ok(Vec::new());
            }
            // Whether the person has let the assistant look through their
            // files at all. Read once per listing, from the vault, so
            // switching it off in Settings takes the file tools out of the
            // very next `tools/list`.
            let files_open = files_open(&service);

            // This caller's own identity, minted server-side from the
            // authenticated bearer token rather than taken from anything on
            // the wire -- see `mcp_caller` and `jatayu_service::domains::
            // meta::WireCaller`'s own doc. What lets `list_tools` answer
            // with exactly the mail tools this account's `mcp_access`
            // switches permit: `send_draft` absent unless some account has
            // turned MCP send on, per `docs/plans/mail.md`'s phase 5.
            let args = json!({ "caller": mcp_caller(&ctx) });
            let named_ctx = ctx.clone();
            let withheld = withheld_for(&ctx);
            let value = service.call(ctx, "list_tools", args).await.map_err(host_error)?;
            let tools: Vec<WireTool> = serde_json::from_value(value).map_err(|e| HostError {
                code: "internal".to_string(),
                message: format!("list_tools answered with something unexpected: {e}"),
            })?;

            let mut refused_for_any_call = Vec::new();
            for t in &tools {
                if judge(&service, &named_ctx, &t.name, &json!({})).await?.refused {
                    refused_for_any_call.push(t.name.clone());
                }
            }
            Ok(tools
                .into_iter()
                // Absent, not refused -- see the module doc. Filtered here
                // rather than trusted to `run_tool`'s own refusal, because
                // the whole point is that a destructive tool a model was
                // never told about is a tool it was never tempted to ask
                // for confirmation to get around. `outward` (`send_draft`)
                // is untouched by this switch: it is gated per account by
                // `mcp_access.send` instead, which `list_tools` has already
                // filtered on above -- see the module doc's "Outward tools
                // over MCP".
                .filter(|t| allow_destructive || t.effect != "destructive")
                // Money, Screen time and Files only for a token that names
                // them -- see the module doc's "Money, Screen time and Files
                // need asking for by name".
                .filter(|t| named_if_needed(&named_ctx, &t.name).is_ok())
                // And no file tools at all while the assistant may not look
                // through the files: there is no conversation here for a
                // file to have been handed in.
                .filter(|t| files_open || !is_file_tool(&t.name))
                // Nothing that makes the assistant act or remember on its
                // own -- see the module doc's "What makes the assistant act
                // on its own is not offered at all".
                .filter(|t| !kept_for_the_app(&t.name))
                // Nor a tool that keeps words for later whatever it is
                // given -- a rule, a memory, a routine: what a later turn
                // reads as the person's own, which an outside model must not
                // be able to write. The rest that keep only for some
                // arguments are refused at the call.
                .filter(|t| !jatayu_core::agent::tools::always_keeps(&t.name))
                // And one every call of which would be refused all the same --
                // `remember`, which keeps whenever somebody is there to have
                // said it, and over MCP somebody always is.
                .filter(|t| !refused_for_any_call.contains(&t.name))
                // Nor one whose answer draws on a domain this token does
                // not name -- a tracker that counts a Health metric, a
                // routine's report -- see `Tool::draws_from`.
                .filter(|t| {
                    jatayu_core::agent::tools::find(&t.name).is_none_or(|tool| {
                        jatayu_core::agent::tools::offered_despite(tool, &withheld)
                    })
                })
                .map(|t| ToolDef {
                    name: t.name,
                    title: t.title,
                    description: t.description,
                    input_schema: t.schema,
                    read_only: t.effect == "read",
                    destructive: t.effect == "destructive",
                })
                .collect())
        }
    }

    fn call(
        &self,
        name: &str,
        arguments: &Value,
    ) -> impl std::future::Future<Output = Result<Value, HostError>> + Send {
        let service = self.service.clone();
        let ctx = self.ctx.clone();
        let allow_destructive = self.allow_destructive;
        let name = name.to_string();
        let arguments = arguments.clone();
        async move {
            // Checked against the catalogue directly, not against this
            // caller's own `tools()` answer -- cheaper than a round trip
            // through `Service::call` just to ask a question this process
            // can answer from `jatayu_core::agent::tools` alone -- and
            // every filter `tools()` applies is applied here too, so a tool
            // left out of the list cannot be called by name instead.
            if let Err((what, scope)) = named_if_needed(&ctx, &name) {
                return Err(HostError {
                    code: "forbidden".to_string(),
                    message: format!(
                        "{name} reads or changes {what}, and this connection's token was not \
                         given the {} scope",
                        scope.as_str()
                    ),
                });
            }
            // Every filter `tools()` applies is applied here too, and this
            // is the one a model asks around most: a tool that is not in the
            // list is exactly the one it will try by name.
            if kept_for_the_app(&name) {
                return Err(HostError {
                    code: "forbidden".to_string(),
                    message: jatayu_core::agent::tools::not_over_mcp_message(&name),
                });
            }
            // The person's switch for letting the assistant look through
            // their files, read now as `tools()` reads it. No file was
            // handed in a conversation here, so a tool's own exception for
            // one does not apply: over MCP the switch is the whole answer.
            if is_file_tool(&name) && !files_open(&service) {
                return Err(HostError {
                    code: "forbidden".to_string(),
                    message: format!(
                        "{name} looks through the files, and the assistant is not allowed to \
                         (Settings \u{2192} Files)"
                    ),
                });
            }
            // Judged on this call, not the tool: a tool that is a write
            // until its arguments say otherwise (`create_event` with guests
            // sends invitations, a delete that loses more than it recovers)
            // is another effect then, and so are the words a call keeps for
            // later. See `tools::effect_for`.
            let judged = judge(&service, &ctx, &name, &arguments).await?;
            if judged.refused {
                return Err(HostError {
                    code: "forbidden".to_string(),
                    message: jatayu_core::agent::tools::not_over_mcp_message(&name),
                });
            }
            let withheld = withheld_for(&ctx);
            if jatayu_core::agent::tools::find(&name)
                .is_some_and(|tool| !jatayu_core::agent::tools::offered_despite(tool, &withheld))
            {
                return Err(HostError {
                    code: "forbidden".to_string(),
                    message: format!(
                        "{name} could hand over records this connection's token was not given \
                         the scope to read"
                    ),
                });
            }
            let static_effect = jatayu_core::agent::tools::find(&name).map(|t| t.effect);
            let effect = judged.effect.or(static_effect);
            if !allow_destructive && effect == Some(Effect::Destructive) {
                return Err(HostError {
                    code: "unsupported".to_string(),
                    message: format!(
                        "{name} deletes something, and this server's destructive-tools \
                         switch is off"
                    ),
                });
            }

            // `Effect::Outward` (`send_draft`) is answered `true`
            // unconditionally rather than gated on `allow_destructive`,
            // which is a different switch about a different risk -- see the
            // module doc's "Outward tools over MCP". MCP has no
            // confirmation UI of its own to ask in, so the real gate is the
            // per-account `mcp_access.send` switch `send_draft` checks for
            // itself before this ever matters; what setting this to `true`
            // does is let a *permitted* send reach that check at all,
            // rather than being refused two layers too early by a generic
            // "nobody confirmed this" rule meant for a caller that could be
            // asked. The call's own effect, not the tool's: a calendar call
            // that reaches guests (`create_event` with attendees, a delete
            // that cancels on them) is outward too, and is gated the same way
            // -- by the account's `mcp_access.send`, which the calendar tools
            // check for an MCP caller before anything is sent.
            let outward = effect == Some(Effect::Outward);
            let args = json!({
                "name": name,
                "arguments": arguments,
                // Never the caller's: see the module doc's "Destructive
                // tools are absent, not refused". This is the server's own
                // configuration, or a fact about the tool's own effect, not
                // a field `tools/call` accepted from the wire.
                "confirmDestructive": (allow_destructive && effect == Some(Effect::Destructive))
                    || outward,
                "caller": mcp_caller(&ctx),
            });
            service.call(ctx, "run_tool", args).await.map_err(host_error)
        }
    }
}

/// The domains whose tools a token reaches only by naming their scope, not
/// through [`Scope::All`]: what each is called in a refusal, and the scope
/// it has to name. See the module doc's "Money, Screen time and Files need
/// asking for by name".
///
/// Which domains those are is [`PRIVATE_DOMAINS`], the one list -- Money,
/// Screen time, Files and Health, the last somebody's body, medicines and
/// diagnoses -- that a job's turn and a tool's withheld text read as well, so
/// a fifth is added there once. The scope is the one the command table gates
/// that domain's tools behind, and the name the one a person would call it.
fn by_name(domain: Domain) -> Option<(&'static str, Scope)> {
    PRIVATE_DOMAINS
        .contains(&domain)
        .then(|| (domain.label(), jatayu_service::domains::meta::scope_of(domain)))
}

/// Is `tool` one an MCP client may neither be offered nor run, because it
/// makes the assistant act or remember on its own? See the module doc's "What
/// makes the assistant act on its own is not offered at all", and
/// [`jatayu_core::agent::tools::NOT_OVER_MCP`] for the list and the
/// reasons.
fn kept_for_the_app(tool: &str) -> bool {
    jatayu_core::agent::tools::is_not_over_mcp(tool)
}

/// Whether the person has let the assistant look through their files: the
/// one switch both `tools()` and `call` read. A vault that cannot say (no
/// catalog, locked) is closed.
fn files_open(service: &Service) -> bool {
    service
        .get()
        .and_then(|vault| vault.files_settings().ok())
        .is_some_and(|settings| settings.assistant_access)
}

/// Is `tool` one of the file tools?
fn is_file_tool(tool: &str) -> bool {
    jatayu_core::agent::tools::find(tool).is_some_and(|t| t.domain == Domain::Files)
}

/// May this caller see or run `tool`? Every tool outside [`by_name`]'s
/// domains, yes; one inside them only when the token names that domain's
/// scope itself. Refused with what the domain is called and the scope it
/// would have needed, for the message.
fn named_if_needed(ctx: &Ctx, tool: &str) -> Result<(), (&'static str, Scope)> {
    match jatayu_core::agent::tools::find(tool).and_then(|t| by_name(t.domain)) {
        Some((what, scope)) if !ctx.names(scope) => Err((what, scope)),
        _ => Ok(()),
    }
}

/// The domains this token may not have read through another domain's tool:
/// every domain it does not hold, and every private domain it does not name
/// -- an MCP token is minted as `All` unless its owner narrows it, and most
/// were minted before those domains existed. The list `jatayu_service::domains::meta` builds for the tools
/// themselves, built the same way here so what is offered and what is
/// answered agree.
fn withheld_for(ctx: &Ctx) -> Vec<Domain> {
    Domain::ALL
        .iter()
        .copied()
        .filter(|domain| {
            let scope = jatayu_service::domains::meta::scope_of(*domain);
            // A private domain must be named; any other, merely held -- a
            // token for the Files app holds Files and not Mail, and a mail
            // attachment among the files is Mail's.
            !ctx.holds(scope) || (PRIVATE_DOMAINS.contains(domain) && !ctx.names(scope))
        })
        .collect()
}

/// What the catalogue says of one call: whether an MCP client is refused it,
/// and the effect it has with these arguments (`None` when `name` is not a
/// tool, or the vault cannot say).
struct Judged {
    refused: bool,
    effect: Option<Effect>,
}

/// [`Judged`], from the vault itself: both answers read the records the call
/// names, so they are made where a tool is run, not guessed from its name.
async fn judge(
    service: &Arc<Service>,
    ctx: &Ctx,
    name: &str,
    arguments: &Value,
) -> Result<Judged, HostError> {
    let Some(vault) = service.get() else {
        return Ok(Judged { refused: false, effect: None });
    };
    let (name, arguments) = (name.to_string(), arguments.clone());
    let tz = service.zone_name();
    let withheld = withheld_for(ctx);
    let client = ctx.caller.origin().unwrap_or("mcp").to_string();
    jatayu_service::blocking(move || {
        use jatayu_core::agent::tools::{self, Caller as ToolCaller, ToolContext};
        let today = jatayu_core::zone::local_date_in(jiff::Timestamp::now(), &tz);
        let tctx = ToolContext::new(&vault, today, &tz)
            .with_withheld(&withheld)
            .with_caller(ToolCaller::Mcp { client });
        Ok(Judged {
            refused: tools::refused_over_mcp(&tctx, &name, &arguments),
            effect: tools::effect_for(&tctx, &name, &arguments),
        })
    })
    .await
    .map_err(host_error)
}

/// The `caller` field `jatayu_service::domains::meta::WireCaller`
/// deserialises -- minted here, server-side, from the [`Ctx`] this
/// [`VaultHost`] was built with, which is itself built by
/// [`crate::auth::Registry::authenticate`] from the request's own bearer
/// token. Never anything an MCP client's JSON-RPC message could set: the
/// protocol carries no such field for this to proxy.
fn mcp_caller(ctx: &Ctx) -> Value {
    json!({ "type": "mcp", "client": ctx.caller.origin().unwrap_or("mcp") })
}

// ---- the server and the route -----------------------------------------

/// Shared state behind `/mcp`: whose services a token may reach, and the
/// switch every [`VaultHost`] built from a request is handed.
pub struct Server {
    host: Arc<Host>,
    allow_destructive: bool,
    /// One notifier per person, made when first asked for. Each fires once per
    /// unlock of that person's vault. See the module doc's "Telling a stream
    /// the vault opened".
    unlocked: Mutex<HashMap<UserId, broadcast::Sender<()>>>,
}

impl Server {
    pub fn new(
        service: Arc<Service>,
        registry: Arc<Registry>,
        allow_destructive: bool,
    ) -> Arc<Self> {
        // This listener's own host: the one person, and a broadcaster nobody
        // reads (MCP has no events of that kind), so nothing the other
        // listeners do changes who holds what.
        let host = Host::personal(service, registry, Arc::new(Broadcaster::new()), String::new());
        Self::for_host(host, allow_destructive)
    }

    /// The server over a [`Host`]: a personal one's single runtime, or each
    /// person's on a server holding several.
    pub fn for_host(host: Arc<Host>, allow_destructive: bool) -> Arc<Self> {
        Arc::new(Self { host, allow_destructive, unlocked: Mutex::new(HashMap::new()) })
    }

    /// `user`'s notifier, made if nobody has asked for it yet.
    fn notifier(&self, user: &UserId) -> broadcast::Sender<()> {
        self.unlocked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(*user)
            .or_insert_with(|| {
                // A small backlog: this only ever carries unlock
                // notifications, and a stream that missed several still only
                // needs to know "at least one happened" to ask `tools/list`
                // again.
                broadcast::channel(8).0
            })
            .clone()
    }

    /// The part of `user`'s event sink that tells their open streams that
    /// their vault unlocked. For a server holding several people, where each
    /// person's runtime has a sink of its own; a personal server's is the
    /// [`EventSink`] this `Server` is.
    pub fn sink_for(&self, user: &UserId) -> Arc<dyn EventSink> {
        Arc::new(Unlocked(self.notifier(user)))
    }
}

/// Tells one person's streams that their vault opened.
struct Unlocked(broadcast::Sender<()>);

impl EventSink for Unlocked {
    fn lock_state(&self, locked: bool) {
        if !locked {
            // No listener is not an error: it is the ordinary state of a
            // server nobody has opened a stream against yet.
            let _ = self.0.send(());
        }
    }
}

impl EventSink for Server {
    /// A personal server's one person. On a server holding several people
    /// nobody is meant: each has their own [`Server::sink_for`].
    fn lock_state(&self, locked: bool) {
        if self.host.is_multi() {
            return;
        }
        if !locked && let Some(rt) = self.host.sole() {
            let _ = self.notifier(&rt.id).send(());
        }
    }
}

fn router(server: Arc<Server>) -> Router {
    Router::new().route("/mcp", post(post_mcp).get(get_mcp).delete(delete_mcp)).with_state(server)
}

/// Whether `message` is attempting the modern, `_meta`-driven era, by the
/// same rule `jatayu_mcp::handle` uses to make the same decision
/// internally: any `_meta` key under `io.modelcontextprotocol/`.
///
/// Duplicated rather than imported, because that predicate is
/// `pub(crate)` inside `jatayu-mcp` and this is its only caller outside
/// that crate. It has to agree exactly with the protocol crate's own
/// answer -- header mirroring is only required for the era `handle` itself
/// treats as modern -- so it is written against the same two facts
/// (`params._meta`, the key prefix) rather than approximated from a
/// narrower signal such as "does `_meta.protocolVersion` happen to be set".
fn is_modern_request(message: &Value) -> bool {
    message
        .get("params")
        .and_then(|p| p.get("_meta"))
        .and_then(Value::as_object)
        .is_some_and(|meta| meta.keys().any(|k| k.starts_with("io.modelcontextprotocol/")))
}

/// Check the three headers the modern Streamable HTTP binding mirrors from
/// the body, and answer the mismatch `jatayu-mcp` already knows how to
/// spell if one disagrees.
///
/// Legacy requests carry none of this -- there is no per-request `_meta`
/// for a header to mirror -- so this is a no-op for anything
/// [`is_modern_request`] does not recognise as an attempt at `2026-07-28`.
fn check_header_mirroring(headers: &HeaderMap, message: &Value) -> Option<Response> {
    if !is_modern_request(message) {
        return None;
    }
    let expected = jatayu_mcp::expected_headers(message);
    let id = message.get("id").cloned().unwrap_or(Value::Null);

    let checks: [(&str, Option<&String>); 3] = [
        ("mcp-protocol-version", expected.protocol_version.as_ref()),
        ("mcp-method", expected.method.as_ref()),
        ("mcp-name", expected.name.as_ref()),
    ];

    for (header_name, want) in checks {
        let Some(want) = want else { continue };
        let got = headers
            .get(header_name)
            .and_then(|v| v.to_str().ok())
            .map(jatayu_mcp::decode_header_value);
        if got.as_deref() != Some(want.as_str()) {
            let detail = match got {
                Some(got) => format!("{header_name}: expected {want:?}, got {got:?}"),
                None => format!("{header_name} is required and was not sent"),
            };
            return Some(expect_reply(jatayu_mcp::header_mismatch(&id, &detail)));
        }
    }
    None
}

/// Turn an [`Outcome`] this module built itself -- as opposed to one
/// `jatayu_mcp::handle` returned -- into a response.
///
/// Every constructor in `jatayu_mcp::errors` this binding calls directly
/// answers with `Outcome::Reply`; there is no header check that could
/// plausibly open a stream. Spelled out as a match anyway, with the other
/// arms panicking, so a change to what these constructors can return is a
/// compile error here rather than a silently wrong response on the wire.
fn expect_reply(outcome: Outcome) -> Response {
    match outcome {
        Outcome::Reply { status, body } => reply_response(status, body),
        Outcome::Accepted | Outcome::Listen { .. } => {
            unreachable!("this binding only ever calls constructors that reply")
        }
    }
}

fn reply_response(status: u16, body: Value) -> Response {
    let status = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(body)).into_response()
}

fn parse_error() -> Response {
    let body = json!({
        "jsonrpc": "2.0",
        "id": Value::Null,
        "error": { "code": -32700, "message": "Parse error" },
    });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

/// Whether `origin` is one this loopback listener should trust.
///
/// Exactly the three spellings a browser gives a page served from this
/// machine -- `http://localhost`, `http://127.0.0.1`, `http://[::1]` --
/// each with or without a port, and nothing else. Not `https`: this
/// listener never terminates TLS (see the module doc), so an `Origin`
/// claiming it is not a browser tab talking to this server.
fn origin_is_local(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else { return false };
    let host = match rest.strip_prefix('[') {
        Some(after_bracket) => match after_bracket.split_once(']') {
            Some((addr, _)) => format!("[{addr}]"),
            None => return false,
        },
        None => rest.split(['/', ':']).next().unwrap_or(rest).to_string(),
    };
    matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

/// Refuse a request whose `Origin` is present and not local.
///
/// The exact condition matters: an *absent* `Origin` is not refused by
/// this rule. A native client -- `jatayu mcp`, `claude mcp add
/// --transport http` -- sends no `Origin` at all, and refusing it for
/// omitting a header only a browser ever sends would lock out every client
/// that is not a browser.
fn reject_bad_origin(headers: &HeaderMap) -> Option<Response> {
    match headers.get(header::ORIGIN) {
        None => None,
        Some(value) => match value.to_str() {
            Ok(origin) if origin_is_local(origin) => None,
            _ => Some(StatusCode::FORBIDDEN.into_response()),
        },
    }
}

/// Turn a bearer token into a [`Ctx`], or answer `401`.
///
/// Answers with a bare [`StatusCode`] rather than a built [`Response`]: the
/// only failure this ever reports is "unauthorized", so there is nothing a
/// response body would add, and `Result<_, Response>` would make this
/// function's error the size of a whole HTTP response for a caller that
/// only ever throws it straight into `into_response`.
async fn authenticate(
    server: &Server,
    headers: &HeaderMap,
) -> Result<(Ctx, Arc<UserRuntime>), StatusCode> {
    let token = bearer(headers, Leniency::Exact);
    let Some(token) = token else { return Err(StatusCode::UNAUTHORIZED) };
    let host = &server.host;
    if !host.is_multi() {
        // A personal server: whatever the registry knows, and the one runtime.
        let ctx = host.registry().authenticate(token).map_err(|_| StatusCode::UNAUTHORIZED)?;
        let rt = host.sole().ok_or(StatusCode::UNAUTHORIZED)?;
        return Ok((ctx, rt));
    }
    who_is(host, token).await
}

/// A token on a server holding several people: whose it is, and their
/// runtime. Fails closed -- a row with no person, an administrator's token
/// (for the admin routes only), and a person with no runtime (switched off,
/// or removed) are all the same `401` as a token nobody knows.
async fn who_is(host: &Host, token: &str) -> Result<(Ctx, Arc<UserRuntime>), StatusCode> {
    let known = host.registry().authenticate_user(token).map_err(|_| StatusCode::UNAUTHORIZED)?;
    let user = known.user.filter(|_| !known.admin).ok_or(StatusCode::UNAUTHORIZED)?;
    // Opened if nobody has yet, so a valid token after a restart reaches the
    // locked vault instead of reading as unknown; a person switched off or
    // removed is the `401` all the same. Anything else -- their data being
    // restored, the server stopping, a vault that would not open -- is for
    // now, and a `401` would have the client throw a good token away.
    let rt = host.runtime_for(&user).await.map_err(|e| {
        if e.code == "unauthorized" {
            StatusCode::UNAUTHORIZED
        } else {
            StatusCode::SERVICE_UNAVAILABLE
        }
    })?;
    // Said again here, whatever the registry stamped: the call is for this
    // person's service and no other's.
    let mut ctx = known.ctx;
    ctx.user = Some(user);
    Ok((ctx, rt))
}

/// How often to send a comment down an idle stream, so a proxy or a phone
/// radio between here and the client does not decide the connection is
/// dead. Same value `sse.rs` uses for the same reason.
const KEEPALIVE: Duration = Duration::from_secs(15);

/// The subscription id the legacy standalone `GET` stream's notifications
/// carry.
///
/// Legacy has no `subscriptions/listen` request to correlate a subscription
/// id back to -- there is no per-request `_meta` in that era at all -- so
/// this is a fixed placeholder rather than one minted per connection. A
/// legacy client has nothing to compare it against and will not look.
const LEGACY_SUBSCRIPTION: &str = "legacy";

fn sse_json(value: &Value) -> Event {
    Event::default().data(value.to_string())
}

/// Build the notification stream both eras open: `subscriptions/listen`'s
/// response (modern, `ack` carries the acknowledgement) and the legacy
/// standalone `GET` (no acknowledgement, since legacy has no handshake for
/// one to answer). One `notifications/tools/list_changed` per vault
/// unlock, for as long as the client keeps the connection open.
fn listen_stream(
    server: &Server,
    user: &UserId,
    subscription_id: String,
    ack: Option<Value>,
) -> Sse<impl Stream<Item = Result<Event, std::convert::Infallible>> + use<>> {
    let rx = server.notifier(user).subscribe();
    let stream = futures::stream::unfold((ack, rx), move |(pending, mut rx)| {
        let subscription_id = subscription_id.clone();
        async move {
            if let Some(ack) = pending {
                return Some((Ok(sse_json(&ack)), (None, rx)));
            }
            loop {
                match rx.recv().await {
                    Ok(()) => {
                        let body = jatayu_mcp::tools_list_changed(&subscription_id);
                        return Some((Ok(sse_json(&body)), (None, rx)));
                    }
                    // A stream that fell behind on unlock notifications has
                    // lost nothing worth resending: the only useful content
                    // is "the list changed, ask again", and that is still
                    // true after a lag exactly as it was before one.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(KEEPALIVE))
}

/// Tell a proxy in front of this stream not to buffer it. Meaningless on a
/// loopback connection with nothing between the two ends, and harmless
/// everywhere else -- cheap enough to send unconditionally rather than
/// worth a flag for whether one might be there.
fn without_buffering(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(HeaderName::from_static("x-accel-buffering"), HeaderValue::from_static("no"));
    response
}

async fn post_mcp(State(server): State<Arc<Server>>, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(response) = reject_bad_origin(&headers) {
        return response;
    }
    let (ctx, rt) = match authenticate(&server, &headers).await {
        Ok(authed) => authed,
        Err(status) => return status.into_response(),
    };
    let message: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => return parse_error(),
    };
    if let Some(response) = check_header_mirroring(&headers, &message) {
        return response;
    }

    let host = VaultHost::new(rt.service.clone(), ctx, server.allow_destructive);
    match jatayu_mcp::handle(&host, &message).await {
        Outcome::Reply { status, body } => reply_response(status, body),
        Outcome::Accepted => StatusCode::ACCEPTED.into_response(),
        Outcome::Listen { subscription_id, ack } => without_buffering(
            listen_stream(&server, &rt.id, subscription_id, Some(ack)).into_response(),
        ),
    }
}

/// The legacy standalone stream: `notifications/tools/list_changed` for a
/// client with no `subscriptions/listen` to open one from. A modern-only
/// client never sends this -- see `delete_mcp` and the crate doc.
async fn get_mcp(State(server): State<Arc<Server>>, headers: HeaderMap) -> Response {
    if let Some(response) = reject_bad_origin(&headers) {
        return response;
    }
    let rt = match authenticate(&server, &headers).await {
        Ok((_, rt)) => rt,
        Err(status) => return status.into_response(),
    };
    without_buffering(
        listen_stream(&server, &rt.id, LEGACY_SUBSCRIPTION.to_string(), None).into_response(),
    )
}

/// `2026-07-28` removed protocol-level sessions and the `Mcp-Session-Id`
/// that would have needed terminating, so there is nothing for `DELETE` to
/// do here at all -- not even for a legacy client, which never had one to
/// begin with in this server's telling of it (see `handle_legacy`'s
/// `Mcp-Session-Id` handling, or rather the absence of it, in
/// `jatayu-mcp`). The specification calls for `405` on a method this
/// endpoint does not implement, so that is the whole of this handler.
async fn delete_mcp() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

// ---- lifecycle ----------------------------------------------------------

/// A running MCP listener, and the handle that stops it.
///
/// [`crate::Running`] generic, instantiated with an `Arc<dyn EventSink>`
/// rather than a name of its own: this listener and the sharing one
/// (`jatayu_server::start`) used to keep two copies of the same
/// `address`/`shutdown`/`stopped` and the same `stop`/`stop_and_wait`/`Drop`,
/// and the copies had already drifted once -- the TLS branch of one forgot
/// to signal `stopped` on its way out, and the fix landed only there until
/// this module stopped keeping its own copy to fix. The field is still
/// called `server` rather than `sink`, matching `crate::Running`'s own
/// field: what a caller here gets back is this listener's [`Server`], seen
/// through the one trait it implements that a caller of *this* function
/// actually needs.
pub type Running = crate::Running<Arc<dyn EventSink>>;

/// Start answering `POST/GET/DELETE /mcp` on `config.listen`.
///
/// Must be spawned on the runtime the rest of the application uses, exactly
/// as `jatayu_server::start` must -- see that function's doc for why a
/// second runtime here would be a second, uncoordinated set of threads
/// touching the same vault.
pub async fn start(
    service: Arc<Service>,
    registry: Arc<Registry>,
    config: &Config,
) -> CommandResult<Running> {
    let server = Server::new(service, registry, config.allow_destructive);
    serve(server, config).await.map(|(running, _)| running)
}

/// [`start`] over a [`Host`]: a personal server's single runtime, or every
/// person's on a server holding several, each token reaching its own
/// person's service.
pub async fn start_host(host: Arc<Host>, config: &Config) -> CommandResult<Running> {
    start_host_with_server(host, config).await.map(|(running, _)| running)
}

/// [`start_host`], also answering the [`Server`], whose [`Server::sink_for`]
/// each person's event sink needs on a server holding several people.
pub async fn start_host_with_server(
    host: Arc<Host>,
    config: &Config,
) -> CommandResult<(Running, Arc<Server>)> {
    serve(Server::for_host(host, config.allow_destructive), config).await
}

async fn serve(server: Arc<Server>, config: &Config) -> CommandResult<(Running, Arc<Server>)> {
    let listener = tokio::net::TcpListener::bind(config.listen).await.map_err(|e| {
        CommandError::new("io", format!("could not listen on {}: {e}", config.listen))
    })?;
    let router = router(server.clone());

    // Always plain: an MCP client has no pinning story of its own and would
    // simply refuse to connect to a self-signed certificate -- see the
    // module doc's "Loopback by default, and `Origin` is checked".
    let running =
        crate::spawn_server(listener, router, None, server.clone() as Arc<dyn EventSink>)?;
    tracing::info!(address = %running.address, "serving MCP");
    Ok((running, server))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::tools::catalog;
    use jatayu_service::Caller;

    fn token(scopes: Vec<Scope>) -> Ctx {
        Ctx {
            caller: Caller::Device("mcp:test".into()),
            scopes,
            proved_at: None,
            request_id: None,
            window: None,
            user: None,
        }
    }

    fn a_tool_of(domain: Domain) -> &'static str {
        catalog()
            .iter()
            .find(|t| t.domain == domain)
            .unwrap_or_else(|| panic!("no {domain:?} tool to test with"))
            .name
    }

    /// Whatever starts the assistant's own work, or changes what it keeps and
    /// is told, is neither listed nor callable over MCP -- a token that holds
    /// the Assistant scope included. See the module doc's "What makes the
    /// assistant act on its own is not offered at all".
    #[test]
    fn nothing_that_makes_the_assistant_act_on_its_own_is_offered_to_a_client() {
        for name in [
            "create_routine",
            "update_routine",
            "run_routine",
            "start_research",
            "remember",
            "confirm_memory",
            "update_profile",
            "create_skill",
            "update_skill",
            "delete_skill",
            "write_own_journal",
            "write_memory_topic",
            "drive_goal",
            "write_goal_plan",
            "accept_proposal",
        ] {
            assert!(kept_for_the_app(name), "{name} must not be reachable over MCP");
            let refusal = jatayu_core::agent::tools::not_over_mcp_message(name);
            assert!(refusal.contains(name) && refusal.contains("in the app"), "{refusal}");
        }
        // What an MCP client is for stays: reading what the assistant made,
        // and its own tasks, notes and entries for the person.
        for name in [
            "list_routines",
            "list_runs",
            "list_memories",
            "list_proposals",
            "job_status",
            "create_task",
            "create_note",
            "create_entry",
        ] {
            assert!(!kept_for_the_app(name), "{name} is an ordinary tool");
        }
    }

    /// `All` reaches every domain but the three that have to be named, and
    /// naming one of them reaches that one and not the others. See the
    /// module doc's "Money, Screen time and Files need asking for by name".
    #[test]
    fn money_screen_time_and_files_are_reached_only_by_naming_them() {
        let money = a_tool_of(Domain::Money);
        let screen = a_tool_of(Domain::ScreenTime);
        let files = a_tool_of(Domain::Files);
        let journal = a_tool_of(Domain::Journals);

        let everything = token(vec![Scope::All]);
        assert!(named_if_needed(&everything, journal).is_ok());
        assert_eq!(named_if_needed(&everything, money), Err(("Money", Scope::Money)));
        assert_eq!(named_if_needed(&everything, screen), Err(("Screen time", Scope::ScreenTime)));
        assert_eq!(named_if_needed(&everything, files), Err(("Files", Scope::Files)));

        let screen_only = token(vec![Scope::ScreenTime]);
        assert!(named_if_needed(&screen_only, screen).is_ok());
        assert!(named_if_needed(&screen_only, money).is_err());
        assert!(named_if_needed(&screen_only, files).is_err());

        let files_only = token(vec![Scope::Files]);
        assert!(named_if_needed(&files_only, files).is_ok());
        assert!(named_if_needed(&files_only, money).is_err());
        assert!(named_if_needed(&files_only, screen).is_err());

        let all_three = token(vec![Scope::All, Scope::Money, Scope::ScreenTime, Scope::Files]);
        assert!(
            named_if_needed(&all_three, money).is_ok()
                && named_if_needed(&all_three, screen).is_ok()
                && named_if_needed(&all_three, files).is_ok()
        );

        // A name the catalogue does not know is nobody's to gate here.
        assert!(named_if_needed(&everything, "no_such_tool").is_ok());
    }
}
