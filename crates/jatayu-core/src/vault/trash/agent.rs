//! Capture and restore for `crate::trash::agent`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::agent::{TrashedMemory, TrashedSkill, TrashedRoutine, TrashedConversation};
use crate::vault::Vault;

impl TrashPayload for TrashedMemory {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedSkill {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedRoutine {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedConversation {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
