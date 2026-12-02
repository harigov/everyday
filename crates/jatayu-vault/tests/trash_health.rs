//! Recently deleted for Health and Money: each delete keeps what it removes,
//! and putting it back reads as it did before, over a real SQLite vault.

mod support;
use support::vault;

use jatayu_core::health::{
    Activity, Allergy, AllergyKind, CarePlan, Condition, ConditionStatus, Dose, DoseOrigin,
    DoseStatus, Food, FoodSource, LabFlag, LabOrigin, LabResult, Meal, MealItem, MealSlot, MedKind,
    MedSchedule, MedStatus, Medication, Nutrients, Severity, Workout,
};
use jatayu_core::money::{AccountKind, CategoryKind, MoneyCategory, MoneyRule, NewTxn, TxnPatch};
use jatayu_core::trash::TrashKind;
use jatayu_core::{
    AllergyId, ConditionId, DoseId, FoodId, LabResultId, MealId, MedicationId, Vault, WorkoutId,
};
use jiff::Timestamp;
use jiff::civil::{Date, Time, date};

fn at(day: i8, hour: i8) -> Timestamp {
    format!("2026-08-{day:02}T{hour:02}:00:00Z").parse().unwrap()
}

fn everything() -> (Timestamp, Timestamp) {
    (Timestamp::MIN, Timestamp::MAX)
}

fn medication(name: &str) -> Medication {
    let now = Timestamp::now();
    Medication {
        id: MedicationId::new(),
        name: name.into(),
        kind: MedKind::Prescription,
        form: String::new(),
        strength: String::new(),
        dose: 1.0,
        dose_unit: String::new(),
        schedule: MedSchedule::Daily { times: vec![Time::constant(8, 0, 0, 0)] },
        rules: Vec::new(),
        tags: Vec::new(),
        status: MedStatus::Active,
        started: None,
        stopped: None,
        stop_reason: String::new(),
        history: Vec::new(),
        condition_ids: Vec::new(),
        prescriber: String::new(),
        pharmacy: String::new(),
        supply: None,
        remind: true,
        codes: Vec::new(),
        source_names: Vec::new(),
        notes: String::new(),
        sort_order: 0,
        created_at: now,
        updated_at: now,
    }
}

fn dose(medication: &Medication, at: Timestamp) -> Dose {
    let now = Timestamp::now();
    Dose {
        id: DoseId::new(),
        medication_id: medication.id,
        scheduled_at: None,
        at,
        status: DoseStatus::Taken,
        amount: Some(1.0),
        origin: DoseOrigin::Manual,
        note: String::new(),
        key: String::new(),
        hidden: false,
        created_at: now,
        updated_at: now,
    }
}

fn condition(name: &str) -> Condition {
    let now = Timestamp::now();
    Condition {
        id: ConditionId::new(),
        name: name.into(),
        template: None,
        status: ConditionStatus::Active,
        diagnosed: None,
        codes: Vec::new(),
        plan: CarePlan::default(),
        notes: String::new(),
        created_at: now,
        updated_at: now,
    }
}

fn doses(vault: &Vault) -> Vec<Dose> {
    let (from, to) = everything();
    vault.list_doses(from, to, None).unwrap()
}

/// The one entry in Recently deleted, of `kind`.
fn the_entry(vault: &Vault, kind: TrashKind) -> jatayu_core::trash::TrashSummary {
    let all = vault.trashed().unwrap();
    assert_eq!(all.len(), 1, "one thing deleted, one entry");
    assert_eq!(all[0].kind, kind);
    all[0].clone()
}

#[test]
fn a_medication_comes_back_with_its_doses() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let med = vault.save_medication(&medication("Ibuprofen")).unwrap();
    vault.log_dose(&dose(&med, at(5, 8))).unwrap();
    vault.log_dose(&dose(&med, at(6, 8))).unwrap();
    let (med_before, doses_before) = (vault.get_medication(med.id).unwrap(), doses(&vault));
    assert_eq!(doses_before.len(), 2);

    vault.delete_medication(med.id).unwrap();
    assert!(vault.get_medication(med.id).is_err());
    assert!(doses(&vault).is_empty());
    let entry = the_entry(&vault, TrashKind::Medication);
    assert_eq!(entry.title, "Ibuprofen");
    assert_eq!(entry.detail.as_deref(), Some("with 2 doses"));

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.get_medication(med.id).unwrap(), med_before);
    assert_eq!(doses(&vault), doses_before);
    assert!(vault.trashed().unwrap().is_empty());
}

#[test]
fn a_dose_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let med = vault.save_medication(&medication("Vitamin D")).unwrap();
    let logged = vault.log_dose(&dose(&med, at(5, 8))).unwrap();

    vault.delete_dose(logged.id).unwrap();
    assert!(doses(&vault).is_empty());
    let entry = the_entry(&vault, TrashKind::Dose);
    assert_eq!(entry.title, "Dose of Vitamin D");

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(doses(&vault), vec![logged]);
}

