//! The helpers a connected service runs -- the coding agents on a Paseo
//! daemon -- in the generic terms the notices router uses.
//!
//! See `docs/plans/notices.md`, "Services with helpers". What is
//! service-specific is the [`HelperSpec`] (`jatayu_core::connection`): which
//! tool lists the helpers, which reads what one did, which passes words on,
//! which answers a pending request. This module interprets it through
//! [`super::Hub::call`]: listing helpers with spoken names, telling one the
//! person's words, answering its question or permission request, starting
//! one again after a crash, and the context card that tells Jatayu what a
//! project is.
//!
//! The spec names the tools; the arguments and answers are read the way
//! Paseo 0.18 shapes them (`agentId`, `structuredContent.agents`, ...), which
//! is the only service there is. A second service whose shapes differ would
//! add those shapes to its spec.
//!
//! # Rules it keeps
//!
//! - **Every call goes through the hub**, so a connection switched off is
//!   refused there, and a tool the person set `Off` in Settings is refused
//!   here before anything is sent. The spec's reads are called directly,
//!   never through the assistant's `judge`: Paseo marks no tool as read-only,
//!   and these are only ever the reads the spec names.
//! - **A write is sent once.** Passing words on, answering a request and
//!   starting a helper again are each one call, never retried: a call that
//!   timed out may have landed, and twice is worse than once.
//! - **What a service returns is a stranger's writing.** It becomes a line
//!   for the person, or data for a model in a fence -- never an instruction.
//!
//! The follow loop that watches them is `crate::jobs::follow`.

use std::collections::BTreeMap;
use std::sync::Arc;

use jatayu_connect::ToolResult;
use jatayu_core::connection::{Connection, HelperSpec, ToolPolicy};
use jatayu_core::notice::{HelperAsk, Notice, NoticeAnswer, Reply, clip, normalize_words};
use jatayu_core::{Job, JobId, JobQuery, NoteQuery, Vault};
use jiff::Timestamp;
use serde_json::{Map, Value, json};

use crate::service::Service;

/// The tag a note carries to be a project's context card: what the project
/// is, who it is for, its goals, its words, its rules, what "checked" means
/// there. See [`context_card`].
pub const CONTEXT_TAG: &str = "context";

/// How many helpers one look asks a service for. Paseo sorts the ones that
/// need attention first, then the running ones, so a small page holds what
/// matters.
pub const LIST_LIMIT: u32 = 25;

/// How many are asked for when a helper the person named is not on that
/// first page: Paseo's most, so an older idle one is still found by name.
pub const WIDE_LIMIT: u32 = 200;

/// The most helpers named back in "there are: ..." when a name fits none.
const NAMES_LISTED: usize = 12;

/// How many of a helper's latest activities are read to say what it did.
/// Small on purpose: the client keeps the head of a long answer, and the
/// activity is newest last.
pub const ACTIVITY_LIMIT: u32 = 6;

/// The most of a context card handed on, in characters.
pub const CONTEXT_CHARS: usize = 3_000;

/// The value of the answer that allows a permission request.
pub const ALLOW: &str = "allow";
/// The value of the answer that denies one.
pub const DENY: &str = "deny";
/// The start of the value of an answer that picks one of a request's own
/// actions ("Implement", "Keep planning"): the rest is the action's id.
pub const ACTION: &str = "action:";
/// After a crash: tell the helpers that stopped to carry on.
pub const CARRY_ON: &str = "continue";
/// After a crash: start each helper that stopped again, on the same task.
pub const START_AGAIN: &str = "restart";
/// After a crash: leave them.
pub const LEAVE: &str = "leave";

/// The longest a title Paseo accepts for a new helper, in characters.
const TITLE_CHARS: usize = 60;
/// The most of a service's own error quoted back.
const ERROR_CHARS: usize = 400;

/// One helper, as the assistant and the person see it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperView {
    /// The connection it runs on, by name.
    pub connection: String,
    /// The service's own id for it.
    pub id: String,
    /// What it is called aloud: its workspace's name, "brave chipmunk".
    pub name: String,
    /// What it was asked to do, as its service titles it.
    pub title: String,
    /// "running", "idle", "error", "closed", as the service says.
    pub status: String,
    /// Why it needs the person, if it does: "finished", "error",
    /// "permission", "question".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
    /// The project it works on, as best known: a folder or a project name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub project: String,
    /// When it last did something.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_at: Option<Timestamp>,
}

/// A project's context card: a note tagged [`CONTEXT_TAG`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContextCard {
    pub title: String,
    pub text: String,
}

// ── What a service says ──────────────────────────────────────────────────

/// One helper as its service listed it, with the name it is called by.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Agent {
    /// The connection it was listed on.
    pub(crate) connection: String,
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) status: String,
    /// Its working folder.
    pub(crate) cwd: String,
    /// Paseo's unread flag: it finished or failed since somebody looked.
    pub(crate) attention: bool,
    /// Why: "finished", "error" or "permission".
    pub(crate) reason: Option<String>,
    /// When the flag was raised, as the service wrote it. A new value is a
    /// new event even when the reason is the same.
    pub(crate) attention_at: Option<String>,
    /// The provider and model it runs on, for starting it again.
    pub(crate) provider: String,
    pub(crate) model: String,
    pub(crate) active_at: Option<Timestamp>,
    /// What it is called aloud. See [`name_apart`].
    pub(crate) name: String,
}

impl Agent {
    pub(crate) fn view(&self, pending: &[Pending]) -> HelperView {
        let waiting = pending.iter().filter(|p| p.agent == self.id);
        let mut needs = None;
        for p in waiting {
            let what = if p.kind == "question" { "question" } else { "permission" };
            if needs.is_none() || what == "question" {
                needs = Some(what.to_string());
            }
        }
        if needs.is_none() && self.attention {
            needs = self.reason.clone();
        }
        HelperView {
            connection: self.connection.clone(),
            id: self.id.clone(),
            name: self.name.clone(),
            title: self.title.clone(),
            status: self.status.clone(),
            needs,
            project: folder_of(&self.cwd).to_string(),
            active_at: self.active_at,
        }
    }
}

/// A permission request or a question a helper is waiting on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Pending {
    pub(crate) agent: String,
    pub(crate) request: String,
    /// "tool", "plan", "question", "mode" or "other".
    pub(crate) kind: String,
    /// The tool or thing it is about, as the provider names it.
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) description: String,
    /// What it wants to run, as the provider sent it.
    pub(crate) input: Value,
    pub(crate) questions: Vec<Question>,
    pub(crate) actions: Vec<Action>,
}

impl Pending {
    pub(crate) fn is_question(&self) -> bool {
        self.kind == "question" && !self.questions.is_empty()
    }
}

/// One question of a request.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Question {
    /// The short label answers are keyed by.
    pub(crate) header: String,
    pub(crate) question: String,
    pub(crate) options: Vec<String>,
    pub(crate) multi: bool,
}

