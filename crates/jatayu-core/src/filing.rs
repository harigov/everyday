//! Filing: putting a new task under a project, a goal or an area, a new
//! project under a goal or an area, and a new goal under an area -- by asking
//! the decision model which of the person's own fits.
//!
//! ```text
//!   Area ──── Goal ──── Project ──── Task
//!     ▲         ▲          ▲
//!     │         │          └── a new task with no project and no purpose
//!     │         └───────────── a new project with no purpose
//!     └─────────────────────── a goal typed without an area
//! ```
//!
//! # What is asked, and of whom
//!
//! One choice question per record: which of these fits? The options are the
//! person's open projects, active goals and areas (whichever apply), plus
//! "something new" and "none of these" -- see [`task_candidates`],
//! [`project_candidates`] and [`goal_candidates`]. The decision model answers
//! when one is switched on, and the Small model, asked for one option's name,
//! when none is. An answer less sure than [`FILING_CONFIDENCE`] files nothing.
//!
//! # Something new
//!
//! A decision model only chooses; it cannot name anything. When it says a
//! task belongs to a project that does not exist yet, the Small model names
//! the project and it is made at once -- projects are cheap, and the person
//! said they may be made without asking. A new goal, or a new area, is the
//! person's to agree to: the record is marked [`FilingOutcome::Ask`], and the
//! interface asks ("File this under a new goal, 'Japan trip', in Fun?").
//!
//! # Once
//!
//! A record is looked at once, when it is new: [`FilingMark`] says it was,
//! whatever came of it, so a task the person later moves back to the inbox
//! stays there. Only records made in the last [`FILING_WINDOW_DAYS`] are
//! looked at, so switching this on does not send a vault's whole backlog to a
//! model at once.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::id::{AreaId, GoalId, ProjectId};
use crate::purpose::{Area, Goal, GoalStatus, Purpose};
use crate::task::Project;

/// The least probability an answer must have to file anything. Under it, the
/// record is left where it was ([`FilingOutcome::Left`]).
pub const FILING_CONFIDENCE: f64 = 0.55;

/// How new a task or project must be to be looked at.
pub const FILING_WINDOW_DAYS: i64 = 14;

/// The most existing records offered as options in one question. The
/// newest-touched first; past this the model is choosing from a list nobody
/// could read either.
pub const MAX_CANDIDATES: usize = 40;

/// Settings → AI features, "Filing". Kept in the assistant's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FilingSettings {
    /// Whether new tasks and projects are filed at all, and goals typed
    /// without an area are given one.
    #[serde(default = "yes")]
    pub on: bool,
    /// Whether a task none of the projects fits may have a project made for
    /// it, without asking.
    #[serde(default = "yes")]
    pub new_projects: bool,
    /// Whether filing may suggest a new goal or a new area -- always asked
    /// first, never made on its own.
    #[serde(default = "yes")]
    pub suggest_new: bool,
}

fn yes() -> bool {
    true
}

impl Default for FilingSettings {
    fn default() -> Self {
        Self { on: true, new_projects: true, suggest_new: true }
    }
}

impl FilingSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// What filing did with one record, and when. See the module docs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct FilingMark {
    pub at: Timestamp,
    pub outcome: FilingOutcome,
}

impl FilingMark {
    pub fn now(outcome: FilingOutcome) -> Self {
        Self { at: Timestamp::now(), outcome }
    }

    /// Whether this record is waiting on the person to agree to something new.
    pub fn is_asking(&self) -> bool {
        matches!(self.outcome, FilingOutcome::Ask { .. })
    }
}

/// What came of looking at one record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FilingOutcome {
    /// Put under `into`. `confidence` is the probability the model gave it.
    Filed {
        into: FiledInto,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
    },
    /// Looked at and left where it was: nothing fitted well enough, the model
    /// said none of them, or it could not answer about this record.
    Left,
    /// It belongs under something that does not exist yet, which the person
    /// is asked to agree to.
    Ask { new: NewParent },
    /// The person said no to an [`FilingOutcome::Ask`].
    Declined,
}

/// What a record was filed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FiledInto {
    /// A project that was there already. Tasks only.
    Project {
        id: ProjectId,
    },
    /// A project filing made for this task, without asking.
    NewProject {
        id: ProjectId,
    },
    Goal {
        id: GoalId,
    },
    Area {
        id: AreaId,
    },
}