#[test]
fn an_allergy_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = Timestamp::now();
    let allergy = vault
        .save_allergy(&Allergy {
            id: AllergyId::new(),
            substance: "Penicillin".into(),
            kind: AllergyKind::Drug,
            reaction: "hives".into(),
            severity: Severity::Moderate,
            noted: Some(date(2024, 3, 1)),
            notes: String::new(),
            created_at: now,
            updated_at: now,
        })
        .unwrap();

    vault.delete_allergy(allergy.id).unwrap();
    assert!(vault.list_allergies().unwrap().is_empty());
    let entry = the_entry(&vault, TrashKind::Allergy);
    assert_eq!(entry.title, "Penicillin");

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.list_allergies().unwrap(), vec![allergy]);
}

#[test]
fn a_condition_comes_back_and_is_named_again_by_its_medications() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let asthma = vault.save_condition(&condition("Asthma")).unwrap();
    let mut inhaler = medication("Inhaler");
    inhaler.condition_ids = vec![asthma.id];
    let inhaler = vault.save_medication(&inhaler).unwrap();

    vault.delete_condition(asthma.id, false).unwrap();
    assert!(vault.get_condition(asthma.id).is_err());
    assert!(vault.get_medication(inhaler.id).unwrap().condition_ids.is_empty());
    let entry = the_entry(&vault, TrashKind::Condition);
    assert_eq!(entry.title, "Asthma");
    assert_eq!(entry.detail.as_deref(), Some("linked to 1 medications"));

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.get_condition(asthma.id).unwrap(), asthma);
    assert_eq!(vault.get_medication(inhaler.id).unwrap().condition_ids, vec![asthma.id]);
}

#[test]
fn a_lab_result_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = Timestamp::now();
    let lab = vault
        .save_lab(&LabResult {
            id: LabResultId::new(),
            code: "2093-3".into(),
            name: "Cholesterol".into(),
            value: Some(180.0),
            text: String::new(),
            unit: "mg/dL".into(),
            ref_low: None,
            ref_high: Some(200.0),
            ref_text: String::new(),
            flag: LabFlag::None,
            collected: date(2026, 8, 1),
            collected_at: None,
            lab: String::new(),
            panel: String::new(),
            document_id: None,
            origin: LabOrigin::Manual,
            note: String::new(),
            created_at: now,
            updated_at: now,
        })
        .unwrap();

    vault.delete_lab(lab.id).unwrap();
    assert!(vault.list_labs(None).unwrap().is_empty());
    let entry = the_entry(&vault, TrashKind::Lab);

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.list_labs(None).unwrap(), vec![lab]);
}

#[test]
fn a_food_and_a_meal_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = Timestamp::now();
    let apple = vault
        .save_food(&Food {
            id: FoodId::new(),
            name: "Apple".into(),
            brand: String::new(),
            barcode: String::new(),
            source: FoodSource::Own,
            per_100g: Nutrients { kcal: 52.0, carbs_g: 14.0, ..Default::default() },
            servings: Vec::new(),
            favorite: false,
            last_used: None,
            use_count: 0,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    let lunch = vault
        .save_meal(&Meal {
            id: MealId::new(),
            at: at(5, 12),
            offset_min: 0,
            slot: MealSlot::Lunch,
            name: String::new(),
            items: vec![MealItem {
                food_id: Some(apple.id),
                name: "Apple".into(),
                amount: 100.0,
                unit: "g".into(),
                grams: Some(100.0),
                nutrients: Nutrients { kcal: 52.0, ..Default::default() },
                estimated: false,
                doubt: String::new(),
            }],
            photo: None,
            note: String::new(),
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    let foods_before = vault.list_foods("").unwrap();
    let meals_before = vault.list_meals(at(1, 0), at(30, 0)).unwrap();
    assert_eq!(meals_before.len(), 1);

    vault.delete_meal(lunch.id).unwrap();
    assert!(vault.list_meals(at(1, 0), at(30, 0)).unwrap().is_empty());
    let entry = vault.trashed().unwrap().remove(0);
    assert_eq!((entry.kind, entry.title.as_str()), (TrashKind::Meal, "Untitled meal"));
    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.list_meals(at(1, 0), at(30, 0)).unwrap(), meals_before);

    vault.delete_food(apple.id).unwrap();
    assert!(vault.list_foods("").unwrap().is_empty());
    let entry = the_entry(&vault, TrashKind::Food);
    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.list_foods("").unwrap(), foods_before);
}

#[test]
fn a_workout_typed_in_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let now = Timestamp::now();
    let yoga = vault
        .save_workout(&Workout {
            id: WorkoutId::new(),
            activity: Activity::Yoga,
            name: "Evening stretch".into(),
            start: at(6, 18),
            end: at(6, 19),
            offset_min: 0,
            active_energy_kcal: Some(80.0),
            total_energy_kcal: None,
            distance_m: None,
            elevation_up_m: None,
            avg_hr: None,
            max_hr: None,
            effort: None,
            indoor: Some(true),
            source: String::new(),
            source_id: None,
            external_id: String::new(),
            route: None,
            note: String::new(),
            key: String::new(),
            hidden: false,
            created_at: now,
            updated_at: now,
        })
        .unwrap();

    vault.delete_workout(yoga.id).unwrap();
    assert!(vault.list_workouts(at(1, 0), at(30, 0)).unwrap().is_empty());
    let entry = the_entry(&vault, TrashKind::Workout);
    assert_eq!(entry.title, "Evening stretch");

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.list_workouts(at(1, 0), at(30, 0)).unwrap(), vec![yoga]);
}

