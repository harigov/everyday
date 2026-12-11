//! Why a thing is being done: the areas of your life and the goals under
//! them.
//!
//! Every other domain in this vault answers *what* — what you wrote, what
//! you have to do, what you spent an hour on, what is on the shelf. None of
//! them answers *why*, and without that "where did my week go" can only ever
//! be answered by project, which is a list of work and not a life.
//!
//! ```text
//!   Area ──── Goal ──── (anything: a project, a task, an hour, an entry)
//!  (family)  (Vera rides without stabilisers)
//! ```
//!
//! # Two records, not one
//!
//! An [`Area`] is a part of your life: family, work, health, yourself.
//! There are a handful, they rarely change, and they are the axis a balance
//! report is drawn against. A [`Goal`] is an outcome under an area with a
//! horizon: it has a status, it gets done or dropped, and there are as many
//! of them as you like. Folding the two together would mean either a
//! permanent goal or an area that finishes, and neither is a thing.
//!
//! # Neither of them is a project
//!
//! A [`Project`](crate::task::Project) is a body of work with tasks under
//! it. A goal is the reason work exists, and most goals have no project at
//! all — "read twelve books this year" is a shelf, "meditate daily" is a
//! tracker, "write more" is a journal. That is why goals are not a level
//! above projects in the todo app's tree: three quarters of them would never
//! reach it.
//!
//! # One pointer, on everything
//!
//! [`Purpose`] is what a record carries. It names a goal, or an area
//! directly, and the second case is not a fallback — a great deal of family
//! life serves no goal whatever and is still the thing you most want
//! counted. It is shaped like [`BlockSubject`](crate::task::BlockSubject) and
//! for the same reason: an enum with an id in it is one nullable pair of
//! columns, and a join rather than a table.
//!
//! It is `Option` everywhere it appears and is never required by anything.
//! An interface that demanded a purpose on capture would be an interface
//! people stop capturing into, which would cost the vault the very records
//! the reports are made of.
//!
//! # Inheritance, and where it happens
//!
//! A time block's purpose is its own if it has one, else its task's, else
//! that task's project's. Set it once on a project and everything under it
//! is attributed, which is what keeps the pointer from being a chore.
//! Resolution is done in SQL by
//! [`PurposeStore::time_by_purpose`](crate::store::purpose::PurposeStore::time_by_purpose)
//! over clear columns, so a year of blocks is a `GROUP BY` and not a
//! decryption; [`resolve`] is the same rule in Rust for callers holding the
//! records already.
//!
//! # Areas are stored as roles
//!
//! Storage spells an area `role`: the `roles` table and `goals.role_id`
//! column, the `role` written in `purposes.purpose_kind`, the AEAD label
//! `jatayu.role.v1:<id>`, and the `roleId` field and `"role"` purpose tag
//! inside sealed payloads. Reading accepts both spellings; writing uses
//! the new one wherever the old is not pinned to storage.

use crate::completable::Completable;
use crate::error::{Error, Result};
use crate::id::{AreaId, GoalId};
use crate::timestamped::Timestamped;
use jiff::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

/// A part of your life. A handful of these, changing about once a year.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Area {
    pub id: AreaId,
    pub name: String,
    /// `#rrggbb`. The axis colour of every balance chart, so it is identity
    /// rather than decoration — two areas the same colour makes the one
    /// report this domain exists for unreadable.
    pub color: String,
    /// A short emoji or glyph shown next to the name.
    pub icon: String,
    /// What this part of your life means to you, in your own words. Plain
    /// text: it is read in a sidebar, not edited in an editor.
    #[serde(default)]
    pub notes: String,
    /// Retired: kept for its history, gone from the pickers.
    ///
    /// The alternative — deleting it — would take every goal under it, and
    /// with them the attribution of a year of hours. That is the wrong
    /// answer to "I changed jobs in March".
    #[serde(default)]
    pub archived: bool,
    /// Manual ordering in the sidebar; ties broken by `name`.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// The longest an area's name may be, in characters. Areas and goals are read
/// into every system prompt, so a name is a line and not a place to put
/// instructions.
pub const MAX_AREA_NAME_CHARS: usize = 120;

/// The longest a goal's title may be, in characters -- see
/// [`MAX_AREA_NAME_CHARS`].
pub const MAX_GOAL_TITLE_CHARS: usize = 120;