impl FiledInto {
    /// The purpose this sets, for a goal or an area. `None` for a project,
    /// which is a `project_id` rather than a purpose.
    pub fn purpose(&self) -> Option<Purpose> {
        match *self {
            FiledInto::Goal { id } => Some(Purpose::Goal { id }),
            FiledInto::Area { id } => Some(Purpose::Area { id }),
            FiledInto::Project { .. } | FiledInto::NewProject { .. } => None,
        }
    }

    pub fn project_id(&self) -> Option<ProjectId> {
        match *self {
            FiledInto::Project { id } | FiledInto::NewProject { id } => Some(id),
            _ => None,
        }
    }
}

/// Something new filing would make, if the person agrees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum NewParent {
    /// A new goal, under an area that exists.
    Goal { title: String, area_id: AreaId },
    /// A new area.
    Area { name: String },
    /// A new goal under a new area: the model chose "a new goal" and none of
    /// the areas fits it either. Accepting makes both, the area first.
    GoalInNewArea { title: String, area_name: String },
}

/// What a goal typed without an area should be put under -- the answer to
/// `suggest_goal_area`, which the interface asks before it saves the goal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AreaSuggestion {
    /// An area that exists.
    Area {
        area_id: AreaId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        confidence: Option<f64>,
    },
    /// None fits; this is what a new one could be called. The person is asked
    /// before it is made.
    NewArea { name: String },
    /// No answer: no model, nothing sure enough, or filing is off. `why` says
    /// which, for a person.
    Unsure {
        #[serde(default)]
        why: String,
    },
}

/// What choosing an option would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Project(ProjectId),
    Goal(GoalId),
    Area(AreaId),
    /// Make a project for it (tasks only).
    NewProject,
    /// Suggest a new goal (tasks and projects).
    NewGoal,
    /// Suggest a new area (goals only).
    NewArea,
    /// None of these: leave it.
    Nothing,
}

/// One option of a filing question: its name, which the model answers with
/// and which is unique within one question, what it is, and what choosing it
/// would do.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub name: String,
    pub description: String,
    pub target: Target,
}

/// The name of the option that applies to "a new project", and so on. Public
/// so a caller can tell which of the options it asked about it was given
/// without comparing prose.
pub const NEW_PROJECT: &str = "A new project";
pub const NEW_GOAL: &str = "A new goal";
pub const NEW_AREA: &str = "A new area";
pub const NONE_OF_THESE: &str = "None of these";

/// How much of a record's notes is offered as its description. A model
/// choosing among forty options reads the first line or two of each.
const DESCRIPTION_CHARS: usize = 200;

/// One existing record on offer, before it is named: when it was last
/// touched (for the cap), and the option it makes.
struct Offer {
    updated_at: Timestamp,
    name: String,
    description: String,
    target: Target,
}

/// The options for a new task: open projects, active goals, areas that are
/// not archived, then "a new project" (when `new_projects`), "a new goal"
/// (when `suggest_new`) and "none of these". Names are unique and say what
/// kind each is ("Project: Taxes 2026", "Goal: Lower my A1c (Health)",
/// "Area: Health"); descriptions carry the record's notes, shortened.
/// At most [`MAX_CANDIDATES`] existing records.
///
/// Only *active* goals are offered. A paused goal is "real, and deliberately
/// not now": new work filed under it would be work the person has said they
/// are not doing. Goals under an archived area are left out with it.
pub fn task_candidates(
    projects: &[Project],
    goals: &[Goal],
    areas: &[Area],
    settings: &FilingSettings,
) -> Vec<Candidate> {
    let mut out = existing(projects, goals, areas);
    if settings.new_projects {
        out.push(Candidate {
            name: NEW_PROJECT.into(),
            description: "A new project: this task is the first step of a distinct body of work \
                          with several steps that none of the projects above covers."
                .into(),
            target: Target::NewProject,
        });
    }
    if settings.suggest_new {
        out.push(new_goal());
    }
    out.push(none_of_these());
    out
}

