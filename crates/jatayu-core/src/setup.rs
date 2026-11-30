//! Setting Jatayu up: how far the person has got through the setup wizard,
//! what they told the "getting to know you" interview, and which apps they
//! keep switched off. See `docs/plans/onboarding.md`.
//!
//! # Why a record of its own
//!
//! A sealed singleton rather than a field on the profile or the assistant's
//! settings, for the reason [`crate::karma::KarmaBook`] gives: both of those
//! are saved whole from a pane, and a pane saved after the wizard would carry
//! back whatever it had loaded before -- undoing a step, or bringing the
//! wizard back.
//!
//! # `None` is an old vault
//!
//! [`crate::Vault::setup_progress`] answers `None` for a vault that never had
//! a wizard -- every vault made before this existed. Those are not walked
//! through it, and not shown a "finish setting up" card: they were set up
//! long ago by hand. A vault made (or joined) since starts its record
//! straight away, so `Some` with `finished: false` is a wizard to resume.

use crate::{Error, Result};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The most a record may hold, serialised. Generous for a dozen answers and
/// a family; small enough that a runaway client cannot grow it without end.
pub const MAX_SETUP_BYTES: usize = 64 * 1024;

/// The longest any one free-text answer may be.
pub const MAX_ANSWER_BYTES: usize = 4_000;

/// The most step ids, chip ids, app ids or family members one list may hold.
pub const MAX_LIST: usize = 64;

/// Who will use this Jatayu: the first question a new one asks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Audience {
    /// Only its owner.
    #[default]
    JustMe,
    /// Its owner and other people, each with a vault of their own on one
    /// server -- `jatayu serve --multi-user`.
    Household,
}

/// How far the wizard has got, and the choices it keeps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct SetupProgress {
    /// Step ids finished, in the order they were (`"ai"`, `"you"`, ...).
    /// Free strings: the steps are the interface's to name.
    pub done: Vec<String>,
    /// Step ids passed over with "Skip": what the "Finish setting up" card
    /// offers to come back to.
    pub skipped: Vec<String>,
    /// The wizard is over -- finished or skipped as a whole. A re-run from
    /// Settings sets it back to false.
    pub finished: bool,
    /// The "Finish setting up" card was put away.
    pub dismissed: bool,
    pub audience: Audience,
    /// "Use it from your phone and other computers".
    pub devices: bool,
    /// Apps the person switched off (interface section ids, `"money"`).
    /// The journal cannot be switched off; the interface ignores it here.
    pub apps_off: Vec<String>,
    /// What the interview was told, kept so that running it again from
    /// Settings starts from the last answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<InterviewAnswers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
}

/// Somebody in the family, as the interview asks for them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct FamilyMember {
    pub name: String,
    /// "Partner", "Daughter", "Mum" -- the person's own word.
    pub relationship: String,
    /// `YYYY-MM-DD`, or `MM-DD` when the year is not known. Empty: not said.
    pub birthday: String,
}

/// The interview's answers. Chips are ids the interface names
/// (`"brief"`, `"sports"`); everything else is the person's own words.
/// Every field may be empty: every question can be skipped.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct InterviewAnswers {
    /// What to call them.
    pub call_me: String,
    /// Roughly where they live -- a city -- for About you's location, which
    /// the weather reads.
    pub city: String,
    /// How it should talk to them: chip ids (`"brief"`, `"warm"`, `"blunt"`,
    /// `"casual"`, `"funny"`, ...).
    pub tone: Vec<String>,
    /// How hard it should push: `"gentle"`, `"steady"` or `"firm"`; empty
    /// leaves the assistant's own default.
    pub push: String,
    /// What annoys them in a reply, in their words.
    pub dislikes: String,
    /// The language they want it to use, when not English.
    pub language: String,
    /// Interests: chip ids (`"politics"`, `"sports"`, `"film"`, ...).
    pub interests: Vec<String>,
    /// Teams, artists, shows -- the particulars behind the chips.
    pub interests_more: String,
    /// `HH:MM`, empty when not said.
    pub wake: String,
    pub sleep: String,
    /// Weekday ids they work (`"mon"` ... `"sun"`).
    pub work_days: Vec<String>,
    /// `HH:MM`, empty when not said.
    pub work_start: String,
    pub work_end: String,
    /// Anything else about their week: "Tuesdays are back-to-back".
    pub schedule_more: String,
    pub family: Vec<FamilyMember>,
    pub family_more: String,
    /// What matters most right now, one thing to a line.
    pub priorities: String,
    /// Hobbies: chip ids, and their own words.
    pub hobbies: Vec<String>,
    pub hobbies_more: String,
    /// Anything else they want true of the assistant.
    pub soul_more: String,
}