impl Area {
    /// Whether this area may be saved: it has a name, and the name is short
    /// enough to be read into every prompt. Called by the tools that make or
    /// change one, and by [`crate::vault::Vault::save_area`].
    pub fn check(&self) -> Result<()> {
        let chars = self.name.trim().chars().count();
        if chars > MAX_AREA_NAME_CHARS {
            return Err(Error::Invalid(format!(
                "an area's name is at most {MAX_AREA_NAME_CHARS} characters; this one is {chars}. \
                 Put the rest in its notes."
            )));
        }
        Ok(())
    }

    pub fn new(name: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: AreaId::new(),
            name: name.into(),
            color: DEFAULT_AREA_COLORS[0].to_string(),
            icon: "\u{1f9ed}".into(), // compass
            notes: String::new(),
            archived: false,
            sort_order: 0,
            created_at: now,
            updated_at: now,
        }
    }

    pub fn with_color(mut self, color: impl Into<String>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = icon.into();
        self
    }

    /// What this area points at, for a record that serves the area itself
    /// rather than any one goal under it.
    pub fn purpose(&self) -> Purpose {
        Purpose::Area { id: self.id }
    }

    /// Everything a text filter should look at.
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(64);
        out.push_str(&self.name);
        out.push('\n');
        out.push_str(&self.notes);
        out
    }
}

/// Area accents. The journal palette, so one vault has one set of colours.
pub const DEFAULT_AREA_COLORS: &[&str] = crate::model::DEFAULT_JOURNAL_COLORS;

/// Areas a vault starts with when somebody asks for a starting point.
///
/// Offered, never imposed: [`Vault::seed_areas`](crate::vault::Vault) writes
/// these only into a vault that has none, and the app asks first. A list of
/// what a life is made of is a personal document, and shipping one as a
/// default would be this application telling somebody who they are.
pub fn suggested_areas() -> Vec<Area> {
    let specs: [(&str, &str); 5] = [
        ("Work", "\u{1f4bc}"),    // briefcase
        ("Family", "\u{1f3e1}"),  // house with garden
        ("Health", "\u{1f331}"),  // seedling
        ("Friends", "\u{1f465}"), // busts in silhouette
        ("Myself", "\u{1f9ed}"),  // compass
    ];
    specs
        .into_iter()
        .enumerate()
        .map(|(i, (name, icon))| {
            let mut area = Area::new(name)
                .with_icon(icon)
                .with_color(DEFAULT_AREA_COLORS[i % DEFAULT_AREA_COLORS.len()]);
            area.sort_order = i as i32;
            area
        })
        .collect()
}

/// How a goal is going.
///
/// A closed set, and the same closed set for every area, which is the
/// argument [`TaskStatus`](crate::task::TaskStatus) and
/// [`ItemStatus`](crate::library::ItemStatus) both make: "how long do my
/// goals sit paused" has to be askable across a whole life at once, and
/// per-area vocabularies would make it unanswerable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum GoalStatus {
    #[default]
    Active,
    /// Real, and deliberately not now. Distinct from dropped, because
    /// "later" and "never" are different answers.
    Paused,
    Done,
    /// Decided against. Kept rather than deleted, so the hours already spent
    /// against it still add up to something.
    Dropped,
}

impl GoalStatus {
    pub const ALL: [GoalStatus; 4] =
        [GoalStatus::Active, GoalStatus::Paused, GoalStatus::Done, GoalStatus::Dropped];

    /// Is this still something you are pursuing? `Paused` counts as open:
    /// it is on the books, it is just not this month.
    pub fn is_open(self) -> bool {
        matches!(self, GoalStatus::Active | GoalStatus::Paused)
    }

    /// Stable wire name, matching the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            GoalStatus::Active => "active",
            GoalStatus::Paused => "paused",
            GoalStatus::Done => "done",
            GoalStatus::Dropped => "dropped",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// An outcome you want, under an area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Goal {
    pub id: GoalId,
    /// Every goal belongs to exactly one area. Not optional: a goal with no
    /// area is a task, and this app already has those.
    ///
    /// Sealed payloads written before areas were renamed from roles say
    /// `roleId`; the alias reads them.
    #[serde(alias = "roleId")]
    pub area_id: AreaId,
    pub title: String,
    /// What "done" looks like, in your own words. Plain text, for the reason
    /// a task's notes are: it keeps the record cheap to make.
    #[serde(default)]
    pub notes: String,
    pub status: GoalStatus,
    /// When you would like this to be true by. Deliberately not called a due
    /// date and deliberately soft — nothing is ever *overdue* against it and
    /// no notification is raised. A goal is not a task and a horizon that
    /// nagged would turn it into one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<Date>,
    /// Manual ordering within its area; ties broken by `title`.
    #[serde(default)]
    pub sort_order: i32,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<Timestamp>,
    /// Set while the assistant drives this goal: it owns the plan, keeps the
    /// sessions on the calendar, checks in, and reviews it weekly with an
    /// honest forecast. `None` for a goal they keep themselves. See
    /// [`Drive`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drive: Option<Drive>,
}

