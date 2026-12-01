//! Capture and restore for `crate::trash::tasks`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::tasks::{TrashedProject, TrashedTask, TrashedBlock, TrashedGoal, TrashedArea, TrashedTracker, TrashedReading};
use crate::vault::Vault;

impl TrashPayload for TrashedProject {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedTask {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedBlock {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedGoal {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedArea {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedTracker {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedReading {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
