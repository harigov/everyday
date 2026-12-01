//! What a provider offers: the model names behind a base URL, read from the
//! provider's own list rather than typed from memory, and what this machine
//! can run itself. Used by the setup wizard and Settings → Models to fill
//! their pickers; reading a list doubles as checking a key.
//!
//! Providers do not agree on what a list says. OpenAI's carries no modality,
//! so a model's kind is read from its name; Google's and Anthropic's give
//! names to show; OpenRouter filters by output on its own side and lists the
//! voices a speech model has. Anything else -- Ollama, LM Studio, vLLM, a
//! company gateway -- is taken to speak OpenAI's `/models` and is offered
//! only as a language model, since nothing in its answer says more.

use crate::error::{CommandError, CommandResult, codes};
use crate::http;
use crate::service::Service;
use jatayu_core::llm::{LLMProviderConfig, Provider};
use jatayu_core::speech::GOOGLE_ENDPOINT;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::time::Duration;

/// A list of a few thousand models is a few hundred kilobytes; this is
/// headroom against a server gone wrong.
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// A list is asked for while somebody looks at a spinner.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

const ANTHROPIC_MODELS: &str = "https://api.anthropic.com/v1/models?limit=1000";
const OPENROUTER_MODELS: &str = "https://openrouter.ai/api/v1/models";

/// Which kind of model a list is wanted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelKind {
    /// A language model for the Large, Medium and Small tiers (and for a
    /// decision answered by a language model).
    Chat,
    /// A decision model (Gemini Decisions, OpenAI Decisions, Jev...).
    Decision,
    /// Speech to text.
    Transcription,
    /// Text to speech: the assistant's voice.
    Speech,
    /// Pictures.
    Image,
}

/// One model a provider offers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    /// As the provider spells it in a request (`gpt-6.2-sol`,
    /// `claude-sonnet-5-5`, `anthropic/claude-sonnet-5.5`).
    pub id: String,
    /// What to show; the id when the provider gives no name.
    pub name: String,
    /// The voices a speech model offers, when the list says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub voices: Vec<String>,
}

/// A graphics card the local models could use.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuInfo {
    pub name: String,
    /// Free memory on the card, in bytes.
    pub free_bytes: u64,
}

/// What this machine has for models that run on it: enough to size them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineInfo {
    /// Total memory, in bytes, when the platform says.
    pub memory_bytes: Option<u64>,
    /// Logical processors.
    pub cpus: u32,
    /// Cards llama.cpp can use; empty without a GPU backend in this build.
    pub gpus: Vec<GpuInfo>,
}