/// The assistant driving a goal -- "hold me to this".
///
/// Any goal can be driven: a marathon, time with the family, reading more,
/// a lower A1c, shipping a project. What differs is how progress is measured
/// (the trackers filed under the goal, including ones that read workouts,
/// finished tasks or a check-in question) and what the assistant does about
/// it (the plan). The method is the same and lives in the assistant's
/// playbook; a [skill](crate::agent::Skill) can add what one domain knows.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    /// The day they handed it over.
    pub since: Date,
    pub stage: DriveStage,
    /// Why it matters to them, in their own words -- what the assistant
    /// leans on in a low week. Asked at kickoff, never guessed.
    #[serde(default)]
    pub why: String,
    /// How they agreed to work on it: the sessions, when to check in, the
    /// review day. Plain words from the kickoff.
    #[serde(default)]
    pub rhythm: String,
    /// The skill that knows this kind of goal, when one fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill_id: Option<crate::id::SkillId>,
    /// The plan: a note the assistant rewrites rather than adds to, filed
    /// under the goal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_note_id: Option<crate::id::NoteId>,
    /// How hard to push on this goal, over the assistant's own setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<crate::agent::proactive::Push>,
    /// Weekly reviews, oldest first, at most [`MAX_GOAL_REVIEWS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviews: Vec<GoalReview>,
}

/// Where a driven goal is.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DriveStage {
    /// Just handed over: the assistant is learning where they are, their
    /// reason, their constraints, and writing the first plan.
    #[default]
    Kickoff,
    /// The plan is running.
    UnderWay,
    /// Set aside for now -- ill, travelling, other priorities. No check-ins.
    Paused,
    /// Reached, or let go, with a last review.
    Finished,
}

/// One weekly review of a driven goal.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalReview {
    pub on: Date,
    pub forecast: Forecast,
    /// What happened against the plan, with the numbers.
    pub summary: String,
    /// What changes next week, if anything.
    #[serde(default)]
    pub next: String,
}

/// The honest answer to "will I make it?".
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Forecast {
    OnTrack,
    AtRisk,
    OffTrack,
}

/// How a goal is doing: what the assistant reads before a check-in or a
/// review, and what the goal's page draws.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalProgress {
    pub goal_id: GoalId,
    /// The plan note's text, as Markdown, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// Each tracker filed under the goal, against its targets.
    #[serde(default)]
    pub measures: Vec<MeasureLine>,
    /// This week (Monday to Sunday): time blocks filed under the goal --
    /// how many, and how many have already ended -- with their minutes.
    pub sessions_planned: u32,
    pub sessions_done: u32,
    pub minutes_planned: u32,
    pub minutes_done: u32,
    /// Tasks filed under the goal still open, and those finished this week.
    pub open_tasks: u32,
    pub tasks_done_this_week: u32,
    /// Whole weeks until the horizon; negative once it has passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weeks_left: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_review: Option<GoalReview>,
}

/// One measure of a goal, in words.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeasureLine {
    pub tracker_id: crate::id::TrackerId,
    pub name: String,
    /// "18 km this week, of at least 20 -- on pace", or the last answer to a
    /// check-in question.
    pub line: String,
    /// `met`, `onPace`, `short`, `over` or `unrecorded`, when it has a
    /// target this period.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<String>,
    /// The check-in question, for a tracker that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
}

/// The most weekly reviews a driven goal keeps; the oldest goes first.
pub const MAX_GOAL_REVIEWS: usize = 26;

/// The longest a driven goal's `why` or `rhythm` may be.
pub const MAX_DRIVE_TEXT_CHARS: usize = 600;

/// The longest a review's summary or next step may be.
pub const MAX_REVIEW_CHARS: usize = 800;

