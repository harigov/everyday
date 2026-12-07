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
use crate::news::transcript::{TimedText, format_clock};
use crate::text::one_line;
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
/// The longest sponsor's name kept, in characters: a name, not a read.
const SPONSOR_CHARS: usize = 60;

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
    /// In order, the first from the start -- or, when the episode opens
    /// with an ad, from where that ad ends ([`tidy`]). Never empty.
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
        // `topics` is in order, so the ones begun by `ms` are a prefix.
        self.topics.partition_point(|topic| topic.start_ms <= ms).checked_sub(1)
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
        // A transcript gone altogether makes nothing stale: the topics still
        // describe the recording, and there is nothing newer to read.
        match self.origin {
            TopicsOrigin::Chapters => false,
            TopicsOrigin::Model => transcript.is_some_and(|file| file != self.from),
        }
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
    let mut lines = Vec::new();
    for (i, paragraph) in paragraphs.iter().enumerate() {
        // The blank lines between blocks typed in by hand are only space.
        let text = one_line(&paragraph.text);
        if text.is_empty() {
            continue;
        }
        let total = text.chars().count();
        let start = paragraph.start_ms;
        let end = paragraph_end(paragraph, total, paragraphs.get(i + 1), duration_ms);
        let at = |offset: usize| start + share(end - start, offset, total);
        // The label is not spoken, so it takes no time: it goes in front of
        // the first line once that line is timed.
        let mut label = paragraph
            .speaker
            .as_deref()
            .map(one_line)
            .filter(|name| !name.is_empty())
            .map(|name| format!("{name}: "));

        let said = sentences(&text);
        let mut open: Option<Line> = None;
        for (k, &(offset, sentence)) in said.iter().enumerate() {
            let ends = said.get(k + 1).map_or(end, |&(next, _)| at(next));
            match open.as_mut() {
                Some(line) if ends.saturating_sub(line.start_ms) <= LINE_MS => {
                    line.text.push(' ');
                    line.text.push_str(sentence);
                }
                _ => {
                    lines.extend(open.take());
                    let text = format!("{}{sentence}", label.take().unwrap_or_default());
                    open = Some(Line { start_ms: at(offset), first: k == 0, text });
                }
            }
        }
        lines.extend(open);
    }
    lines
}

/// Where `paragraph` ends, for spreading its time over its `chars`
/// characters: its own end when it has one, else -- the last paragraph of a
/// file, whose end nothing says -- as long as they take to say at
/// [`SPEECH_CHARS_PER_S`], stopping at the next paragraph and at the end of
/// the episode. Never before it begins.
fn paragraph_end(
    paragraph: &TimedText,
    chars: usize,
    next: Option<&TimedText>,
    duration_ms: Option<u64>,
) -> u64 {
    let start = paragraph.start_ms;
    if paragraph.end_ms > start {
        return paragraph.end_ms;
    }
    let mut end = start.saturating_add(speaking_ms(chars));
    if let Some(next) = next {
        end = end.min(next.start_ms);
    }
    if let Some(duration) = duration_ms {
        end = end.min(duration);
    }
    end.max(start)
}

/// How long `chars` characters take to say, at [`SPEECH_CHARS_PER_S`].
fn speaking_ms(chars: usize) -> u64 {
    u64::try_from(chars).unwrap_or(u64::MAX).saturating_mul(1000) / SPEECH_CHARS_PER_S
}

/// `offset` characters of `total` as the same share of `span` milliseconds.
fn share(span: u64, offset: usize, total: usize) -> u64 {
    if total == 0 {
        return 0;
    }
    let ms = u128::from(span) * offset as u128 / total as u128;
    u64::try_from(ms).unwrap_or(span)
}

/// Closing quotes and brackets that may stand after a sentence's stop.
const CLOSERS: [char; 6] = ['"', '\'', ')', ']', '\u{201d}', '\u{2019}'];

/// `text` -- on one line, single-spaced -- cut into sentences, each with how
/// many characters come before it. A sentence ends at a `.`, `!`, `?` or `…`,
/// and any closing quote after it, that a space follows; the stop stays with
/// it. "Mr. Smith" is two, which costs nothing: lines are a few sentences.
fn sentences(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let (mut from, mut from_chars) = (0, 0);
    let mut stopped = false;
    for (n, (at, c)) in text.char_indices().enumerate() {
        if c.is_whitespace() {
            if stopped {
                let sentence = text[from..at].trim();
                if !sentence.is_empty() {
                    out.push((from_chars, sentence));
                }
                from = at + c.len_utf8();
                from_chars = n + 1;
            }
            stopped = false;
        } else if matches!(c, '.' | '!' | '?' | '\u{2026}') {
            stopped = true;
        } else if !CLOSERS.contains(&c) {
            // A closing quote leaves a stop before it standing.
            stopped = false;
        }
    }
    let rest = text[from..].trim();
    if !rest.is_empty() {
        out.push((from_chars, rest));
    }
    out
}

/// `lines[range]` as the model reads them: one to a line, numbered from 1 by
/// their place in `lines`, the first line of a paragraph with its time --
/// `12 [00:04:05] text`, `13 text`.
pub fn numbered(lines: &[Line], range: std::ops::Range<usize>) -> String {
    let end = range.end.min(lines.len());
    let start = range.start.min(end);
    let mut out = Vec::with_capacity(end - start);
    for (n, line) in (start + 1..).zip(&lines[start..end]) {
        let text = one_line(&line.text);
        if line.first {
            out.push(format!("{n} [{}] {text}", format_clock(line.start_ms)));
        } else {
            out.push(format!("{n} {text}"));
        }
    }
    out.join("\n")
}

