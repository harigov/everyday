//! Payloads for what the person entered in Health, and Money's categories and rules.
//!
//! Each payload holds the record a delete removed and, as its domain grows
//! one, everything that delete took with it, so putting it back restores the
//! whole of what went. Capture and restore live in `crate::vault::trash::health`.
//! A field added here later needs `#[serde(default)]`, so an entry saved
//! before it still reads back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMedication {
    pub medication: crate::health::Medication,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedDose {
    pub dose: crate::health::Dose,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedAllergy {
    pub allergy: crate::health::Allergy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedCondition {
    pub condition: crate::health::Condition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedLab {
    pub lab: crate::health::LabResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMeal {
    pub meal: crate::health::Meal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedFood {
    pub food: crate::health::Food,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedWorkout {
    pub workout: crate::health::Workout,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMoneyCategory {
    pub category: crate::money::MoneyCategory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMoneyRule {
    pub rule: crate::money::MoneyRule,
}
