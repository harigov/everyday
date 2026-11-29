//! What each person on a shared server has used of the server's models, and
//! how much of it they may use.
//!
//! On a server holding several people's vaults the administrator pays for
//! the models none of them set up themselves (see
//! [`SharedModels`](crate::llm::SharedModels)). This module is the language
//! the meter, the ledger and the limits speak: what one request adds up to
//! ([`Counts`]), what a person may use in a month ([`Caps`]), the refusal
//! ([`QuotaReached`]), and the one seam the layer that actually sends a
//! request holds ([`Meter`], over a [`UsageSink`]).
//!
//! Counts only, never content: a request adds to a tally and nothing about
//! what was asked or answered is kept, so the administrator can see how much
//! was used without being able to read anything.
//!
//! A personal installation never has a meter: every access it builds carries
//! `meter: None`, and none of this is consulted. Only the shared door on a
//! multi-user server stamps one on, and only for a model that costs money --
//! a model on this machine is neither metered nor capped.

use crate::id::UserId;
use crate::llm::ModelTier;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

/// Which model a request used, as the limits tell them apart: the three
/// language tiers, and the four other things the server pays for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Large,
    Medium,
    Small,
    /// The decision model that sorts and files.
    Decision,
    /// Speech to text.
    Speech,
    /// Text to speech.
    Voice,
    /// Pictures.
    Image,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Kind::Large,
        Kind::Medium,
        Kind::Small,
        Kind::Decision,
        Kind::Speech,
        Kind::Voice,
        Kind::Image,
    ];

    /// Whether this is one of the three language tiers, the ones counted in
    /// tokens.
    pub fn is_chat(self) -> bool {
        matches!(self, Kind::Large | Kind::Medium | Kind::Small)
    }

    /// How a sentence to a person names it.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Large => "Large model",
            Kind::Medium => "Medium model",
            Kind::Small => "Small model",
            Kind::Decision => "decision model",
            Kind::Speech => "speech recognition",
            Kind::Voice => "voice",
            Kind::Image => "picture maker",
        }
    }
}

impl From<ModelTier> for Kind {
    fn from(tier: ModelTier) -> Self {
        match tier {
            ModelTier::Large => Kind::Large,
            ModelTier::Medium => Kind::Medium,
            ModelTier::Small => Kind::Small,
        }
    }
}

/// What a limit counts: the unit a cap is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    /// Weighted tokens -- [`Counts::chat_units`].
    Units,
    /// Weighted tokens of requests sent at the highest reasoning effort,
    /// over every language tier: what caps the nightly dreams alone.
    Heavy,
    Requests,
    Seconds,
    Chars,
    Images,
}

/// What one request, or a day, or a month adds up to. Every field is
/// optional on the wire so a newer build can add one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct Counts {
    pub requests: u64,
    /// Fresh prompt tokens: the prompt less what was read from the cache.
    pub input_tokens: u64,
    /// Prompt tokens the provider read from its cache.
    pub cached_tokens: u64,
    /// Completion tokens, which include any reasoning.
    pub output_tokens: u64,
    /// [`Counts::chat_units`] of the requests sent at the highest reasoning
    /// effort: a subset of the figures above, not an addition to them.
    pub heavy_units: u64,
    /// Milliseconds of audio sent to be recognised.
    pub audio_ms: u64,
    /// Characters sent to be spoken.
    pub chars: u64,
    pub images: u64,
    /// Requests whose tokens were estimated because the provider reported
    /// none.
    pub estimated: u64,
    /// Millionths of a dollar, when the provider says what a request cost.
    /// Shown, not capped.
    pub cost_micros: u64,
}

impl Counts {
    /// The one number a language tier is capped in: fresh input and output
    /// tokens at face value, and a cached read at a tenth, which is about
    /// what providers charge for it.
    pub fn chat_units(&self) -> u64 {
        self.input_tokens.saturating_add(self.output_tokens).saturating_add(self.cached_tokens / 10)
    }

