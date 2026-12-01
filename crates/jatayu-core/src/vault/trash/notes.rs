//! Capture and restore for `crate::trash::notes`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::notes::{TrashedNote, TrashedTemplate, TrashedWritingAssist, TrashedEntry, TrashedJournal};
use crate::vault::Vault;

impl TrashPayload for TrashedNote {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedTemplate {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedWritingAssist {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedEntry {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedJournal {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