fn typed(
    account: &jatayu_core::BankAccount,
    amount: i64,
    payee: &str,
    category: Option<jatayu_core::MoneyCategoryId>,
) -> NewTxn {
    NewTxn {
        account_id: account.id,
        date: Date::constant(2026, 8, 3),
        amount,
        payee: payee.into(),
        note: String::new(),
        category,
    }
}

#[test]
fn a_category_comes_back_and_takes_its_transactions_and_rules_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let snacks = MoneyCategory::new("Snacks", "Food", CategoryKind::Expense);
    vault.save_money_category(&snacks).unwrap();
    let cash = vault.create_manual_account("Cash", AccountKind::Cash, "USD").unwrap();
    let chips =
        vault.add_manual_transaction(&typed(&cash, -300, "Chips", Some(snacks.id))).unwrap();
    let other = vault.add_manual_transaction(&typed(&cash, -500, "Bus", None)).unwrap();
    let mut rule = MoneyRule::new("chips");
    rule.category = Some(snacks.id);
    rule.exclude = true;
    vault.save_money_rule(&rule).unwrap();
    let chips_before = vault.transaction(chips.id).unwrap();
    let snacks_before = vault.money_categories().unwrap();

    vault.delete_money_category(snacks.id).unwrap();
    assert!(vault.money_categories().unwrap().is_empty());
    assert_eq!(vault.transaction(chips.id).unwrap().category, None);
    let entry = the_entry(&vault, TrashKind::MoneyCategory);
    assert_eq!(entry.title, "Snacks");
    assert_eq!(entry.detail.as_deref(), Some("1 transactions were in it and 1 rules set it"));

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.money_categories().unwrap(), snacks_before);
    let chips_after = vault.transaction(chips.id).unwrap();
    assert_eq!(
        (chips_after.category, chips_after.categorized_by),
        (chips_before.category, chips_before.categorized_by)
    );
    assert_eq!(
        vault.transaction(other.id).unwrap().category,
        None,
        "what was never in it stays out"
    );
    let rules = vault.money_rules().unwrap();
    assert_eq!(
        (rules.len(), rules[0].category, rules[0].exclude),
        (1, Some(rule.category.unwrap()), true)
    );
}

#[test]
fn a_transaction_sorted_elsewhere_since_is_not_pulled_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let snacks = MoneyCategory::new("Snacks", "Food", CategoryKind::Expense);
    let treats = MoneyCategory::new("Treats", "Food", CategoryKind::Expense);
    vault.save_money_category(&snacks).unwrap();
    vault.save_money_category(&treats).unwrap();
    let cash = vault.create_manual_account("Cash", AccountKind::Cash, "USD").unwrap();
    let chips =
        vault.add_manual_transaction(&typed(&cash, -300, "Chips", Some(snacks.id))).unwrap();

    vault.delete_money_category(snacks.id).unwrap();
    let patch = TxnPatch { category: Some(Some(treats.id)), ..Default::default() };
    vault.update_transactions(&[chips.id], &patch).unwrap();

    let entry = the_entry(&vault, TrashKind::MoneyCategory);
    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.transaction(chips.id).unwrap().category, Some(treats.id));
}

#[test]
fn a_rule_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut rule = MoneyRule::new("netflix");
    rule.rename = "Netflix".into();
    vault.save_money_rule(&rule).unwrap();
    let before = vault.money_rules().unwrap();

    vault.delete_money_rule(rule.id).unwrap();
    assert!(vault.money_rules().unwrap().is_empty());
    let entry = the_entry(&vault, TrashKind::MoneyRule);
    assert_eq!(entry.title, "netflix");

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.money_rules().unwrap(), before);
}