/// One of a request's own ways to answer: a plan's "Implement".
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Action {
    pub(crate) id: String,
    pub(crate) label: String,
    /// "allow" or "deny".
    pub(crate) behavior: String,
    pub(crate) primary: bool,
}

/// The helpers in a `list_agents` answer, unnamed.
pub(crate) fn agents_of(connection: &str, structured: &Value) -> Vec<Agent> {
    let rows = structured.get("agents").and_then(Value::as_array).cloned().unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let id = text(row, "id");
            if id.is_empty() {
                return None;
            }
            let active_at = ["attentionTimestamp", "lastUserMessageAt", "updatedAt", "createdAt"]
                .iter()
                .filter_map(|key| row.get(*key).and_then(Value::as_str))
                .filter_map(|at| at.parse::<Timestamp>().ok())
                .max();
            Some(Agent {
                connection: connection.to_string(),
                id,
                title: text(row, "title"),
                status: text(row, "status"),
                cwd: text(row, "cwd"),
                attention: row.get("requiresAttention").and_then(Value::as_bool).unwrap_or(false),
                reason: row.get("attentionReason").and_then(Value::as_str).map(str::to_string),
                attention_at: row
                    .get("attentionTimestamp")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                provider: text(row, "provider"),
                model: text(row, "model"),
                active_at,
                name: String::new(),
            })
        })
        .collect()
}

/// The requests in a `list_pending_permissions` answer.
pub(crate) fn pending_of(structured: &Value) -> Vec<Pending> {
    let rows = structured.get("permissions").and_then(Value::as_array).cloned().unwrap_or_default();
    rows.iter()
        .filter_map(|row| {
            let request = row.get("request")?;
            let agent = text(row, "agentId");
            let id = text(request, "id");
            if agent.is_empty() || id.is_empty() {
                return None;
            }
            let input = request.get("input").cloned().unwrap_or(Value::Null);
            let questions = input
                .get("questions")
                .and_then(Value::as_array)
                .map(|qs| {
                    qs.iter()
                        .map(|q| Question {
                            header: text(q, "header"),
                            question: text(q, "question"),
                            options: q
                                .get("options")
                                .and_then(Value::as_array)
                                .map(|os| {
                                    os.iter()
                                        .map(|o| match o {
                                            Value::String(s) => s.trim().to_string(),
                                            _ => text(o, "label"),
                                        })
                                        .filter(|o| !o.is_empty())
                                        .collect()
                                })
                                .unwrap_or_default(),
                            multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
                        })
                        .filter(|q| !q.question.is_empty() || !q.header.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let actions = request
                .get("actions")
                .and_then(Value::as_array)
                .map(|acts| {
                    acts.iter()
                        .map(|a| Action {
                            id: text(a, "id"),
                            label: text(a, "label"),
                            behavior: text(a, "behavior"),
                            primary: text(a, "variant") == "primary",
                        })
                        .filter(|a| !a.id.is_empty() && !a.label.is_empty())
                        .filter(|a| a.behavior == ALLOW || a.behavior == DENY)
                        .collect()
                })
                .unwrap_or_default();
            Some(Pending {
                agent,
                request: id,
                kind: text(request, "kind"),
                name: text(request, "name"),
                title: text(request, "title"),
                description: text(request, "description"),
                input,
                questions,
                actions,
            })
        })
        .collect()
}

/// A string field, trimmed; empty when missing or not a string.
fn text(row: &Value, key: &str) -> String {
    row.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

/// A tool's answer as data: its `structuredContent`, or -- from a server
/// that sent only text -- the JSON in the text, after whatever Paseo puts in
/// front of it (`agents_count=2`).
fn structured_of(result: &ToolResult) -> Option<Value> {
    if let Some(value) = result.structured.clone() {
        return Some(value);
    }
    let start = result.text.find('{')?;
    serde_json::from_str(&result.text[start..]).ok()
}

/// The last part of a folder's path.
fn folder_of(cwd: &str) -> &str {
    cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").trim()
}

/// Give every helper a spoken name ([`spoken_name`]), and set apart those
/// that would share one -- two agents in one workspace -- with the first
/// words of what each was asked to do, or failing that the end of its id.
pub(crate) fn name_apart(agents: &mut [Agent]) {
    for agent in agents.iter_mut() {
        agent.name = spoken_name(&agent.cwd, &agent.title, &agent.id);
    }
    let shared = |agents: &[Agent], i: usize| {
        let key = normalize_words(&agents[i].name);
        agents.iter().enumerate().any(|(j, a)| j != i && normalize_words(&a.name) == key)
    };
    let clashing: Vec<usize> = (0..agents.len()).filter(|i| shared(agents, *i)).collect();
    for &i in &clashing {
        let words: Vec<&str> = agents[i].title.split_whitespace().take(3).collect();
        if !words.is_empty() {
            agents[i].name = format!("{} ({})", agents[i].name, words.join(" "));
        }
    }
    let still: Vec<usize> = (0..agents.len()).filter(|i| shared(agents, *i)).collect();
    for &i in &still {
        let id = &agents[i].id;
        let tail: String = id.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
        agents[i].name = format!("{} ({tail})", spoken_name(&agents[i].cwd, &agents[i].title, id));
    }
}

/// Words a person puts around a helper's name that are not part of it.
const FILLER: &[&str] = &["the", "a", "an", "agent", "helper", "one", "my", "on", "in", "that"];

/// The helper among `views` that `named` means: its id or the start of it,
/// its spoken name, or words of its name and title. Two or more that fit is
/// a question back, naming them.
pub(crate) fn pick<'a>(views: &'a [HelperView], named: &str) -> Result<&'a HelperView, String> {
    let named = named.trim();
    // The first few only: a wide list can hold a couple of hundred, and the
    // service puts those that matter now first.
    let listing = || {
        let names: Vec<&str> = views.iter().take(NAMES_LISTED).map(|v| v.name.as_str()).collect();
        let rest = views.len().saturating_sub(NAMES_LISTED);
        if rest == 0 { names.join(", ") } else { format!("{} and {rest} more", names.join(", ")) }
    };
    if views.is_empty() {
        return Err("No helpers are running on any connected service right now.".into());
    }
    if named.is_empty() {
        return Err(format!("Which helper? There are: {}.", listing()));
    }
    let ambiguous = |fits: &[&HelperView]| {
        let names: Vec<&str> = fits.iter().map(|v| v.name.as_str()).collect();
        format!(
            "More than one helper fits \u{201c}{named}\u{201d}: {}. Say which.",
            names.join(", ")
        )
    };
    let one = |fits: Vec<&'a HelperView>| -> Option<Result<&'a HelperView, String>> {
        match fits.len() {
            0 => None,
            1 => Some(Ok(fits[0])),
            _ => Some(Err(ambiguous(&fits))),
        }
    };

    if let Some(found) = one(views.iter().filter(|v| v.id == named).collect()) {
        return found;
    }
    let lower = named.to_ascii_lowercase();
    if lower.len() >= 4
        && let Some(found) =
            one(views.iter().filter(|v| v.id.to_ascii_lowercase().starts_with(&lower)).collect())
    {
        return found;
    }
    let said = normalize_words(named);
    if let Some(found) = one(views.iter().filter(|v| normalize_words(&v.name) == said).collect()) {
        return found;
    }
    let words: Vec<&str> =
        said.split(' ').filter(|w| !w.is_empty() && !FILLER.contains(w)).collect();
    if words.is_empty() {
        return Err(format!("Which helper? There are: {}.", listing()));
    }
    let has_all = |hay: &str| {
        let hay = format!(" {} ", normalize_words(hay));
        words.iter().all(|w| hay.contains(&format!(" {w} ")))
    };
    let by_name: Vec<&HelperView> = views.iter().filter(|v| has_all(&v.name)).collect();
    if let Some(found) = one(by_name) {
        return found;
    }
    let by_title: Vec<&HelperView> =
        views.iter().filter(|v| has_all(&format!("{} {}", v.name, v.title))).collect();
    if let Some(found) = one(by_title) {
        return found;
    }
    Err(format!("No helper is called \u{201c}{named}\u{201d}. There are: {}.", listing()))
}

// ── Reaching a service ───────────────────────────────────────────────────

/// A connection with helpers, ready to be called.
#[derive(Debug, Clone)]
pub(crate) struct Served {
    pub(crate) connection: Connection,
    pub(crate) spec: &'static HelperSpec,
}

/// Why a connection could not be used for its helpers.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Unserved {
    /// There is no connection by that name.
    Gone(String),
    /// The person switched it off, or switched off a tool it needs.
    Off(String),
    /// It could not be reached to learn what it offers.
    Unreachable(String),
    /// It answered, but refused Jatayu's credentials: only the person can
    /// mend that, with a password or a token, so it is not "down".
    SignIn(String),
    /// It answers, but runs no helpers Jatayu knows how to follow.
    NoHelpers(String),
}

impl Unserved {
    pub(crate) fn why(self) -> String {
        match self {
            Unserved::Gone(why)
            | Unserved::Off(why)
            | Unserved::Unreachable(why)
            | Unserved::SignIn(why)
            | Unserved::NoHelpers(why) => why,
        }
    }
}

/// Why a call to a service failed, keeping whether only a sign-in -- a
/// password set on it since, a token that ran out -- can mend it, so the
/// follow loop does not call a refused password "down". Turns into its
/// words wherever only words are wanted.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Failed {
    pub(crate) why: String,
    pub(crate) sign_in: bool,
}