/// The longest a driven goal's plan note may be, in characters.
pub const MAX_PLAN_CHARS: usize = 8_000;

impl Drive {
    pub fn new(since: Date) -> Self {
        Self {
            since,
            stage: DriveStage::Kickoff,
            why: String::new(),
            rhythm: String::new(),
            skill_id: None,
            plan_note_id: None,
            push: None,
            reviews: Vec::new(),
        }
    }

    /// Whether the assistant is working on it now: kickoff or under way.
    pub fn is_live(&self) -> bool {
        matches!(self.stage, DriveStage::Kickoff | DriveStage::UnderWay)
    }

    /// The latest review, if any.
    pub fn last_review(&self) -> Option<&GoalReview> {
        self.reviews.last()
    }

    pub fn validate(&self) -> Result<()> {
        for (what, text) in [("why", &self.why), ("rhythm", &self.rhythm)] {
            if text.chars().count() > MAX_DRIVE_TEXT_CHARS {
                return Err(Error::Invalid(format!(
                    "a driven goal's {what} is at most {MAX_DRIVE_TEXT_CHARS} characters"
                )));
            }
        }
        if self.reviews.len() > MAX_GOAL_REVIEWS {
            return Err(Error::Invalid(format!(
                "a driven goal keeps at most {MAX_GOAL_REVIEWS} reviews"
            )));
        }
        for r in &self.reviews {
            if r.summary.chars().count() > MAX_REVIEW_CHARS
                || r.next.chars().count() > MAX_REVIEW_CHARS
            {
                return Err(Error::Invalid(format!(
                    "a review's summary and next step are at most {MAX_REVIEW_CHARS} characters"
                )));
            }
        }
        Ok(())
    }
}

impl Goal {
    /// Whether this goal may be saved: its title is short enough to be read
    /// into every prompt. Called by the tools that make or change one, and by
    /// [`crate::vault::Vault::save_goal`].
    pub fn check(&self) -> Result<()> {
        let chars = self.title.trim().chars().count();
        if chars > MAX_GOAL_TITLE_CHARS {
            return Err(Error::Invalid(format!(
                "a goal's title is at most {MAX_GOAL_TITLE_CHARS} characters; this one is \
                 {chars}. Put the rest in its notes."
            )));
        }
        Ok(())
    }

    pub fn new(area_id: AreaId, title: impl Into<String>) -> Self {
        let now = Timestamp::now();
        Self {
            id: GoalId::new(),
            area_id,
            title: title.into(),
            notes: String::new(),
            status: GoalStatus::Active,
            horizon: None,
            sort_order: 0,
            created_at: now,
            updated_at: now,
            completed_at: None,
            drive: None,
        }
    }

    pub fn with_horizon(mut self, horizon: Date) -> Self {
        self.horizon = Some(horizon);
        self
    }

    /// What this goal points at, for a record that serves it.
    pub fn purpose(&self) -> Purpose {
        Purpose::Goal { id: self.id }
    }

    /// Everything a text filter should look at.
    pub fn searchable_text(&self) -> String {
        let mut out = String::with_capacity(64);
        out.push_str(&self.title);
        out.push('\n');
        out.push_str(&self.notes);
        out
    }
}

/// Only [`Done`](GoalStatus::Done) stamps `completed_at`. Dropping a goal is
/// not finishing it, and a "completed" date on something you gave up on
/// would poison the one count anybody wants from this -- how many of the
/// things you set out to do you actually did.
impl Completable for Goal {
    type Status = GoalStatus;
    const DONE: GoalStatus = GoalStatus::Done;

    fn status_mut(&mut self) -> &mut GoalStatus {
        &mut self.status
    }

    fn completed_at_mut(&mut self) -> &mut Option<Timestamp> {
        &mut self.completed_at
    }

    fn updated_at_mut(&mut self) -> &mut Timestamp {
        &mut self.updated_at
    }
}

impl Timestamped for Goal {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

/// What a record is *for*.
///
/// Pointing at an area directly is not a degraded case of pointing at a goal.
/// Reading to a child at bedtime serves family and no particular outcome, and
/// an hour of it should count against that area rather than against nothing
/// at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Purpose {
    Goal {
        id: GoalId,
    },
    /// Tagged `"role"` in every sealed payload written before areas were
    /// renamed from roles, which the alias reads.
    #[serde(alias = "role")]
    Area {
        id: AreaId,
    },
}

