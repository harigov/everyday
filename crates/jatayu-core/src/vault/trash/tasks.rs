//! Restore for `crate::trash::tasks`'s payloads; the capture of each sits in
//! the delete it belongs to (`vault::tasks`, `vault::purpose`,
//! `vault::trackers`). See the parent module's contract.
//!
//! Records go back as they were, through the vault's `put_back_*` writes
//! rather than its ordinary saves: those stamp times and settle kinds, and a
//! record put back should read as it did before it went. Each still records
//! what it wrote, and the purpose side table is rebuilt from each record's own
//! pointer as it is written.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::task::{BlockSubject, Task, TimeBlock};
use crate::trash::tasks::{
    TrashedArea, TrashedBlock, TrashedGoal, TrashedProject, TrashedReading, TrashedTask,
    TrashedTracker,
};
use crate::vault::Vault;

/// Refuse to put a task or block back under a parent that is gone. The store
/// takes a dangling pointer without complaint, and the record would then sit
/// in no list -- a subtask whose parent is missing is hidden from the top
/// level and has no parent to show it -- so say which step is missing, as a
/// goal does for its area. What the same entry restores counts as present.
fn check_parents(vault: &Vault, tasks: &[Task], blocks: &[TimeBlock]) -> Result<()> {
    let inside = |id| tasks.iter().any(|t| t.id == id);
    for t in tasks {
        if let Some(project) = t.project_id
            && vault.project(project).is_err()
        {
            return Err(Error::Invalid(
                "this task's project has been deleted; put the project back first".into(),
            ));
        }
        if let Some(parent) = t.parent_id
            && !inside(parent)
            && vault.task(parent).is_err()
        {
            return Err(Error::Invalid(
                "this subtask's parent task has been deleted; put the task back first".into(),
            ));
        }
    }
    for b in blocks {
        match b.subject {
            BlockSubject::Task { id } if !inside(id) && vault.task(id).is_err() => {
                return Err(Error::Invalid(
                    "the task this block was booked on has been deleted; put the task back first"
                        .into(),
                ));
            }
            BlockSubject::Project { id } if vault.project(id).is_err() => {
                return Err(Error::Invalid(
                    "the project this block was booked on has been deleted; put the project \
                     back first"
                        .into(),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

impl TrashPayload for TrashedProject {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.put_back_tasks(Some(&self.project), &self.tasks, &self.blocks)
    }
}

impl TrashPayload for TrashedTask {
    fn restore(self, vault: &Vault) -> Result<()> {
        let mut tasks = vec![self.task];
        tasks.extend(self.subtasks);
        check_parents(vault, &tasks, &self.blocks)?;
        vault.put_back_tasks(None, &tasks, &self.blocks)
    }
}

impl TrashPayload for TrashedBlock {
    fn restore(self, vault: &Vault) -> Result<()> {
        check_parents(vault, &[], &self.blocks)?;
        vault.put_back_tasks(None, &[], &self.blocks)
    }
}

impl TrashPayload for TrashedGoal {
    fn restore(self, vault: &Vault) -> Result<()> {
        // A goal under an area that is gone would be invisible in every view
        // grouped by area, which is why `save_goal` refuses one; say which
        // step is missing rather than "not found".
        if vault.area(self.goal.area_id).is_err() {
            return Err(Error::Invalid(
                "this goal's area has been deleted; put the area back first".into(),
            ));
        }
        vault.put_back_goal(&self.goal)
    }
}

impl TrashPayload for TrashedArea {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.put_back_area(&self.area)
    }
}

impl TrashPayload for TrashedTracker {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.put_back_tracker(&self.tracker, &self.readings)
    }
}

impl TrashPayload for TrashedReading {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.put_back_reading(&self.reading)
    }
}