impl Failed {
    fn plain(why: impl Into<String>) -> Self {
        Self { why: why.into(), sign_in: false }
    }
}

impl From<Failed> for String {
    fn from(failed: Failed) -> String {
        failed.why
    }
}

/// The connection named `named` and its helpers description. A connection
/// whose tools were never listed is listed now, once, through the hub.
pub(crate) async fn served(
    service: &Service,
    vault: &Arc<Vault>,
    named: &str,
) -> Result<Served, Unserved> {
    let reading = vault.clone();
    let wanted = named.to_string();
    let found = super::vault_task(move || {
        let settings = reading.connection_settings()?;
        let Some(connection) = settings.find(&wanted).cloned() else { return Ok(None) };
        let state = reading.connection_states()?.of(connection.id);
        Ok(Some((connection, state)))
    })
    .await
    .map_err(|e| Unserved::Unreachable(e.message))?;
    let Some((connection, state)) = found else {
        return Err(Unserved::Gone(format!(
            "There is no connection called \u{201c}{}\u{201d} in Settings \u{2192} Connections.",
            named.trim()
        )));
    };
    if !connection.enabled {
        return Err(Unserved::Off(format!(
            "{} is switched off in Settings \u{2192} Connections.",
            connection.name
        )));
    }
    let state = if state.tools.is_empty() {
        service.hub().refresh(vault, connection.id).await.map_err(|e| {
            if e.needs_sign_in {
                Unserved::SignIn(e.message)
            } else {
                Unserved::Unreachable(e.message)
            }
        })?
    } else {
        state
    };
    let Some(spec) = jatayu_core::connection::helper_spec(&state) else {
        return Err(Unserved::NoHelpers(format!(
            "{} does not run helpers Jatayu can follow: its server is not one Jatayu knows \
             (Paseo's agent daemon is).",
            connection.name
        )));
    };
    Ok(Served { connection, spec })
}

/// Why `tool` may not be called on `connection`, if the person switched it
/// off. Only their own `Off`: these calls are never put to the tool policy's
/// default, which would ask about every one of Paseo's tools.
pub(crate) fn switched_off(connection: &Connection, tool: &str) -> Option<String> {
    (connection.policies.get(tool) == Some(&ToolPolicy::Off)).then(|| {
        format!("{tool} on {} is switched off in Settings \u{2192} Connections.", connection.name)
    })
}

/// Call `tool` once.
async fn call(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    tool: &str,
    arguments: Value,
) -> Result<ToolResult, Failed> {
    if let Some(why) = switched_off(&served.connection, tool) {
        return Err(Failed::plain(why));
    }
    service
        .hub()
        .call(vault, served.connection.id, tool, arguments)
        .await
        .map_err(|e| Failed { why: e.message, sign_in: e.needs_sign_in })
}

/// Call one of the spec's reads and hand back what it answered as data.
async fn read(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    tool: &str,
    arguments: Value,
) -> Result<Value, Failed> {
    let result = call(service, vault, served, tool, arguments).await?;
    if result.is_error {
        return Err(Failed::plain(format!(
            "{}: {tool} reported an error: {}",
            served.connection.name,
            clip(result.text.trim(), ERROR_CHARS)
        )));
    }
    structured_of(&result).ok_or_else(|| {
        Failed::plain(format!(
            "{}: {tool} answered with nothing that could be read",
            served.connection.name
        ))
    })
}

/// What one look at a service saw.
#[derive(Debug, Clone, Default)]
pub(crate) struct Look {
    /// The helpers, named.
    pub(crate) agents: Vec<Agent>,
    /// What they are waiting on -- `None` when that could not be read, which
    /// is not the same as nothing.
    pub(crate) pending: Option<Vec<Pending>>,
    /// Whether the service filled the page it was asked for: then there may
    /// be more helpers than were listed, and one missing from this look is
    /// only out of view, not gone.
    pub(crate) full: bool,
}