/// A goal the interview suggests, under an area by name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct DraftGoal {
    pub title: String,
    /// One of the person's areas, or one of the suggested ones (Work,
    /// Family, Health, Friends, Myself).
    pub area: String,
}

/// A habit the interview suggests: a yes/no tracker done some days a week.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct DraftHabit {
    pub name: String,
    /// 1..=7.
    pub per_week: u32,
}

/// What the model made of the answers: the prose the person could not easily
/// write, and the goals and habits their own words imply. Shown in "Here's
/// what I'll set up" and written only once they agree.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct InterviewDraft {
    /// The soul: who the assistant should be, in the second person ("Be
    /// brief. Call me Sam."). Temperament, not procedure.
    pub soul: String,
    /// A paragraph for About you, in the first person.
    pub about: String,
    /// What matters this month, a line or two.
    pub month: String,
    pub goals: Vec<DraftGoal>,
    pub habits: Vec<DraftHabit>,
}

fn check_text(what: &str, value: &str) -> Result<()> {
    if value.len() > MAX_ANSWER_BYTES {
        return Err(Error::Invalid(format!("{what} is too long")));
    }
    Ok(())
}

fn check_list(what: &str, len: usize) -> Result<()> {
    if len > MAX_LIST {
        return Err(Error::Invalid(format!("too many {what}")));
    }
    Ok(())
}

impl InterviewAnswers {
    pub fn validate(&self) -> Result<()> {
        for (what, value) in [
            ("what to call you", &self.call_me),
            ("the city", &self.city),
            ("the push", &self.push),
            ("what annoys you", &self.dislikes),
            ("the language", &self.language),
            ("the interests", &self.interests_more),
            ("the wake time", &self.wake),
            ("the sleep time", &self.sleep),
            ("the work start", &self.work_start),
            ("the work end", &self.work_end),
            ("the schedule", &self.schedule_more),
            ("the family", &self.family_more),
            ("the priorities", &self.priorities),
            ("the hobbies", &self.hobbies_more),
            ("anything else", &self.soul_more),
        ] {
            check_text(what, value)?;
        }
        check_list("tone choices", self.tone.len())?;
        check_list("interests", self.interests.len())?;
        check_list("work days", self.work_days.len())?;
        check_list("family members", self.family.len())?;
        check_list("hobbies", self.hobbies.len())?;
        for member in &self.family {
            check_text("a name", &member.name)?;
            check_text("a relationship", &member.relationship)?;
            check_text("a birthday", &member.birthday)?;
        }
        Ok(())
    }
}

impl SetupProgress {
    pub fn validate(&self) -> Result<()> {
        check_list("finished steps", self.done.len())?;
        check_list("skipped steps", self.skipped.len())?;
        check_list("switched-off apps", self.apps_off.len())?;
        if let Some(answers) = &self.answers {
            answers.validate()?;
        }
        let bytes = serde_json::to_vec(self).map_err(|e| Error::Invalid(e.to_string()))?.len();
        if bytes > MAX_SETUP_BYTES {
            return Err(Error::Invalid("the setup record is too large".into()));
        }
        Ok(())
    }
}

/// The label the record is sealed under. Pinned: changing it would make every
/// vault's record unreadable.
pub fn setup_aad() -> Vec<u8> {
    b"jatayu.setup-progress.v1".to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_record_reads_and_validates() {
        let p: SetupProgress = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(p, SetupProgress::default());
        assert!(p.validate().is_ok());
        assert_eq!(serde_json::to_value(Audience::Household).unwrap(), "household");
    }

    #[test]
    fn a_runaway_answer_is_refused() {
        let p = SetupProgress {
            answers: Some(InterviewAnswers {
                dislikes: "x".repeat(MAX_ANSWER_BYTES + 1),
                ..InterviewAnswers::default()
            }),
            ..SetupProgress::default()
        };
        assert!(p.validate().is_err());
    }
}
