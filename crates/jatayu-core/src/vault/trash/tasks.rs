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
use crate::trash::tasks::{
    TrashedArea, TrashedBlock, TrashedGoal, TrashedProject, TrashedReading, TrashedTask,
    TrashedTracker,
};
use crate::vault::Vault;

impl TrashPayload for TrashedProject {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.put_back_tasks(Some(&self.project), &self.tasks, &self.blocks)
    }
}

impl TrashPayload for TrashedTask {
    fn restore(self, vault: &Vault) -> Result<()> {
        let mut tasks = vec![self.task];
        tasks.extend(self.subtasks);
        vault.put_back_tasks(None, &tasks, &self.blocks)
    }
}

impl TrashPayload for TrashedBlock {
    fn restore(self, vault: &Vault) -> Result<()> {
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
        vault.save_goal(&self.goal)
    }
}

impl TrashPayload for TrashedArea {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_area(&self.area)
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