/// List the first `limit` helpers on `served` ([`LIST_LIMIT`] for a look,
/// [`WIDE_LIMIT`] to find one by name), and, with `pending`, what they wait
/// on. The list has to be read; the pending requests are only as good as
/// they can be.
pub(crate) async fn look(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    pending: bool,
    limit: u32,
) -> Result<Look, Failed> {
    let listed = read(
        service,
        vault,
        served,
        served.spec.list,
        json!({ "limit": limit, "includeArchived": false, "includeBackground": false }),
    )
    .await?;
    let mut agents = agents_of(&served.connection.name, &listed);
    let full = agents.len() >= limit as usize;
    name_apart(&mut agents);
    let pending = if pending {
        match read(service, vault, served, served.spec.pending, json!({})).await {
            Ok(value) => Some(pending_of(&value)),
            Err(failed) => {
                tracing::debug!(why = %failed.why, "could not read what the helpers wait on");
                None
            }
        }
    } else {
        None
    };
    Ok(Look { agents, pending, full })
}

/// What a helper did lately, newest last, as its service wrote it: a
/// stranger's writing.
pub(crate) async fn activity(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    helper: &str,
) -> Result<String, String> {
    let value = read(
        service,
        vault,
        served,
        served.spec.activity,
        json!({ "agentId": helper, "limit": ACTIVITY_LIMIT }),
    )
    .await?;
    Ok(value.get("content").and_then(Value::as_str).unwrap_or("").trim().to_string())
}

/// Every connection that is switched on and runs helpers, followed or not,
/// from what was last learned about each. Nothing is connected to find them.
async fn helper_connections(vault: &Arc<Vault>) -> Result<Vec<Served>, String> {
    let reading = vault.clone();
    super::vault_task(move || {
        let settings = reading.connection_settings()?;
        let states = reading.connection_states()?;
        Ok(settings
            .connections
            .into_iter()
            .filter(|c| c.enabled)
            .filter_map(|c| {
                let spec = jatayu_core::connection::helper_spec(&states.of(c.id))?;
                Some(Served { connection: c, spec })
            })
            .collect())
    })
    .await
    .map_err(|e| e.message)
}

// ── The API ──────────────────────────────────────────────────────────────

/// The helpers description of the connection named `connection`, if it has
/// one, from what its server said it is.
pub fn spec_of(vault: &Vault, connection: &str) -> Option<&'static HelperSpec> {
    let settings = vault.connection_settings().ok()?;
    let found = settings.find(connection)?;
    let states = vault.connection_states().ok()?;
    jatayu_core::connection::helper_spec(&states.of(found.id))
}

/// The connections whose helpers are followed now: the live follow jobs'.
pub fn followed(vault: &Vault) -> Vec<String> {
    let Ok(jobs) = vault.jobs(&JobQuery::live()) else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for job in &jobs {
        if let Some(connection) = job.kind.followed()
            && !out.iter().any(|known| known.trim().eq_ignore_ascii_case(connection.trim()))
        {
            out.push(connection.to_string());
        }
    }
    out
}

/// The helpers on every connection that runs them -- followed or not, so
/// "what is chipmunk doing?" works before anybody asked to follow it. Each
/// service's first page of them ([`LIST_LIMIT`]): those that need the person
/// first, then those at work, then the latest. [`find`] looks further for
/// one the person names.
pub async fn list(service: &Arc<Service>, vault: &Arc<Vault>) -> Result<Vec<HelperView>, String> {
    gather(service, vault, LIST_LIMIT).await.map(|(views, _)| views)
}

/// The first `limit` helpers on every connection that runs them, and
/// whether any service filled its page (so there may be more).
async fn gather(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    limit: u32,
) -> Result<(Vec<HelperView>, bool), String> {
    let mut agents = Vec::new();
    let mut pending = Vec::new();
    let mut trouble = Vec::new();
    let mut full = false;
    for served in helper_connections(vault).await? {
        if let Some(why) = switched_off(&served.connection, served.spec.list) {
            trouble.push(why);
            continue;
        }
        match look(service, vault, &served, true, limit).await {
            Ok(seen) => {
                full |= seen.full;
                agents.extend(seen.agents);
                pending.extend(seen.pending.unwrap_or_default());
            }
            Err(failed) => trouble.push(failed.why),
        }
    }
    // Named across every connection, so one name is one helper whatever the
    // person asks about.
    name_apart(&mut agents);
    if agents.is_empty() && !trouble.is_empty() {
        return Err(trouble.join("; "));
    }
    Ok((agents.iter().map(|a| a.view(&pending)).collect(), full))
}

/// Find a helper by what the person called it: its spoken name, a word of
/// its title, or its id. Among the first page first, named as the person
/// heard them in notices and lists; then, when a page was full and nothing
/// there fits, among all of them, so an older idle helper is still found.
pub async fn find(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    named: &str,
) -> Result<HelperView, String> {
    let (views, full) = gather(service, vault, LIST_LIMIT).await?;
    match pick(&views, named) {
        Ok(found) => Ok(found.clone()),
        Err(why) if !full => Err(why),
        Err(_) => {
            let (all, _) = gather(service, vault, WIDE_LIMIT).await?;
            pick(&all, named).cloned()
        }
    }
}

/// Pass `words` on to `helper` on `connection`, unchanged, the service's
/// way (Paseo's `steer`, so a running turn is not interrupted). `helper` is
/// its id, or what the person called it. What came of it, in words.
///
/// One call, never retried: words that may have landed are not sent twice.
pub async fn tell(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    connection: &str,
    helper: &str,
    words: &str,
) -> Result<String, String> {
    if words.trim().is_empty() {
        return Err("There is nothing to pass on.".into());
    }
    let served = served(service, vault, connection).await.map_err(Unserved::why)?;
    let seen = look(service, vault, &served, false, LIST_LIMIT).await?;
    let views: Vec<HelperView> = seen.agents.iter().map(|a| a.view(&[])).collect();
    let target = match pick(&views, helper) {
        Ok(target) => target.clone(),
        Err(why) if !seen.full => return Err(why),
        // Past the first page, perhaps: an older idle helper.
        Err(_) => {
            let all = look(service, vault, &served, false, WIDE_LIMIT).await?;
            let views: Vec<HelperView> = all.agents.iter().map(|a| a.view(&[])).collect();
            pick(&views, helper)?.clone()
        }
    };
    send(service, vault, &served, &target.id, words).await?;
    Ok(format!("Sent to {}.", target.name))
}

/// Send `words` to the helper with `id`: the spec's send, with its fixed
/// arguments.
async fn send(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    id: &str,
    words: &str,
) -> Result<(), String> {
    let mut arguments = Map::new();
    arguments.insert("agentId".into(), id.into());
    arguments.insert("prompt".into(), words.into());
    for (key, value) in served.spec.send_fixed {
        arguments.insert((*key).into(), (*value).into());
    }
    let result = call(service, vault, served, served.spec.send, Value::Object(arguments)).await?;
    if result.is_error {
        return Err(format!(
            "{} did not take it: {}",
            served.spec.service,
            clip(result.text.trim(), ERROR_CHARS)
        ));
    }
    Ok(())
}

/// What is said when a request was answered somewhere else first.
fn answered_elsewhere(spec: &HelperSpec) -> String {
    format!("Somebody already answered that one in {}.", spec.service)
}

