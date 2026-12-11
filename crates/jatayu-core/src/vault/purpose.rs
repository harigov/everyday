//! Areas and goals: what everything else in the vault answers "what was
//! this for" to.
//!
//! The purpose domain, on exactly the terms of every domain before it. What
//! is different is that almost nothing here is *about* areas and goals: the
//! two records are small and dull, and the interesting half is the pair
//! of reports, which read every other domain's tables and are the only
//! reason the pointer exists.

use super::Vault;
use super::session::Domain;
use crate::error::{Error, Result};
use crate::id::{AreaId, GoalId};
use crate::purpose::{
    Area, AreaEventMinutes, Goal, GoalActivity, PurposeDayMinutes, PurposeMinutes, suggested_areas,
};
use crate::record::RecordKind;
use crate::store::purpose::{GoalQuery, PurposeStore, PurposeWindow};
use crate::trash::Trashed;
use crate::trash::tasks::{TrashedArea, TrashedGoal};

impl Vault {
    /// Does this vault's backend store areas and goals?
    pub fn supports_purpose(&self) -> bool {
        self.with_purpose(|_| Ok(())).is_ok()
    }

    fn with_purpose<T>(&self, f: impl FnOnce(&dyn PurposeStore) -> Result<T>) -> Result<T> {
        self.with_domain(Domain::Purpose, |s| s.purpose().map(f))
    }

