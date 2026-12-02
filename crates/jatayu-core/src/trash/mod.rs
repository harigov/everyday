//! Recently deleted: what a delete removed, kept sealed for the vault's
//! retention period so it can be put back.
//!
//! A delete of anything the person or the assistant wrote or curated -- a
//! note, a project and its tasks, a journal entry, a memory, a goal, a shelf,
//! a medication they entered -- first saves a [`TrashEntry`] holding the record
//! *and everything its delete takes with it* (a note's transcript and meeting
//! links, a project's tasks, subtasks and time blocks), then deletes as it
//! always did. Putting it back writes every one of those records again under
//! the ids they had, so whatever linked to them links again, and search
//! indexes them again through the same saves that indexed them the first time.
//! After the retention period ([`crate::files::FilesSettings::trash_days`],
//! one setting for files and records alike) the hourly sweep deletes the entry
//! for good.
//!
//! # Why a snapshot and not a "deleted" flag
//!
//! A flag on every table would need a filter in every list, every search,
//! every count and every tool the assistant has, and one forgotten filter
//! hands a deleted record straight back to a model. A snapshot leaves every
//! query as it was: deleted is deleted, until it is put back.
//!
//! # Why domain records and not raw rows
//!
//! Rows would break on the first schema migration inside the retention
//! period, and some deletes change records they do not delete (a note's
//! delete rewrites the recording that pointed at it). The domain types are
//! what every schema step already keeps readable through `serde` defaults.
//!
//! # What is not kept here
//!
//! - Mail, which has the server's Trash, and files, which have their own.
//! - Copies of what is held elsewhere: an event on a synced calendar that has
//!   guests (deleting it tells them, and that cannot be taken back), bank
//!   transactions, imported health samples, screen time, feeds.
//! - Housekeeping that cleans itself up: jobs, runs, proposals.
//! - Secrets and biometrics, deleted for real on purpose: accounts,
//!   connections, chat links, voiceprints.
//!
//! See `docs/plans/trash.md` and [`crate::vault::Vault::keep_deleted`].

pub mod agent;
pub mod events;
pub mod health;
pub mod library;
pub mod notes;
pub mod tasks;

use crate::id::TrashId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// What kind of thing a [`TrashEntry`] holds. In the sealed summary, never in
/// the clear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum TrashKind {
    Note,
    Template,
    WritingAssist,
    Entry,
    Journal,
    Project,
    Task,
    Block,
    Goal,
    Area,
    Tracker,
    Reading,
    Memory,
    Skill,
    Routine,
    Conversation,
    Shelf,
    Item,
    Log,
    Album,
    Medication,
    Dose,
    Allergy,
    Condition,
    Lab,
    Meal,
    Food,
    Workout,
    MoneyCategory,
    MoneyRule,
    Event,
}

impl TrashKind {
    /// Every kind, for a test that means "every kind".
    pub const ALL: [TrashKind; 31] = [
        TrashKind::Note,
        TrashKind::Template,
        TrashKind::WritingAssist,
        TrashKind::Entry,
        TrashKind::Journal,
        TrashKind::Project,
        TrashKind::Task,
        TrashKind::Block,
        TrashKind::Goal,
        TrashKind::Area,
        TrashKind::Tracker,
        TrashKind::Reading,
        TrashKind::Memory,
        TrashKind::Skill,
        TrashKind::Routine,
        TrashKind::Conversation,
        TrashKind::Shelf,
        TrashKind::Item,
        TrashKind::Log,
        TrashKind::Album,
        TrashKind::Medication,
        TrashKind::Dose,
        TrashKind::Allergy,
        TrashKind::Condition,
        TrashKind::Lab,
        TrashKind::Meal,
        TrashKind::Food,
        TrashKind::Workout,
        TrashKind::MoneyCategory,
        TrashKind::MoneyRule,
        TrashKind::Event,
    ];