/// Whether a service's error says the request is no longer waiting: Paseo's
/// "No pending permission request with id" or "already being submitted".
fn says_answered(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("no pending permission request")
        || text.contains("already being submitted")
        || text.contains("no longer pending")
}

/// The answers a notice about `pending` takes, and which Jatayu would pick:
/// the request's own actions when it has them, a question's options, or
/// Allow and Deny. The first is recommended, as the plan says; the person's
/// answer is what decides.
pub(crate) fn answers_for(pending: &Pending) -> (Vec<NoticeAnswer>, Option<usize>) {
    if pending.is_question() {
        let options = &pending.questions[0].options;
        let answers: Vec<NoticeAnswer> =
            options.iter().map(|o| NoticeAnswer::new(o.clone(), o.clone())).collect();
        let recommended = (!answers.is_empty()).then_some(0);
        return (answers, recommended);
    }
    if !pending.actions.is_empty() {
        let answers: Vec<NoticeAnswer> = pending
            .actions
            .iter()
            .map(|a| NoticeAnswer::new(a.label.clone(), format!("{ACTION}{}", a.id)))
            .collect();
        let recommended = pending.actions.iter().position(|a| a.primary).or(Some(0));
        return (answers, recommended);
    }
    (vec![NoticeAnswer::new("Allow", ALLOW), NoticeAnswer::new("Deny", DENY)], Some(0))
}

/// Run a helper notice's reply action with `value`: allow or deny its
/// permission request, answer its question, pass words on, or -- after a
/// crash -- carry on or start again. What came of it, in words.
pub async fn answer(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    notice: &Notice,
    value: &str,
) -> Result<String, String> {
    let named = if notice.about.trim().is_empty() { None } else { Some(notice.about.trim()) };
    match &notice.reply {
        // Straight to the helper the notice is about, by its id: it may
        // have dropped off the first page of the service's list since.
        Reply::Helper { connection, helper, ask: HelperAsk::Words, .. } => {
            if value.trim().is_empty() {
                return Err("There is nothing to pass on.".into());
            }
            let served = served(service, vault, connection).await.map_err(Unserved::why)?;
            send(service, vault, &served, helper, value).await?;
            Ok(format!("Sent to {}.", named.unwrap_or(helper.as_str())))
        }
        Reply::Helper { connection, helper, ask, request } => {
            let Some(request) = request.as_deref() else {
                return Err("That request has no id to answer it by.".into());
            };
            let name = named.unwrap_or(helper.as_str());
            respond(service, vault, notice, connection, helper, request, *ask, value, name).await
        }
        Reply::Recover { connection, helpers } => {
            recover(service, vault, notice, connection, helpers, value).await
        }
        _ => Err("That notice does not go to a helper.".into()),
    }
}

/// Answer a permission request or a question.
#[allow(clippy::too_many_arguments)]
async fn respond(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    notice: &Notice,
    connection: &str,
    helper: &str,
    request: &str,
    ask: HelperAsk,
    value: &str,
    name: &str,
) -> Result<String, String> {
    let served = served(service, vault, connection).await.map_err(Unserved::why)?;
    // Read again: whether it is still waiting, and its questions and actions
    // as they are now. A read that fails leaves a plain allow or deny
    // possible, and a question not.
    let current = match read(service, vault, &served, served.spec.pending, json!({})).await {
        Ok(value) => Ok(pending_of(&value)),
        Err(failed) => Err(String::from(failed)),
    };
    let found = match &current {
        Ok(all) => match all.iter().find(|p| p.request == request && p.agent == helper) {
            Some(p) => Some(p.clone()),
            None => return Err(answered_elsewhere(served.spec)),
        },
        Err(_) => None,
    };
    let picked = notice.answer_named(value).cloned();

    let (response, outcome) = match ask {
        HelperAsk::Question => {
            let pending = match (found, &current) {
                (Some(p), _) => p,
                (None, Err(why)) => {
                    return Err(format!("Could not read the question again: {why}"));
                }
                (None, Ok(_)) => return Err(answered_elsewhere(served.spec)),
            };
            let chosen = picked.map(|a| a.label).unwrap_or_else(|| value.trim().to_string());
            if chosen.is_empty() {
                return Err("What is the answer?".into());
            }
            let answers = question_answers(&pending, &chosen);
            (
                json!({ "behavior": ALLOW, "updatedInput": { "answers": answers } }),
                format!("Told {name}: \u{201c}{chosen}\u{201d}."),
            )
        }
        _ => {
            // Only an answer the notice offers, or "allow" or "deny" said in
            // so many words. A bare "yes" is the gate's to turn into the
            // recommended answer, where it knows what was just said aloud.
            let picked_value = picked.as_ref().map(|a| a.value.clone());
            let said = picked_value.unwrap_or_else(|| normalize_words(value));
            match said.as_str() {
                ALLOW => {
                    (json!({ "behavior": ALLOW }), format!("Allowed {name}\u{2019}s request."))
                }
                DENY => (json!({ "behavior": DENY }), format!("Denied {name}\u{2019}s request.")),
                action if action.starts_with(ACTION) => {
                    let id = &action[ACTION.len()..];
                    let Some(pending) = found else {
                        return Err(format!(
                            "Could not read the request again: {}",
                            current.err().unwrap_or_default()
                        ));
                    };
                    let Some(chosen) = pending.actions.iter().find(|a| a.id == id) else {
                        return Err("That is not one of the request's answers any more.".into());
                    };
                    (
                        json!({ "behavior": chosen.behavior, "selectedActionId": chosen.id }),
                        format!("Chose \u{201c}{}\u{201d} for {name}.", chosen.label),
                    )
                }
                _ => {
                    let labels: Vec<&str> =
                        notice.answers.iter().map(|a| a.label.as_str()).collect();
                    return Err(if labels.is_empty() {
                        "That one takes Allow or Deny.".into()
                    } else {
                        format!("That one takes {}.", labels.join(" or "))
                    });
                }
            }
        }
    };

    let arguments = json!({ "agentId": helper, "requestId": request, "response": response });
    let result = call(service, vault, &served, served.spec.respond, arguments).await?;
    if result.is_error {
        if says_answered(&result.text) {
            return Err(answered_elsewhere(served.spec));
        }
        return Err(format!(
            "{} did not take the answer: {}",
            served.spec.service,
            clip(result.text.trim(), ERROR_CHARS)
        ));
    }
    Ok(outcome)
}

/// The answers to send for a question form: `chosen` for its first question
/// only, keyed by that question's header (its text when it has none), as
/// the option it names when it names one. The notice put only the first
/// question to the person -- its answers are that question's options -- so
/// the rest are left out for the helper to ask again. A "yes" to "Refactor
/// first?" is never also a yes to "Push to main when done?": nothing is
/// answered for the person that they were not asked.
pub(crate) fn question_answers(pending: &Pending, chosen: &str) -> Map<String, Value> {
    let mut answers = Map::new();
    let Some(first) = pending.questions.first() else { return answers };
    let key = if first.header.is_empty() { first.question.clone() } else { first.header.clone() };
    if key.is_empty() {
        return answers;
    }
    let wanted = normalize_words(chosen);
    let value = first
        .options
        .iter()
        .find(|o| normalize_words(o) == wanted)
        .cloned()
        .unwrap_or_else(|| chosen.to_string());
    answers.insert(key, value.into());
    answers
}