    /// Add `other` to this, saturating.
    pub fn add(&mut self, other: &Counts) {
        self.requests = self.requests.saturating_add(other.requests);
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(other.cached_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.heavy_units = self.heavy_units.saturating_add(other.heavy_units);
        self.audio_ms = self.audio_ms.saturating_add(other.audio_ms);
        self.chars = self.chars.saturating_add(other.chars);
        self.images = self.images.saturating_add(other.images);
        self.estimated = self.estimated.saturating_add(other.estimated);
        self.cost_micros = self.cost_micros.saturating_add(other.cost_micros);
    }

    /// How much of a limit counted in `metric` these have used.
    pub fn used(&self, metric: Metric) -> u64 {
        match metric {
            Metric::Units => self.chat_units(),
            Metric::Heavy => self.heavy_units,
            Metric::Requests => self.requests,
            Metric::Seconds => self.audio_ms / 1000,
            Metric::Chars => self.chars,
            Metric::Images => self.images,
        }
    }

    /// Whether nothing at all has been counted.
    pub fn is_empty(&self) -> bool {
        *self == Counts::default()
    }
}

/// A month's limits. `None` is no limit. A person's own `Caps` replaces the
/// server's default as a whole, never field by field, so that "no limit"
/// can be given to one person by clearing a field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct Caps {
    pub large_units: Option<u64>,
    pub medium_units: Option<u64>,
    pub small_units: Option<u64>,
    /// Units of requests sent at the highest reasoning effort, whichever
    /// language tier they went to.
    pub heavy_units: Option<u64>,
    pub decision_requests: Option<u64>,
    pub speech_seconds: Option<u64>,
    pub voice_chars: Option<u64>,
    pub images: Option<u64>,
}

impl Caps {
    /// The limits a request of `kind` is checked against, each with the
    /// metric it is counted in. `heavy` adds the limit on heavy work, which
    /// only a request sent at the highest reasoning effort is subject to.
    pub fn limit(&self, kind: Kind, heavy: bool) -> Vec<(Metric, u64)> {
        let mut out = Vec::new();
        let own = match kind {
            Kind::Large => self.large_units.map(|c| (Metric::Units, c)),
            Kind::Medium => self.medium_units.map(|c| (Metric::Units, c)),
            Kind::Small => self.small_units.map(|c| (Metric::Units, c)),
            Kind::Decision => self.decision_requests.map(|c| (Metric::Requests, c)),
            Kind::Speech => self.speech_seconds.map(|c| (Metric::Seconds, c)),
            Kind::Voice => self.voice_chars.map(|c| (Metric::Chars, c)),
            Kind::Image => self.images.map(|c| (Metric::Images, c)),
        };
        out.extend(own);
        if heavy && kind.is_chat() {
            out.extend(self.heavy_units.map(|c| (Metric::Heavy, c)));
        }
        out
    }

    /// The limit on `kind` alone, for showing a bar: its own metric and cap.
    pub fn cap_of(&self, kind: Kind) -> Option<(Metric, u64)> {
        self.limit(kind, false).into_iter().next()
    }

    /// Whether no limit is set at all.
    pub fn is_unlimited(&self) -> bool {
        *self == Caps::default()
    }
}

/// The text a refusal starts with, which survives a trip through an error
/// that is only a string -- see [`is_quota_text`].
pub const QUOTA_MARK: &str = "quota_reached:";

/// A request was refused because the person's share of the server's models
/// is used up for the month.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaReached {
    pub kind: Kind,
    pub metric: Metric,
    pub used: u64,
    pub cap: u64,
    /// RFC 3339: the first of next month, 00:00 UTC.
    pub resets_at: String,
}

impl QuotaReached {
    /// The sentence a person reads. Plain, with no code in it, and chosen so
    /// that none of the substrings the interface's error friendliness looks
    /// for ("connect", "rate limit", and the like) appear.
    pub fn plain(&self) -> String {
        let what = match self.metric {
            Metric::Heavy => "deep thinking".to_string(),
            _ => self.kind.label().to_string(),
        };
        let when = match month_and_day(&self.resets_at) {
            Some((m, d)) => format!("It starts again on {d} {m}."),
            None => "It starts again next month.".to_string(),
        };
        format!(
            "Your share of the server's {what} for this month is used up. {when} \
             Ask the administrator if you need more."
        )
    }
}

impl fmt::Display for QuotaReached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{QUOTA_MARK} {}", self.plain())
    }
}

impl std::error::Error for QuotaReached {}

/// Whether an error's text is a [`QuotaReached`]'s. A rig error carries only
/// the text of what went wrong, so the mark is how a refusal is told apart
/// from any other failure after the type is gone.
pub fn is_quota_text(s: &str) -> bool {
    s.contains(QUOTA_MARK)
}

/// The sentence in a [`QuotaReached`]'s text, with the mark and anything a
/// wrapper put before it taken off.
pub fn plain_from_text(s: &str) -> Option<&str> {
    let at = s.find(QUOTA_MARK)?;
    let rest = s[at + QUOTA_MARK.len()..].trim();
    let rest = rest.lines().next().unwrap_or("").trim();
    if rest.is_empty() { None } else { Some(rest) }
}

/// "2026-12-01T00:00:00Z" as ("December", 1).
fn month_and_day(rfc3339: &str) -> Option<(&'static str, u32)> {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let m: usize = rfc3339.get(5..7)?.parse().ok()?;
    let d: u32 = rfc3339.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    Some((NAMES[m - 1], d))
}

