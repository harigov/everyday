//! The assistant giving feedback: helping the person get a little better
//! every day, and never overwhelming them.
//!
//! The assistant is their mentor as well as their chief of staff (see
//! [`crate::agent::proactive::prompts::PLAYBOOK`]). This is the body of that
//! part of its job, kept in the book it already keeps
//! ([`crate::agent::proactive::AssistantBook::growth`]) rather than in a
//! module, table, settings page or routine of its own -- the same rule the
//! proactive assistant was folded under. See `docs/plans/growth.md`.
//!
//! - [`GrowthFocus`] -- what the person said they are working on, in their
//!   words: "be more concise in mail", "listen more in one-to-ones". It steers
//!   what the assistant looks for.
//! - [`GrowthNote`] -- one piece of feedback: what it noticed (the evidence),
//!   one small thing to try, what it is about (a person, a meeting, something
//!   they read), when to look back, and what came of it. The nightly dream
//!   offers at most one a day ([`Cadence`]); the person answers it ("I'll try
//!   it", "Not for me"), and the dream looks back when it is due.
//! - [`GrowthTheme`] -- the week's one theme, chosen by the weekly dream.
//! - [`GrowthReview`] -- the month looked back on, written by the monthly
//!   dream.
//!
//! What the code keeps here is promises and limits: how often feedback may
//! come, where the assistant may look for it ([`GrowthSources`] -- the
//! journal and health only when the person says so), that a theme turned
//! down twice is dropped, and that feedback nobody answered lapses. Every
//! judgement -- what is worth saying, how to say it, whether to say anything
//! -- is the model's, made by reading [`prompts`].

pub mod mail;
pub mod prompts;
pub mod writing;

use jiff::Timestamp;
use jiff::civil::{Date, Weekday};
use serde::{Deserialize, Serialize};

use crate::{Error, NoteId, Result};

// ---- limits -----------------------------------------------------------------

/// The most things a person can be working on at once.
pub const MAX_FOCUS: usize = 5;
/// The longest one focus, in characters.
pub const MAX_FOCUS_CHARS: usize = 200;
/// The longest theme, in characters: a few words, "concise replies".
pub const MAX_THEME_CHARS: usize = 60;
/// The longest observation -- the evidence -- in characters.
pub const MAX_OBSERVATION_CHARS: usize = 500;
/// The longest suggestion -- the one thing to try -- in characters.
pub const MAX_SUGGESTION_CHARS: usize = 300;
/// The longest account of what came of a note, in characters.
pub const MAX_OUTCOME_CHARS: usize = 400;
/// The longest week's theme, in characters.
pub const MAX_WEEK_THEME_CHARS: usize = 200;
/// The longest reason for the week's theme, in characters.
pub const MAX_WEEK_WHY_CHARS: usize = 400;
/// The longest monthly review, in characters.
pub const MAX_REVIEW_CHARS: usize = 3_000;
/// The longest title kept on what a note is about, in characters.
pub const MAX_ABOUT_CHARS: usize = 200;
/// Notes kept in the book, newest kept.
pub const MAX_NOTES_KEPT: usize = 120;
/// Days after a note is tried before it is looked back on, unless the
/// assistant says otherwise.
pub const DEFAULT_CHECK_DAYS: i32 = 7;
/// The shortest and longest wait before a look back, in days.
pub const MIN_CHECK_DAYS: i32 = 2;
pub const MAX_CHECK_DAYS: i32 = 21;
/// Days a note may wait for an answer before it counts as ignored.
pub const LAPSE_DAYS: i32 = 7;
/// How many times a theme may be turned down -- not for them, ignored, or
/// tried and no help -- inside [`DROP_WINDOW_DAYS`] before it is dropped.
pub const DROP_AFTER: usize = 2;
/// The window [`DROP_AFTER`] counts over, in days.
pub const DROP_WINDOW_DAYS: i32 = 90;
/// The most notes in seven days at [`Cadence::FewAWeek`].
pub const FEW_A_WEEK: usize = 3;
/// How far back the interface's "recent" list reaches, in days.
pub const RECENT_DAYS: i32 = 30;
/// How old a writing review may be and still be shown as the week's.
pub const WRITING_FRESH_DAYS: i64 = 2;

// ---- settings ---------------------------------------------------------------

/// How often feedback may come. Whatever is allowed, the assistant may -- and
/// mostly should -- say nothing: this is a ceiling, never a quota.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cadence {
    /// No feedback at all.
    Off,
    /// At most one note in any seven days.
    Weekly,
    /// At most [`FEW_A_WEEK`] notes in any seven days, never two on one day.
    FewAWeek,
    /// At most one a day.
    #[default]
    Daily,
}

/// Where the assistant may look for something worth feedback. The journal
/// and health are off until the person turns them on: what they wrote in
/// confidence, and their body, are theirs to offer. Money is not here at
/// all: no dream ever reads it.
///
/// Read through [`GrowthSourcesWire`]: settings saved before writing,
/// planning, follow-through and focus existed take each of those from the
/// switches it reads under -- writing from mail or meetings, follow-through
/// from mail, focus from time -- so somebody who had turned mail off does not
/// find their sent mail read for patterns after an upgrade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "GrowthSourcesWire")]
pub struct GrowthSources {
    /// The replies they send: length, tone, clarity, how quickly, what they
    /// promised.
    pub mail: bool,
    /// Meetings with transcripts: how much they talked, the questions they
    /// asked, decisions left without an owner.
    pub meetings: bool,
    /// What they read and listened to in the Feed and the Library.
    pub reading: bool,
    /// The people in their life: who they are drifting from.
    pub people: bool,
    /// Habits and goals against what they said matters.
    pub habits: bool,
    /// Where their time went: the calendar and screen time.
    pub time: bool,
    /// Patterns in their own journal.
    pub journal: bool,
    /// Their health trackers.
    pub health: bool,
    /// How they communicate: their own words in the mail they send, what
    /// they said in meetings and what they write to the assistant -- clarity,
    /// structure, tone, grammar -- read for patterns once a night
    /// ([`WritingReview`]), never for a single slip.
    pub writing: bool,
    /// How they plan and get through what they plan: tasks planned against
    /// done, what keeps being put off, time set aside against what happened.
    pub planning: bool,
    /// What they said they would do and whether it happened: promises in their
    /// mail and meetings, replies they owe, delegated work gone quiet, who
    /// starts the conversations that matter.
    pub follow_through: bool,
    /// How their attention is spent: a day cut up by meetings, switching
    /// between applications, the longest stretch they had on one thing.
    pub focus: bool,
}