    /// What a person calls one of these, for the Recently deleted list.
    pub fn label(self) -> &'static str {
        match self {
            TrashKind::Note => "Note",
            TrashKind::Template => "Template",
            TrashKind::WritingAssist => "Writing help",
            TrashKind::Entry => "Journal entry",
            TrashKind::Journal => "Journal",
            TrashKind::Project => "Project",
            TrashKind::Task => "Task",
            TrashKind::Block => "Time block",
            TrashKind::Goal => "Goal",
            TrashKind::Area => "Area",
            TrashKind::Tracker => "Tracker",
            TrashKind::Reading => "Reading",
            TrashKind::Memory => "Memory",
            TrashKind::Skill => "Skill",
            TrashKind::Routine => "Routine",
            TrashKind::Conversation => "Conversation",
            TrashKind::Shelf => "Shelf",
            TrashKind::Item => "Library item",
            TrashKind::Log => "Library log",
            TrashKind::Album => "Album",
            TrashKind::Medication => "Medication",
            TrashKind::Dose => "Dose",
            TrashKind::Allergy => "Allergy",
            TrashKind::Condition => "Condition",
            TrashKind::Lab => "Lab result",
            TrashKind::Meal => "Meal",
            TrashKind::Food => "Food",
            TrashKind::Workout => "Workout",
            TrashKind::MoneyCategory => "Money category",
            TrashKind::MoneyRule => "Money rule",
            TrashKind::Event => "Event",
        }
    }

    /// The domain a caller must be allowed to see this kind's entries --
    /// the same domain its live records answer to. What a list of Recently
    /// deleted shows a caller of narrower scope, and what it may restore.
    pub fn domain(self) -> crate::agent::tools::Domain {
        use crate::agent::tools::Domain;
        match self {
            TrashKind::Note | TrashKind::Template => Domain::Notes,
            TrashKind::WritingAssist => Domain::Agent,
            TrashKind::Entry | TrashKind::Journal => Domain::Journals,
            TrashKind::Project | TrashKind::Task | TrashKind::Block => Domain::Tasks,
            TrashKind::Goal | TrashKind::Area => Domain::Purpose,
            TrashKind::Tracker | TrashKind::Reading => Domain::Trackers,
            TrashKind::Memory | TrashKind::Skill | TrashKind::Conversation => Domain::Agent,
            TrashKind::Routine => Domain::Routines,
            TrashKind::Shelf | TrashKind::Item | TrashKind::Log => Domain::Library,
            TrashKind::Album => Domain::Files,
            TrashKind::Medication
            | TrashKind::Dose
            | TrashKind::Allergy
            | TrashKind::Condition
            | TrashKind::Lab
            | TrashKind::Meal
            | TrashKind::Food
            | TrashKind::Workout => Domain::Health,
            TrashKind::MoneyCategory | TrashKind::MoneyRule => Domain::Money,
            TrashKind::Event => Domain::Calendars,
        }
    }
}

/// One thing in Recently deleted, as a list shows it. Sealed on its own,
/// apart from the [`Trashed`] payload, so a list never decrypts the records.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct TrashSummary {
    pub id: TrashId,
    pub kind: TrashKind,
    /// The id the record had, and will have again once put back.
    pub record_id: String,
    /// What it was called: a note's title, a task's, a memory's first words.
    pub title: String,
    /// What else went with it, in a few words: "with 5 tasks", "and its
    /// transcript". `None` when nothing did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub deleted_at: Timestamp,
    /// When the sweep will delete it for good: `deleted_at` plus the
    /// retention period as it stands now. Worked out when listed, not stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purge_at: Option<Timestamp>,
}

/// One thing in Recently deleted, whole: what a list shows, and everything
/// needed to put it back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrashEntry {
    pub summary: TrashSummary,
    pub payload: Trashed,
}