/// After a crash: carry on, start again, or leave them.
async fn recover(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    notice: &Notice,
    connection: &str,
    helpers: &[String],
    value: &str,
) -> Result<String, String> {
    let said = notice
        .answer_named(value)
        .map(|a| a.value.clone())
        .unwrap_or_else(|| normalize_words(value));
    let choice = match said.as_str() {
        // The values, and the labels for a notice that lost its answers.
        CARRY_ON | "carry on" => CARRY_ON,
        START_AGAIN | "start again" => START_AGAIN,
        LEAVE | "leave them" => LEAVE,
        _ => return Err("That one takes Carry on, Start again or Leave them.".into()),
    };
    if choice == LEAVE {
        return Ok("Left them as they are.".into());
    }
    let served = served(service, vault, connection).await.map_err(Unserved::why)?;
    // Names for what is said back; the ids are what is acted on.
    let names: BTreeMap<String, String> =
        match look(service, vault, &served, false, LIST_LIMIT).await {
            Ok(seen) => seen.agents.into_iter().map(|a| (a.id, a.name)).collect(),
            Err(_) => BTreeMap::new(),
        };
    let name_of = |id: &str| names.get(id).cloned().unwrap_or_else(|| short_id(id));

    let mut done = Vec::new();
    let mut failed = Vec::new();
    for id in helpers {
        let outcome = if choice == CARRY_ON {
            send(service, vault, &served, id, CARRY_ON).await
        } else {
            start_again(service, vault, &served, id, &name_of(id)).await
        };
        match outcome {
            Ok(()) => done.push(name_of(id)),
            Err(why) => failed.push(format!("{}: {why}", name_of(id))),
        }
    }
    if done.is_empty() {
        return Err(failed.join("; "));
    }
    let mut out = if choice == CARRY_ON {
        format!("Told {} to carry on.", and_list(&done))
    } else {
        format!("Started {} again.", and_list(&done))
    };
    if !failed.is_empty() {
        out.push_str(&format!(" Could not reach the rest: {}.", failed.join("; ")));
    }
    Ok(out)
}

/// Start the helper with `id` again: a new one in the same workspace, on the
/// same model, told that its earlier session stopped and to carry on from the
/// state of the worktree. Never without the workspace: Paseo would otherwise
/// make a new one wherever its daemon runs.
async fn start_again(
    service: &Service,
    vault: &Arc<Vault>,
    served: &Served,
    id: &str,
    name: &str,
) -> Result<(), String> {
    let status = read(service, vault, served, served.spec.status, json!({ "agentId": id })).await?;
    let snapshot = status.get("snapshot").unwrap_or(&status);
    let arguments = restart_arguments(snapshot, name, served.spec.service)?;
    let result = call(service, vault, served, served.spec.create, arguments).await?;
    if result.is_error {
        return Err(clip(result.text.trim(), ERROR_CHARS));
    }
    Ok(())
}

/// What the service's create tool is sent to start again the helper whose
/// status is `snapshot`: its title, its workspace, and `provider/model`.
///
/// Paseo splits that at the first slash, so the model goes after it whole,
/// slashes and all: an OpenCode helper on `anthropic/claude-sonnet-4-5` is
/// `opencode/anthropic/claude-sonnet-4-5`. A helper left on its provider's
/// default model names none of its own; the model its runtime reported is
/// used then, and with neither the person is told to start it again there.
pub(crate) fn restart_arguments(
    snapshot: &Value,
    name: &str,
    service: &str,
) -> Result<Value, String> {
    let workspace = text(snapshot, "workspaceId");
    if workspace.is_empty() {
        return Err(format!("{service} did not say which workspace it was in"));
    }
    let provider = text(snapshot, "provider");
    let model = Some(text(snapshot, "model"))
        .filter(|m| !m.is_empty())
        .or_else(|| snapshot.get("runtimeInfo").map(|r| text(r, "model")))
        .unwrap_or_default();
    if provider.is_empty() || model.is_empty() {
        return Err(format!(
            "{service} did not say which model {name} ran on, so it cannot be started again from \
             here; start it again in {service} itself"
        ));
    }
    let title = text(snapshot, "title");
    let title = if title.is_empty() { name.to_string() } else { title };
    Ok(json!({
        "title": clip(&title, TITLE_CHARS),
        "provider": format!("{provider}/{model}"),
        "workspaceId": workspace,
        "initialPrompt": restart_prompt(&title, service),
    }))
}

/// What a helper started again is told first.
pub(crate) fn restart_prompt(title: &str, service: &str) -> String {
    format!(
        "Your earlier session on this task stopped when {service} went down. The task was: \
         \u{201c}{}\u{201d}. Read the state of the worktree first -- what has changed, what is \
         committed, any notes or plans you left -- and then carry on from where it stopped.",
        title.trim()
    )
}

/// Start following the helpers on `connection`: a follow job, made once.
/// Answers the job's id (the existing one if it was followed already).
pub async fn start_following(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    connection: &str,
    asked_in: Option<jatayu_core::ConversationId>,
) -> Result<JobId, String> {
    let served = served(service, vault, connection).await.map_err(Unserved::why)?;
    for tool in [served.spec.list, served.spec.pending] {
        if let Some(why) = switched_off(&served.connection, tool) {
            return Err(format!(
                "{why} Its {}s cannot be followed without it.",
                served.spec.helper_word
            ));
        }
    }
    let name = served.connection.name.clone();
    let now = service.now();
    let writing = vault.clone();
    let (id, made) = crate::service::blocking(move || {
        let live = writing.jobs(&JobQuery::live())?;
        if let Some(job) = live.iter().find(|job| {
            job.kind.followed().is_some_and(|c| c.trim().eq_ignore_ascii_case(name.trim()))
        }) {
            return Ok((job.id, false));
        }
        let job = Job::follow(name, asked_in, now);
        writing.save_job(&job)?;
        Ok((job.id, true))
    })
    .await
    .map_err(|e| e.message)?;
    if made {
        service.wake_follows();
    }
    Ok(id)
}

/// What a helper is called aloud: its workspace folder's last part with
/// dashes made spaces ("brave-chipmunk" -> "brave chipmunk"), else the first
/// words of its title, else the last digits of its id.
pub fn spoken_name(cwd: &str, title: &str, id: &str) -> String {
    let folder = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("").trim();
    if !folder.is_empty() {
        return folder.replace(['-', '_'], " ");
    }
    let words: Vec<&str> = title.split_whitespace().take(4).collect();
    if !words.is_empty() {
        return words.join(" ");
    }
    id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect()
}