impl Purpose {
    pub fn goal_id(&self) -> Option<GoalId> {
        match self {
            Purpose::Goal { id } => Some(*id),
            Purpose::Area { .. } => None,
        }
    }

    /// The area this names *directly*. A goal's area is one join away and is
    /// deliberately not resolved here: this module has no store.
    pub fn area_id(&self) -> Option<AreaId> {
        match self {
            Purpose::Area { id } => Some(*id),
            Purpose::Goal { .. } => None,
        }
    }

    /// The discriminant, as the `purpose_kind` column spells it.
    ///
    /// An area is `role` there, as it was before the rename: the column is
    /// what the reports group by, so rows written since have to match every
    /// row written before. See the module docs.
    pub fn kind_str(&self) -> &'static str {
        match self {
            Purpose::Goal { .. } => "goal",
            Purpose::Area { .. } => "role",
        }
    }

    /// The id, as the `purpose_id` column spells it.
    pub fn id_str(&self) -> String {
        match self {
            Purpose::Goal { id } => id.to_string(),
            Purpose::Area { id } => id.to_string(),
        }
    }

    /// Rebuild one from the pair of clear columns.
    ///
    /// Both are nullable and are only ever written together, so a half-set
    /// pair is a corrupt row rather than a state to model: it reads as no
    /// purpose, which is what an unattributed record already looks like.
    pub fn from_columns(kind: Option<&str>, id: Option<&str>) -> Option<Self> {
        match (kind?, id?) {
            ("goal", id) => GoalId::parse(id).ok().map(|id| Purpose::Goal { id }),
            ("role", id) => AreaId::parse(id).ok().map(|id| Purpose::Area { id }),
            _ => None,
        }
    }
}

/// The inheritance rule, for callers holding the records rather than a
/// database: a thing's own purpose, else its parent's, else its
/// grandparent's.
///
/// Written as a fold over an ordered list rather than as three arguments so
/// that a task (own, then project) and a block (own, then task, then
/// project) are the same call with a different number of terms.
pub fn resolve(chain: impl IntoIterator<Item = Option<Purpose>>) -> Option<Purpose> {
    chain.into_iter().flatten().next()
}

/// Minutes recorded against one purpose over a window.
///
/// `purpose` is `None` for the unattributed row, which is always present and
/// is the point of the report as much as any other row: most of a life is
/// not booked against anything, and a chart that quietly dropped that share
/// would be flattering rather than useful.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PurposeMinutes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    /// Total across [`BlockKind::Actual`](crate::task::BlockKind::Actual)
    /// blocks in the window.
    pub actual_minutes: u64,
    /// Total across [`BlockKind::Planned`](crate::task::BlockKind::Planned)
    /// blocks. Beside the actual rather than instead of it, because "meant
    /// to be a parent for five hours, was one for two" is the comparison the
    /// whole planned/actual split exists to make.
    pub planned_minutes: u64,
    /// Blocks counted, both kinds. A report that says nine hours over two
    /// blocks means something different from nine hours over thirty.
    pub blocks: u64,
}

impl PurposeMinutes {
    pub fn empty(purpose: Option<Purpose>) -> Self {
        Self { purpose, actual_minutes: 0, planned_minutes: 0, blocks: 0 }
    }
}

/// Actual minutes against one resolved purpose on one day.
///
/// The per-day cut of [`PurposeMinutes`], and what a
/// [`TrackerSource::Time`](crate::tracker::TrackerSource::Time) tracker's
/// readings are made of. Actual time only: a planned hour is an intention,
/// and a target of "an hour of piano a week" is met by playing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurposeDayMinutes {
    pub date: jiff::civil::Date,
    /// `None` is time filed under nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<Purpose>,
    pub minutes: u64,
}

/// Minutes from a subscribed calendar, attributed by the calendar's area.
///
/// Kept apart from [`PurposeMinutes`] rather than summed into it. An event
/// is somebody else's claim on an hour and a block is your own record of
/// one; adding them would double-count every meeting you also logged, and
/// the two questions — "how much of my week did other people book" and "what
/// did I actually do" — are different questions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct AreaEventMinutes {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area_id: Option<AreaId>,
    pub minutes: u64,
    pub events: u64,
}