/// When a month's counts start again: the first of the month after
/// `month` ("2026-11"), 00:00 UTC, RFC 3339. `None` for anything that is
/// not `YYYY-MM`.
pub fn resets_at(month: &str) -> Option<String> {
    let (y, m) = month.split_once('-')?;
    if y.len() != 4 || m.len() != 2 {
        return None;
    }
    let y: u32 = y.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if !(1..=12).contains(&m) {
        return None;
    }
    let (y, m) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    Some(format!("{y:04}-{m:02}-01T00:00:00Z"))
}

/// Where a request's usage is checked and added up. The server's ledger
/// implements it; everything else holds it only through a [`Meter`].
pub trait UsageSink: Send + Sync {
    /// May `who` send another request of `kind`? In memory and quick: it is
    /// asked before every request. `heavy` is whether the request is sent at
    /// the highest reasoning effort.
    fn admit(&self, who: &UserId, kind: Kind, heavy: bool) -> Result<(), QuotaReached>;
    /// Add what a request came to to today's count.
    fn record(&self, who: &UserId, kind: Kind, counts: &Counts);
    /// What `who` has used this month, against their limits.
    fn summary(&self, who: &UserId) -> UsageSummary;
}

/// One person's one kind of model, bound to the ledger: what the layer that
/// sends a request holds, and all it needs. Cheap to clone.
#[derive(Clone)]
pub struct Meter {
    sink: Arc<dyn UsageSink>,
    who: UserId,
    pub kind: Kind,
}

impl Meter {
    pub fn new(sink: Arc<dyn UsageSink>, who: UserId, kind: Kind) -> Self {
        Self { sink, who, kind }
    }

    /// Whom this counts for.
    pub fn who(&self) -> &UserId {
        &self.who
    }

    /// Ask before a request goes out. `heavy`: sent at the highest
    /// reasoning effort.
    pub fn admit(&self, heavy: bool) -> Result<(), QuotaReached> {
        self.sink.admit(&self.who, self.kind, heavy)
    }

    /// Count a request after it has been answered, or has failed.
    pub fn record(&self, counts: &Counts) {
        self.sink.record(&self.who, self.kind, counts);
    }
}

/// Prints the kind and nothing else: the sink is the server's, and a debug
/// line is no place for it.
impl fmt::Debug for Meter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Meter").field("kind", &self.kind).finish()
    }
}

/// One kind's use this month against its limit, in the limit's own unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KindUsage {
    pub kind: Kind,
    pub counts: Counts,
    /// `counts` in `metric`'s unit.
    pub used: u64,
    /// The limit, `None` for none.
    pub cap: Option<u64>,
    pub metric: Metric,
}