impl Default for GrowthSources {
    fn default() -> Self {
        Self {
            mail: true,
            meetings: true,
            reading: true,
            people: true,
            habits: true,
            time: true,
            journal: false,
            health: false,
            writing: true,
            planning: true,
            follow_through: true,
            focus: true,
        }
    }
}

/// [`GrowthSources`] as stored, every switch optional: what a record from
/// before a switch existed reads as.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrowthSourcesWire {
    mail: Option<bool>,
    meetings: Option<bool>,
    reading: Option<bool>,
    people: Option<bool>,
    habits: Option<bool>,
    time: Option<bool>,
    journal: Option<bool>,
    health: Option<bool>,
    writing: Option<bool>,
    planning: Option<bool>,
    follow_through: Option<bool>,
    focus: Option<bool>,
}

impl From<GrowthSourcesWire> for GrowthSources {
    fn from(w: GrowthSourcesWire) -> Self {
        let d = GrowthSources::default();
        let mail = w.mail.unwrap_or(d.mail);
        let meetings = w.meetings.unwrap_or(d.meetings);
        let time = w.time.unwrap_or(d.time);
        GrowthSources {
            mail,
            meetings,
            reading: w.reading.unwrap_or(d.reading),
            people: w.people.unwrap_or(d.people),
            habits: w.habits.unwrap_or(d.habits),
            time,
            journal: w.journal.unwrap_or(d.journal),
            health: w.health.unwrap_or(d.health),
            writing: w.writing.unwrap_or(mail || meetings),
            planning: w.planning.unwrap_or(d.planning),
            follow_through: w.follow_through.unwrap_or(mail),
            focus: w.focus.unwrap_or(time),
        }
    }
}

impl GrowthSources {
    /// Whether feedback drawn from `source` is allowed. [`GrowthSource::Life`]
    /// -- what they told the assistant themselves -- always is.
    pub fn allows(&self, source: GrowthSource) -> bool {
        match source {
            GrowthSource::Mail => self.mail,
            GrowthSource::Meetings => self.meetings,
            GrowthSource::Reading => self.reading,
            GrowthSource::People => self.people,
            GrowthSource::Habits => self.habits,
            GrowthSource::Time => self.time,
            GrowthSource::Journal => self.journal,
            GrowthSource::Health => self.health,
            GrowthSource::Writing => self.writing,
            GrowthSource::Planning => self.planning,
            GrowthSource::FollowThrough => self.follow_through,
            GrowthSource::Focus => self.focus,
            GrowthSource::Life => true,
        }
    }
}

/// The person's choices about feedback. A field of
/// [`crate::agent::AgentSettings`], saved with the rest of the assistant's
/// settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GrowthSettings {
    pub cadence: Cadence,
    pub sources: GrowthSources,
}

// ---- the book's part --------------------------------------------------------

/// What a note was drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrowthSource {
    Mail,
    Meetings,
    Reading,
    People,
    Habits,
    Time,
    Journal,
    Health,
    /// How they communicate.
    Writing,
    /// How they plan and execute.
    Planning,
    /// Promises, replies owed, delegated work, who reaches out.
    FollowThrough,
    /// How their attention is spent.
    Focus,
    /// What they told the assistant themselves, in a conversation.
    Life,
}

impl GrowthSource {
    pub const ALL: [GrowthSource; 13] = [
        GrowthSource::Mail,
        GrowthSource::Meetings,
        GrowthSource::Reading,
        GrowthSource::People,
        GrowthSource::Habits,
        GrowthSource::Time,
        GrowthSource::Journal,
        GrowthSource::Health,
        GrowthSource::Writing,
        GrowthSource::Planning,
        GrowthSource::FollowThrough,
        GrowthSource::Focus,
        GrowthSource::Life,
    ];

    /// The word it is written as.
    pub fn as_str(self) -> &'static str {
        match self {
            GrowthSource::Mail => "mail",
            GrowthSource::Meetings => "meetings",
            GrowthSource::Reading => "reading",
            GrowthSource::People => "people",
            GrowthSource::Habits => "habits",
            GrowthSource::Time => "time",
            GrowthSource::Journal => "journal",
            GrowthSource::Health => "health",
            GrowthSource::Writing => "writing",
            GrowthSource::Planning => "planning",
            GrowthSource::FollowThrough => "followThrough",
            GrowthSource::Focus => "focus",
            GrowthSource::Life => "life",
        }
    }

    /// The source written as `word`, if it is one: any case, with or without
    /// an underscore -- "followThrough", "follow_through", "FOLLOWTHROUGH".
    pub fn parse(word: &str) -> Option<GrowthSource> {
        let bare = |w: &str| w.trim().replace('_', "").to_lowercase();
        let word = bare(word);
        Self::ALL.into_iter().find(|s| bare(s.as_str()) == word)
    }
}

/// What a note is about, so it can be shown where it matters: replying to
/// that person, walking into a meeting with them, on the meeting's note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum GrowthAbout {
    /// Somebody they write to or meet. `email` is kept lower-case.
    Person {
        email: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// A meeting, by the note its words were written into.
    Meeting { note_id: NoteId, title: String },
    /// Something they read or listened to, by the Feed's key for it
    /// (`ContentRef::key`).
    Story { key: String, title: String },
}

impl GrowthAbout {
    /// Whether this is about the person at `email`, compared without case.
    pub fn is_person(&self, email: &str) -> bool {
        matches!(self, GrowthAbout::Person { email: e, .. } if e.eq_ignore_ascii_case(email.trim()))
    }