/// `lines` cut into consecutive ranges of at most `max_chars` of text each,
/// on whole lines: what one ask can take. Every line is in exactly one.
pub fn pieces(lines: &[Line], max_chars: usize) -> Vec<std::ops::Range<usize>> {
    // A line longer than a piece on its own still goes, as a piece of its
    // own: cutting it would hand the model half a sentence and a number that
    // means two places.
    let mut out = Vec::new();
    let (mut from, mut held) = (0, 0usize);
    for (i, line) in lines.iter().enumerate() {
        let chars = line.text.chars().count();
        if i > from && held.saturating_add(chars) > max_chars {
            out.push(from..i);
            (from, held) = (i, 0);
        }
        held = held.saturating_add(chars);
    }
    if from < lines.len() {
        out.push(from..lines.len());
    }
    out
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
    let start_of = |n: usize| Some(lines.get(n.checked_sub(1)?)?.start_ms);
    let topics: Vec<Topic> = answer
        .topics
        .iter()
        .filter_map(|(n, title)| Some(Topic { start_ms: start_of(*n)?, title: title.clone() }))
        .collect();

    // An ad said to run to the end runs to the end of the episode: its
    // length when known, else the last line's start and as long as that
    // line's words take to say.
    let episode_end = duration_ms.or_else(|| {
        let last = lines.last()?;
        Some(last.start_ms.saturating_add(speaking_ms(last.text.chars().count())))
    });
    let mut ads = Vec::new();
    for (from, resume, sponsor) in &answer.ads {
        let Some(start_ms) = start_of(*from) else { continue };
        // A number that is no line says nothing about where the ad ends, so
        // it is as good as none.
        let Some(end_ms) = resume.and_then(start_of).or(episode_end) else { continue };
        if end_ms > start_ms {
            ads.push(AdBreak { start_ms, end_ms, sponsor: sponsor.clone() });
        }
    }
    (topics, ads)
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
///   to a topic never lands in one -- the first too, when the episode opens
///   with an ad. Of two topics that then begin together, the one that began
///   there anyway is kept, and the rules above are applied again.
///
/// No topic may be left (an episode the model found nothing in, or one
/// that is all ads): the caller decides what that means. The ads are
/// answered either way.
pub fn tidy(
    topics: Vec<Topic>,
    ads: Vec<AdBreak>,
    duration_ms: Option<u64>,
) -> (Vec<Topic>, Vec<AdBreak>) {
    let ads = tidy_ads(ads, duration_ms);
    let before_end = |topic: &Topic| duration_ms.is_none_or(|end| topic.start_ms < end);

    let mut topics: Vec<Topic> = topics
        .into_iter()
        .map(|topic| Topic { title: clean(&topic.title, TITLE_CHARS), ..topic })
        .filter(|topic| !topic.title.is_empty() && before_end(topic))
        .collect();
    // A stable sort, so of two that begin together the first said is kept.
    topics.sort_by_key(|topic| topic.start_ms);
    topics.dedup_by_key(|topic| topic.start_ms);
    if let Some(first) = topics.first_mut() {
        first.start_ms = 0;
    }
    let mut topics = fold(topics, duration_ms);

    if !ads.is_empty() {
        for topic in &mut topics {
            if let Some(ad) = ads.iter().find(|ad| ad.holds(topic.start_ms)) {
                topic.start_ms = ad.end_ms;
            }
        }
        topics.sort_by_key(|topic| topic.start_ms);
        topics = last_of_each_start(topics);
        topics.retain(before_end);
        topics = fold(topics, duration_ms);
    }
    topics.truncate(MAX_TOPICS);
    (topics, ads)
}

/// The ads half of [`tidy`].
fn tidy_ads(ads: Vec<AdBreak>, duration_ms: Option<u64>) -> Vec<AdBreak> {
    let inside = |ms: u64| duration_ms.map_or(ms, |end| ms.min(end));
    let mut ads: Vec<AdBreak> = ads
        .into_iter()
        .map(|ad| AdBreak {
            start_ms: inside(ad.start_ms),
            end_ms: inside(ad.end_ms),
            sponsor: clean(&ad.sponsor, SPONSOR_CHARS),
        })
        .filter(|ad| (MIN_AD_MS..=MAX_AD_MS).contains(&ad.len_ms()))
        .collect();
    ads.sort_by_key(|ad| (ad.start_ms, ad.end_ms));

    let mut joined: Vec<AdBreak> = Vec::with_capacity(ads.len());
    for ad in ads {
        match joined.last_mut() {
            Some(open) if ad.start_ms <= open.end_ms.saturating_add(AD_JOIN_MS) => {
                open.end_ms = open.end_ms.max(ad.end_ms);
                if open.sponsor.is_empty() {
                    open.sponsor = ad.sponsor;
                }
            }
            _ => joined.push(ad),
        }
    }
    joined.truncate(MAX_ADS);

    // An episode that is mostly "ads" was misread as a whole: a show about
    // products, say. Skipping any of it would skip the show.
    let covered: u64 = joined.iter().map(AdBreak::len_ms).sum();
    if duration_ms.is_some_and(|end| covered as f64 > f64::from(MAX_AD_SHARE) * end as f64) {
        joined.clear();
    }
    joined
}

/// `topics`, in order and one to a start, without those shorter than
/// [`MIN_TOPIC_MS`]: each is folded into the one before it, which then runs
/// on to where the next begins. The first is kept whatever its length,
/// having none before it, and the last is measured to `duration_ms` -- and
/// kept when that is not known.
fn fold(topics: Vec<Topic>, duration_ms: Option<u64>) -> Vec<Topic> {
    let ends: Vec<Option<u64>> =
        topics.iter().skip(1).map(|next| Some(next.start_ms)).chain([duration_ms]).collect();
    let mut kept = Vec::with_capacity(topics.len());
    for (i, (topic, end)) in topics.into_iter().zip(ends).enumerate() {
        let long = end.is_none_or(|end| end.saturating_sub(topic.start_ms) >= MIN_TOPIC_MS);
        if i == 0 || long {
            kept.push(topic);
        }
    }
    kept
}

/// `topics`, in order, with only the last of those that begin together. A
/// topic moved out of an ad lands where the ad ends, and if another already
/// began there, that one -- placed after the ad by whoever found it -- is
/// what follows the ad.
fn last_of_each_start(topics: Vec<Topic>) -> Vec<Topic> {
    let mut out: Vec<Topic> = Vec::with_capacity(topics.len());
    for topic in topics {
        match out.last_mut() {
            Some(last) if last.start_ms == topic.start_ms => *last = topic,
            _ => out.push(topic),
        }
    }
    out
}

/// `text` on one line, with no control characters, and at most `max`
/// characters: cut at a word boundary when there is one not too far back,
/// with an ellipsis when anything was cut. Strangers' words, made fit to
/// show.
fn clean(text: &str, max: usize) -> String {
    let flat = one_line(&text.replace(char::is_control, " "));
    if flat.chars().count() <= max {
        return flat;
    }
    // Room for the ellipsis inside the limit.
    let keep = max.saturating_sub(1);
    let end = flat.char_indices().nth(keep).map_or(flat.len(), |(at, _)| at);
    let mut head = &flat[..end];
    if !flat[end..].starts_with(' ')
        && let Some(space) = head.rfind(' ')
        && head[..space].chars().count() >= keep / 2
    {
        head = &head[..space];
    }
    format!("{}\u{2026}", head.trim_end_matches(is_loose_end))
}

// ── A sponsor's chapter ──────────────────────────────────────────────────

/// Phrases that make a title a sponsor's wherever they are in it, matched as
/// whole words: "Bad break" is not "ad break".
const SPONSOR_PHRASES: [&str; 12] = [
    "brought to you by",
    "sponsored by",
    "ad break",
    "ad breaks",
    "from our sponsor",
    "from our sponsors",
    "midroll",
    "mid roll",
    "preroll",
    "pre roll",
    "postroll",
    "post roll",
];

/// Whether a chapter's title says it is a sponsor's: "Sponsor: Acme",
/// "Ad break", "Advertisement", "This episode is brought to you by…".
pub fn is_sponsor_title(title: &str) -> bool {
    // ASCII lower case leaves every byte where it was, so a place found in
    // `lower` is the same place in the title; every marker is ASCII.
    let lower = one_line(title).to_ascii_lowercase();
    let words = words_of(&lower);
    let joined: Vec<&str> = words.iter().map(|&(word, _)| word).collect();
    let spaced = format!(" {} ", joined.join(" "));
    SPONSOR_PHRASES.iter().any(|phrase| spaced.contains(&format!(" {phrase} ")))
        || sponsor_colon(&lower, &words).is_some()
        || leading_marker(&lower, &words).is_some()
}

/// A word that makes a title a sponsor's whenever the title begins with it.
fn is_sponsor_word(word: &str) -> bool {
    matches!(word, "sponsor" | "sponsors" | "sponsored" | "advertisement" | "advertisements")
}

/// A word that makes a title an ad's when the title begins with it only if
/// it stands alone, comes before a word like "break", or before a
/// separator: "Ad", "Ad break", "Promo: Acme" -- never "Ad hoc networks" or
/// "Commercial real estate".
fn is_shy_word(word: &str) -> bool {
    matches!(
        word,
        "ad" | "ads" | "advert" | "adverts" | "commercial" | "commercials" | "promo" | "promos"
    )
}

/// What may follow one of the shy words in an ad's title: "Ad break".
fn is_break_word(word: &str) -> bool {
    matches!(word, "break" | "breaks" | "read" | "reads" | "spot" | "spots" | "segment")
}

/// Punctuation that may stand between a marker and a name.
fn is_separator(c: char) -> bool {
    matches!(c, ':' | '|' | '/' | '(' | ')' | '[' | ']' | '-')
        || matches!(c, '\u{2013}' | '\u{2014}' | '\u{2022}' | '\u{b7}')
}

/// What is trimmed from the ends of a name found in a title, or of a title
/// that was cut.
fn is_loose_end(c: char) -> bool {
    c.is_whitespace() || is_separator(c) || matches!(c, '.' | ',' | ';' | '!' | '\u{2026}')
}

/// The words of `text` -- runs of letters and digits -- each with the byte
/// where it ends.
fn words_of(text: &str) -> Vec<(&str, usize)> {
    let mut out = Vec::new();
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric(), from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                out.push((&text[start..at], at));
                from = None;
            }
            _ => {}
        }
    }
    out
}