/// The models of `kind` the provider at `endpoint` offers. `key` is the one
/// just typed, when there is one; otherwise the vault's key for `endpoint`
/// (spelt as `LLMProviderConfig::endpoint` spells it) is used.
///
/// Reading a list is also how a key is checked: a refused one is a
/// [`codes::FORBIDDEN`] error saying so. The key is never logged or echoed.
pub async fn list_models(
    svc: &Service,
    kind: ModelKind,
    endpoint: &str,
    key: Option<String>,
) -> CommandResult<Vec<ModelChoice>> {
    let endpoint = endpoint.trim().trim_end_matches('/');
    LLMProviderConfig { provider: Provider::OpenAi, base_url: Some(endpoint.to_string()) }
        .validate()?;
    if endpoint.is_empty() {
        return Err(CommandError::new(codes::INVALID, "an address is needed to list models"));
    }
    let host = endpoint_host(endpoint);
    let provider = ProviderKind::of(&host);
    let key = match key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()) {
        Some(typed) => Some(typed),
        None => stored_key(svc, endpoint, provider)?,
    };
    if provider.needs_key() && key.is_none() {
        return Err(CommandError::new(
            codes::FORBIDDEN,
            "a key is needed to list this provider's models",
        ));
    }

    let request = match provider {
        ProviderKind::OpenAi | ProviderKind::Other => {
            if provider == ProviderKind::Other
                && !matches!(kind, ModelKind::Chat | ModelKind::Decision)
            {
                return Ok(Vec::new());
            }
            let mut r = http::model_client(endpoint)?.get(format!("{endpoint}/models"));
            if let Some(key) = &key {
                r = r.bearer_auth(key);
            }
            r
        }
        ProviderKind::Google => http::client()?
            .get(format!("{GOOGLE_ENDPOINT}/models?pageSize=1000"))
            .header("x-goog-api-key", key.unwrap_or_default()),
        ProviderKind::Anthropic => {
            if !matches!(kind, ModelKind::Chat | ModelKind::Decision) {
                return Ok(Vec::new());
            }
            http::client()?
                .get(ANTHROPIC_MODELS)
                .header("x-api-key", key.unwrap_or_default())
                .header("anthropic-version", "2023-06-01")
        }
        ProviderKind::OpenRouter => {
            let mut r = http::client()?.get(format!(
                "{OPENROUTER_MODELS}?output_modalities={}",
                openrouter_modality(kind)
            ));
            if let Some(key) = &key {
                r = r.bearer_auth(key);
            }
            r
        }
    };
    let shown_host = if host.is_empty() { "that server".to_string() } else { host };
    let response = request
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| http::transport_to(&shown_host, &e))?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            404 => CommandError::new(
                codes::NOT_FOUND,
                format!("{shown_host} does not offer a list of its models"),
            ),
            _ => http::status_error(&shown_host, status, "model"),
        });
    }
    let body = http::read_capped(response, MAX_RESPONSE_BYTES, || {
        format!("{shown_host} sent back a longer list than this app will read")
    })
    .await?;
    let json: Value = serde_json::from_slice(&body).map_err(|_| {
        CommandError::new(
            codes::UNREADABLE,
            format!("{shown_host} sent back a list that is not JSON"),
        )
    })?;
    Ok(choices_from(provider, kind, &json))
}

/// The key filed under `endpoint`, or -- for Google, which keeps one key
/// under two spellings of its address -- under the other spelling.
fn stored_key(
    svc: &Service,
    endpoint: &str,
    provider: ProviderKind,
) -> CommandResult<Option<String>> {
    let vault = svc.require()?;
    let mut spellings = vec![endpoint.to_string()];
    if provider == ProviderKind::Google {
        let openai = format!("{GOOGLE_ENDPOINT}/openai");
        spellings.push(if endpoint == GOOGLE_ENDPOINT {
            openai
        } else {
            GOOGLE_ENDPOINT.to_string()
        });
    }
    for spelling in spellings {
        if let Some(key) = vault.model_key_at(&spelling)? {
            return Ok(Some(key));
        }
    }
    Ok(None)
}

fn endpoint_host(endpoint: &str) -> String {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default()
}

/// Whose list this is, by the address's host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProviderKind {
    OpenAi,
    Google,
    Anthropic,
    OpenRouter,
    Other,
}

impl ProviderKind {
    fn of(host: &str) -> Self {
        match host {
            "api.openai.com" => Self::OpenAi,
            "generativelanguage.googleapis.com" => Self::Google,
            "api.anthropic.com" => Self::Anthropic,
            "openrouter.ai" => Self::OpenRouter,
            _ => Self::Other,
        }
    }

    /// OpenRouter lists without one and a server of one's own may need none;
    /// the three companies' own lists are for their customers.
    fn needs_key(self) -> bool {
        matches!(self, Self::OpenAi | Self::Google | Self::Anthropic)
    }
}

fn openrouter_modality(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Chat => "text",
        ModelKind::Decision => "decisions",
        ModelKind::Transcription => "transcription",
        ModelKind::Speech => "speech",
        ModelKind::Image => "image",
    }
}