    fn validate(&self) -> Result<()> {
        let too_long = |what: &str, text: &str| {
            let n = text.chars().count();
            (n > MAX_ABOUT_CHARS).then(|| {
                Error::Invalid(format!(
                    "{what} can be at most {MAX_ABOUT_CHARS} characters; this one is {n}"
                ))
            })
        };
        let err = match self {
            GrowthAbout::Person { email, name } => {
                if !email.contains('@') {
                    return Err(Error::Invalid(format!("{email:?} is not an email address")));
                }
                too_long("an address", email)
                    .or_else(|| name.as_deref().and_then(|n| too_long("a name", n)))
            }
            GrowthAbout::Meeting { title, .. } => too_long("a meeting's title", title),
            GrowthAbout::Story { key, title } => {
                if key.trim().is_empty() {
                    return Err(Error::Invalid("a story needs its key".into()));
                }
                too_long("a story's key", key).or_else(|| too_long("a story's title", title))
            }
        };
        err.map_or(Ok(()), Err)
    }
}

/// Where a note stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrowthStatus {
    /// Offered; no answer yet.
    #[default]
    Offered,
    /// They said they would try it; looked back on at `check_on`.
    Trying,
    /// It helped -- they said so, or the look back found it stuck.
    Helped,
    /// They tried it and it did not help.
    NotHelpful,
    /// "Not for me."
    Dismissed,
    /// No answer in [`LAPSE_DAYS`].
    Ignored,
}

impl GrowthStatus {
    /// Settled: nothing more will come of it.
    pub fn is_closed(self) -> bool {
        !matches!(self, GrowthStatus::Offered | GrowthStatus::Trying)
    }

    /// A turn-down, which is what drops a theme: not for them, ignored, or no
    /// help.
    pub fn is_turned_down(self) -> bool {
        matches!(self, GrowthStatus::Dismissed | GrowthStatus::Ignored | GrowthStatus::NotHelpful)
    }
}

/// The person's answer to a note, from a button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrowthResponse {
    /// "I'll try it."
    Try,
    /// "Not for me."
    NotForMe,
    /// "It helped."
    Helped,
    /// "Not really."
    NotHelpful,
    /// "Still trying": look back again in [`DEFAULT_CHECK_DAYS`].
    StillTrying,
}

/// What a look back found, as the assistant settles a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GrowthVerdict {
    /// It stuck: the evidence shows it.
    Helped,
    /// It did not take, or did not help.
    NotHelpful,
    /// Too early to tell: look again later.
    StillTrying,
}

/// One thing the person is working on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthFocus {
    pub id: String,
    pub text: String,
    /// The owner's day it was said.
    pub set_on: Date,
}

/// One piece of feedback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthNote {
    /// Unique; a card's id.
    pub id: String,
    pub at: Timestamp,
    /// The owner's day it was offered for
    /// ([`crate::agent::proactive::owner_day`]).
    pub day: Date,
    pub source: GrowthSource,
    /// A few words, "concise replies": what a theme turned down twice is
    /// recognised by.
    pub theme: String,
    /// What the assistant noticed: the evidence, in a sentence or two.
    pub observation: String,
    /// The one small thing to try.
    pub suggestion: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<GrowthAbout>,
    /// The [`GrowthFocus`] it serves, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<String>,
    /// A check before sending that would hold them to it -- "The ask is in
    /// the first two lines" -- offered as one tap that adds it to Settings ->
    /// Mail writing's checks ([`crate::mail::MailWriting::send_checks`]). For
    /// a note about how they write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_check: Option<String>,
    /// When to look back: set once they try it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_on: Option<Date>,
    /// The owner's day they first said they would try it -- what "trying it
    /// since" means; a later "still trying" does not move it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried_on: Option<Date>,
    /// How many days after trying it the look back comes.
    #[serde(default = "default_check_days")]
    pub check_days: i32,
    #[serde(default)]
    pub status: GrowthStatus,
    /// When they answered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<Timestamp>,
    /// What the look back found, in the assistant's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// When it was settled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Timestamp>,
}

fn default_check_days() -> i32 {
    DEFAULT_CHECK_DAYS
}

/// The week's one theme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthTheme {
    pub text: String,
    /// Why this one, with the evidence.
    pub why: String,
    /// The first day of the week it is for.
    pub week_of: Date,
    pub at: Timestamp,
}

/// The month looked back on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthReview {
    /// Markdown, at most [`MAX_REVIEW_CHARS`].
    pub markdown: String,
    /// The first day of the month it looks back on.
    pub month: Date,
    pub at: Timestamp,
}

/// Feedback, as kept in the assistant's book.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Growth {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub focus: Vec<GrowthFocus>,
    /// Oldest first, capped at [`MAX_NOTES_KEPT`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<GrowthNote>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week: Option<GrowthTheme>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<GrowthReview>,
    /// The latest read of how they write, made once a night. See
    /// [`WritingReview`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub writing: Option<WritingReview>,
}

pub use writing::{
    Promise, WritingChannel, WritingKind, WritingPattern, WritingReview, WritingSamples,
};

/// A note as the assistant offers it, before it has an id or a status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteDraft {
    pub source: GrowthSource,
    pub theme: String,
    pub observation: String,
    pub suggestion: String,
    pub about: Option<GrowthAbout>,
    pub focus: Option<String>,
    /// Days after trying it to look back; `None` is [`DEFAULT_CHECK_DAYS`].
    pub check_days: Option<i32>,
    /// See [`GrowthNote::send_check`].
    pub send_check: Option<String>,
}