/// What has happened against one goal.
///
/// Every field is a count or an instant, so the whole thing is answerable
/// from clear columns and nothing is decrypted to draw the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GoalActivity {
    /// Tasks pointing here, or at a project pointing here, that are neither
    /// done nor cancelled.
    pub open_tasks: u64,
    pub done_tasks: u64,
    pub projects: u64,
    /// Minutes of [`BlockKind::Actual`](crate::task::BlockKind::Actual) over
    /// all time.
    pub actual_minutes: u64,
    /// Journal entries filed against it.
    pub entries: u64,
    /// Readings from trackers that measure it.
    pub readings: u64,
    /// Shelf items pointing here.
    pub items: u64,
    /// The most recent of everything above.
    ///
    /// What the Overview sorts by, because "the goal you have not touched
    /// since June" is the single most useful thing this domain can tell
    /// somebody, and it is the one thing no individual app can see.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_touched: Option<Timestamp>,
}

impl GoalActivity {
    /// Fold in one candidate instant, keeping the latest.
    pub fn touch(&mut self, at: Option<Timestamp>) {
        if let Some(at) = at
            && self.last_touched.is_none_or(|held| at > held)
        {
            self.last_touched = Some(at);
        }
    }

    /// Has anything at all been recorded against this goal?
    pub fn is_empty(&self) -> bool {
        self.open_tasks == 0
            && self.done_tasks == 0
            && self.projects == 0
            && self.actual_minutes == 0
            && self.entries == 0
            && self.readings == 0
            && self.items == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_goal_title_and_an_area_name_are_short_enough_to_read_into_a_prompt() {
        let area = Area::new("x".repeat(MAX_AREA_NAME_CHARS));
        assert!(area.check().is_ok());
        assert!(Area::new("x".repeat(MAX_AREA_NAME_CHARS + 1)).check().is_err());
        let goal = Goal::new(area.id, "y".repeat(MAX_GOAL_TITLE_CHARS));
        assert!(goal.check().is_ok());
        assert!(Goal::new(area.id, "y".repeat(MAX_GOAL_TITLE_CHARS + 1)).check().is_err());
    }
    use jiff::civil::date;

    #[test]
    fn a_new_goal_is_active_and_unfinished() {
        let g = Goal::new(AreaId::new(), "learn to swim");
        assert!(g.status.is_open());
        assert_eq!(g.completed_at, None);
        assert_eq!(g.horizon, None, "a goal need not have a date to be a goal");
    }

    #[test]
    fn finishing_a_goal_stamps_it_and_dropping_one_does_not() {
        let mut g = Goal::new(AreaId::new(), "x");
        g.set_status(GoalStatus::Done);
        let stamped = g.completed_at.expect("a finished goal carries the moment");

        // Twice must not move the stamp: re-saving a finished goal should
        // not restate when it was finished.
        g.set_status(GoalStatus::Done);
        assert_eq!(g.completed_at, Some(stamped));

        // Giving up is not finishing, and must not leave a completion date
        // behind to be counted as one.
        g.set_status(GoalStatus::Dropped);
        assert_eq!(g.completed_at, None);
        assert!(!g.status.is_open());
    }

    #[test]
    fn a_paused_goal_is_still_open() {
        // "Later" and "never" are different answers, and only one of them
        // should drop off the list of things you are trying to do.
        assert!(GoalStatus::Paused.is_open());
        assert!(!GoalStatus::Dropped.is_open());
        assert!(!GoalStatus::Done.is_open());
    }

    #[test]
    fn a_purpose_survives_the_pair_of_columns() {
        let goal = Purpose::Goal { id: GoalId::new() };
        let area = Purpose::Area { id: AreaId::new() };
        for p in [goal, area] {
            let id = p.id_str();
            let back = Purpose::from_columns(Some(p.kind_str()), Some(&id));
            assert_eq!(back, Some(p));
        }
    }

    #[test]
    fn half_a_pair_of_columns_is_no_purpose_rather_than_a_panic() {
        let id = GoalId::new().to_string();
        assert_eq!(Purpose::from_columns(Some("goal"), None), None);
        assert_eq!(Purpose::from_columns(None, Some(&id)), None);
        // A kind written by a later build that this one does not know.
        assert_eq!(Purpose::from_columns(Some("project"), Some(&id)), None);
        // A pair that does not parse is unattributed, not an error: the
        // report has to draw either way.
        assert_eq!(Purpose::from_columns(Some("goal"), Some("not-a-uuid")), None);
    }

    #[test]
    fn a_goal_and_an_area_are_different_purposes_even_with_the_same_bytes() {
        // The two id types are distinct in Rust but the same 16 bytes on the
        // wire, so the discriminant is doing real work here.
        let uuid = uuid::Uuid::now_v7();
        let goal = Purpose::Goal { id: GoalId::from(uuid) };
        let area = Purpose::Area { id: AreaId::from(uuid) };
        assert_ne!(goal, area);
        assert_ne!(goal.kind_str(), area.kind_str());
        assert_eq!(goal.id_str(), area.id_str());
    }

    #[test]
    fn resolution_takes_the_first_purpose_in_the_chain() {
        let own = Purpose::Goal { id: GoalId::new() };
        let inherited = Purpose::Area { id: AreaId::new() };

        // Its own wins over what it would inherit.
        assert_eq!(resolve([Some(own), Some(inherited)]), Some(own));
        // With none of its own, the parent's is used.
        assert_eq!(resolve([None, Some(inherited)]), Some(inherited));
        // A block with nothing anywhere up the chain is unattributed, which
        // is a real answer and not a missing one.
        assert_eq!(resolve([None, None, None]), None);
    }

    #[test]
    fn a_goal_serialises_with_the_shape_the_interface_expects() {
        let mut g = Goal::new(AreaId::new(), "ride without stabilisers");
        g.horizon = Some(date(2027, 3, 1));
        let json = serde_json::to_value(&g).expect("a goal serialises");
        assert_eq!(json["title"], "ride without stabilisers");
        assert_eq!(json["areaId"], g.area_id.to_string());
        assert_eq!(json["status"], "active");
        assert_eq!(json["horizon"], "2027-03-01");
        assert!(json.get("completedAt").is_none(), "an unfinished goal omits the field");
    }

    #[test]
    fn a_purpose_serialises_as_a_tagged_object() {
        // The same shape as BlockSubject, so the interface has one idea of
        // what a pointer-with-a-kind looks like.
        let id = GoalId::new();
        let json = serde_json::to_value(Purpose::Goal { id }).expect("a purpose serialises");
        assert_eq!(json["type"], "goal");
        assert_eq!(json["id"], id.to_string());
    }

    #[test]
    fn what_was_written_as_a_role_reads_as_an_area() {
        // Every vault from before the rename holds these spellings inside
        // its sealed payloads, and none of it was rewritten.
        let id = AreaId::new();
        let old: Purpose = serde_json::from_value(serde_json::json!({ "type": "role", "id": id }))
            .expect("a purpose tagged role still reads");
        assert_eq!(old, Purpose::Area { id });
        let new = serde_json::to_value(old).expect("a purpose serialises");
        assert_eq!(new["type"], "area", "written under the new name");

        let goal = Goal::new(id, "ride without stabilisers");
        let mut json = serde_json::to_value(&goal).expect("a goal serialises");
        let held = json.as_object_mut().expect("an object");
        let area = held.remove("areaId").expect("written as areaId");
        held.insert("roleId".into(), area);
        let back: Goal = serde_json::from_value(json).expect("a goal with roleId still reads");
        assert_eq!(back, goal);
    }

    #[test]
    fn suggested_areas_are_distinct_and_not_written_by_default() {
        let areas = suggested_areas();
        assert_eq!(areas.len(), 5);
        let mut names: Vec<&str> = areas.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 5, "a starting point should not offer the same area twice");
        let mut colors: Vec<&str> = areas.iter().map(|r| r.color.as_str()).collect();
        colors.sort_unstable();
        colors.dedup();
        assert_eq!(colors.len(), 5, "area colour is identity, so a default set cannot collide");
        for (i, area) in areas.iter().enumerate() {
            assert_eq!(area.sort_order, i as i32);
            assert!(!area.archived);
        }
    }

    #[test]
    fn activity_keeps_the_latest_instant_and_ignores_the_absent() {
        let mut a = GoalActivity::default();
        assert!(a.is_empty());
        assert_eq!(a.last_touched, None);

        let early = Timestamp::from_second(1_700_000_000).expect("a valid instant");
        let late = Timestamp::from_second(1_800_000_000).expect("a valid instant");

        a.touch(Some(late));
        a.touch(Some(early));
        a.touch(None);
        assert_eq!(a.last_touched, Some(late), "an older instant must not win");

        a.entries = 1;
        assert!(!a.is_empty());
    }
}
