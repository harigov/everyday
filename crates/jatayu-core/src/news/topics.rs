//! An episode's topics and its ads: where the conversation turns to
//! something new, and the stretches that are somebody's paid message -- so
//! the player can show what is being talked about, jump from one topic to the
//! next, and step over an ad. See `docs/plans/podcast-topics.md`.
//!
//! # Where they come from
//!
//! The recording's own chapters, when the publisher put them in the file (an
//! MP3's ID3 `CHAP` frames, an M4A's chapter track): free, and the
//! publisher's own words. A chapter whose title says it is a sponsor's
//! ([`is_sponsor_title`]) is an ad ([`from_chapters`]).
//!
//! Otherwise the Small model reads the transcript, which is shown to it as
//! numbered lines ([`lines_of`], [`numbered`]) -- a sentence or a few, with
//! the time each begins worked out from where it falls in its paragraph --
//! and answers with line numbers, never times ([`RawAnswer`]): the house rule
//! that a model names a numbered thing rather than invent an identifier, and
//! the reason the times are exact to the line. [`from_answer`] maps the
//! numbers back and [`tidy`] keeps only what makes sense.
//!
//! Only an episode somebody is listening to is ever asked about, and only
//! once per transcript: the service's rules, in `jatayu-service::news::topics`.
//!
//! # Where they are kept
//!
//! On the story ([`super::Story::topics`]), sealed with it, written only
//! through [`crate::Vault::update_story_topics`] -- a refresh's stale copy of a
//! story never carries them away. A story has topics only while it has files
//! (the store's invariant), so the copy a refresh holds is never the one kept.
//!
//! Everything here is pure: no file, no socket, no model.

use crate::id::FileId;
use crate::news::transcript::TimedText;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The most topics kept for one episode.
pub const MAX_TOPICS: usize = 60;
/// The most ads kept for one episode.
pub const MAX_ADS: usize = 30;
/// A topic shorter than this is folded into the one before it: a jump list
/// of thirty-second topics is no help.
pub const MIN_TOPIC_MS: u64 = 45_000;
/// An ad shorter than this is not one worth a button.
pub const MIN_AD_MS: u64 = 8_000;
/// An "ad" longer than this is a misreading -- a long conversation about a
/// product, not a sponsor's read -- and is dropped rather than skipped.
pub const MAX_AD_MS: u64 = 8 * 60_000;
/// Two ads this close together are one break.
pub const AD_JOIN_MS: u64 = 5_000;
/// Ads covering more than this share of an episode are taken for a
/// misreading of the whole, and none is kept.
pub const MAX_AD_SHARE: f32 = 0.4;
/// The longest title kept, in characters.
pub const TITLE_CHARS: usize = 80;
/// How long a line shown to the model runs at most, in milliseconds: a
/// sentence or a few, so an ad's edges fall within a few seconds.
pub const LINE_MS: u64 = 20_000;
/// How fast speech goes, in characters a second, where nothing says how long
/// a paragraph lasted (the last one in a transcript).
pub const SPEECH_CHARS_PER_S: u64 = 15;

/// What an episode's topics were made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TopicsOrigin {
    /// The chapters the publisher put in the recording.
    Chapters,
    /// The Small model, reading the transcript.
    Model,
}

/// One topic: where it begins, and what it is about. It runs until the next
/// begins, the last to the end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    pub start_ms: u64,
    /// A few words, as a chapter is titled. At most [`TITLE_CHARS`].
    pub title: String,
}

/// One stretch of advertising.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AdBreak {
    pub start_ms: u64,
    /// Where the show itself carries on.
    pub end_ms: u64,
    /// Who it is for, when that was said. Empty when not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sponsor: String,
}

impl AdBreak {
    pub fn len_ms(&self) -> u64 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    /// Whether `ms` falls inside it.
    pub fn holds(&self, ms: u64) -> bool {
        self.start_ms <= ms && ms < self.end_ms
    }
}

/// An episode's topics and ads, as kept on its story.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct EpisodeTopics {
    /// In order, the first from the start. Never empty.
    pub topics: Vec<Topic>,
    /// In order, none overlapping.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ads: Vec<AdBreak>,
    pub origin: TopicsOrigin,
    /// The file they were read from: the transcript, for the model's; the
    /// recording, for its own chapters. A transcript made again is a new
    /// file, and the topics of the old one are stale ([`Self::stale_for`]).
    pub from: FileId,
    pub made_at: Timestamp,
}

impl EpisodeTopics {
    /// Which topic is playing at `ms`: the last that began at or before it.
    pub fn topic_at(&self, ms: u64) -> Option<usize> {
        let _ = ms;
        None
    }

    /// The ad playing at `ms`, if one is.
    pub fn ad_at(&self, ms: u64) -> Option<&AdBreak> {
        self.ads.iter().find(|ad| ad.holds(ms))
    }

