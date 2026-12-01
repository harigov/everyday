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
    /// Every dose the delete took with it, the hidden ones a source brought
    /// included, so they still match by key when the phone sends the week again.
    #[serde(default)]
    pub doses: Vec<crate::health::Dose>,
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
    /// The medications that named it, which lost the reference; putting it
    /// back names it again. Only the ids: whatever else was edited since stays.
    #[serde(default)]
    pub medications: Vec<crate::id::MedicationId>,
    /// The documents that named it, likewise.
    #[serde(default)]
    pub documents: Vec<crate::id::HealthDocumentId>,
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
    /// The transactions that lost this category, with how each had been
    /// sorted into it. Putting the category back points the ones still
    /// uncategorised at it again; one the person has sorted elsewhere since
    /// is left where it is.
    #[serde(default)]
    pub transactions: Vec<(crate::id::TxnId, crate::money::CategorizedBy)>,
    /// The rules that set it and now set nothing, likewise.
    #[serde(default)]
    pub rules: Vec<crate::id::MoneyRuleId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedMoneyRule {
    pub rule: crate::money::MoneyRule,
}
