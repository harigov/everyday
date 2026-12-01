//! Capture and restore for `crate::trash::library`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::library::{TrashedShelf, TrashedItem, TrashedLog, TrashedAlbum};
use crate::vault::Vault;

impl TrashPayload for TrashedShelf {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedItem {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedLog {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedAlbum {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
