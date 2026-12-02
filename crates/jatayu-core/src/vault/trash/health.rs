//! Capture and restore for `crate::trash::health`'s payloads. See the parent
//! module's contract.
//!
//! Capture happens in each delete (`vault/health/care.rs`, `vault/health/data.rs`,
//! `vault/money.rs`), which read what the delete is about to take; the puts
//! back live beside them too, where the domain's write gate and store handles
//! are in reach. This file only says which put back each payload makes, and
//! what a meal lets go of when its entry goes for good.

use super::TrashPayload;
use crate::error::Result;
use crate::trash::health::{
    TrashedAllergy, TrashedCondition, TrashedDose, TrashedFood, TrashedLab, TrashedMeal,
    TrashedMedication, TrashedMoneyCategory, TrashedMoneyRule, TrashedWorkout,
};
use crate::vault::Vault;

impl TrashPayload for TrashedMedication {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_medication(self)
    }
}

impl TrashPayload for TrashedDose {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_dose(self)
    }
}

impl TrashPayload for TrashedAllergy {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_allergy(self)
    }
}

impl TrashPayload for TrashedCondition {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_condition(self)
    }
}

impl TrashPayload for TrashedLab {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_lab(self)
    }
}

impl TrashPayload for TrashedMeal {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_meal(self)
    }

    /// The photograph was held on to while the meal could come back; now it
    /// is let go of, and goes to the Files trash if nothing else uses it.
    fn release(&self, vault: &Vault) -> Result<()> {
        vault.release_meal_photo(self.meal.id, self.meal.photo);
        Ok(())
    }
}

impl TrashPayload for TrashedFood {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_food(self)
    }
}

impl TrashPayload for TrashedWorkout {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_workout(self)
    }
}

impl TrashPayload for TrashedMoneyCategory {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_money_category(self)
    }
}

impl TrashPayload for TrashedMoneyRule {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_money_rule(self)
    }
}
