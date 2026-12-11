//! The vault's side of a driven goal ([`crate::purpose::Drive`]): handing a
//! goal over, its plan note, its weekly reviews, and how it is doing.

use super::Vault;
use crate::error::{Error, Result};
use crate::id::GoalId;
use crate::note::Note;
use crate::purpose::{Drive, Goal, GoalProgress, GoalReview};

impl Vault {
    /// Starts driving a goal (a fresh [`Drive`] at kickoff, `since` today,
    /// keeping any earlier plan note and reviews if it was driven before) or
    /// stops (`on: false` clears it). Refused on a goal that is done or
    /// dropped.
    pub fn drive_goal(&self, id: GoalId, on: bool, today: jiff::civil::Date) -> Result<Goal> {
        let _ = (id, on, today);
        Err(Error::Invalid("driven goals are not built yet".into()))
    }

    /// Changes a driven goal's drive with `change` and saves it, after
    /// [`Drive::validate`]. Refused on a goal not being driven. The one path
    /// that writes `Goal::drive`: [`Vault::save_goal`] keeps what is stored.
    pub fn update_drive(
        &self,
        id: GoalId,
        change: impl FnOnce(&mut Drive) -> Result<()>,
    ) -> Result<Goal> {
        let _ = (id, change);
        Err(Error::Invalid("driven goals are not built yet".into()))
    }

    /// Writes a driven goal's plan: rewrites its plan note, or makes one --
    /// titled "Plan: <goal>", filed under the goal, written by the assistant
    /// -- and keeps its id on the drive. At most
    /// [`crate::purpose::MAX_PLAN_CHARS`]. Returns the note and, when it
    /// already existed, the note as it was.
    pub fn write_goal_plan(&self, id: GoalId, markdown: &str) -> Result<(Note, Option<Note>)> {
        let _ = (id, markdown);
        Err(Error::Invalid("driven goals are not built yet".into()))
    }

    /// Adds a weekly review to a driven goal, keeping the newest
    /// [`crate::purpose::MAX_GOAL_REVIEWS`]; a second review on the same day
    /// replaces the first.
    pub fn add_goal_review(&self, id: GoalId, review: GoalReview) -> Result<Goal> {
        let _ = (id, review);
        Err(Error::Invalid("driven goals are not built yet".into()))
    }

    /// How a goal is doing, as of `today`: see [`GoalProgress`].
    pub fn goal_progress(&self, id: GoalId, today: jiff::civil::Date) -> Result<GoalProgress> {
        let _ = (id, today);
        Err(Error::Invalid("driven goals are not built yet".into()))
    }

    /// Every goal being driven (kickoff or under way), each as a few
    /// Markdown lines for a dream's digest: the goal, its stage and why,
    /// weeks left, the plan's current part, each measure against its target,
    /// this week's sessions planned and done, and the last review. Empty when
    /// none is driven.
    pub fn driven_goals_digest(&self, today: jiff::civil::Date) -> Result<Vec<String>> {
        let _ = today;
        Ok(Vec::new())
    }
}