/// The last few characters of an id, for a helper with no other name.
fn short_id(id: &str) -> String {
    id.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect()
}

/// "a", "a and b", "a, b and c".
pub(crate) fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The context card for a project, found by any of `hints` (a folder, a
/// project name, a title) among the notes tagged [`CONTEXT_TAG`]: a card
/// whose title, or a "Matches:" line, names one of them. The longest name
/// that fits wins, so "Jatayu notices" is preferred to "Jatayu". The card's
/// plain text, cut to [`CONTEXT_CHARS`].
///
/// The card is the person's own note, so it is handed on as theirs.
pub fn context_card(vault: &Vault, hints: &[&str]) -> Option<ContextCard> {
    let hints: Vec<String> =
        hints.iter().map(|h| normalize_words(h)).filter(|h| !h.is_empty()).collect();
    if hints.is_empty() {
        return None;
    }
    let query = NoteQuery { tags: vec![CONTEXT_TAG.to_string()], ..Default::default() };
    let cards = vault.notes(&query).ok()?;
    let mut best: Option<(usize, ContextCard)> = None;
    for summary in cards {
        let Ok(note) = vault.note(summary.id) else { continue };
        let text = note.body.plain_text();
        let title = if note.title.trim().is_empty() {
            text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string()
        } else {
            note.title.trim().to_string()
        };
        let mut names = vec![title.clone()];
        names.extend(matches_line(&text));
        let score = names
            .iter()
            .map(|n| normalize_words(n))
            .filter(|n| n.chars().count() >= 3)
            .filter(|n| hints.iter().any(|h| format!(" {h} ").contains(&format!(" {n} "))))
            .map(|n| n.chars().count())
            .max();
        if let Some(score) = score
            && best.as_ref().is_none_or(|(b, _)| score > *b)
        {
            best = Some((score, ContextCard { title, text: clip(text.trim(), CONTEXT_CHARS) }));
        }
    }
    best.map(|(_, card)| card)
}

/// The names a card's "Matches: a, b" lines give it.
fn matches_line(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let (head, rest) = line.split_once(':')?;
            head.trim().eq_ignore_ascii_case("matches").then_some(rest)
        })
        .flat_map(|rest| rest.split([',', ';']).map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, cwd: &str, title: &str) -> Agent {
        Agent {
            connection: "Paseo".into(),
            id: id.into(),
            cwd: cwd.into(),
            title: title.into(),
            status: "running".into(),
            ..Default::default()
        }
    }

    fn views(agents: &mut [Agent]) -> Vec<HelperView> {
        name_apart(agents);
        agents.iter().map(|a| a.view(&[])).collect()
    }

    #[test]
    fn a_helper_is_called_by_its_folder_and_two_in_one_folder_by_their_titles_too() {
        let mut agents = [
            agent("a1", "/w/x/brave-chipmunk", "Fix the login bug"),
            agent("b2", "/w/y/sordid-pony", "Write the notices plan"),
            agent("c3", "/w/y/sordid-pony", "Add the helpers layer"),
            agent("d4", "", "Look into the flaky test"),
        ];
        let views = views(&mut agents);
        let names: Vec<&str> = views.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "brave chipmunk",
                "sordid pony (Write the notices)",
                "sordid pony (Add the helpers)",
                "Look into the flaky",
            ]
        );
        assert_eq!(views[0].project, "brave-chipmunk");
    }

    #[test]
    fn twins_with_the_same_title_are_told_apart_by_their_ids() {
        let mut agents =
            [agent("abcd1111", "/w/pony", "Same"), agent("abcd2222", "/w/pony", "Same")];
        let views = views(&mut agents);
        assert_eq!(views[0].name, "pony (1111)");
        assert_eq!(views[1].name, "pony (2222)");
    }

    #[test]
    fn a_helper_is_found_by_name_words_title_or_id_and_two_that_fit_are_a_question() {
        let mut agents = [
            agent("agent-one-1234", "/w/brave-chipmunk", "Fix the login bug"),
            agent("agent-two-5678", "/w/sordid-pony", "Write the notices plan"),
            agent("agent-three-9", "/w/sordid-pony", "Add the helpers layer"),
        ];
        let views = views(&mut agents);
        assert_eq!(pick(&views, "brave chipmunk").unwrap().id, "agent-one-1234");
        assert_eq!(pick(&views, "the chipmunk").unwrap().id, "agent-one-1234");
        assert_eq!(pick(&views, "agent-two").unwrap().id, "agent-two-5678");
        assert_eq!(pick(&views, "agent-three-9").unwrap().id, "agent-three-9");
        assert_eq!(pick(&views, "helpers layer").unwrap().id, "agent-three-9");
        let why = pick(&views, "pony").unwrap_err();
        assert!(why.contains("More than one") && why.contains("sordid pony (Write"), "{why}");
        let why = pick(&views, "walrus").unwrap_err();
        assert!(why.contains("No helper is called") && why.contains("brave chipmunk"), "{why}");
        assert!(pick(&[], "anything").unwrap_err().contains("No helpers"));
    }

    #[test]
    fn what_paseo_lists_is_read_from_its_structured_answer() {
        let listed = json!({ "agents": [
            {
                "id": "a1", "shortId": "a1", "title": null, "provider": "claude",
                "model": "opus", "status": "idle", "cwd": "/w/brave-chipmunk",
                "createdAt": "2026-12-03T10:00:00Z", "updatedAt": "2026-12-03T11:00:00Z",
                "lastUserMessageAt": null, "requiresAttention": true,
                "attentionReason": "finished", "attentionTimestamp": "2026-12-03T11:05:00Z",
                "labels": {}
            },
            { "title": "no id, skipped" }
        ]});
        let agents = agents_of("Paseo", &listed);
        assert_eq!(agents.len(), 1);
        let a = &agents[0];
        assert_eq!((a.id.as_str(), a.status.as_str(), a.title.as_str()), ("a1", "idle", ""));
        assert!(a.attention);
        assert_eq!(a.reason.as_deref(), Some("finished"));
        assert_eq!(a.attention_at.as_deref(), Some("2026-12-03T11:05:00Z"));
        assert_eq!(a.active_at, Some("2026-12-03T11:05:00Z".parse().unwrap()));
        assert_eq!(a.view(&[]).needs.as_deref(), Some("finished"));
    }

    fn question() -> Value {
        json!({ "permissions": [{
            "agentId": "a1", "status": "running",
            "request": {
                "id": "r1", "provider": "claude", "name": "AskUserQuestion", "kind": "question",
                "input": { "questions": [
                    { "header": "Database", "question": "Which database?",
                      "options": [{ "label": "Postgres" }, { "label": "SQLite" }],
                      "multiSelect": false },
                    { "header": "Tests", "question": "Run them?",
                      "options": [{ "label": "Yes" }, { "label": "No" }] }
                ]}
            }
        }]})
    }

    #[test]
    fn a_question_takes_its_options_and_is_answered_by_its_header() {
        let pending = pending_of(&question());
        assert_eq!(pending.len(), 1);
        let p = &pending[0];
        assert!(p.is_question());
        let (answers, recommended) = answers_for(p);
        let labels: Vec<&str> = answers.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Postgres", "SQLite"]);
        assert_eq!(recommended, Some(0));
        let sent = question_answers(p, "sqlite");
        assert_eq!(Value::Object(sent), json!({ "Database": "SQLite" }));
        let sent = question_answers(p, "use whatever is simplest");
        assert_eq!(Value::Object(sent), json!({ "Database": "use whatever is simplest" }));
        // "Yes" is one of the second question's options, but only the first
        // was asked.
        let sent = question_answers(p, "yes");
        assert_eq!(Value::Object(sent), json!({ "Database": "yes" }));
        let waiting = agent("a1", "/w/x", "t").view(&pending);
        assert_eq!(waiting.needs.as_deref(), Some("question"));
    }

    #[test]
    fn a_yes_answers_only_the_question_that_was_asked() {
        let pending = pending_of(&json!({ "permissions": [{
            "agentId": "a1", "status": "running",
            "request": {
                "id": "r1", "provider": "claude", "name": "AskUserQuestion", "kind": "question",
                "input": { "questions": [
                    { "header": "Refactor", "question": "Refactor the module first?",
                      "options": [{ "label": "Yes" }, { "label": "No" }] },
                    { "header": "Push", "question": "Push to main when done?",
                      "options": [{ "label": "Yes" }, { "label": "No" }] }
                ]}
            }
        }]}));
        let sent = question_answers(&pending[0], "yes");
        assert_eq!(Value::Object(sent), json!({ "Refactor": "Yes" }), "Push is not answered");
    }

    #[test]
    fn a_helper_is_started_again_on_its_provider_and_whole_model() {
        let snapshot = json!({
            "provider": "opencode", "model": "anthropic/claude-sonnet-4-5",
            "workspaceId": "ws-1", "title": "Add the helpers layer",
        });
        let args = restart_arguments(&snapshot, "brave chipmunk", "Paseo").unwrap();
        assert_eq!(args["provider"], "opencode/anthropic/claude-sonnet-4-5");
        assert_eq!(args["workspaceId"], "ws-1");
        assert_eq!(args["title"], "Add the helpers layer");

        let snapshot = json!({ "provider": "claude", "model": "opus", "workspaceId": "ws-1" });
        let args = restart_arguments(&snapshot, "brave chipmunk", "Paseo").unwrap();
        assert_eq!(args["provider"], "claude/opus");
        assert_eq!(args["title"], "brave chipmunk", "no title of its own");

        // On its provider's default model: the model its runtime reported.
        let snapshot = json!({
            "provider": "codex", "model": null, "workspaceId": "ws-1",
            "runtimeInfo": { "provider": "codex", "sessionId": "s", "model": "gpt-5.4" },
        });
        let args = restart_arguments(&snapshot, "pony", "Paseo").unwrap();
        assert_eq!(args["provider"], "codex/gpt-5.4");

        let snapshot = json!({ "provider": "codex", "model": null, "workspaceId": "ws-1" });
        let why = restart_arguments(&snapshot, "pony", "Paseo").unwrap_err();
        assert!(why.contains("start it again in Paseo itself"), "{why}");
        let why =
            restart_arguments(&json!({ "provider": "claude", "model": "opus" }), "p", "Paseo")
                .unwrap_err();
        assert!(why.contains("workspace"), "{why}");
    }

    #[test]
    fn a_long_list_of_helpers_is_named_only_in_part_when_none_fits() {
        let mut agents: Vec<Agent> =
            (0..20).map(|i| agent(&format!("id-{i}"), &format!("/w/folder-{i}"), "t")).collect();
        let views = views(&mut agents);
        let why = pick(&views, "walrus").unwrap_err();
        assert!(why.contains("folder 0") && why.contains("folder 11"), "{why}");
        assert!(!why.contains("folder 12") && why.contains("and 8 more"), "{why}");
    }

    #[test]
    fn a_permission_takes_allow_and_deny_or_its_own_actions() {
        let tool = Pending {
            agent: "a".into(),
            request: "r".into(),
            kind: "tool".into(),
            ..Default::default()
        };
        let (answers, recommended) = answers_for(&tool);
        assert_eq!(
            answers,
            vec![NoticeAnswer::new("Allow", ALLOW), NoticeAnswer::new("Deny", DENY)]
        );
        assert_eq!(recommended, Some(0));

        let plan = pending_of(&json!({ "permissions": [{
            "agentId": "a", "status": "running",
            "request": { "id": "r", "provider": "claude", "name": "ExitPlanMode", "kind": "plan",
              "actions": [
                { "id": "keep", "label": "Keep planning", "behavior": "deny" },
                { "id": "go", "label": "Implement", "behavior": "allow", "variant": "primary" },
                { "id": "odd", "label": "Odd", "behavior": "maybe" }
              ] }
        }]}));
        let (answers, recommended) = answers_for(&plan[0]);
        assert_eq!(
            answers,
            vec![
                NoticeAnswer::new("Keep planning", "action:keep"),
                NoticeAnswer::new("Implement", "action:go"),
            ]
        );
        assert_eq!(recommended, Some(1), "the primary action");
    }

    #[test]
    fn an_already_answered_request_is_recognised_from_paseos_words() {
        assert!(says_answered("No pending permission request with id 'r1'"));
        assert!(says_answered("A response to this permission request is already being submitted"));
        assert!(!says_answered("Agent a1 not found"));
    }

    #[test]
    fn text_only_answers_are_read_after_paseos_counts() {
        let result = ToolResult {
            is_error: false,
            text: "agents_count=1\nagents_ids=a1\n\n{\"agents\":[{\"id\":\"a1\"}]}".into(),
            structured: None,
        };
        assert_eq!(structured_of(&result), Some(json!({ "agents": [{ "id": "a1" }] })));
    }

    #[test]
    fn a_restarted_helper_is_told_what_happened_and_to_read_the_worktree() {
        let prompt = restart_prompt("Add the helpers layer", "Paseo");
        assert!(prompt.contains("stopped when Paseo went down"), "{prompt}");
        assert!(prompt.contains("\u{201c}Add the helpers layer\u{201d}"), "{prompt}");
        assert!(prompt.contains("worktree"), "{prompt}");
        assert_eq!(and_list(&["a".into(), "b".into(), "c".into()]), "a, b and c");
    }

    #[test]
    fn a_card_matches_by_its_title_or_its_matches_line() {
        assert_eq!(
            matches_line("Notes\nMatches: sordid-pony, Jatayu; notices\n"),
            ["sordid-pony", "Jatayu", "notices"]
        );
        assert!(matches_line("What it matches is told elsewhere").is_empty());
    }
}