/// The options for a new project: active goals, areas, then "a new goal"
/// (when `suggest_new`) and "none of these".
pub fn project_candidates(
    goals: &[Goal],
    areas: &[Area],
    settings: &FilingSettings,
) -> Vec<Candidate> {
    let mut out = existing(&[], goals, areas);
    if settings.suggest_new {
        out.push(new_goal());
    }
    out.push(none_of_these());
    out
}

/// The options for a goal typed without an area: the areas, then "a new
/// area" (when `suggest_new`) and "none of these".
pub fn goal_candidates(areas: &[Area], settings: &FilingSettings) -> Vec<Candidate> {
    let mut out = existing(&[], &[], areas);
    if settings.suggest_new {
        out.push(Candidate {
            name: NEW_AREA.into(),
            description: "A new area: this goal belongs to a part of life none of the areas \
                          above covers."
                .into(),
            target: Target::NewArea,
        });
    }
    out.push(none_of_these());
    out
}

fn new_goal() -> Candidate {
    Candidate {
        name: NEW_GOAL.into(),
        description: "A new goal: this is part of an outcome the person is working towards that \
                      none of the goals above describes."
            .into(),
        target: Target::NewGoal,
    }
}

fn none_of_these() -> Candidate {
    Candidate {
        name: NONE_OF_THESE.into(),
        description: "None of these: it fits none of them well \u{2014} leave it in the inbox."
            .into(),
        target: Target::Nothing,
    }
}

/// The person's own records as options, projects then goals then areas. Every
/// area is offered (there are a handful, and they are the safest answer); what
/// is left of [`MAX_CANDIDATES`] goes to the projects and goals touched most
/// recently.
fn existing(projects: &[Project], goals: &[Goal], areas: &[Area]) -> Vec<Candidate> {
    let live_areas: Vec<&Area> = areas.iter().filter(|a| !a.archived).collect();
    let area_name = |id: AreaId| areas.iter().find(|a| a.id == id).map(|a| a.name.trim());

    let mut offers: Vec<Offer> = Vec::new();
    for p in projects.iter().filter(|p| p.status.is_open()) {
        let mut description = shorten(&p.notes);
        let serves = match p.purpose {
            Some(Purpose::Goal { id }) => goals
                .iter()
                .find(|g| g.id == id)
                .map(|g| format!("Serves the goal \u{201c}{}\u{201d}.", g.title.trim())),
            Some(Purpose::Area { id }) => {
                area_name(id).map(|n| format!("Serves the area \u{201c}{n}\u{201d}."))
            }
            None => None,
        };
        if let Some(serves) = serves {
            description =
                if description.is_empty() { serves } else { format!("{description} {serves}") };
        }
        offers.push(Offer {
            updated_at: p.updated_at,
            name: format!("Project: {}", p.name.trim()),
            description,
            target: Target::Project(p.id),
        });
    }
    for g in goals.iter().filter(|g| g.status == GoalStatus::Active) {
        if areas.iter().any(|a| a.id == g.area_id && a.archived) {
            continue;
        }
        let name = match area_name(g.area_id) {
            Some(area) => format!("Goal: {} ({area})", g.title.trim()),
            None => format!("Goal: {}", g.title.trim()),
        };
        offers.push(Offer {
            updated_at: g.updated_at,
            name,
            description: shorten(&g.notes),
            target: Target::Goal(g.id),
        });
    }
    // Newest first, and the sort is stable: records touched together keep the
    // order they came in.
    offers.sort_by_key(|o| std::cmp::Reverse(o.updated_at));
    let room = MAX_CANDIDATES.saturating_sub(live_areas.len().min(MAX_CANDIDATES));
    offers.truncate(room);
    // Back to a stable reading order: projects, then goals.
    offers.sort_by_key(|o| matches!(o.target, Target::Goal(_)));

    let mut taken: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let areas_offered = live_areas.into_iter().take(MAX_CANDIDATES).map(|a| Offer {
        updated_at: a.updated_at,
        name: format!("Area: {}", a.name.trim()),
        description: shorten(&a.notes),
        target: Target::Area(a.id),
    });
    for offer in offers.into_iter().chain(areas_offered) {
        out.push(Candidate {
            name: unique(&mut taken, offer.name),
            description: offer.description,
            target: offer.target,
        });
    }
    out
}