/// Whether a separator comes next after byte `at` of `text`, spaces aside:
/// "Ad: Acme", "[Ad] Acme", "Ad | Acme", "Ad - Acme" -- but not "Ad-free",
/// where the hyphen makes one word of two.
fn separated(text: &str, at: usize) -> bool {
    let rest = &text[at..];
    let next = rest.trim_start();
    match next.chars().next() {
        Some('-') => next.len() < rest.len(),
        Some(c) => is_separator(c),
        None => false,
    }
}

/// Where "Sponsor:" (or "Sponsors:") ends in `lower`, wherever it is.
fn sponsor_colon(lower: &str, words: &[(&str, usize)]) -> Option<usize> {
    words.iter().find_map(|&(word, end)| {
        let named = matches!(word, "sponsor" | "sponsors");
        (named && lower[end..].trim_start().starts_with(':')).then_some(end)
    })
}

/// Where the marker a title begins with ends, if it begins with one --
/// numbers in front ("3. Ad break") aside: a word that always says so
/// ([`is_sponsor_word`]), or a shy one alone, before a word like "break", or
/// before a separator ([`is_shy_word`]).
fn leading_marker(lower: &str, words: &[(&str, usize)]) -> Option<usize> {
    let mut rest = words.iter().skip_while(|(word, _)| word.bytes().all(|b| b.is_ascii_digit()));
    let &(first, end) = rest.next()?;
    if is_sponsor_word(first) {
        return Some(end);
    }
    if !is_shy_word(first) {
        return None;
    }
    match rest.next() {
        None => Some(end),
        Some(&(next, next_end)) if is_break_word(next) => Some(next_end),
        Some(_) => separated(lower, end).then_some(end),
    }
}

/// Who a sponsor's chapter is for, where its title says so plainly: what
/// follows "brought to you by", "sponsored by" or "Sponsor:", or a marker
/// and a separator ("Ad: Acme", "[Ad] Acme"). Empty when it does not say,
/// as "Ad break" does not.
fn sponsor_of(title: &str) -> String {
    let title = one_line(title);
    let lower = title.to_ascii_lowercase();
    let words = words_of(&lower);
    let after = ["brought to you by", "sponsored by"]
        .iter()
        .find_map(|phrase| lower.find(phrase).map(|at| at + phrase.len()))
        .or_else(|| sponsor_colon(&lower, &words))
        .or_else(|| leading_marker(&lower, &words).filter(|&end| separated(&lower, end)));
    let Some(after) = after else { return String::new() };
    title[after..].trim_matches(is_loose_end).to_string()
}