/// `theme` as it is compared: lower case, letters and digits only, one space
/// between words. "Concise replies!" and "concise  replies" are one theme.
pub fn normalize_theme(theme: &str) -> String {
    theme
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn days_between(from: Date, to: Date) -> i64 {
    i64::from((to - from).get_days())
}

fn check_len(what: &str, text: &str, most: usize) -> Result<()> {
    let n = text.trim().chars().count();
    if n == 0 {
        return Err(Error::Invalid(format!("{what} cannot be empty")));
    }
    if n > most {
        return Err(Error::Invalid(format!(
            "{what} can be at most {most} characters; this one is {n}. Say it shorter."
        )));
    }
    Ok(())
}

fn add_days(date: Date, days: i32) -> Date {
    date.checked_add(jiff::Span::new().days(i64::from(days))).unwrap_or(date)
}

/// The first day of the week `date` is in, weeks starting on `week_start`.
pub fn week_begins(date: Date, week_start: Weekday) -> Date {
    let back = i64::from(date.weekday().since(week_start));
    date.checked_sub(jiff::Span::new().days(back)).unwrap_or(date)
}

impl Growth {
    /// Nothing kept yet: what lets the book leave the field out.
    pub fn is_empty(&self) -> bool {
        self.focus.is_empty()
            && self.notes.is_empty()
            && self.week.is_none()
            && self.review.is_none()
            && self.writing.is_none()
    }

    /// Whether a new note may be offered on the owner's day `today`, and if
    /// not, why -- in words the assistant is told.
    pub fn may_offer(
        &self,
        settings: &GrowthSettings,
        today: Date,
    ) -> std::result::Result<(), String> {
        let on_day = |d: Date| self.notes.iter().filter(|n| n.day == d).count();
        let in_week =
            self.notes.iter().filter(|n| (0..7).contains(&days_between(n.day, today))).count();
        match settings.cadence {
            Cadence::Off => Err("they have switched feedback off".into()),
            Cadence::Daily if on_day(today) > 0 => {
                Err("one note has already been offered today; at most one a day".into())
            }
            Cadence::FewAWeek if on_day(today) > 0 => {
                Err("one note has already been offered today".into())
            }
            Cadence::FewAWeek if in_week >= FEW_A_WEEK => Err(format!(
                "{in_week} notes in the last seven days already; at most {FEW_A_WEEK} a week"
            )),
            Cadence::Weekly if in_week > 0 => {
                Err("a note was offered in the last seven days; at most one a week".into())
            }
            _ => Ok(()),
        }
    }

    /// The themes dropped as of `today`: turned down [`DROP_AFTER`] times in
    /// the last [`DROP_WINDOW_DAYS`], as first written, oldest first.
    pub fn dropped_themes(&self, today: Date) -> Vec<String> {
        let mut counts: Vec<(String, String, usize)> = Vec::new();
        for n in &self.notes {
            if !n.status.is_turned_down()
                || days_between(n.day, today) > i64::from(DROP_WINDOW_DAYS)
            {
                continue;
            }
            let key = normalize_theme(&n.theme);
            match counts.iter_mut().find(|(k, _, _)| *k == key) {
                Some((_, _, c)) => *c += 1,
                None => counts.push((key, n.theme.trim().to_string(), 1)),
            }
        }
        counts.into_iter().filter(|(_, _, c)| *c >= DROP_AFTER).map(|(_, shown, _)| shown).collect()
    }

    /// Whether `theme` is dropped as of `today`.
    pub fn is_dropped(&self, theme: &str, today: Date) -> bool {
        let key = normalize_theme(theme);
        self.dropped_themes(today).iter().any(|t| normalize_theme(t) == key)
    }

    /// Offer a note on the owner's day `today`: checked against the limits
    /// (lengths, the source allowed, how often, a dropped theme, a focus that
    /// exists), given an id, and kept. Answers with the note as kept.
    pub fn offer(
        &mut self,
        draft: NoteDraft,
        settings: &GrowthSettings,
        today: Date,
        at: Timestamp,
    ) -> Result<GrowthNote> {
        check_len("the theme", &draft.theme, MAX_THEME_CHARS)?;
        check_len("the observation", &draft.observation, MAX_OBSERVATION_CHARS)?;
        check_len("the suggestion", &draft.suggestion, MAX_SUGGESTION_CHARS)?;
        if let Some(about) = &draft.about {
            about.validate()?;
        }
        // One line, as Mail writing keeps its checks: a check with a line
        // break in it would be refused when they tapped to add it.
        let send_check = draft
            .send_check
            .as_deref()
            .map(|c| c.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|c| !c.is_empty());
        if let Some(check) = &send_check {
            check_len(
                "the check before sending",
                check,
                crate::mail::writing::MAX_SEND_CHECK_CHARS,
            )?;
        }
        if !settings.sources.allows(draft.source) {
            return Err(Error::Invalid(format!(
                "they have not let you draw feedback from {}; leave it alone",
                draft.source.as_str()
            )));
        }
        self.may_offer(settings, today).map_err(Error::Invalid)?;
        if self.is_dropped(&draft.theme, today) {
            return Err(Error::Invalid(format!(
                "{:?} has been turned down {DROP_AFTER} times lately; it is dropped -- choose \
                 something else or nothing",
                draft.theme.trim()
            )));
        }
        if let Some(focus) = &draft.focus
            && !self.focus.iter().any(|f| f.id == *focus)
        {
            return Err(Error::Invalid(format!("there is no focus with the id {focus:?}")));
        }
        let check_days = draft.check_days.unwrap_or(DEFAULT_CHECK_DAYS);
        if !(MIN_CHECK_DAYS..=MAX_CHECK_DAYS).contains(&check_days) {
            return Err(Error::Invalid(format!(
                "look back in {MIN_CHECK_DAYS} to {MAX_CHECK_DAYS} days, not {check_days}"
            )));
        }
        let about = draft.about.map(|a| match a {
            GrowthAbout::Person { email, name } => GrowthAbout::Person {
                email: email.trim().to_lowercase(),
                name: name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()),
            },
            other => other,
        });
        let note = GrowthNote {
            id: uuid::Uuid::now_v7().to_string(),
            at,
            day: today,
            source: draft.source,
            theme: draft.theme.trim().to_string(),
            observation: draft.observation.trim().to_string(),
            suggestion: draft.suggestion.trim().to_string(),
            about,
            focus: draft.focus,
            send_check,
            check_on: None,
            tried_on: None,
            check_days,
            status: GrowthStatus::Offered,
            answered_at: None,
            outcome: None,
            settled_at: None,
        };
        self.notes.push(note.clone());
        let over = self.notes.len().saturating_sub(MAX_NOTES_KEPT);
        self.notes.drain(..over);
        Ok(note)
    }

    /// The note `id`, if it is kept.
    pub fn note(&self, id: &str) -> Option<&GrowthNote> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// The person's answer to note `id` on `today`. "I'll try it", "Not for
    /// me" and "Still trying" are refused on a note that is already settled --
    /// a card left open on another screen must not reopen one, or turn one that
    /// worked into a turn-down -- while "It helped" and "Not really" are taken
    /// over anything: people change their minds, and an ignored note can still
    /// have helped. Answers whether anything changed.
    pub fn respond(
        &mut self,
        id: &str,
        response: GrowthResponse,
        today: Date,
        at: Timestamp,
    ) -> Result<bool> {
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return Err(Error::NotFound { kind: "feedback", id: id.to_string() });
        };
        let settled =
            || Error::Invalid("that one is already settled; nothing more to answer on it".into());
        let before = note.clone();
        match response {
            GrowthResponse::Try => match note.status {
                GrowthStatus::Trying => {}
                GrowthStatus::Offered => {
                    note.status = GrowthStatus::Trying;
                    note.check_on = Some(add_days(today, note.check_days));
                    note.tried_on.get_or_insert(today);
                }
                _ => return Err(settled()),
            },
            GrowthResponse::NotForMe => {
                if note.status.is_closed() {
                    return Err(settled());
                }
                note.status = GrowthStatus::Dismissed;
                note.settled_at = Some(at);
            }
            GrowthResponse::Helped | GrowthResponse::NotHelpful => {
                note.status = if response == GrowthResponse::Helped {
                    GrowthStatus::Helped
                } else {
                    GrowthStatus::NotHelpful
                };
                if note.settled_at.is_none() || before.status != note.status {
                    note.settled_at = Some(at);
                }
            }
            GrowthResponse::StillTrying => {
                if note.status.is_closed() {
                    return Err(settled());
                }
                note.status = GrowthStatus::Trying;
                note.check_on = Some(add_days(today, DEFAULT_CHECK_DAYS));
                note.tried_on.get_or_insert(today);
                note.settled_at = None;
            }
        }
        if *note != before {
            note.answered_at = Some(at);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// The assistant's look back on note `id`, one they have been trying:
    /// what it found, in its words. [`GrowthVerdict::StillTrying`] moves the
    /// look back on by the note's own wait. A note they never said they would
    /// try -- still waiting, ignored, or settled -- is not one to look back on.
    pub fn settle(
        &mut self,
        id: &str,
        verdict: GrowthVerdict,
        outcome: &str,
        today: Date,
        at: Timestamp,
    ) -> Result<GrowthNote> {
        check_len("what came of it", outcome, MAX_OUTCOME_CHARS)?;
        let Some(note) = self.notes.iter_mut().find(|n| n.id == id) else {
            return Err(Error::NotFound { kind: "feedback", id: id.to_string() });
        };
        if note.status != GrowthStatus::Trying {
            return Err(Error::Invalid(
                "only a note they are trying can be looked back on; this one is not being tried \
                 -- leave it as it is"
                    .into(),
            ));
        }
        note.outcome = Some(outcome.trim().to_string());
        match verdict {
            GrowthVerdict::Helped => {
                note.status = GrowthStatus::Helped;
                note.settled_at = Some(at);
            }
            GrowthVerdict::NotHelpful => {
                note.status = GrowthStatus::NotHelpful;
                note.settled_at = Some(at);
            }
            GrowthVerdict::StillTrying => {
                note.check_on = Some(add_days(today, note.check_days));
            }
        }
        Ok(note.clone())
    }

    /// Mark every note offered more than [`LAPSE_DAYS`] before `today` and
    /// never answered as ignored. Answers whether any changed.
    pub fn lapse(&mut self, today: Date, at: Timestamp) -> bool {
        let mut changed = false;
        for n in &mut self.notes {
            if n.status == GrowthStatus::Offered
                && days_between(n.day, today) > i64::from(LAPSE_DAYS)
            {
                n.status = GrowthStatus::Ignored;
                n.settled_at = Some(at);
                changed = true;
            }
        }
        changed
    }

    /// The note to show today: the newest one still waiting for an answer,
    /// offered within [`LAPSE_DAYS`].
    pub fn current(&self, today: Date) -> Option<&GrowthNote> {
        self.notes.iter().rev().find(|n| {
            n.status == GrowthStatus::Offered
                && (0..=i64::from(LAPSE_DAYS)).contains(&days_between(n.day, today))
        })
    }

    /// The notes being tried whose look back is due by `today`, oldest first.
    pub fn due(&self, today: Date) -> Vec<&GrowthNote> {
        self.notes
            .iter()
            .filter(|n| n.status == GrowthStatus::Trying && n.check_on.is_some_and(|d| d <= today))
            .collect()
    }

    /// The notes being tried, oldest first -- what a hint at the moment it
    /// matters reminds them of.
    pub fn trying(&self) -> Vec<&GrowthNote> {
        self.notes.iter().filter(|n| n.status == GrowthStatus::Trying).collect()
    }

    /// The notes worth a hint where they matter: the current one and the ones
    /// being tried, newest first.
    pub fn live(&self, today: Date) -> Vec<&GrowthNote> {
        let current = self.current(today).map(|n| n.id.clone());
        self.notes
            .iter()
            .rev()
            .filter(|n| n.status == GrowthStatus::Trying || Some(&n.id) == current.as_ref())
            .collect()
    }

    /// The live notes about the person at `email`, newest first.
    pub fn about_person(&self, email: &str, today: Date) -> Vec<&GrowthNote> {
        self.live(today)
            .into_iter()
            .filter(|n| n.about.as_ref().is_some_and(|a| a.is_person(email)))
            .collect()
    }

    /// Notes offered in the last `days` days before `today`, newest first.
    pub fn recent(&self, today: Date, days: i32) -> Vec<&GrowthNote> {
        self.notes
            .iter()
            .rev()
            .filter(|n| (0..=i64::from(days)).contains(&days_between(n.day, today)))
            .collect()
    }

    /// Replace what they are working on with `texts`, in their words, as said
    /// on `today`. A focus whose words did not change keeps its id and day,
    /// so the notes that serve it still point at it. Blank lines are dropped.
    pub fn set_focus(&mut self, texts: &[String], today: Date) -> Result<()> {
        let mut texts: Vec<&str> =
            texts.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).collect();
        // The same words twice are one thing to work on, kept where first said.
        let mut seen = std::collections::HashSet::new();
        texts.retain(|t| seen.insert(*t));
        if texts.len() > MAX_FOCUS {
            return Err(Error::Invalid(format!(
                "at most {MAX_FOCUS} things to work on at once; choose the ones that matter most"
            )));
        }
        for t in &texts {
            check_len("a focus", t, MAX_FOCUS_CHARS)?;
        }
        let mut next = Vec::with_capacity(texts.len());
        for t in texts {
            match self.focus.iter().find(|f| f.text == t) {
                Some(kept) => next.push(kept.clone()),
                None => next.push(GrowthFocus {
                    id: uuid::Uuid::now_v7().to_string(),
                    text: t.to_string(),
                    set_on: today,
                }),
            }
        }
        self.focus = next;
        Ok(())
    }

    /// Add one thing they are working on. Answers with it -- the one already
    /// kept, when the same words are.
    pub fn add_focus(&mut self, text: &str, today: Date) -> Result<GrowthFocus> {
        let text = text.trim();
        if let Some(kept) = self.focus.iter().find(|f| f.text == text) {
            return Ok(kept.clone());
        }
        let mut texts: Vec<String> = self.focus.iter().map(|f| f.text.clone()).collect();
        texts.push(text.to_string());
        self.set_focus(&texts, today)?;
        Ok(self.focus.iter().find(|f| f.text == text).cloned().expect("just added"))
    }

    /// Drop the focus `id`. Answers whether there was one.
    pub fn remove_focus(&mut self, id: &str) -> bool {
        let before = self.focus.len();
        self.focus.retain(|f| f.id != id);
        self.focus.len() != before
    }

    /// Set the week's theme: for the week ahead when `today` is the last day
    /// of a week -- the weekly dream runs on Sunday morning, and the theme it
    /// chooses is for the week starting Monday -- and otherwise for the week
    /// `today` is in (a weekly dream somebody ran by hand midweek).
    pub fn set_week(
        &mut self,
        text: &str,
        why: &str,
        today: Date,
        week_start: Weekday,
        at: Timestamp,
    ) -> Result<GrowthTheme> {
        check_len("the theme", text, MAX_WEEK_THEME_CHARS)?;
        check_len("why", why, MAX_WEEK_WHY_CHARS)?;
        let theme = GrowthTheme {
            text: text.trim().to_string(),
            why: why.trim().to_string(),
            week_of: week_begins(today.tomorrow().unwrap_or(today), week_start),
            at,
        };
        self.week = Some(theme.clone());
        Ok(theme)
    }

    /// The week's theme as of `today`: the one set for the week `today` is
    /// in, or -- on a week's last day, the day the weekly dream chooses it --
    /// the one set for the week ahead.
    pub fn week_theme(&self, today: Date, week_start: Weekday) -> Option<&GrowthTheme> {
        let this = week_begins(today, week_start);
        let next = week_begins(today.tomorrow().unwrap_or(today), week_start);
        self.week.as_ref().filter(|w| w.week_of == this || w.week_of == next)
    }

    /// Keep the review of the month `month` is in.
    pub fn set_review(
        &mut self,
        markdown: &str,
        month: Date,
        at: Timestamp,
    ) -> Result<GrowthReview> {
        check_len("the review", markdown, MAX_REVIEW_CHARS)?;
        let review = GrowthReview {
            markdown: markdown.trim().to_string(),
            month: month.first_of_month(),
            at,
        };
        self.review = Some(review.clone());
        Ok(review)
    }
}