/// `name`, or `name (2)`, `name (3)` ... when one like it -- compared without
/// regard to case, as [`chosen`] does -- is already in `taken`.
fn unique(taken: &mut Vec<String>, name: String) -> String {
    let mut candidate = name.clone();
    let mut n = 1;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&candidate)) {
        n += 1;
        candidate = format!("{name} ({n})");
    }
    taken.push(candidate.clone());
    candidate
}

/// `notes` on one line and no longer than [`DESCRIPTION_CHARS`].
fn shorten(notes: &str) -> String {
    let flat = notes.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= DESCRIPTION_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(DESCRIPTION_CHARS).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// The candidate the model named, by its name -- trimmed and compared without
/// regard to case, since a model may echo either. `None` for a name that is
/// not one of them.
pub fn chosen<'a>(candidates: &'a [Candidate], name: &str) -> Option<&'a Candidate> {
    let want = name.trim();
    candidates.iter().find(|c| c.name.trim().eq_ignore_ascii_case(want))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::ProjectStatus;

    fn on() -> FilingSettings {
        FilingSettings::default()
    }

    fn names(c: &[Candidate]) -> Vec<&str> {
        c.iter().map(|c| c.name.as_str()).collect()
    }

    fn area(name: &str) -> Area {
        Area::new(name)
    }

    #[test]
    fn a_task_is_offered_projects_goals_areas_and_the_new_and_none_options() {
        let health = area("Health");
        let goal = Goal::new(health.id, "Lower my A1c");
        let project = Project::new("Taxes 2026");
        let c = task_candidates(
            std::slice::from_ref(&project),
            std::slice::from_ref(&goal),
            std::slice::from_ref(&health),
            &on(),
        );
        assert_eq!(
            names(&c),
            [
                "Project: Taxes 2026",
                "Goal: Lower my A1c (Health)",
                "Area: Health",
                NEW_PROJECT,
                NEW_GOAL,
                NONE_OF_THESE
            ]
        );
        assert_eq!(c[0].target, Target::Project(project.id));
        assert_eq!(c[1].target, Target::Goal(goal.id));
        assert_eq!(c[2].target, Target::Area(health.id));
        assert_eq!(c[3].target, Target::NewProject);
        assert_eq!(c[4].target, Target::NewGoal);
        assert_eq!(c[5].target, Target::Nothing);
        assert!(c[3].description.starts_with("A new project:"));
        assert!(c[5].description.starts_with("None of these:"));
    }

    #[test]
    fn settings_switch_the_new_options_off() {
        let a = area("Health");
        let none = FilingSettings { on: true, new_projects: false, suggest_new: false };
        let c = task_candidates(&[], &[], std::slice::from_ref(&a), &none);
        assert_eq!(names(&c), ["Area: Health", NONE_OF_THESE]);
        let only_projects = FilingSettings { suggest_new: false, ..on() };
        assert_eq!(
            names(&task_candidates(&[], &[], std::slice::from_ref(&a), &only_projects)),
            ["Area: Health", NEW_PROJECT, NONE_OF_THESE]
        );
        assert_eq!(
            names(&project_candidates(&[], std::slice::from_ref(&a), &none)),
            ["Area: Health", NONE_OF_THESE]
        );
        assert_eq!(
            names(&goal_candidates(std::slice::from_ref(&a), &none)),
            ["Area: Health", NONE_OF_THESE]
        );
        assert_eq!(names(&goal_candidates(&[a], &on())), ["Area: Health", NEW_AREA, NONE_OF_THESE]);
    }

    #[test]
    fn a_project_is_never_offered_a_new_project() {
        let a = area("Health");
        let c = project_candidates(&[], &[a], &on());
        assert_eq!(names(&c), ["Area: Health", NEW_GOAL, NONE_OF_THESE]);
    }

    #[test]
    fn closed_projects_inactive_goals_and_archived_areas_are_left_out() {
        let live = area("Home");
        let mut archived = area("Old job");
        archived.archived = true;
        let mut done = Project::new("Done thing");
        done.status = ProjectStatus::Done;
        let mut shelved = Project::new("Shelved");
        shelved.status = ProjectStatus::Archived;
        let mut paused = Project::new("Paused one");
        paused.status = ProjectStatus::Paused;
        let mut dropped = Goal::new(live.id, "Dropped");
        dropped.status = GoalStatus::Dropped;
        let mut resting = Goal::new(live.id, "Resting");
        resting.status = GoalStatus::Paused;
        let under_archived = Goal::new(archived.id, "In the old job");
        let c = task_candidates(
            &[done, shelved, paused],
            &[dropped, resting, under_archived],
            &[live, archived],
            &on(),
        );
        assert_eq!(
            names(&c),
            ["Project: Paused one", "Area: Home", NEW_PROJECT, NEW_GOAL, NONE_OF_THESE]
        );
    }

    #[test]
    fn names_are_unique_and_say_their_kind() {
        let a = area("Health");
        let first = Project::new("Taxes");
        let second = Project::new("taxes");
        let third = Project::new("Taxes");
        let c = task_candidates(&[first, second, third], &[], &[a], &on());
        assert_eq!(&names(&c)[..3], ["Project: Taxes", "Project: taxes (2)", "Project: Taxes (3)"]);
        let mut seen = std::collections::HashSet::new();
        for n in names(&c) {
            assert!(seen.insert(n.to_lowercase()), "{n} appears twice");
        }
    }

    #[test]
    fn descriptions_are_notes_shortened_and_a_project_says_what_it_serves() {
        let health = area("Health");
        let goal = Goal::new(health.id, "Run a 10k");
        let mut serving_goal = Project::new("Training plan");
        serving_goal.notes = "Weekly runs\n  and   a long one".into();
        serving_goal.purpose = Some(Purpose::Goal { id: goal.id });
        let mut serving_area = Project::new("Check-ups");
        serving_area.notes = "x".repeat(500);
        serving_area.purpose = Some(Purpose::Area { id: health.id });
        let c = task_candidates(&[serving_goal, serving_area], &[goal], &[health], &on());
        let by_name = |n: &str| c.iter().find(|c| c.name == n).unwrap();
        assert_eq!(
            by_name("Project: Training plan").description,
            "Weekly runs and a long one Serves the goal \u{201c}Run a 10k\u{201d}."
        );
        let long = &by_name("Project: Check-ups").description;
        assert!(long.contains("\u{2026} Serves the area \u{201c}Health\u{201d}."));
        assert!(long.chars().count() < 260);
    }

    #[test]
    fn existing_records_are_capped_newest_first_but_every_area_stays() {
        let areas: Vec<Area> = (0..3).map(|i| area(&format!("Area {i}"))).collect();
        let base = Timestamp::from_second(1_700_000_000).unwrap();
        let projects: Vec<Project> = (0..60)
            .map(|i| {
                let mut p = Project::new(format!("P{i}"));
                p.updated_at = base + jiff::SignedDuration::from_secs(i);
                p
            })
            .collect();
        let c = task_candidates(&projects, &[], &areas, &on());
        let existing: Vec<&Candidate> = c
            .iter()
            .filter(|c| matches!(c.target, Target::Project(_) | Target::Goal(_) | Target::Area(_)))
            .collect();
        assert_eq!(existing.len(), MAX_CANDIDATES);
        let projects_offered: Vec<&str> = c
            .iter()
            .filter(|c| matches!(c.target, Target::Project(_)))
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(projects_offered.len(), MAX_CANDIDATES - 3);
        assert!(projects_offered.contains(&"Project: P59"));
        assert!(!projects_offered.contains(&"Project: P0"));
        assert_eq!(c.iter().filter(|c| matches!(c.target, Target::Area(_))).count(), 3);
    }

    #[test]
    fn a_goal_with_no_area_to_name_still_has_the_other_options() {
        let c = goal_candidates(&[], &on());
        assert_eq!(names(&c), [NEW_AREA, NONE_OF_THESE]);
    }

    #[test]
    fn chosen_round_trips_without_regard_to_case_or_spaces() {
        let a = area("Health");
        let c = task_candidates(&[], &[], std::slice::from_ref(&a), &on());
        for candidate in &c {
            assert_eq!(chosen(&c, &candidate.name), Some(candidate));
            assert_eq!(chosen(&c, &candidate.name.to_uppercase()), Some(candidate));
            assert_eq!(
                chosen(&c, &format!("  {}\n", candidate.name.to_lowercase())),
                Some(candidate)
            );
        }
        assert_eq!(chosen(&c, "Area: Wealth"), None);
        assert_eq!(chosen(&c, ""), None);
    }
}