/// What a provider's list says, as the choices of `kind`, in the provider's
/// order with dated snapshots after their alias.
fn choices_from(provider: ProviderKind, kind: ModelKind, json: &Value) -> Vec<ModelChoice> {
    let rows = |key: &str| json.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut found: Vec<ModelChoice> = Vec::new();
    match provider {
        ProviderKind::OpenAi | ProviderKind::Other => {
            for row in rows("data") {
                let Some(id) = text(&row, "id") else { continue };
                let wanted = match provider {
                    ProviderKind::OpenAi => classify_openai(id) == Some(kind),
                    _ => true,
                };
                if wanted {
                    found.push(ModelChoice { id: id.into(), name: id.into(), voices: Vec::new() });
                }
            }
        }
        ProviderKind::Google => {
            for row in rows("models") {
                let Some(name) = text(&row, "name") else { continue };
                let id = name.strip_prefix("models/").unwrap_or(name);
                if classify_google(id) == Some(kind) {
                    let shown = text(&row, "displayName").unwrap_or(id);
                    found.push(ModelChoice {
                        id: id.into(),
                        name: shown.into(),
                        voices: Vec::new(),
                    });
                }
            }
        }
        ProviderKind::Anthropic => {
            for row in rows("data") {
                let Some(id) = text(&row, "id") else { continue };
                let shown = text(&row, "display_name").unwrap_or(id);
                found.push(ModelChoice { id: id.into(), name: shown.into(), voices: Vec::new() });
            }
        }
        ProviderKind::OpenRouter => {
            for row in rows("data") {
                let Some(id) = text(&row, "id") else { continue };
                let voices = row
                    .get("supported_voices")
                    .and_then(Value::as_array)
                    .map(|v| v.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default();
                found.push(ModelChoice {
                    id: id.into(),
                    name: text(&row, "name").unwrap_or(id).into(),
                    voices,
                });
            }
        }
    }
    let mut seen = HashSet::new();
    found.retain(|c| seen.insert(c.id.clone()));
    snapshots_after_aliases(found)
}

fn text<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row.get(field).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

/// OpenAI's list has no modality, so a model is what its name says.
fn classify_openai(id: &str) -> Option<ModelKind> {
    let id = id.to_lowercase();
    if id.contains("transcribe") || id.contains("whisper") {
        return Some(ModelKind::Transcription);
    }
    if id.contains("tts") {
        return Some(ModelKind::Speech);
    }
    if id.starts_with("gpt-image") || id.starts_with("dall-e") {
        return Some(ModelKind::Image);
    }
    if id.contains("luna") {
        return Some(ModelKind::Decision);
    }
    let named_like_chat = id.starts_with("gpt-")
        || id
            .strip_prefix('o')
            .and_then(|rest| rest.chars().next())
            .is_some_and(|c| c.is_ascii_digit());
    let other = ["embedding", "moderation", "realtime", "audio", "search", "codex"];
    (named_like_chat && !other.iter().any(|w| id.contains(w))).then_some(ModelKind::Chat)
}

/// Google's list says what a model can do in terms that do not separate a
/// voice from a decision model, so the name does it here too.
fn classify_google(id: &str) -> Option<ModelKind> {
    let id = id.to_lowercase();
    if id.contains("decision") {
        return Some(ModelKind::Decision);
    }
    if id.contains("-tts") {
        return Some(ModelKind::Speech);
    }
    if id.contains("transcribe") {
        return Some(ModelKind::Transcription);
    }
    if id.contains("image") || id.contains("nano-banana") {
        return Some(ModelKind::Image);
    }
    let other = ["embedding", "live", "aqa"];
    (id.starts_with("gemini-") && !other.iter().any(|w| id.contains(w))).then_some(ModelKind::Chat)
}

/// `id` without a trailing date -- `-20250929`, `-2024-08-06` or `-0125` --
/// when it ends in one: the alias a snapshot is of.
fn undated(id: &str) -> Option<&str> {
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    let (head, tail) = id.rsplit_once('-')?;
    if digits(tail, 8) || digits(tail, 4) {
        // A year on its own (`-2024`) is not a date; `-0125` is a month and
        // a day, and a year then follows nothing.
        if digits(tail, 4)
            && tail.starts_with("20")
            && tail[2..4].parse::<u32>().is_ok_and(|n| n > 12)
        {
            return None;
        }
        return Some(head);
    }
    if digits(tail, 2) {
        let (head, month) = head.rsplit_once('-')?;
        let (head, year) = head.rsplit_once('-')?;
        if digits(month, 2) && digits(year, 4) {
            return Some(head);
        }
    }
    None
}

/// The provider's order, except that a dated snapshot comes after its alias
/// (and its sibling snapshots) rather than wherever it was listed; one whose
/// alias is not in the list stays where it was.
fn snapshots_after_aliases(list: Vec<ModelChoice>) -> Vec<ModelChoice> {
    let aliases: HashSet<String> =
        list.iter().filter(|c| undated(&c.id).is_none()).map(|c| c.id.clone()).collect();
    let mut snapshots: Vec<ModelChoice> = Vec::new();
    let mut ordered: Vec<ModelChoice> = Vec::new();
    for choice in list {
        match undated(&choice.id) {
            Some(alias) if aliases.contains(alias) => snapshots.push(choice),
            _ => ordered.push(choice),
        }
    }
    let mut out = Vec::new();
    for choice in ordered {
        let id = choice.id.clone();
        let dated = undated(&id).is_some();
        out.push(choice);
        if !dated {
            let (mine, rest): (Vec<_>, Vec<_>) =
                snapshots.into_iter().partition(|s| undated(&s.id) == Some(id.as_str()));
            out.extend(mine);
            snapshots = rest;
        }
    }
    out
}

/// This machine's memory, processors and cards.
pub fn machine_info() -> MachineInfo {
    MachineInfo {
        memory_bytes: total_memory(),
        cpus: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
        gpus: gpus(),
    }
}

/// `MemTotal` from `/proc/meminfo`, which is in kibibytes.
#[cfg(target_os = "linux")]
fn total_memory() -> Option<u64> {
    memtotal(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(not(target_os = "linux"))]
fn total_memory() -> Option<u64> {
    None
}

#[cfg(any(target_os = "linux", test))]
fn memtotal(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(feature = "decisions")]
fn gpus() -> Vec<GpuInfo> {
    crate::local::llama::gpus()
        .into_iter()
        .map(|g| GpuInfo { name: g.name, free_bytes: g.free })
        .collect()
}

#[cfg(not(feature = "decisions"))]
fn gpus() -> Vec<GpuInfo> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ids(list: &[ModelChoice]) -> Vec<&str> {
        list.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn openai_models_are_sorted_into_kinds_by_name() {
        let list = json!({ "data": [
            {"id": "gpt-6.2-sol"}, {"id": "o4-mini"}, {"id": "gpt-4o-transcribe"},
            {"id": "whisper-1"}, {"id": "gpt-4o-mini-tts"}, {"id": "tts-1"},
            {"id": "gpt-image-1"}, {"id": "dall-e-3"}, {"id": "text-embedding-3-small"},
            {"id": "gpt-realtime"}, {"id": "gpt-5-search-api"}, {"id": "luna-2"},
            {"id": "omni-moderation-latest"}, {"id": "gpt-5-codex"}, {"id": "gpt-6.2-sol"},
        ]});
        let of = |kind| choices_from(ProviderKind::OpenAi, kind, &list);
        assert_eq!(ids(&of(ModelKind::Chat)), ["gpt-6.2-sol", "o4-mini"]);
        assert_eq!(ids(&of(ModelKind::Transcription)), ["gpt-4o-transcribe", "whisper-1"]);
        assert_eq!(ids(&of(ModelKind::Speech)), ["gpt-4o-mini-tts", "tts-1"]);
        assert_eq!(ids(&of(ModelKind::Image)), ["gpt-image-1", "dall-e-3"]);
        assert_eq!(ids(&of(ModelKind::Decision)), ["luna-2"]);
    }

    #[test]
    fn google_models_are_named_and_sorted_into_kinds() {
        let list = json!({ "models": [
            {"name": "models/gemini-3.8-pro", "displayName": "Gemini 3.8 Pro"},
            {"name": "models/gemini-3.8-flash-tts", "displayName": "Gemini 3.8 Flash TTS"},
            {"name": "models/gemini-3.8-flash-transcribe"},
            {"name": "models/gemini-3.8-flash-image"},
            {"name": "models/gemini-decisions-1"},
            {"name": "models/gemini-embedding-001"},
            {"name": "models/gemini-3.8-flash-live"},
            {"name": "models/aqa"},
        ]});
        let of = |kind| choices_from(ProviderKind::Google, kind, &list);
        let chat = of(ModelKind::Chat);
        assert_eq!(ids(&chat), ["gemini-3.8-pro"]);
        assert_eq!(chat[0].name, "Gemini 3.8 Pro");
        assert_eq!(ids(&of(ModelKind::Speech)), ["gemini-3.8-flash-tts"]);
        assert_eq!(ids(&of(ModelKind::Transcription)), ["gemini-3.8-flash-transcribe"]);
        assert_eq!(ids(&of(ModelKind::Image)), ["gemini-3.8-flash-image"]);
        assert_eq!(ids(&of(ModelKind::Decision)), ["gemini-decisions-1"]);
        assert_eq!(of(ModelKind::Transcription)[0].name, "gemini-3.8-flash-transcribe");
    }

    #[test]
    fn anthropic_and_openrouter_lists_keep_their_names_and_voices() {
        let anthropic =
            json!({ "data": [{"id": "claude-sonnet-5-5", "display_name": "Claude Sonnet 5.5"}] });
        let list = choices_from(ProviderKind::Anthropic, ModelKind::Chat, &anthropic);
        assert_eq!(
            (list[0].id.as_str(), list[0].name.as_str()),
            ("claude-sonnet-5-5", "Claude Sonnet 5.5")
        );

        let router = json!({ "data": [
            {"id": "x/voice", "name": "Voice", "supported_voices": ["alloy", "nova"]},
            {"id": "x/plain"},
        ]});
        let list = choices_from(ProviderKind::OpenRouter, ModelKind::Speech, &router);
        assert_eq!(list[0].voices, ["alloy", "nova"]);
        assert_eq!(list[1].name, "x/plain");
    }

    #[test]
    fn a_server_of_one_s_own_is_read_as_openai_shaped() {
        let list = json!({ "data": [{"id": "qwen3:32b"}, {"id": "qwen3:32b"}, {"id": "llama3"}] });
        let list = choices_from(ProviderKind::Other, ModelKind::Chat, &list);
        assert_eq!(ids(&list), ["qwen3:32b", "llama3"], "deduplicated");
        assert_eq!(ProviderKind::of("localhost"), ProviderKind::Other);
        assert_eq!(ProviderKind::of("openrouter.ai"), ProviderKind::OpenRouter);
    }

    #[test]
    fn a_dated_snapshot_follows_its_alias() {
        let choice = |id: &str| ModelChoice { id: id.into(), name: id.into(), voices: vec![] };
        let list = [
            "gpt-4o-2024-08-06",
            "gpt-4o",
            "claude-x-20250929",
            "o3",
            "gpt-4o-0513",
            "claude-x",
            "orphan-20240101",
        ]
        .map(choice)
        .to_vec();
        let ordered = snapshots_after_aliases(list);
        assert_eq!(
            ids(&ordered),
            [
                "gpt-4o",
                "gpt-4o-2024-08-06",
                "gpt-4o-0513",
                "o3",
                "claude-x",
                "claude-x-20250929",
                "orphan-20240101"
            ]
        );
        assert_eq!(undated("gpt-4o-2024-08-06"), Some("gpt-4o"));
        assert_eq!(undated("claude-x-20250929"), Some("claude-x"));
        assert_eq!(undated("gpt-5.1"), None);
        assert_eq!(undated("model-2025"), None);
    }

    #[test]
    fn memory_is_read_from_meminfo_in_bytes() {
        assert_eq!(memtotal("MemTotal:       16384 kB\nMemFree: 1 kB\n"), Some(16384 * 1024));
        assert_eq!(memtotal("nothing"), None);
        assert!(machine_info().cpus >= 1);
    }
}