// ---- what the interface draws -----------------------------------------------

/// Feedback as the interface draws it, in one read: About you's part, the
/// Home card, and the hints at the moment they matter.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowthView {
    /// Whether feedback can come at all: the assistant on, dreaming, and
    /// feedback not switched off.
    pub on: bool,
    pub settings: GrowthSettings,
    pub focus: Vec<GrowthFocus>,
    /// Today's note, still waiting for an answer.
    pub current: Option<GrowthNote>,
    /// Notes being tried whose look back is due.
    pub due: Vec<GrowthNote>,
    /// Notes being tried -- what a hint reminds them of.
    pub trying: Vec<GrowthNote>,
    /// The last [`RECENT_DAYS`] days' notes, newest first.
    pub recent: Vec<GrowthNote>,
    /// This week's theme.
    pub week: Option<GrowthTheme>,
    /// The latest monthly review.
    pub review: Option<GrowthReview>,
    /// Themes turned down enough to be dropped.
    pub dropped: Vec<String>,
    /// The latest read of how they write, while they let feedback look at it.
    pub writing: Option<WritingReview>,
}

impl GrowthView {
    /// The view of `growth` on the owner's day `today`.
    pub fn of(growth: &Growth, settings: &GrowthSettings, on: bool, today: Date) -> Self {
        let owned = |v: Vec<&GrowthNote>| v.into_iter().cloned().collect::<Vec<_>>();
        GrowthView {
            on: on && settings.cadence != Cadence::Off,
            settings: *settings,
            focus: growth.focus.clone(),
            current: growth.current(today).cloned(),
            due: owned(growth.due(today)),
            trying: owned(growth.trying()),
            recent: owned(growth.recent(today, RECENT_DAYS)),
            week: growth.week_theme(today, Weekday::Monday).cloned(),
            review: growth.review.clone(),
            dropped: growth.dropped_themes(today),
            // Only a fresh one: a review is not replaced on a night with too
            // little writing or a failed call, and an old one is not "the last
            // seven days".
            writing: growth.writing.clone().filter(|w| {
                settings.sources.writing
                    && (0..=WRITING_FRESH_DAYS).contains(&days_between(w.day, today))
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn ts(d: Date) -> Timestamp {
        d.at(9, 0, 0, 0).to_zoned(jiff::tz::TimeZone::UTC).unwrap().timestamp()
    }

    fn draft(theme: &str) -> NoteDraft {
        NoteDraft {
            source: GrowthSource::Mail,
            theme: theme.into(),
            observation: "Your last five replies to Sam ran three times longer than his.".into(),
            suggestion: "Try three lines in your next reply to him.".into(),
            about: Some(GrowthAbout::Person { email: "Sam@Example.com".into(), name: None }),
            focus: None,
            check_days: None,
            send_check: None,
        }
    }

    #[test]
    fn daily_allows_one_a_day_and_off_allows_none() {
        let mut g = Growth::default();
        let s = GrowthSettings::default();
        let d = date(2026, 11, 30);
        let n = g.offer(draft("concise replies"), &s, d, ts(d)).unwrap();
        assert_eq!(n.status, GrowthStatus::Offered);
        assert!(n.about.as_ref().unwrap().is_person("sam@example.com"));
        assert!(g.offer(draft("something else"), &s, d, ts(d)).is_err());
        let next = d.tomorrow().unwrap();
        assert!(g.offer(draft("something else"), &s, next, ts(next)).is_ok());
        let off = GrowthSettings { cadence: Cadence::Off, ..s };
        assert!(g.may_offer(&off, date(2026, 12, 5)).is_err());
    }

    #[test]
    fn few_a_week_and_weekly_count_seven_days() {
        let s = GrowthSettings { cadence: Cadence::FewAWeek, ..GrowthSettings::default() };
        let mut g = Growth::default();
        let d = date(2026, 11, 1);
        for i in 0..3 {
            let day = add_days(d, i * 2);
            g.offer(draft(&format!("t{i}")), &s, day, ts(day)).unwrap();
        }
        assert!(g.may_offer(&s, add_days(d, 6)).is_err(), "three in seven days");
        assert!(g.may_offer(&s, add_days(d, 7)).is_ok(), "the first has left the window");
        let weekly = GrowthSettings { cadence: Cadence::Weekly, ..s };
        assert!(g.may_offer(&weekly, add_days(d, 10)).is_err());
        assert!(g.may_offer(&weekly, add_days(d, 11)).is_ok());
    }

    #[test]
    fn a_source_they_have_not_allowed_is_refused() {
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        let mut j = draft("sleep and mood");
        j.source = GrowthSource::Journal;
        assert!(g.offer(j.clone(), &GrowthSettings::default(), d, ts(d)).is_err());
        let mut s = GrowthSettings::default();
        s.sources.journal = true;
        assert!(g.offer(j, &s, d, ts(d)).is_ok());
    }

    #[test]
    fn a_theme_turned_down_twice_is_dropped() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 1);
        let a = g.offer(draft("Concise replies"), &s, d, ts(d)).unwrap();
        g.respond(&a.id, GrowthResponse::NotForMe, d, ts(d)).unwrap();
        let d2 = add_days(d, 1);
        let b = g.offer(draft("concise  replies!"), &s, d2, ts(d2)).unwrap();
        // Ignored: no answer in the lapse window.
        assert!(g.lapse(add_days(d2, LAPSE_DAYS + 1), ts(d2)));
        assert_eq!(g.note(&b.id).unwrap().status, GrowthStatus::Ignored);
        let later = add_days(d2, 9);
        assert_eq!(g.dropped_themes(later), vec!["Concise replies".to_string()]);
        assert!(g.offer(draft("concise replies"), &s, later, ts(later)).is_err());
        // Out of the window, it may come back.
        let much_later = add_days(d, DROP_WINDOW_DAYS + 2);
        assert!(g.dropped_themes(much_later).is_empty());
    }

    #[test]
    fn trying_sets_a_look_back_and_the_owner_closes_it() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        let n = g.offer(draft("concise replies"), &s, d, ts(d)).unwrap();
        assert_eq!(g.current(d).unwrap().id, n.id);
        assert!(g.respond(&n.id, GrowthResponse::Try, d, ts(d)).unwrap());
        assert!(!g.respond(&n.id, GrowthResponse::Try, d, ts(d)).unwrap(), "no change");
        assert!(g.current(d).is_none());
        assert_eq!(g.note(&n.id).unwrap().check_on, Some(add_days(d, DEFAULT_CHECK_DAYS)));
        assert!(g.due(add_days(d, 6)).is_empty());
        assert_eq!(g.due(add_days(d, 7)).len(), 1);
        assert_eq!(g.about_person("SAM@example.com", d).len(), 1);
        g.respond(&n.id, GrowthResponse::Helped, add_days(d, 7), ts(d)).unwrap();
        assert!(g.trying().is_empty());
        assert!(g.settle(&n.id, GrowthVerdict::NotHelpful, "no", d, ts(d)).is_err());
    }

    #[test]
    fn the_look_back_settles_or_waits() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        let n = g.offer(draft("concise replies"), &s, d, ts(d)).unwrap();
        g.respond(&n.id, GrowthResponse::Try, d, ts(d)).unwrap();
        let back = add_days(d, 7);
        let still =
            g.settle(&n.id, GrowthVerdict::StillTrying, "two of five short", back, ts(back));
        assert_eq!(still.unwrap().check_on, Some(add_days(back, DEFAULT_CHECK_DAYS)));
        let done = g.settle(&n.id, GrowthVerdict::Helped, "all short", back, ts(back)).unwrap();
        assert_eq!(done.status, GrowthStatus::Helped);
    }

