//! Capture and restore for `crate::trash::health`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::trash::health::{TrashedMedication, TrashedDose, TrashedAllergy, TrashedCondition, TrashedLab, TrashedMeal, TrashedFood, TrashedWorkout, TrashedMoneyCategory, TrashedMoneyRule};
use crate::vault::Vault;

impl TrashPayload for TrashedMedication {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedDose {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedAllergy {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedCondition {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedLab {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedMeal {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedFood {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedWorkout {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedMoneyCategory {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}

impl TrashPayload for TrashedMoneyRule {
    fn restore(self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Err(Error::Unsupported("putting this back"))
    }
}