/// Everything one delete removed, by kind. Each payload is defined beside the
/// domain it belongs to (`trash::notes`, `trash::tasks`, ...), and knows how
/// to put itself back and what to let go of when it is deleted for good --
/// see `crate::vault::trash`.
///
/// Serialised by name (`{"note": {...}}`), so a payload that gains a field
/// with a `serde(default)` still reads back an entry saved before it did.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trashed {
    Note(notes::TrashedNote),
    Template(notes::TrashedTemplate),
    WritingAssist(notes::TrashedWritingAssist),
    Entry(notes::TrashedEntry),
    Journal(notes::TrashedJournal),
    Project(tasks::TrashedProject),
    Task(tasks::TrashedTask),
    Block(tasks::TrashedBlock),
    Goal(tasks::TrashedGoal),
    Area(tasks::TrashedArea),
    Tracker(tasks::TrashedTracker),
    Reading(tasks::TrashedReading),
    Memory(agent::TrashedMemory),
    Skill(agent::TrashedSkill),
    Routine(agent::TrashedRoutine),
    Conversation(agent::TrashedConversation),
    Shelf(library::TrashedShelf),
    Item(library::TrashedItem),
    Log(library::TrashedLog),
    Album(library::TrashedAlbum),
    Medication(health::TrashedMedication),
    Dose(health::TrashedDose),
    Allergy(health::TrashedAllergy),
    Condition(health::TrashedCondition),
    Lab(health::TrashedLab),
    Meal(health::TrashedMeal),
    Food(health::TrashedFood),
    Workout(health::TrashedWorkout),
    MoneyCategory(health::TrashedMoneyCategory),
    MoneyRule(health::TrashedMoneyRule),
    Event(events::TrashedEvent),
}

impl Trashed {
    /// Which kind this payload is.
    pub fn kind(&self) -> TrashKind {
        match self {
            Trashed::Note(_) => TrashKind::Note,
            Trashed::Template(_) => TrashKind::Template,
            Trashed::WritingAssist(_) => TrashKind::WritingAssist,
            Trashed::Entry(_) => TrashKind::Entry,
            Trashed::Journal(_) => TrashKind::Journal,
            Trashed::Project(_) => TrashKind::Project,
            Trashed::Task(_) => TrashKind::Task,
            Trashed::Block(_) => TrashKind::Block,
            Trashed::Goal(_) => TrashKind::Goal,
            Trashed::Area(_) => TrashKind::Area,
            Trashed::Tracker(_) => TrashKind::Tracker,
            Trashed::Reading(_) => TrashKind::Reading,
            Trashed::Memory(_) => TrashKind::Memory,
            Trashed::Skill(_) => TrashKind::Skill,
            Trashed::Routine(_) => TrashKind::Routine,
            Trashed::Conversation(_) => TrashKind::Conversation,
            Trashed::Shelf(_) => TrashKind::Shelf,
            Trashed::Item(_) => TrashKind::Item,
            Trashed::Log(_) => TrashKind::Log,
            Trashed::Album(_) => TrashKind::Album,
            Trashed::Medication(_) => TrashKind::Medication,
            Trashed::Dose(_) => TrashKind::Dose,
            Trashed::Allergy(_) => TrashKind::Allergy,
            Trashed::Condition(_) => TrashKind::Condition,
            Trashed::Lab(_) => TrashKind::Lab,
            Trashed::Meal(_) => TrashKind::Meal,
            Trashed::Food(_) => TrashKind::Food,
            Trashed::Workout(_) => TrashKind::Workout,
            Trashed::MoneyCategory(_) => TrashKind::MoneyCategory,
            Trashed::MoneyRule(_) => TrashKind::MoneyRule,
            Trashed::Event(_) => TrashKind::Event,
        }
    }
}

/// Additional authenticated data for a trash entry's sealed payload.
pub fn trash_aad(id: TrashId) -> Vec<u8> {
    format!("jatayu.trash.v1:{id}").into_bytes()
}

/// Additional authenticated data for a trash entry's sealed summary.
pub fn trash_summary_aad(id: TrashId) -> Vec<u8> {
    format!("jatayu.trash_summary.v1:{id}").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ALL` and `label` agree, and every kind answers to a domain.
    #[test]
    fn every_kind_is_listed_once() {
        let mut seen = std::collections::HashSet::new();
        for kind in TrashKind::ALL {
            assert!(seen.insert(kind), "{kind:?} twice");
            assert!(!kind.label().is_empty());
            let _ = kind.domain();
        }
    }
}