    #[test]
    fn a_settled_note_is_not_reopened_but_may_turn_out_to_have_helped() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 1);
        let n = g.offer(draft("concise replies"), &s, d, ts(d)).unwrap();
        g.lapse(add_days(d, LAPSE_DAYS + 1), ts(d));
        let later = add_days(d, 9);
        for refused in [GrowthResponse::Try, GrowthResponse::NotForMe, GrowthResponse::StillTrying]
        {
            assert!(g.respond(&n.id, refused, later, ts(later)).is_err(), "{refused:?}");
        }
        assert_eq!(g.note(&n.id).unwrap().status, GrowthStatus::Ignored);
        assert!(g.respond(&n.id, GrowthResponse::Helped, later, ts(later)).unwrap());
        assert_eq!(g.note(&n.id).unwrap().status, GrowthStatus::Helped);
        assert!(g.respond(&n.id, GrowthResponse::NotForMe, later, ts(later)).is_err());
        assert!(g.respond(&n.id, GrowthResponse::NotHelpful, later, ts(later)).unwrap());
    }

    #[test]
    fn only_a_note_being_tried_is_looked_back_on_and_trying_since_holds() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 1);
        let n = g.offer(draft("concise replies"), &s, d, ts(d)).unwrap();
        assert!(g.settle(&n.id, GrowthVerdict::StillTrying, "x", d, ts(d)).is_err(), "offered");
        g.respond(&n.id, GrowthResponse::Try, d, ts(d)).unwrap();
        let week = add_days(d, 7);
        g.respond(&n.id, GrowthResponse::StillTrying, week, ts(week)).unwrap();
        assert_eq!(g.note(&n.id).unwrap().tried_on, Some(d), "since the first day");
        let still = g.settle(&n.id, GrowthVerdict::StillTrying, "two of five", week, ts(week));
        assert_eq!(still.unwrap().tried_on, Some(d));

        let other = add_days(d, 1);
        let m = g.offer(draft("listen more"), &s, other, ts(other)).unwrap();
        g.lapse(add_days(other, LAPSE_DAYS + 1), ts(other));
        assert!(g.settle(&m.id, GrowthVerdict::Helped, "x", week, ts(week)).is_err(), "ignored");
    }

    #[test]
    fn the_same_words_twice_are_one_focus() {
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        g.set_focus(&["Be concise".into(), " Be concise ".into(), "Listen".into()], d).unwrap();
        assert_eq!(g.focus.len(), 2);
    }

    #[test]
    fn focus_keeps_ids_for_unchanged_words_and_is_capped() {
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        g.set_focus(&["Be concise".into(), "Listen more".into()], d).unwrap();
        let id = g.focus[0].id.clone();
        g.set_focus(&["Be concise".into(), " ".into(), "Ask questions".into()], d).unwrap();
        assert_eq!(g.focus.len(), 2);
        assert_eq!(g.focus[0].id, id);
        let six: Vec<String> = (0..6).map(|i| format!("f{i}")).collect();
        assert!(g.set_focus(&six, d).is_err());
        let added = g.add_focus("Be concise", d).unwrap();
        assert_eq!(added.id, id);
        assert!(g.remove_focus(&id));
        assert!(!g.remove_focus(&id));
    }

    #[test]
    fn a_note_naming_a_missing_focus_or_a_long_wait_is_refused() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        let mut bad = draft("x");
        bad.focus = Some("nope".into());
        assert!(g.offer(bad, &s, d, ts(d)).is_err());
        let mut long = draft("x");
        long.check_days = Some(30);
        assert!(g.offer(long, &s, d, ts(d)).is_err());
    }

    #[test]
    fn the_week_theme_chosen_on_sunday_is_for_the_week_ahead() {
        let mut g = Growth::default();
        let sunday = date(2026, 11, 29);
        let theme = g
            .set_week(
                "Listen first",
                "you talked most in four meetings",
                sunday,
                Weekday::Monday,
                ts(sunday),
            )
            .unwrap();
        assert_eq!(theme.week_of, date(2026, 11, 30));
        assert!(g.week_theme(sunday, Weekday::Monday).is_some(), "the weekly brief that morning");
        assert!(g.week_theme(date(2026, 11, 30), Weekday::Monday).is_some());
        assert!(g.week_theme(date(2026, 12, 6), Weekday::Monday).is_some(), "its last day");
        assert!(g.week_theme(date(2026, 12, 7), Weekday::Monday).is_none());
        assert!(g.week_theme(date(2026, 11, 28), Weekday::Monday).is_none());
        // Chosen midweek, it is this week's.
        let wednesday = date(2026, 12, 2);
        let theme =
            g.set_week("Ask first", "why", wednesday, Weekday::Monday, ts(wednesday)).unwrap();
        assert_eq!(theme.week_of, date(2026, 11, 30));
    }

    #[test]
    fn notes_are_capped_keeping_the_newest() {
        let s = GrowthSettings::default();
        let mut g = Growth::default();
        let d = date(2026, 1, 1);
        for i in 0..(MAX_NOTES_KEPT as i32 + 5) {
            let day = add_days(d, i);
            g.offer(draft(&format!("t{i}")), &s, day, ts(day)).unwrap();
        }
        assert_eq!(g.notes.len(), MAX_NOTES_KEPT);
        assert_eq!(g.notes[0].theme, "t5");
    }

    #[test]
    fn settings_from_before_the_new_sources_take_them_from_the_old_switches() {
        let old: GrowthSources = serde_json::from_value(
            serde_json::json!({ "mail": false, "meetings": false, "time": false }),
        )
        .unwrap();
        assert!(!old.writing && !old.follow_through && !old.focus);
        assert!(old.planning, "planning reads tasks and the calendar, under no older switch");
        let kept: GrowthSources =
            serde_json::from_value(serde_json::json!({ "mail": false, "writing": true })).unwrap();
        assert!(kept.writing, "a choice made is kept");
        let fresh: GrowthSources = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(fresh, GrowthSources::default());
        let back: GrowthSources =
            serde_json::from_value(serde_json::to_value(GrowthSources::default()).unwrap())
                .unwrap();
        assert_eq!(back, GrowthSources::default());
    }

    #[test]
    fn a_check_before_sending_is_kept_on_one_line() {
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        let mut with = draft("ask first");
        with.send_check = Some("The ask is first\n and has a date ".into());
        let n = g.offer(with, &GrowthSettings::default(), d, ts(d)).unwrap();
        assert_eq!(n.send_check.as_deref(), Some("The ask is first and has a date"));
    }

    #[test]
    fn the_view_round_trips_in_camel_case() {
        let mut g = Growth::default();
        let d = date(2026, 11, 30);
        g.offer(draft("concise replies"), &GrowthSettings::default(), d, ts(d)).unwrap();
        let v = GrowthView::of(&g, &GrowthSettings::default(), true, d);
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["current"]["about"]["type"], "person");
        assert_eq!(json["settings"]["cadence"], "daily");
        assert_eq!(json["settings"]["sources"]["journal"], false);
        let back: GrowthView = serde_json::from_value(json).unwrap();
        assert_eq!(back, v);
    }
}