    /// Whether these were made from something the story no longer has: the
    /// model's from a transcript since made again. The recording's own
    /// chapters are never stale -- a file downloaded again is the same
    /// episode.
    pub fn stale_for(&self, transcript: Option<FileId>) -> bool {
        let _ = transcript;
        false
    }
}

// ── What the model is shown ──────────────────────────────────────────────

/// One numbered line of a transcript as the model sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// When it begins: its paragraph's time, or a time worked out from where
    /// it falls in the paragraph.
    pub start_ms: u64,
    /// Whether it is the first of its paragraph: its time is the
    /// transcript's own, and is shown.
    pub first: bool,
    pub text: String,
}

/// The transcript's paragraphs cut into lines of a sentence or a few, none
/// running past [`LINE_MS`] unless one sentence does, each timed by where it
/// falls in its paragraph -- the paragraph's time spread over its characters,
/// the last paragraph's at [`SPEECH_CHARS_PER_S`] and never past
/// `duration_ms`. A speaker label stays in front of the paragraph's first
/// line.
pub fn lines_of(paragraphs: &[TimedText], duration_ms: Option<u64>) -> Vec<Line> {
    let _ = duration_ms;
    paragraphs
        .iter()
        .map(|p| Line { start_ms: p.start_ms, first: true, text: p.text.clone() })
        .collect()
}

/// `lines[range]` as the model reads them: one to a line, numbered from 1 by
/// their place in `lines`, the first line of a paragraph with its time --
/// `12 [00:04:05] text`, `13 text`.
pub fn numbered(lines: &[Line], range: std::ops::Range<usize>) -> String {
    let _ = (lines, range);
    String::new()
}

/// `lines` cut into consecutive ranges of at most `max_chars` of text each,
/// on whole lines: what one ask can take. Every line is in exactly one.
pub fn pieces(lines: &[Line], max_chars: usize) -> Vec<std::ops::Range<usize>> {
    let _ = max_chars;
    // One range over the whole transcript until pieces are cut on `max_chars`.
    // Not `vec![0..len]`: that reads as the integers in the range.
    let mut pieces = Vec::new();
    if !lines.is_empty() {
        pieces.push(0..lines.len());
    }
    pieces
}

/// What the model answers: line numbers (from 1, as [`numbered`] shows them)
/// and words. Read from its JSON by the service; anything malformed is left
/// out there.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawAnswer {
    /// `(line, title)`: a topic begins at that line.
    pub topics: Vec<(usize, String)>,
    /// `(first line of the ad, first line after it, sponsor)`. The second is
    /// `None` when the ad runs to the end.
    pub ads: Vec<(usize, Option<usize>, String)>,
}

/// The model's answer as times: each number mapped to its line's start, a
/// number that is no line left out. Not tidied: see [`tidy`].
pub fn from_answer(
    answer: &RawAnswer,
    lines: &[Line],
    duration_ms: Option<u64>,
) -> (Vec<Topic>, Vec<AdBreak>) {
    let _ = (answer, lines, duration_ms);
    (Vec::new(), Vec::new())
}

/// Topics and ads that make sense together:
///
/// - titles made one line, cut to [`TITLE_CHARS`], empty ones dropped;
/// - topics in order, one to a start, none past the end; the first moved to
///   the start of the episode; one shorter than [`MIN_TOPIC_MS`] folded into
///   the one before it; at most [`MAX_TOPICS`];
/// - ads in order, inside the episode, shorter than [`MIN_AD_MS`] or longer
///   than [`MAX_AD_MS`] dropped, overlapping or within [`AD_JOIN_MS`] joined,
///   at most [`MAX_ADS`] -- and none at all when they would cover more than
///   [`MAX_AD_SHARE`] of it;
/// - a topic that begins inside an ad moved to where the ad ends, so jumping
///   to a topic never lands in one.
pub fn tidy(
    topics: Vec<Topic>,
    ads: Vec<AdBreak>,
    duration_ms: Option<u64>,
) -> (Vec<Topic>, Vec<AdBreak>) {
    let _ = duration_ms;
    (topics, ads)
}

/// Whether a chapter's title says it is a sponsor's: "Sponsor: Acme",
/// "Ad break", "Advertisement", "This episode is brought to you by…".
pub fn is_sponsor_title(title: &str) -> bool {
    let _ = title;
    false
}

/// A recording's own chapters as topics and ads: a sponsor's chapter
/// ([`is_sponsor_title`]) is an ad that runs to the next chapter, every other
/// chapter a topic; then [`tidy`]. `chapters` are `(start_ms, title)`, in
/// any order.
pub fn from_chapters(
    chapters: &[(u64, String)],
    duration_ms: Option<u64>,
) -> (Vec<Topic>, Vec<AdBreak>) {
    let _ = (chapters, duration_ms);
    (Vec::new(), Vec::new())
}