/// What a person has used this month, against their limits: what they see
/// in Settings. Built from their own id by the ledger, never from anything a
/// request says, so nobody reads another's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct UsageSummary {
    /// Whether the server's models are in play at all. `false` on a
    /// personal installation, where the interface shows nothing.
    pub shared: bool,
    /// "2026-11", UTC.
    pub month: String,
    /// RFC 3339: when the counts start again.
    pub resets_at: String,
    pub kinds: Vec<KindUsage>,
    /// Heavy work (the highest reasoning effort) over every language tier,
    /// against its own limit.
    pub heavy_used: u64,
    pub heavy_cap: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn a_cached_read_counts_a_tenth() {
        let c = Counts {
            input_tokens: 100,
            output_tokens: 50,
            cached_tokens: 1000,
            ..Default::default()
        };
        assert_eq!(c.chat_units(), 250);
    }

    #[test]
    fn adding_sums_every_field_and_saturates() {
        let mut a = Counts { requests: 1, chars: u64::MAX, images: 2, ..Default::default() };
        let b = Counts { requests: 2, chars: 5, audio_ms: 3000, ..Default::default() };
        a.add(&b);
        assert_eq!(a.requests, 3);
        assert_eq!(a.chars, u64::MAX);
        assert_eq!(a.images, 2);
        assert_eq!(a.used(Metric::Seconds), 3);
    }

    #[test]
    fn a_cap_applies_to_its_own_kind_and_heavy_adds_one() {
        let caps = Caps {
            large_units: Some(100),
            heavy_units: Some(40),
            voice_chars: Some(7),
            ..Default::default()
        };
        assert_eq!(caps.limit(Kind::Large, false), vec![(Metric::Units, 100)]);
        assert_eq!(caps.limit(Kind::Large, true), vec![(Metric::Units, 100), (Metric::Heavy, 40)]);
        // Heavy work is a language-tier idea.
        assert_eq!(caps.limit(Kind::Voice, true), vec![(Metric::Chars, 7)]);
        assert!(caps.limit(Kind::Medium, false).is_empty());
        assert!(caps.limit(Kind::Image, true).is_empty());
        assert_eq!(caps.cap_of(Kind::Voice), Some((Metric::Chars, 7)));
        assert!(Caps::default().is_unlimited());
        assert!(!caps.is_unlimited());
    }

    #[test]
    fn caps_read_with_fields_missing_and_ignore_new_ones() {
        let caps: Caps = serde_json::from_str(r#"{"largeUnits":5,"somethingNewer":1}"#).unwrap();
        assert_eq!(caps.large_units, Some(5));
        assert_eq!(caps.images, None);
        let counts: Counts = serde_json::from_str(r#"{"requests":3}"#).unwrap();
        assert_eq!(counts.requests, 3);
        assert_eq!(counts.chars, 0);
    }

    #[test]
    fn the_resets_date_is_the_first_of_next_month() {
        assert_eq!(resets_at("2026-11").as_deref(), Some("2026-12-01T00:00:00Z"));
        assert_eq!(resets_at("2026-12").as_deref(), Some("2027-01-01T00:00:00Z"));
        assert_eq!(resets_at("2026-13"), None);
        assert_eq!(resets_at("nonsense"), None);
    }

    fn reached(kind: Kind, metric: Metric) -> QuotaReached {
        QuotaReached { kind, metric, used: 10, cap: 10, resets_at: "2026-12-01T00:00:00Z".into() }
    }

    #[test]
    fn the_refusal_reads_plainly_and_carries_the_mark() {
        let q = reached(Kind::Large, Metric::Units);
        let text = q.to_string();
        assert!(text.starts_with(QUOTA_MARK));
        assert!(is_quota_text(&text));
        assert_eq!(
            plain_from_text(&text),
            Some(
                "Your share of the server's Large model for this month is used up. \
                 It starts again on 1 December. Ask the administrator if you need more."
            )
        );
        let lower = text.to_lowercase();
        for banned in ["connect", "429", "rate limit", "404"] {
            assert!(!lower.contains(banned), "{banned}");
        }
        assert!(reached(Kind::Medium, Metric::Heavy).plain().contains("deep thinking"));
    }

    #[test]
    fn the_sentence_is_found_inside_a_wrapped_error() {
        let q = reached(Kind::Voice, Metric::Chars).to_string();
        let wrapped = format!("HttpError: Instance error: {q}\nmore");
        assert!(is_quota_text(&wrapped));
        assert_eq!(
            plain_from_text(&wrapped),
            Some(reached(Kind::Voice, Metric::Chars).plain().as_str())
        );
        assert_eq!(plain_from_text("some other failure"), None);
        assert_eq!(plain_from_text("quota_reached:"), None);
    }

    #[test]
    fn a_tier_names_its_kind() {
        assert_eq!(Kind::from(ModelTier::Large), Kind::Large);
        assert_eq!(Kind::from(ModelTier::Small), Kind::Small);
        assert!(Kind::Small.is_chat());
        assert!(!Kind::Image.is_chat());
        assert_eq!(Kind::ALL.len(), 7);
        assert_eq!(serde_json::to_value(Kind::Decision).unwrap(), "decision");
    }

    struct Tally(Mutex<Vec<(Kind, u64)>>);
    impl UsageSink for Tally {
        fn admit(&self, _: &UserId, kind: Kind, _: bool) -> Result<(), QuotaReached> {
            if kind == Kind::Image { Err(reached(kind, Metric::Images)) } else { Ok(()) }
        }
        fn record(&self, _: &UserId, kind: Kind, counts: &Counts) {
            self.0.lock().unwrap().push((kind, counts.requests));
        }
        fn summary(&self, _: &UserId) -> UsageSummary {
            UsageSummary::default()
        }
    }

    #[test]
    fn a_meter_asks_and_records_for_its_own_kind_and_prints_no_sink() {
        let sink = Arc::new(Tally(Mutex::new(Vec::new())));
        let who = UserId::new();
        let meter = Meter::new(sink.clone(), who, Kind::Small);
        assert!(meter.admit(false).is_ok());
        meter.record(&Counts { requests: 1, ..Default::default() });
        assert_eq!(sink.0.lock().unwrap().as_slice(), &[(Kind::Small, 1)]);
        assert!(Meter::new(sink, who, Kind::Image).admit(false).is_err());
        assert_eq!(format!("{meter:?}"), "Meter { kind: Small }");
        assert_eq!(meter.who(), &who);
    }

    #[test]
    fn the_error_has_its_own_code_and_shows_the_sentence_as_it_is() {
        let q = reached(Kind::Small, Metric::Units);
        let e = crate::error::Error::QuotaReached(q.to_string());
        assert_eq!(e.code(), "quota_reached");
        assert_eq!(e.to_string(), q.to_string());
    }

    #[test]
    fn a_default_summary_is_not_shared() {
        let s = UsageSummary::default();
        assert!(!s.shared);
        assert!(s.kinds.is_empty());
    }
}