    pub fn areas(&self) -> Result<Vec<Area>> {
        self.with_purpose(|p| {
            let mut areas = p.list_areas()?;
            areas.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| a.name.cmp(&b.name)));
            Ok(areas)
        })
    }

    pub fn area(&self, id: AreaId) -> Result<Area> {
        self.with_purpose(|p| p.get_area(id))
    }

    pub fn save_area(&self, area: &Area) -> Result<()> {
        self.writable()?;
        // The cap is on new or changed words: a name already stored over it
        // (written before the cap, synced, imported) must still be savable
        // when something else about the area changes.
        let changed =
            self.with_purpose(|p| p.get_area(area.id)).map_or(true, |s| s.name != area.name);
        if changed {
            area.check()?;
        }
        if area.name.trim().is_empty() {
            return Err(Error::Invalid("an area needs a name".into()));
        }
        self.with_purpose(|p| p.put_area(area))?;
        self.wrote(RecordKind::Area, area.id);
        Ok(())
    }

    /// Delete an area, which the backend refuses while goals point at it.
    ///
    /// Kept in Recently deleted first -- before the backend's refusal, so a
    /// refused delete leaves a copy of an area that is still there, which
    /// putting back overwrites with the same thing.
    pub fn delete_area(&self, id: AreaId) -> Result<()> {
        self.writable()?;
        match self.with_purpose(|p| p.get_area(id)) {
            Ok(area) => {
                // Not kept when it is about to be refused: nothing is deleted.
                if self.count_goals(id)?.0 == 0 {
                    self.keep_deleted(
                        id.to_string(),
                        area.name.clone(),
                        None,
                        Trashed::Area(TrashedArea { area }),
                    )?;
                }
            }
            Err(Error::NotFound { .. }) => {}
            Err(e) => return Err(e),
        }
        self.with_purpose(|p| p.delete_area(id))?;
        self.wrote(RecordKind::Area, id);
        Ok(())
    }

    /// How many goals sit under an area, and how many are still open.
    pub fn count_goals(&self, area: AreaId) -> Result<(u64, u64)> {
        self.with_purpose(|p| p.count_goals(area))
    }

    /// Put a starting set of areas in a vault that has none, and do nothing
    /// at all otherwise. Returns how many were added.
    ///
    /// Unlike [`seed_library`](Vault::seed_library) this is **not** called on
    /// unlock. A list of shelves is a guess about what people read; a list
    /// of areas is a claim about what somebody's life is made of, and an
    /// application that wrote one unasked would be telling them who they
    /// are. The Overview offers it behind a button on an empty screen, and
    /// somebody who deletes the lot never sees it again.
    pub fn seed_areas(&self) -> Result<usize> {
        self.writable()?;
        let added = self.with_purpose(|p| {
            if !p.list_areas()?.is_empty() {
                return Ok(Vec::new());
            }
            let seeds = suggested_areas();
            for area in &seeds {
                p.put_area(area)?;
            }
            Ok(seeds)
        })?;
        for area in &added {
            self.wrote(RecordKind::Area, area.id);
        }
        Ok(added.len())
    }

    pub fn goals(&self, query: &GoalQuery) -> Result<Vec<Goal>> {
        self.with_purpose(|p| p.list_goals(query))
    }

    pub fn goal(&self, id: GoalId) -> Result<Goal> {
        self.with_purpose(|p| p.get_goal(id))
    }

    /// Write a goal back exactly as it was, for Recently deleted: no cap on a
    /// title that was already stored over it. The area must still exist.
    pub(crate) fn put_back_goal(&self, goal: &Goal) -> Result<()> {
        self.writable()?;
        self.with_purpose(|p| {
            p.get_area(goal.area_id)?;
            p.put_goal(goal)
        })?;
        self.wrote(RecordKind::Goal, goal.id);
        Ok(())
    }

    /// Write an area back exactly as it was, for Recently deleted.
    pub(crate) fn put_back_area(&self, area: &Area) -> Result<()> {
        self.writable()?;
        self.with_purpose(|p| p.put_area(area))?;
        self.wrote(RecordKind::Area, area.id);
        Ok(())
    }

    pub fn save_goal(&self, goal: &Goal) -> Result<()> {
        self.writable()?;
        // As for an area's name: only a new or changed title is held to the cap.
        let changed =
            self.with_purpose(|p| p.get_goal(goal.id)).map_or(true, |s| s.title != goal.title);
        if changed {
            goal.check()?;
        }
        if goal.title.trim().is_empty() {
            return Err(Error::Invalid("a goal needs a title".into()));
        }
        // A goal must name an area that exists. Checked here rather than by a
        // foreign key because the backend deliberately has none — see
        // `PurposeStore::delete_area` for why — and a goal under an area that
        // was never written would be invisible in every view the Overview
        // has, all of which are grouped by area.
        //
        // The drive is never the caller's to set here -- a screen that read the
        // goal before it was handed over would write it back as none -- so
        // what is stored stays, and a new goal has none. `update_drive` and
        // `drive_goal` are the paths that change it.
        self.with_purpose(|p| {
            p.get_area(goal.area_id)?;
            let mut goal = goal.clone();
            goal.drive = p.get_goal(goal.id).ok().and_then(|stored| stored.drive);
            p.put_goal(&goal)
        })?;
        self.wrote(RecordKind::Goal, goal.id);
        Ok(())
    }

    /// As [`Vault::save_goal`] for several at once, with the same rule about
    /// the drive.
    pub fn save_goals(&self, goals: &[Goal]) -> Result<()> {
        self.writable()?;
        self.with_purpose(|p| {
            let kept: Vec<Goal> = goals
                .iter()
                .map(|g| {
                    let mut g = g.clone();
                    g.drive = p.get_goal(g.id).ok().and_then(|stored| stored.drive);
                    g
                })
                .collect();
            p.put_goals(&kept)
        })?;
        for goal in goals {
            self.wrote(RecordKind::Goal, goal.id);
        }
        Ok(())
    }

    /// Kept in Recently deleted first. Records that pointed at the goal are
    /// left pointing at it, so putting it back reconnects them.
    pub fn delete_goal(&self, id: GoalId) -> Result<()> {
        self.writable()?;
        match self.with_purpose(|p| p.get_goal(id)) {
            Ok(goal) => {
                self.keep_deleted(
                    id.to_string(),
                    goal.title.clone(),
                    None,
                    Trashed::Goal(TrashedGoal { goal }),
                )?;
            }
            Err(Error::NotFound { .. }) => {}
            Err(e) => return Err(e),
        }
        self.with_purpose(|p| p.delete_goal(id))?;
        self.wrote(RecordKind::Goal, id);
        Ok(())
    }

    /// Minutes per resolved purpose over a window, planned and actual.
    pub fn time_by_purpose(&self, window: PurposeWindow) -> Result<Vec<PurposeMinutes>> {
        self.with_purpose(|p| p.time_by_purpose(window))
    }

    /// Actual minutes per resolved purpose per day over a window.
    pub fn actual_minutes_by_day(&self, window: PurposeWindow) -> Result<Vec<PurposeDayMinutes>> {
        self.with_purpose(|p| p.actual_minutes_by_day(window))
    }

    /// Minutes of subscribed-calendar events per area over a window.
    pub fn events_by_area(&self, window: PurposeWindow) -> Result<Vec<AreaEventMinutes>> {
        self.with_purpose(|p| p.events_by_area(window))
    }

    pub fn goal_activity(&self, id: GoalId) -> Result<GoalActivity> {
        self.with_purpose(|p| p.goal_activity(id))
    }
}
