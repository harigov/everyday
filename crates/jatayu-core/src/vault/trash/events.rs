//! Capture and restore for `crate::trash::events`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::events::{TrashedEvent};
use crate::vault::Vault;

impl TrashPayload for TrashedEvent {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