/// A recording's own chapters as topics and ads: a sponsor's chapter
/// ([`is_sponsor_title`]) is an ad that runs to the next chapter, every other
/// chapter a topic; then [`tidy`]. `chapters` are `(start_ms, title)`, in
/// any order.
pub fn from_chapters(
    chapters: &[(u64, String)],
    duration_ms: Option<u64>,
) -> (Vec<Topic>, Vec<AdBreak>) {
    let mut chapters: Vec<&(u64, String)> = chapters.iter().collect();
    chapters.sort_by_key(|(start_ms, _)| *start_ms);
    let mut topics = Vec::new();
    let mut ads = Vec::new();
    for (i, (start_ms, title)) in chapters.iter().enumerate() {
        if !is_sponsor_title(title) {
            topics.push(Topic { start_ms: *start_ms, title: title.clone() });
            continue;
        }
        // The last chapter of a recording whose length is not known runs to
        // nobody knows where: no button can promise to skip it.
        let Some(end_ms) = chapters.get(i + 1).map(|(next, _)| *next).or(duration_ms) else {
            continue;
        };
        ads.push(AdBreak { start_ms: *start_ms, end_ms, sponsor: sponsor_of(title) });
    }
    tidy(topics, ads, duration_ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::news::transcript::parse_markdown;

    const MIN: u64 = 60_000;

    fn said(start_ms: u64, end_ms: u64, text: &str) -> TimedText {
        TimedText { start_ms, end_ms, text: text.into(), speaker: None }
    }

    fn line(start_ms: u64, first: bool, text: &str) -> Line {
        Line { start_ms, first, text: text.into() }
    }

    fn topic(start_ms: u64, title: &str) -> Topic {
        Topic { start_ms, title: title.into() }
    }

    fn ad(start_ms: u64, end_ms: u64, sponsor: &str) -> AdBreak {
        AdBreak { start_ms, end_ms, sponsor: sponsor.into() }
    }

    fn found(topics: Vec<Topic>, ads: Vec<AdBreak>, origin: TopicsOrigin) -> EpisodeTopics {
        EpisodeTopics { topics, ads, origin, from: FileId::new(), made_at: Timestamp::UNIX_EPOCH }
    }

    fn starts(topics: &[Topic]) -> Vec<u64> {
        topics.iter().map(|t| t.start_ms).collect()
    }

    fn titles(topics: &[Topic]) -> Vec<&str> {
        topics.iter().map(|t| t.title.as_str()).collect()
    }

    // ── The records ──────────────────────────────────────────────────────

    #[test]
    fn the_topic_playing_is_the_last_to_have_begun() {
        let none = found(Vec::new(), Vec::new(), TopicsOrigin::Model);
        assert_eq!(none.topic_at(0), None);
        assert_eq!(none.topic_at(u64::MAX), None);

        let three = vec![topic(10_000, "a"), topic(MIN, "b"), topic(5 * MIN, "c")];
        let three = found(three, Vec::new(), TopicsOrigin::Model);
        assert_eq!(three.topic_at(0), None, "before the first began");
        assert_eq!(three.topic_at(9_999), None);
        assert_eq!(three.topic_at(10_000), Some(0));
        assert_eq!(three.topic_at(MIN - 1), Some(0));
        assert_eq!(three.topic_at(MIN), Some(1));
        assert_eq!(three.topic_at(5 * MIN - 1), Some(1));
        assert_eq!(three.topic_at(5 * MIN), Some(2));
        assert_eq!(three.topic_at(u64::MAX), Some(2), "the last runs to the end");
    }

    #[test]
    fn an_ad_holds_its_start_but_not_its_end() {
        let episode = found(vec![topic(0, "a")], vec![ad(MIN, 2 * MIN, "")], TopicsOrigin::Model);
        assert_eq!(episode.ad_at(MIN - 1), None);
        assert_eq!(episode.ad_at(MIN), Some(&episode.ads[0]));
        assert_eq!(episode.ad_at(2 * MIN - 1), Some(&episode.ads[0]));
        assert_eq!(episode.ad_at(2 * MIN), None, "where the show carries on");
        assert_eq!(episode.ads[0].len_ms(), MIN);
    }

    #[test]
    fn only_the_models_topics_of_a_transcript_since_made_again_are_stale() {
        let model = found(vec![topic(0, "a")], Vec::new(), TopicsOrigin::Model);
        assert!(!model.stale_for(Some(model.from)), "the transcript they were read from");
        assert!(model.stale_for(Some(FileId::new())), "a transcript made again");
        assert!(!model.stale_for(None), "no transcript: nothing newer to read");

        let chapters = found(vec![topic(0, "a")], Vec::new(), TopicsOrigin::Chapters);
        assert!(!chapters.stale_for(Some(chapters.from)));
        assert!(!chapters.stale_for(Some(FileId::new())), "a recording's own are never stale");
        assert!(!chapters.stale_for(None));
    }

    #[test]
    fn topics_travel_in_camel_case_and_leave_out_what_is_empty() {
        let mut episode = found(vec![topic(0, "Welcome")], Vec::new(), TopicsOrigin::Chapters);
        let json = serde_json::to_value(&episode).unwrap();
        assert_eq!(json["topics"][0]["startMs"], 0);
        assert_eq!(json["origin"], "chapters");
        assert!(json.get("ads").is_none(), "no ads, no field");
        assert!(json.get("madeAt").is_some());

        episode.ads = vec![ad(MIN, 2 * MIN, "")];
        let json = serde_json::to_value(&episode).unwrap();
        assert_eq!(json["ads"][0]["endMs"], 2 * MIN);
        assert!(json["ads"][0].get("sponsor").is_none(), "no sponsor, no field");
        let back: EpisodeTopics = serde_json::from_value(json).unwrap();
        assert_eq!(back, episode);
    }

    // ── Lines ────────────────────────────────────────────────────────────

    /// Six sentences of nine characters, a space between: 59 characters,
    /// each sentence starting ten after the one before.
    fn six_sentences() -> String {
        let text = (0..6).map(|i| format!("Say {i} ok.")).collect::<Vec<_>>().join(" ");
        assert_eq!(text.chars().count(), 59);
        text
    }

    #[test]
    fn sentences_are_gathered_into_lines_of_at_most_twenty_seconds() {
        // A second a character, from 100 s in.
        let lines = lines_of(&[said(100_000, 159_000, &six_sentences())], None);
        assert_eq!(
            lines,
            vec![
                line(100_000, true, "Say 0 ok. Say 1 ok."),
                line(120_000, false, "Say 2 ok. Say 3 ok."),
                line(140_000, false, "Say 4 ok. Say 5 ok."),
            ]
        );
        for line in &lines {
            assert!(line.text.chars().count() <= 20);
        }
    }

    #[test]
    fn a_sentence_longer_than_a_line_is_a_line_of_its_own() {
        // 24 characters, a space and 5: a second a character.
        let text = "This one runs on and on. Done.";
        let lines = lines_of(&[said(0, 30_000, text)], None);
        assert_eq!(
            lines,
            vec![line(0, true, "This one runs on and on."), line(25_000, false, "Done.")]
        );

        // One sentence with no stop at all, a minute long, is still a line.
        let lines = lines_of(&[said(0, MIN, "on and on with no stop")], None);
        assert_eq!(lines, vec![line(0, true, "on and on with no stop")]);
    }

    #[test]
    fn a_speaker_goes_in_front_of_the_first_line_only_and_takes_no_time() {
        let mut paragraph = said(0, 59_000, &six_sentences());
        paragraph.speaker = Some(" Anna\n Lee ".into());
        let lines = lines_of(&[paragraph], None);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Anna Lee: Say 0 ok. Say 1 ok.");
        assert_eq!((lines[1].start_ms, lines[1].text.as_str()), (20_000, "Say 2 ok. Say 3 ok."));
        assert_eq!(lines[2].start_ms, 40_000);

        let mut nameless = said(0, 1_000, "Hello.");
        nameless.speaker = Some("  ".into());
        assert_eq!(lines_of(&[nameless], None), vec![line(0, true, "Hello.")]);
    }

    #[test]
    fn time_is_shared_by_characters_not_bytes() {
        // Eight characters before the second sentence, eighteen in all, but
        // eleven bytes and twenty-two: two seconds a character puts it at 16 s
        // (counted in bytes it would be 18 s).
        let text = "\u{c7}a \u{e9}t\u{e9}. Tr\u{e8}s bien.";
        assert_eq!((text.chars().count(), text.len()), (18, 22));
        let lines = lines_of(&[said(0, 36_000, text)], None);
        assert_eq!(lines[1], line(16_000, false, "Tr\u{e8}s bien."));
    }

    #[test]
    fn the_last_paragraph_lasts_as_long_as_its_words_take_to_say() {
        // A hundred "Word."s: 599 characters, about 40 s at fifteen a second,
        // so two lines -- the second beginning near 20 s in.
        let words = "Word. ".repeat(100);
        let paragraphs = [said(0, 10_000, "Hello there."), said(10_000, 10_000, &words)];
        let lines = lines_of(&paragraphs, None);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], line(0, true, "Hello there."));
        assert_eq!((lines[1].start_ms, lines[1].first), (10_000, true));
        assert!(!lines[2].first);
        assert!((29_000..=30_000).contains(&lines[2].start_ms), "{}", lines[2].start_ms);
        let spoken = 10_000 + 599 * 1000 / SPEECH_CHARS_PER_S;
        assert!(lines[2].start_ms < spoken);

        // Never past the end of the episode: twenty seconds left is one line.
        let lines = lines_of(&paragraphs, Some(30_000));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].start_ms, 10_000);

        // An episode said to end before the paragraph begins puts it all at
        // its start rather than going backwards.
        let lines = lines_of(&paragraphs, Some(5_000));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].start_ms, 10_000);
    }

    #[test]
    fn a_paragraph_with_no_end_stops_where_the_next_begins() {
        let paragraphs = [said(0, 0, &"Word. ".repeat(100)), said(5_000, 9_000, "Next.")];
        let lines = lines_of(&paragraphs, None);
        assert!(lines.windows(2).all(|w| w[0].start_ms <= w[1].start_ms), "{lines:?}");
        assert_eq!(lines.last().unwrap(), &line(5_000, true, "Next."));
    }

    #[test]
    fn empty_paragraphs_are_left_out() {
        let paragraphs = [said(0, 10_000, " \n\n "), said(10_000, 20_000, "Hello.")];
        assert_eq!(lines_of(&paragraphs, None), vec![line(10_000, true, "Hello.")]);
        assert!(lines_of(&[], None).is_empty());
    }

    #[test]
    fn sentences_end_at_a_stop_and_a_space_and_keep_a_closing_quote() {
        let text = "He said \"stop.\" Then he left. Mr. Smith! Who? Well\u{2026} 3.5 is fine";
        assert_eq!(
            sentences(text),
            vec![
                (0, "He said \"stop.\""),
                (16, "Then he left."),
                (30, "Mr."),
                (34, "Smith!"),
                (41, "Who?"),
                (46, "Well\u{2026}"),
                (52, "3.5 is fine"),
            ]
        );
        assert!(sentences("").is_empty());
        assert_eq!(sentences("No stop at all"), vec![(0, "No stop at all")]);
    }

    /// A transcript file as the service writes it, with a block typed in by
    /// hand under the second paragraph.
    const TRANSCRIPT: &str = "# The episode\n\nThe Show \u{b7} transcript\n\n\
        [00:00:00] **Anna:** Welcome back. This is the show.\n\n\
        [00:00:30] It begins here\n\ntyped by hand.\n\n\
        [00:01:00] The end.\n";

    #[test]
    fn a_transcript_file_becomes_numbered_lines() {
        let lines = lines_of(&parse_markdown(TRANSCRIPT), Some(3_600_000));
        // "This is the show." begins 14 characters into 31, of 30 s.
        assert_eq!(
            lines,
            vec![
                line(0, true, "Anna: Welcome back."),
                line(13_548, false, "This is the show."),
                line(30_000, true, "It begins here typed by hand."),
                line(60_000, true, "The end."),
            ]
        );
        assert_eq!(
            numbered(&lines, 0..lines.len()),
            "1 [00:00:00] Anna: Welcome back.\n\
             2 This is the show.\n\
             3 [00:00:30] It begins here typed by hand.\n\
             4 [00:01:00] The end."
        );
    }

    #[test]
    fn numbers_count_from_the_whole_and_a_range_past_the_end_is_cut() {
        let lines = lines_of(&parse_markdown(TRANSCRIPT), None);
        assert_eq!(
            numbered(&lines, 1..3),
            "2 This is the show.\n3 [00:00:30] It begins here typed by hand."
        );
        assert_eq!(numbered(&lines, 3..99), "4 [00:01:00] The end.");
        assert_eq!(numbered(&lines, 5..9), "");
        assert_eq!(numbered(&lines, 2..2), "");
        assert_eq!(numbered(&[], 0..3), "");

        // A line's text is put on one line, whoever made it.
        let typed = [line(4 * 3_600_000 + 5_000, true, "two\nlines"), line(0, false, "a\n\nb")];
        assert_eq!(numbered(&typed, 0..2), "1 [04:00:05] two lines\n2 a b");
    }

    // ── Pieces ───────────────────────────────────────────────────────────

    fn texts(texts: &[&str]) -> Vec<Line> {
        texts.iter().map(|text| line(0, false, text)).collect()
    }

    #[test]
    fn pieces_hold_whole_lines_up_to_a_number_of_characters() {
        let lines = texts(&["aaaa", "bbbb", "cc", "dddddddddd", "e"]);
        assert_eq!(pieces(&lines, 8), vec![0..2, 2..3, 3..4, 4..5]);
        assert_eq!(pieces(&lines, 100), vec![0..5], "all of it in one");
        assert_eq!(pieces(&lines, 0), vec![0..1, 1..2, 2..3, 3..4, 4..5]);
        assert!(pieces(&[], 10).is_empty());

        // Characters, not bytes.
        let accents = texts(&["\u{e9}\u{e9}\u{e9}\u{e9}", "\u{e9}\u{e9}\u{e9}\u{e9}"]);
        assert_eq!(pieces(&accents, 8), vec![0..2]);
    }

    #[test]
    fn every_line_is_in_exactly_one_piece() {
        let lines: Vec<Line> =
            (0..200).map(|i| line(0, false, &"x".repeat((i * 37) % 23 + 1))).collect();
        for max in [1, 5, 22, 23, 24, 50, 999] {
            let pieces = pieces(&lines, max);
            assert_eq!(pieces.first().unwrap().start, 0);
            assert_eq!(pieces.last().unwrap().end, lines.len());
            for pair in pieces.windows(2) {
                assert_eq!(pair[0].end, pair[1].start, "consecutive, none missed");
            }
            for piece in &pieces {
                assert!(!piece.is_empty());
                let held: usize = lines[piece.clone()].iter().map(|l| l.text.len()).sum();
                assert!(held <= max || piece.len() == 1, "{piece:?} holds {held} of {max}");
            }
        }
    }

    // ── The model's answer ───────────────────────────────────────────────

    fn answered_lines() -> Vec<Line> {
        vec![
            line(0, true, "a"),
            line(10_000, false, "b"),
            line(20_000, false, "c"),
            line(30_000, true, "d"),
            // Fifteen characters: a second to say.
            line(40_000, false, "eeeeeeeeeeeeeee"),
        ]
    }

    #[test]
    fn an_answers_numbers_become_their_lines_times() {
        let answer = RawAnswer {
            topics: vec![
                (1, "Intro".into()),
                (4, "Main".into()),
                (0, "no line nought".into()),
                (6, "past the end".into()),
            ],
            ads: Vec::new(),
        };
        let (topics, ads) = from_answer(&answer, &answered_lines(), Some(100_000));
        assert_eq!(topics, vec![topic(0, "Intro"), topic(30_000, "Main")]);
        assert!(ads.is_empty());
    }

    #[test]
    fn an_ad_runs_to_the_line_after_it_or_to_the_end() {
        let answer = RawAnswer {
            topics: Vec::new(),
            ads: vec![
                (2, Some(4), "Acme".into()),
                (4, None, String::new()),
                // No such line to begin at.
                (0, Some(2), "nought".into()),
                (6, None, "past".into()),
                // Resuming before it began, or where it began.
                (3, Some(2), "backwards".into()),
                (3, Some(3), "nothing".into()),
                // Resuming at no line is as good as not saying.
                (2, Some(9), "to the end".into()),
                (2, Some(0), "also to the end".into()),
            ],
        };
        let (_, ads) = from_answer(&answer, &answered_lines(), Some(100_000));
        assert_eq!(
            ads,
            vec![
                ad(10_000, 30_000, "Acme"),
                ad(30_000, 100_000, ""),
                ad(10_000, 100_000, "to the end"),
                ad(10_000, 100_000, "also to the end"),
            ]
        );

        // With no length, the end is the last line and the time to say it.
        let (_, ads) = from_answer(&answer, &answered_lines(), None);
        assert_eq!(ads[1], ad(30_000, 41_000, ""));

        // An end before the start is no ad.
        let (_, ads) = from_answer(&answer, &answered_lines(), Some(25_000));
        assert!(ads.iter().all(|ad| ad.end_ms > ad.start_ms));
        assert!(!ads.iter().any(|ad| ad.start_ms == 30_000));
    }

    #[test]
    fn an_answer_with_no_lines_finds_nothing() {
        let answer =
            RawAnswer { topics: vec![(1, "Intro".into())], ads: vec![(1, None, String::new())] };
        assert_eq!(from_answer(&answer, &[], Some(MIN)), (Vec::new(), Vec::new()));
    }

    // ── Tidying ──────────────────────────────────────────────────────────

    #[test]
    fn titles_are_one_line_cut_at_a_word_and_never_empty() {
        let words = "word ".repeat(30);
        let unbroken = "x".repeat(200);
        let letters = "abcdefghij ".repeat(10);
        let (topics, _) = tidy(
            vec![
                topic(0, "  Welcome\n\tback \u{7}"),
                topic(MIN, "  \n "),
                topic(2 * MIN, &words),
                topic(3 * MIN, &unbroken),
                topic(4 * MIN, &letters),
                topic(5 * MIN, &"\u{e9}".repeat(81)),
            ],
            Vec::new(),
            None,
        );
        assert_eq!(starts(&topics), vec![0, 2 * MIN, 3 * MIN, 4 * MIN, 5 * MIN], "empty went");
        assert_eq!(topics[0].title, "Welcome back");
        // Sixteen whole words fill 79 characters exactly.
        assert_eq!(topics[1].title, format!("{}\u{2026}", ["word"; 16].join(" ")));
        assert_eq!(topics[2].title, format!("{}\u{2026}", "x".repeat(79)), "no word to cut at");
        assert_eq!(topics[3].title, format!("{}\u{2026}", ["abcdefghij"; 7].join(" ")));
        assert_eq!(topics[4].title, format!("{}\u{2026}", "\u{e9}".repeat(79)));
        for topic in &topics {
            assert!(topic.title.chars().count() <= TITLE_CHARS, "{}", topic.title);
        }

        // Exactly as long as allowed is not cut.
        let full = "y".repeat(TITLE_CHARS);
        let (topics, _) = tidy(vec![topic(0, &full)], Vec::new(), None);
        assert_eq!(topics[0].title, full);
    }

    #[test]
    fn topics_are_put_in_order_one_to_a_start_inside_the_episode_from_its_start() {
        let (topics, _) = tidy(
            vec![
                topic(5 * MIN, "C"),
                topic(MIN, "B"),
                topic(10_000, "A"),
                topic(MIN, "B again"),
                topic(20 * MIN, "Past the end"),
                topic(10 * MIN, "At the end"),
            ],
            Vec::new(),
            Some(10 * MIN),
        );
        assert_eq!(titles(&topics), vec!["A", "B", "C"]);
        assert_eq!(starts(&topics), vec![0, MIN, 5 * MIN], "the first from the start");

        // Not knowing the length keeps what would be past it.
        let (topics, _) = tidy(vec![topic(MIN, "A"), topic(99 * MIN, "B")], Vec::new(), None);
        assert_eq!(starts(&topics), vec![0, 99 * MIN]);
    }

    #[test]
    fn a_short_topic_is_folded_into_the_one_before() {
        let six = || {
            vec![
                topic(0, "A"),
                topic(60_000, "B"),
                topic(80_000, "C"),
                topic(100_000, "D"),
                topic(200_000, "E"),
                topic(590_000, "F"),
            ]
        };
        // B and C last twenty seconds each, and F ten to the end.
        let (topics, _) = tidy(six(), Vec::new(), Some(600_000));
        assert_eq!(titles(&topics), vec!["A", "D", "E"]);
        // With no end known, the last runs on.
        let (topics, _) = tidy(six(), Vec::new(), None);
        assert_eq!(titles(&topics), vec!["A", "D", "E", "F"]);

        // Exactly long enough stays; the first stays whatever its length.
        let (topics, _) = tidy(
            vec![topic(0, "A"), topic(10_000, "B"), topic(10_000 + MIN_TOPIC_MS, "C")],
            Vec::new(),
            Some(10_000 + 2 * MIN_TOPIC_MS),
        );
        assert_eq!(titles(&topics), vec!["A", "B", "C"]);
        let (topics, _) = tidy(vec![topic(0, "A"), topic(1_000, "B")], Vec::new(), None);
        assert_eq!(titles(&topics), vec!["A", "B"]);
    }

    #[test]
    fn at_most_so_many_topics_and_the_earliest_are_kept() {
        let many: Vec<Topic> = (0..100).map(|i| topic(i * MIN, &format!("T{i}"))).collect();
        let (topics, _) = tidy(many, Vec::new(), Some(100 * MIN));
        assert_eq!(topics.len(), MAX_TOPICS);
        assert_eq!(topics.last().unwrap().title, format!("T{}", MAX_TOPICS - 1));
    }

    #[test]
    fn ads_are_kept_inside_the_episode_and_only_of_a_sensible_length() {
        let hour = 60 * MIN;
        let (_, ads) = tidy(
            Vec::new(),
            vec![
                ad(30 * MIN, 30 * MIN + MIN_AD_MS - 1, "too short"),
                ad(10 * MIN, 10 * MIN + MIN_AD_MS, "just long enough"),
                ad(20 * MIN, 20 * MIN + MAX_AD_MS, "just short enough"),
                ad(40 * MIN, 40 * MIN + MAX_AD_MS + 1, "too long"),
                ad(hour - 10_000, hour + MIN, "clamped"),
                ad(hour, hour + MIN, "past the end"),
                ad(5 * MIN, MIN, "backwards"),
            ],
            Some(hour),
        );
        assert_eq!(
            ads,
            vec![
                ad(10 * MIN, 10 * MIN + MIN_AD_MS, "just long enough"),
                ad(20 * MIN, 20 * MIN + MAX_AD_MS, "just short enough"),
                ad(hour - 10_000, hour, "clamped"),
            ]
        );
    }

    #[test]
    fn ads_that_overlap_or_nearly_touch_are_one_break() {
        let (_, ads) = tidy(
            Vec::new(),
            vec![
                ad(335_001, 360_000, "apart"),
                ad(120_000, 150_000, "Other"),
                ad(100_000, 130_000, "Acme"),
                ad(235_000, 260_000, "Beta"),
                ad(200_000, 230_000, ""),
                ad(300_000, 330_000, "  Gamma\n Corp "),
                ad(400_000, 420_000, &"Sponsor ".repeat(20)),
            ],
            Some(3_600_000),
        );
        assert_eq!(
            ads[..4],
            [
                ad(100_000, 150_000, "Acme"),
                ad(200_000, 260_000, "Beta"),
                ad(300_000, 330_000, "Gamma Corp"),
                ad(335_001, 360_000, "apart"),
            ]
        );
        assert!(ads[4].sponsor.chars().count() <= SPONSOR_CHARS);
        assert!(ads[4].sponsor.ends_with('\u{2026}'));
        assert_eq!(ads.len(), 5);
    }

    #[test]
    fn at_most_so_many_ads_and_none_when_they_would_be_most_of_it() {
        let many: Vec<AdBreak> = (0..40).map(|i| ad(i * MIN, i * MIN + 10_000, "")).collect();
        let (_, ads) = tidy(Vec::new(), many, Some(60 * MIN));
        assert_eq!(ads.len(), MAX_ADS);
        assert_eq!(ads.last().unwrap().start_ms, (MAX_ADS as u64 - 1) * MIN);

        // Forty-five seconds of a hundred is too much; thirty-nine is not.
        let much = || vec![ad(0, 20_000, ""), ad(50_000, 75_000, "")];
        let less = vec![ad(0, 20_000, ""), ad(50_000, 69_000, "")];
        assert!(tidy(Vec::new(), much(), Some(100_000)).1.is_empty());
        assert_eq!(tidy(Vec::new(), less, Some(100_000)).1.len(), 2);
        // Not knowing the length, nothing is too much.
        assert_eq!(tidy(Vec::new(), much(), None).1.len(), 2);
    }

    #[test]
    fn a_topic_inside_an_ad_begins_where_the_ad_ends() {
        let hour = Some(60 * MIN);
        let four =
            vec![topic(0, "A"), topic(100_000, "B"), topic(300_000, "C"), topic(400_000, "D")];
        let (topics, ads) = tidy(four, vec![ad(90_000, 150_000, "Acme")], hour);
        assert_eq!(starts(&topics), vec![0, 150_000, 300_000, 400_000]);
        assert_eq!(ads, vec![ad(90_000, 150_000, "Acme")]);

        // Landing on one that begins there already: that one is kept.
        let crowded =
            vec![topic(0, "A"), topic(100_000, "B"), topic(150_000, "C"), topic(400_000, "D")];
        let (topics, _) = tidy(crowded, vec![ad(90_000, 150_000, "")], hour);
        assert_eq!(titles(&topics), vec!["A", "C", "D"]);
        assert_eq!(starts(&topics), vec![0, 150_000, 400_000]);

        // Moved to the end of an ad that runs to the end: gone.
        let (topics, _) =
            tidy(vec![topic(0, "A"), topic(55 * MIN, "B")], vec![ad(54 * MIN, 60 * MIN, "")], hour);
        assert_eq!(titles(&topics), vec!["A"]);

        // Moved to just before the next: folded into the one before.
        let (topics, _) = tidy(
            vec![topic(0, "A"), topic(100_000, "B"), topic(160_000, "C")],
            vec![ad(90_000, 150_000, "")],
            hour,
        );
        assert_eq!(titles(&topics), vec!["A", "C"]);
    }

    #[test]
    fn an_episode_that_opens_with_an_ad_has_its_first_topic_after_it() {
        let (topics, ads) = tidy(
            vec![topic(5_000, "Intro"), topic(300_000, "Main")],
            vec![ad(0, 30_000, "Acme")],
            Some(60 * MIN),
        );
        assert_eq!(starts(&topics), vec![30_000, 300_000]);
        let episode = found(topics, ads, TopicsOrigin::Model);
        assert_eq!(episode.topic_at(10_000), None, "nothing but the ad yet");
        assert_eq!(episode.topic_at(30_000), Some(0));
        assert!(episode.ad_at(10_000).is_some());
    }

    #[test]
    fn with_no_topics_left_the_ads_are_still_answered() {
        let (topics, ads) = tidy(
            vec![topic(0, "  "), topic(MIN, "\n")],
            vec![ad(10_000, 40_000, "Acme")],
            Some(60 * MIN),
        );
        assert!(topics.is_empty());
        assert_eq!(ads, vec![ad(10_000, 40_000, "Acme")]);
        assert_eq!(tidy(Vec::new(), Vec::new(), None), (Vec::new(), Vec::new()));
    }

    // ── Chapters ─────────────────────────────────────────────────────────

    #[test]
    fn a_sponsors_title_is_known_by_its_words() {
        for title in [
            "Sponsor: Acme",
            "SPONSORS",
            "Sponsored",
            "Sponsored by Acme",
            "Sponsor",
            "Ad",
            "ads",
            "Ad break",
            "AD BREAK",
            "Ad read: Acme",
            "Ad: Squarespace",
            "Ad - Squarespace",
            "Ad \u{2014} Squarespace",
            "[Ad] Squarespace",
            "(Sponsored) Acme",
            "Advert",
            "Advertisement",
            "Commercial",
            "Commercial break",
            "Promo",
            "Promo: Acme",
            "3. Ad break",
            "Back after the ad break",
            "This episode is brought to you by Acme",
            "A word from our sponsors",
            "Midroll",
            "Mid-roll",
            "Chapter 4 \u{b7} Sponsor: Acme",
        ] {
            assert!(is_sponsor_title(title), "{title:?} is a sponsor's");
        }
    }

    #[test]
    fn a_title_merely_containing_such_a_word_is_not_a_sponsors() {
        for title in [
            "The advertising industry",
            "Adventure",
            "Adam's story",
            "Our new address",
            "Badly drawn",
            "Bad break",
            "Ad hoc networks",
            "Ad-free listening",
            "Commercial real estate",
            "Promo codes, and how they work",
            "How ads shape the web",
            "Sponsorship in football",
            "Adelaide",
            "Roadside",
            "Cold open",
            "",
        ] {
            assert!(!is_sponsor_title(title), "{title:?} is not a sponsor's");
        }
    }

    #[test]
    fn a_sponsors_name_is_taken_from_the_title_where_it_is_plain() {
        for (title, sponsor) in [
            ("Sponsor: Acme Mattresses", "Acme Mattresses"),
            ("Sponsors:   Acme", "Acme"),
            ("Sponsored by Acme.", "Acme"),
            ("This episode is brought to you by Acme Bank", "Acme Bank"),
            ("Ad: Squarespace", "Squarespace"),
            ("Ad - Squarespace", "Squarespace"),
            ("[Ad] Squarespace", "Squarespace"),
            ("(Sponsored) Acme", "Acme"),
            ("Ad break: Acme", "Acme"),
            ("Promo | Acme", "Acme"),
            ("Chapter 4: Sponsor: Acme", "Acme"),
            ("Ad break", ""),
            ("Ads", ""),
            ("Advertisement", ""),
            ("Sponsor spotlight", ""),
            ("A word from our sponsors", ""),
            ("Brought to you by\u{2026}", ""),
        ] {
            assert_eq!(sponsor_of(title), sponsor, "{title:?}");
        }
    }

    fn chapters(list: &[(u64, &str)]) -> Vec<(u64, String)> {
        list.iter().map(|&(start, title)| (start, title.to_string())).collect()
    }

    #[test]
    fn a_recordings_chapters_are_its_topics_and_its_sponsors_chapters_its_ads() {
        let list = chapters(&[
            (600_000, "Sponsor: Acme Mattresses"),
            (0, "Cold open"),
            (660_000, "The interview"),
            (90_000, "Ad break"),
            (120_000, "News of the week"),
            (1_500_000, "Advertisement"),
        ]);
        let (topics, ads) = from_chapters(&list, Some(1_800_000));
        assert_eq!(titles(&topics), vec!["Cold open", "News of the week", "The interview"]);
        assert_eq!(starts(&topics), vec![0, 120_000, 660_000]);
        assert_eq!(
            ads,
            vec![
                ad(90_000, 120_000, ""),
                ad(600_000, 660_000, "Acme Mattresses"),
                ad(1_500_000, 1_800_000, ""),
            ]
        );

        // Not knowing the length, the last chapter's ad runs nowhere known.
        let (topics, ads) = from_chapters(&list, None);
        assert_eq!(starts(&topics), vec![0, 120_000, 660_000]);
        assert_eq!(ads.len(), 2);
        assert_eq!(ads[1], ad(600_000, 660_000, "Acme Mattresses"));
    }

    #[test]
    fn sponsors_chapters_one_after_another_are_one_break() {
        let list = chapters(&[
            (0, "Welcome"),
            (300_000, "Sponsor: Acme"),
            (330_000, "Sponsor: Beta"),
            (360_000, "Back to it"),
        ]);
        let (topics, ads) = from_chapters(&list, Some(20 * MIN));
        assert_eq!(titles(&topics), vec!["Welcome", "Back to it"]);
        assert_eq!(ads, vec![ad(300_000, 360_000, "Acme")]);
    }

    #[test]
    fn chapters_are_tidied_like_anything_else() {
        let list = chapters(&[(5_000, "  Intro \n"), (20_000, "Too short"), (MIN, "Main")]);
        let (topics, ads) = from_chapters(&list, Some(10 * MIN));
        assert_eq!(titles(&topics), vec!["Intro", "Main"]);
        assert_eq!(starts(&topics), vec![0, MIN]);
        assert!(ads.is_empty());
        assert_eq!(from_chapters(&[], None), (Vec::new(), Vec::new()));
    }
}
