//! What this app's own phone build reads from the phone's health store --
//! HealthKit on an iPhone, Health Connect on Android -- turned into a
//! [`HealthBatch`].
//!
//! The phone reads incrementally (one anchored query per type on iOS, one
//! change token per record type on Android) and sends what it read with
//! `record_phone_health`, in the shape below: one [`PhoneRecord`] per
//! value, one [`PhoneWorkout`] per workout. The phone does as little as it
//! can. It names each value the way its own platform names it -- a
//! HealthKit type identifier and the category's raw value, or a Health
//! Connect record type -- and leaves the mapping to here, so the mapping is
//! in one place, tested without a phone, and for an iPhone the same mapping
//! the export reader ([`super::apple`]) applies to HealthKit's export.
//! `docs/plans/phone.md`, "Health from the phone", has the two tables in
//! prose.
//!
//! # The same reading twice
//!
//! The vault knows a reading by its metric, its start second, its length
//! and its value, not by who sent it (`chunk::merge`). A step count the
//! phone read from HealthKit and the same step count in an `export.zip`
//! are therefore one sample, provided they come out of here and out of the
//! export reader as the same numbers: the export writes times to the second
//! and the vault cuts these to the second when it files them; a HealthKit
//! percentage is a fraction both times and is scaled by the same
//! `apple::percent`; a sleep stage, a stand hour and a mindful
//! session become the same code, the same 1 and the same minutes. A
//! workout is known by its activity and its start and end seconds, and the
//! iOS raw values below are the activities the export reader gives the
//! same workouts.
//!
//! # A record changed on the phone
//!
//! A HealthKit sample never changes once written, but a Health Connect
//! record can: an app that keeps one record per hour of steps goes on
//! adding to it, a sleep session is written again once its stages are
//! worked out, and the phone sends the basal metabolic rate as the whole
//! day's energy at the latest rate, so a second reading that day replaces
//! the first. The vault knows a reading only by what it is, so the new
//! readings alone would stand beside the old ones and the hour or the day
//! would count twice. The Android phone therefore remembers what it sent
//! for each record -- by Health Connect's record id, and for the basal rate
//! by app and day -- and when a record comes back changed it sends the old
//! readings in [`PhoneHealthBatch::retract`] beside the new ones in
//! `records`. They go through the same mapping, so they come out as the
//! samples filed then, and the vault removes those exactly -- the same
//! reading, filed under the same app or device -- before it files the
//! batch: [`HealthBatch::retract`]. It leaves no tombstone, so a record
//! changed back is filed again.
//!
//! # What is dropped, and how it is counted
//!
//! [`parse`] never fails. A record kind it does not know, or one passed over
//! on purpose (Health Connect's heart-rate variability is RMSSD, not the
//! SDNN [`Metric::HeartRateVariability`] is; its total calories are basal
//! and active together, which arrive on their own), is counted by name in
//! [`HealthBatch::skipped`]; a workout activity it cannot read, as
//! `workout:<activity>`. A record it cannot use -- one that ends before it
//! starts, a sleep stage or stand hour outside its table, an insulin
//! delivery without a reason, a workout without an activity -- is counted
//! in [`HealthBatch::rejected`]. One thing is dropped without a count, as
//! in an export, because it carries nothing: an idle stand hour (an hour
//! without a stand is the absence of a sample).
//!
//! Units and plausible ranges are left to the vault, which checks them for
//! every connector on the way in (`Vault::ingest_health`): a unit no metric
//! can be in, or a value no body can have, is counted there.
//!
//! Nothing here logs a value.

use super::super::{Activity, HealthBatch, Metric, RawSample, RawWorkout, SleepStage};
use super::apple::percent;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The longest kind or activity name a skipped count is filed under, in
/// characters. A platform names its types in a few dozen; what a phone
/// sends is outside text, and the counts go back to it in the report.
const MAX_SKIPPED_NAME: usize = 100;

/// The name an [`Activity::Other`] workout gets when the phone sent none.
const OTHER_WORKOUT: &str = "Workout";

/// Health Connect record types, one value each, and the metric each is.
/// The phone splits a record that holds several values (blood pressure,
/// nutrition) into one of these per value, and sends each sample of a
/// series record (heart rate) as an instant. `SleepStage` is not here: its
/// value is a stage, read by [`android_sleep_stage`].
///
/// Health Connect has one distance record, whatever moved: a ride or a swim
/// that Strava or a watch wrote is a `DistanceRecord` over the session like
/// a walk. The phone tells them apart by the exercise session of the same
/// app the distance falls in, and names a ride's `DistanceCycling` and a
/// swim's `DistanceSwimming`, so they are filed beside HealthKit's own
/// cycling and swimming distances and never added to the day's walking. A
/// distance in a session of some other kind not on foot (rowing, skiing, a
/// wheelchair) it leaves out, for want of a metric to file it under.
const ANDROID: &[(&str, Metric)] = &[
    ("Steps", Metric::Steps),
    ("Distance", Metric::WalkingRunningDistance),
    ("DistanceCycling", Metric::CyclingDistance),
    ("DistanceSwimming", Metric::SwimmingDistance),
    ("ActiveCaloriesBurned", Metric::ActiveEnergy),
    ("BasalMetabolicRate", Metric::BasalEnergy),
    ("FloorsClimbed", Metric::FlightsClimbed),
    ("HeartRate", Metric::HeartRate),
    ("RestingHeartRate", Metric::RestingHeartRate),
    ("Vo2Max", Metric::Vo2Max),
    ("RespiratoryRate", Metric::RespiratoryRate),
    ("OxygenSaturation", Metric::OxygenSaturation),
    ("Weight", Metric::Weight),
    ("Height", Metric::Height),
    ("BodyFat", Metric::BodyFat),
    ("LeanBodyMass", Metric::LeanBodyMass),
    ("BodyTemperature", Metric::BodyTemperature),
    ("BloodPressureSystolic", Metric::BloodPressureSystolic),
    ("BloodPressureDiastolic", Metric::BloodPressureDiastolic),
    ("BloodGlucose", Metric::BloodGlucose),
    ("Hydration", Metric::Water),
    ("NutritionEnergy", Metric::DietaryEnergy),
    ("NutritionProtein", Metric::DietaryProtein),
    ("NutritionCarbs", Metric::DietaryCarbs),
    ("NutritionFat", Metric::DietaryFat),
    ("NutritionFiber", Metric::DietaryFiber),
    ("NutritionSugar", Metric::DietarySugar),
    ("NutritionSodium", Metric::DietarySodium),
    ("NutritionCaffeine", Metric::DietaryCaffeine),
    ("MindfulnessSession", Metric::MindfulMinutes),
];

/// `HKWorkoutActivityType` raw values and the activity each is -- the same
/// activities the export reader gives the same types by name, so a workout
/// read here and the same workout in an export are one. Any other raw
/// value is [`Activity::Other`].
const IOS_ACTIVITIES: &[(u32, Activity)] = &[
    (52, Activity::Walking),
    (37, Activity::Running),
    (13, Activity::Cycling),
    (46, Activity::Swimming),
    (24, Activity::Hiking),
    (35, Activity::Rowing),
    (16, Activity::Elliptical),
    (44, Activity::StairClimbing),
    (68, Activity::StairClimbing),
    (50, Activity::StrengthTraining),
    (20, Activity::FunctionalTraining),
    (59, Activity::CoreTraining),
    (63, Activity::Hiit),
    (57, Activity::Yoga),
    (66, Activity::Pilates),
    (14, Activity::Dance),
    (77, Activity::Dance),
    (78, Activity::Dance),
    (28, Activity::MartialArts),
    (48, Activity::Tennis),
    (41, Activity::Soccer),
    (6, Activity::Basketball),
    (21, Activity::Golf),
    (80, Activity::Cooldown),
    (29, Activity::Mindfulness),
];

/// Which phone read a batch: it decides how every kind and activity in it
/// is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum PhonePlatform {
    /// HealthKit on an iPhone.
    Ios,
    /// Health Connect on an Android phone.
    Android,
}

/// One read's worth of a phone's health data, as `record_phone_health`
/// takes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PhoneHealthBatch {
    pub platform: PhonePlatform,
    #[serde(default)]
    pub records: Vec<PhoneRecord>,
    #[serde(default)]
    pub workouts: Vec<PhoneWorkout>,
    /// Readings this phone sent before and now takes back, each exactly as
    /// it was sent, because the record they came from changed: see "A record
    /// changed on the phone" in the module doc. Only an Android phone sends
    /// any; a HealthKit sample never changes once written.
    #[serde(default)]
    pub retract: Vec<PhoneRecord>,
}

impl PhoneHealthBatch {
    /// Records, workouts and readings taken back, together: what a size
    /// limit counts.
    pub fn len(&self) -> usize {
        self.records.len() + self.workouts.len() + self.retract.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty() && self.workouts.is_empty() && self.retract.is_empty()
    }
}

/// One value the phone read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PhoneRecord {
    /// iOS: a HealthKit type identifier
    /// (`HKQuantityTypeIdentifierStepCount`,
    /// `HKCategoryTypeIdentifierSleepAnalysis`). Android: one of the names
    /// in the plan's table (`Steps`, `NutritionProtein`, `SleepStage`).
    pub kind: String,
    pub start: Timestamp,
    /// Equal to `start` for an instant.
    pub end: Timestamp,
    /// In `unit`; for a HealthKit category type, the category's raw value;
    /// for Health Connect's `SleepStage`, its stage number.
    pub value: f64,
    /// HealthKit's own unit string (`count/min`, `%`, `mL/(kg·min)`), or the
    /// unit the plan's Android table gives. Empty: the metric's own unit.
    #[serde(default)]
    pub unit: String,
    /// The app or device that wrote it, on the phone.
    #[serde(default)]
    pub source: String,
    /// The UTC offset at `start`, in minutes: what decides the local day.
    #[serde(default)]
    pub offset_min: i16,
    /// What else the value needs: for HealthKit's insulin delivery, the
    /// reason (1 basal, 2 bolus). Nothing else reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<i64>,
}

/// One workout the phone read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PhoneWorkout {
    /// iOS: the `HKWorkoutActivityType` raw value, as text (`"37"`).
    /// Android: an [`Activity`] as serde writes it (`"running"`,
    /// `"strength_training"`), the phone having mapped Health Connect's
    /// exercise type to one.
    pub activity: String,
    /// What the workout was called, if anything called it something.
    /// Kept on an [`Activity::Other`], which is otherwise "Workout".
    #[serde(default)]
    pub name: String,
    pub start: Timestamp,
    pub end: Timestamp,
    #[serde(default)]
    pub offset_min: i16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_energy_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_energy_kcal: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_hr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_hr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indoor: Option<bool>,
    #[serde(default)]
    pub source: String,
    /// The phone's own id for it: the `HKWorkout`'s UUID, or the Health
    /// Connect record's metadata id. Sealed with the workout.
    #[serde(default)]
    pub external_id: String,
}

/// `batch` as a [`HealthBatch`] for `Vault::ingest_health`. Never fails:
/// see the module doc for what is skipped, rejected and dropped.
///
/// A reading taken back is read exactly as it was when it was sent, so it
/// comes out as the sample that was filed then. One that comes out as no
/// sample at all was never filed, leaves nothing to take back, and is not
/// counted: the phone's skipped and rejected records were counted when
/// they were sent.
pub fn parse(batch: &PhoneHealthBatch) -> HealthBatch {
    let mut out = HealthBatch::default();
    let read = |record: &PhoneRecord| match batch.platform {
        PhonePlatform::Ios => ios_record(record),
        PhonePlatform::Android => android_record(record),
    };
    for record in &batch.records {
        match read(record) {
            Read::Sample(sample) => out.samples.push(sample),
            Read::Skipped => out.skip(&skipped_name(&record.kind)),
            Read::Rejected => out.rejected += 1,
            Read::Nothing => {}
        }
    }
    for record in &batch.retract {
        if let Read::Sample(sample) = read(record) {
            out.retract.push(sample);
        }
    }
    for workout in &batch.workouts {
        let activity = workout.activity.trim();
        if activity.is_empty() {
            out.rejected += 1;
            continue;
        }
        let read = match batch.platform {
            PhonePlatform::Ios => ios_activity(activity),
            PhonePlatform::Android => android_activity(activity),
        };
        match read {
            Some(activity) => out.workouts.push(raw_workout(workout, activity)),
            None => out.skip(&skipped_name(&format!("workout:{activity}"))),
        }
    }
    out
}

/// What became of one record.
enum Read {
    Sample(RawSample),
    /// A kind this does not take: counted by name.
    Skipped,
    /// A kind it takes, with a value it cannot use: counted.
    Rejected,
    /// Nothing to keep and nothing wrong (an idle stand hour).
    Nothing,
}

/// How an iOS record becomes a sample: the four types that are not simply
/// a number in a unit, and the ones that are -- as in the export reader.
enum IosKind {
    Sleep,
    StandHour,
    Mindful,
    Insulin,
    Plain(Metric),
}

fn ios_record(record: &PhoneRecord) -> Read {
    let kind = match record.kind.as_str() {
        "HKCategoryTypeIdentifierSleepAnalysis" => IosKind::Sleep,
        "HKCategoryTypeIdentifierAppleStandHour" => IosKind::StandHour,
        "HKCategoryTypeIdentifierMindfulSession" => IosKind::Mindful,
        "HKQuantityTypeIdentifierInsulinDelivery" => IosKind::Insulin,
        other => match Metric::from_apple(other) {
            Some(metric) => IosKind::Plain(metric),
            None => return Read::Skipped,
        },
    };
    if record.end < record.start || !record.value.is_finite() {
        return Read::Rejected;
    }
    let (metric, value, unit) = match kind {
        IosKind::Sleep => match raw_value(record.value).and_then(ios_sleep_stage) {
            Some(stage) => (Metric::SleepStage, stage.code(), String::new()),
            None => return Read::Rejected,
        },
        // HKCategoryValueAppleStandHour: 0 stood, 1 idle.
        IosKind::StandHour => match raw_value(record.value) {
            Some(0) => (Metric::StandHour, 1.0, String::new()),
            Some(1) => return Read::Nothing,
            _ => return Read::Rejected,
        },
        // A mindful session's value is "not applicable": what it measures
        // is how long it lasted.
        IosKind::Mindful => {
            let minutes = (record.end.as_second() - record.start.as_second()) as f64 / 60.0;
            (Metric::MindfulMinutes, minutes, "min".to_string())
        }
        // HKInsulinDeliveryReason: 1 basal, 2 bolus.
        IosKind::Insulin => {
            let metric = match record.meta {
                Some(1) => Metric::InsulinBasal,
                Some(2) => Metric::InsulinBolus,
                _ => return Read::Rejected,
            };
            (metric, record.value, record.unit.clone())
        }
        IosKind::Plain(metric) if record.unit.trim() == "%" => {
            (metric, percent(record.value), record.unit.clone())
        }
        IosKind::Plain(metric) => (metric, record.value, record.unit.clone()),
    };
    Read::Sample(sample(record, metric, value, unit))
}

fn android_record(record: &PhoneRecord) -> Read {
    let kind = record.kind.as_str();
    let metric = if kind == "SleepStage" {
        Metric::SleepStage
    } else {
        match ANDROID.iter().find(|(name, _)| *name == kind) {
            Some(&(_, metric)) => metric,
            // `HeartRateVariabilityRmssd` and `TotalCaloriesBurned` too, on
            // purpose: see the module doc.
            None => return Read::Skipped,
        }
    };
    if record.end < record.start || !record.value.is_finite() {
        return Read::Rejected;
    }
    if metric == Metric::SleepStage {
        return match raw_value(record.value).and_then(android_sleep_stage) {
            Some(stage) => Read::Sample(sample(record, metric, stage.code(), String::new())),
            None => Read::Rejected,
        };
    }
    Read::Sample(sample(record, metric, record.value, record.unit.clone()))
}

fn sample(record: &PhoneRecord, metric: Metric, value: f64, unit: String) -> RawSample {
    RawSample {
        metric,
        start: record.start,
        end: record.end,
        value,
        unit,
        source: record.source.clone(),
        offset_min: record.offset_min,
    }
}

/// A category's raw value: a whole number, or nothing.
fn raw_value(value: f64) -> Option<i64> {
    (value.is_finite() && value.fract() == 0.0 && value.abs() <= 1e15).then_some(value as i64)
}

/// `HKCategoryValueSleepAnalysis`: 0 inBed, 1 asleepUnspecified (the
/// `asleep` of before iOS 16), 2 awake, 3 asleepCore, 4 asleepDeep,
/// 5 asleepREM.
fn ios_sleep_stage(raw: i64) -> Option<SleepStage> {
    Some(match raw {
        0 => SleepStage::InBed,
        1 => SleepStage::Asleep,
        2 => SleepStage::Awake,
        3 => SleepStage::Core,
        4 => SleepStage::Deep,
        5 => SleepStage::Rem,
        _ => return None,
    })
}

/// Health Connect's `SleepSessionRecord` stage types: 0 unknown, 1 awake,
/// 2 sleeping, 3 out of bed, 4 light, 5 deep, 6 REM, 7 awake in bed. An
/// unknown stage is still sleep, of no known kind; out of bed and awake in
/// bed are both awake, since a night is told by its sleep, not by where the
/// person lay. Light sleep is what Apple calls core. The phone sends a
/// session without stages as one stage 2 covering it.
fn android_sleep_stage(raw: i64) -> Option<SleepStage> {
    Some(match raw {
        0 | 2 => SleepStage::Asleep,
        1 | 3 | 7 => SleepStage::Awake,
        4 => SleepStage::Core,
        5 => SleepStage::Deep,
        6 => SleepStage::Rem,
        _ => return None,
    })
}

/// An iOS workout's activity from its raw value; `None` for one that is
/// not a number at all.
fn ios_activity(raw: &str) -> Option<Activity> {
    let raw: u32 = raw.parse().ok()?;
    Some(
        IOS_ACTIVITIES
            .iter()
            .find(|(value, _)| *value == raw)
            .map_or(Activity::Other, |&(_, activity)| activity),
    )
}

/// An Android workout's activity by the word serde writes for it, so this
/// can never drift from [`Activity`] itself; `None` for a word it does not
/// have (a phone built against a newer list, say).
fn android_activity(word: &str) -> Option<Activity> {
    serde_json::from_value(serde_json::Value::String(word.to_ascii_lowercase())).ok()
}

fn raw_workout(workout: &PhoneWorkout, activity: Activity) -> RawWorkout {
    let name = workout.name.trim();
    let name = if activity == Activity::Other && name.is_empty() { OTHER_WORKOUT } else { name };
    RawWorkout {
        activity,
        name: name.to_string(),
        start: workout.start,
        end: workout.end,
        offset_min: workout.offset_min,
        active_energy_kcal: workout.active_energy_kcal,
        total_energy_kcal: workout.total_energy_kcal,
        distance_m: workout.distance_m,
        elevation_up_m: None,
        avg_hr: workout.avg_hr,
        max_hr: workout.max_hr,
        effort: None,
        indoor: workout.indoor,
        source: workout.source.clone(),
        external_id: workout.external_id.clone(),
        route: Vec::new(),
        heart_rate: Vec::new(),
    }
}

/// `name`, cut to [`MAX_SKIPPED_NAME`] characters.
fn skipped_name(name: &str) -> String {
    name.trim().chars().take(MAX_SKIPPED_NAME).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::units;
    use serde_json::json;

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn record(kind: &str, value: f64, unit: &str) -> PhoneRecord {
        PhoneRecord {
            kind: kind.into(),
            start: at("2026-11-01T08:00:00Z"),
            end: at("2026-11-01T08:05:00Z"),
            value,
            unit: unit.into(),
            source: "Pixel Watch".into(),
            offset_min: -420,
            meta: None,
        }
    }

    fn workout(activity: &str) -> PhoneWorkout {
        PhoneWorkout {
            activity: activity.into(),
            name: String::new(),
            start: at("2026-11-01T07:00:00Z"),
            end: at("2026-11-01T07:30:00Z"),
            offset_min: 60,
            active_energy_kcal: Some(250.0),
            total_energy_kcal: Some(310.0),
            distance_m: Some(5000.0),
            avg_hr: Some(150.0),
            max_hr: Some(171.0),
            indoor: Some(false),
            source: "Apple Watch".into(),
            external_id: "4F2A".into(),
        }
    }

    fn batch(platform: PhonePlatform, records: Vec<PhoneRecord>) -> PhoneHealthBatch {
        PhoneHealthBatch { platform, records, workouts: Vec::new(), retract: Vec::new() }
    }

    fn ios(records: Vec<PhoneRecord>) -> HealthBatch {
        parse(&batch(PhonePlatform::Ios, records))
    }

    fn android(records: Vec<PhoneRecord>) -> HealthBatch {
        parse(&batch(PhonePlatform::Android, records))
    }

    fn one(out: &HealthBatch) -> &RawSample {
        assert_eq!(out.samples.len(), 1, "{out:?}");
        &out.samples[0]
    }

    #[test]
    fn the_json_is_camel_case_and_every_optional_field_may_be_left_out() {
        let batch: PhoneHealthBatch = serde_json::from_value(json!({
            "platform": "android",
            "records": [{
                "kind": "Steps",
                "start": "2026-11-01T08:00:00Z",
                "end": "2026-11-01T08:05:00Z",
                "value": 312,
            }],
            "workouts": [{
                "activity": "running",
                "start": "2026-11-01T07:00:00Z",
                "end": "2026-11-01T07:30:00Z",
            }],
        }))
        .unwrap();
        assert_eq!(batch.platform, PhonePlatform::Android);
        let r = &batch.records[0];
        assert_eq!((r.unit.as_str(), r.source.as_str(), r.offset_min, r.meta), ("", "", 0, None));
        let w = &batch.workouts[0];
        assert_eq!((w.name.as_str(), w.offset_min, w.indoor), ("", 0, None));
        assert_eq!((w.active_energy_kcal, w.external_id.as_str()), (None, ""));
        assert!(batch.retract.is_empty(), "a phone that takes nothing back says nothing of it");
        assert_eq!(batch.len(), 2);

        let empty: PhoneHealthBatch = serde_json::from_value(json!({ "platform": "ios" })).unwrap();
        assert_eq!(empty.platform, PhonePlatform::Ios);
        assert!(empty.is_empty());

        // Readings taken back, and nothing else, are a batch to send.
        let taking_back: PhoneHealthBatch = serde_json::from_value(json!({
            "platform": "android",
            "retract": [{
                "kind": "Steps",
                "start": "2026-11-01T08:00:00Z",
                "end": "2026-11-01T09:00:00Z",
                "value": 800,
            }],
        }))
        .unwrap();
        assert_eq!(taking_back.retract[0].value, 800.0);
        assert!(!taking_back.is_empty());
        assert_eq!(taking_back.len(), 1, "counted against the size limit like a record");

        let mut full = record("HKQuantityTypeIdentifierInsulinDelivery", 0.8, "IU");
        full.meta = Some(1);
        let written = serde_json::to_value(PhoneHealthBatch {
            platform: PhonePlatform::Ios,
            records: vec![full],
            workouts: vec![workout("37")],
            retract: Vec::new(),
        })
        .unwrap();
        assert_eq!(written["platform"], "ios");
        assert_eq!(written["records"][0]["offsetMin"], -420);
        assert_eq!(written["records"][0]["meta"], 1);
        assert_eq!(written["workouts"][0]["activeEnergyKcal"], 250.0);
        assert_eq!(written["workouts"][0]["externalId"], "4F2A");
        let back: PhoneHealthBatch = serde_json::from_value(written).unwrap();
        assert_eq!(back.records[0].meta, Some(1));
    }

    #[test]
    fn readings_taken_back_are_read_as_they_were_filed_and_never_counted() {
        let mut changed = batch(PhonePlatform::Android, vec![record("Steps", 1500.0, "count")]);
        changed.retract = vec![
            record("Steps", 800.0, "count"),
            record("BasalMetabolicRate", 1600.0, "kcal"),
            // Never filed, so nothing to take back, and counted when it was
            // sent: not counted again.
            record("TotalCaloriesBurned", 2100.0, "kcal"),
            record("SleepStage", 9.0, ""),
        ];
        let out = parse(&changed);
        assert_eq!(one(&out).value, 1500.0);
        let back: Vec<(Metric, f64, &str)> =
            out.retract.iter().map(|s| (s.metric, s.value, s.unit.as_str())).collect();
        assert_eq!(back, [(Metric::Steps, 800.0, "count"), (Metric::BasalEnergy, 1600.0, "kcal")]);
        let first = &out.retract[0];
        assert_eq!(
            (first.start, first.end),
            (at("2026-11-01T08:00:00Z"), at("2026-11-01T08:05:00Z"))
        );
        assert_eq!((first.source.as_str(), first.offset_min), ("Pixel Watch", -420));
        assert!(out.skipped.is_empty() && out.rejected == 0, "{out:?}");
        assert!(!out.is_empty());
    }

    #[test]
    fn a_platform_it_does_not_know_is_refused_when_read() {
        let e = serde_json::from_value::<PhoneHealthBatch>(json!({ "platform": "windows" }));
        assert!(e.is_err());
    }

    #[test]
    fn an_ios_quantity_is_its_catalogue_metric_in_its_own_unit() {
        let out = ios(vec![record("HKQuantityTypeIdentifierStepCount", 312.0, "count")]);
        let s = one(&out);
        assert_eq!(s.metric, Metric::Steps);
        assert_eq!((s.value, s.unit.as_str()), (312.0, "count"));
        assert_eq!((s.start, s.end), (at("2026-11-01T08:00:00Z"), at("2026-11-01T08:05:00Z")));
        assert_eq!((s.source.as_str(), s.offset_min), ("Pixel Watch", -420));

        for (kind, metric, unit) in [
            ("HKQuantityTypeIdentifierHeartRate", Metric::HeartRate, "count/min"),
            ("HKQuantityTypeIdentifierDistanceWalkingRunning", Metric::WalkingRunningDistance, "m"),
            ("HKQuantityTypeIdentifierActiveEnergyBurned", Metric::ActiveEnergy, "kcal"),
            (
                "HKQuantityTypeIdentifierHeartRateVariabilitySDNN",
                Metric::HeartRateVariability,
                "ms",
            ),
            ("HKQuantityTypeIdentifierBodyMass", Metric::Weight, "kg"),
            ("HKQuantityTypeIdentifierBloodGlucose", Metric::BloodGlucose, "mg/dL"),
            ("HKQuantityTypeIdentifierVO2Max", Metric::Vo2Max, "mL/(kg·min)"),
            ("HKQuantityTypeIdentifierDietaryWater", Metric::Water, "mL"),
        ] {
            let out = ios(vec![record(kind, 42.0, unit)]);
            let s = one(&out);
            assert_eq!(s.metric, metric, "{kind}");
            assert_eq!((s.value, s.unit.as_str()), (42.0, unit), "{kind}");
            assert!(units::to_canonical(metric, s.value, &s.unit).is_some(), "{kind} {unit}");
        }
    }

    #[test]
    fn an_ios_percentage_is_scaled_as_the_export_scales_it() {
        let out = ios(vec![
            record("HKQuantityTypeIdentifierOxygenSaturation", 0.97, "%"),
            record("HKQuantityTypeIdentifierBodyFatPercentage", 0.57, "%"),
        ]);
        assert_eq!(out.samples[0].value, 97.0);
        assert_eq!(out.samples[1].value, 57.0, "rounded, not 56.99999999999999");
        // ...and filed as the export's are: the same number, once.
        for s in &out.samples {
            assert_eq!(units::to_canonical(s.metric, s.value, &s.unit), Some(s.value));
        }
        // Android sends 0 to 100 already, and it comes out the same.
        let out = android(vec![record("OxygenSaturation", 97.0, "%")]);
        let s = one(&out);
        assert_eq!(s.value, 97.0);
        assert_eq!(units::to_canonical(s.metric, s.value, &s.unit), Some(97.0));
    }

    #[test]
    fn ios_sleep_is_staged_by_its_raw_value() {
        let stages = [
            (0.0, SleepStage::InBed),
            (1.0, SleepStage::Asleep),
            (2.0, SleepStage::Awake),
            (3.0, SleepStage::Core),
            (4.0, SleepStage::Deep),
            (5.0, SleepStage::Rem),
        ];
        let records =
            stages.iter().map(|(raw, _)| record("HKCategoryTypeIdentifierSleepAnalysis", *raw, ""));
        let out = ios(records.collect());
        assert_eq!(out.samples.len(), stages.len());
        for (s, (raw, stage)) in out.samples.iter().zip(stages) {
            assert_eq!(s.metric, Metric::SleepStage, "{raw}");
            assert_eq!(s.value, stage.code(), "{raw}");
            assert_eq!(s.unit, "", "a stage is in the metric's own unit");
        }
        let out = ios(vec![
            record("HKCategoryTypeIdentifierSleepAnalysis", 6.0, ""),
            record("HKCategoryTypeIdentifierSleepAnalysis", -1.0, ""),
            record("HKCategoryTypeIdentifierSleepAnalysis", 2.5, ""),
        ]);
        assert!(out.samples.is_empty());
        assert_eq!(out.rejected, 3);
    }

    #[test]
    fn android_sleep_is_staged_by_health_connects_stage() {
        for (raw, stage) in [
            (0.0, SleepStage::Asleep),
            (1.0, SleepStage::Awake),
            (2.0, SleepStage::Asleep),
            (3.0, SleepStage::Awake),
            (4.0, SleepStage::Core),
            (5.0, SleepStage::Deep),
            (6.0, SleepStage::Rem),
            (7.0, SleepStage::Awake),
        ] {
            let out = android(vec![record("SleepStage", raw, "")]);
            let s = one(&out);
            assert_eq!((s.metric, s.value), (Metric::SleepStage, stage.code()), "{raw}");
        }
        let out = android(vec![record("SleepStage", 8.0, ""), record("SleepStage", 1.5, "")]);
        assert!(out.samples.is_empty());
        assert_eq!(out.rejected, 2);
    }

    #[test]
    fn a_stand_hour_stood_is_one_and_an_idle_one_is_nothing() {
        let out = ios(vec![
            record("HKCategoryTypeIdentifierAppleStandHour", 0.0, ""),
            record("HKCategoryTypeIdentifierAppleStandHour", 1.0, ""),
            record("HKCategoryTypeIdentifierAppleStandHour", 2.0, ""),
        ]);
        let s = one(&out);
        assert_eq!((s.metric, s.value), (Metric::StandHour, 1.0));
        assert_eq!(out.rejected, 1, "only the value outside the table; idle is not wrong");
        assert!(out.skipped.is_empty());
    }

    #[test]
    fn a_mindful_session_is_its_length_in_minutes() {
        let mut r = record("HKCategoryTypeIdentifierMindfulSession", 0.0, "");
        r.end = at("2026-11-01T08:10:00Z");
        let out = ios(vec![r]);
        let s = one(&out);
        assert_eq!(s.metric, Metric::MindfulMinutes);
        assert_eq!((s.value, s.unit.as_str()), (10.0, "min"));

        // Fractions of a second are cut, as the export cuts them, so the
        // two read the same session as the same minutes.
        let mut r = record("HKCategoryTypeIdentifierMindfulSession", 0.0, "");
        r.start = at("2026-11-01T08:00:00.700Z");
        r.end = at("2026-11-01T08:05:00.200Z");
        assert_eq!(one(&ios(vec![r])).value, 5.0);
    }

    #[test]
    fn insulin_is_basal_or_bolus_by_its_reason() {
        let with = |meta: Option<i64>, value: f64| {
            let mut r = record("HKQuantityTypeIdentifierInsulinDelivery", value, "IU");
            r.meta = meta;
            r
        };
        let out =
            ios(vec![with(Some(1), 0.8), with(Some(2), 5.0), with(None, 1.0), with(Some(3), 1.0)]);
        assert_eq!(out.samples.len(), 2);
        assert_eq!(out.samples[0].metric, Metric::InsulinBasal);
        assert_eq!((out.samples[0].value, out.samples[0].unit.as_str()), (0.8, "IU"));
        assert_eq!(out.samples[1].metric, Metric::InsulinBolus);
        assert_eq!(out.samples[1].value, 5.0);
        assert_eq!(out.rejected, 2, "no reason, and a reason HealthKit does not have");
    }

    #[test]
    fn every_android_kind_is_its_metric() {
        let table = [
            ("Steps", Metric::Steps, "count"),
            ("Distance", Metric::WalkingRunningDistance, "m"),
            ("DistanceCycling", Metric::CyclingDistance, "m"),
            ("DistanceSwimming", Metric::SwimmingDistance, "m"),
            ("ActiveCaloriesBurned", Metric::ActiveEnergy, "kcal"),
            ("BasalMetabolicRate", Metric::BasalEnergy, "kcal"),
            ("FloorsClimbed", Metric::FlightsClimbed, "count"),
            ("HeartRate", Metric::HeartRate, "count/min"),
            ("RestingHeartRate", Metric::RestingHeartRate, "count/min"),
            ("Vo2Max", Metric::Vo2Max, "mL/kg/min"),
            ("RespiratoryRate", Metric::RespiratoryRate, "count/min"),
            ("OxygenSaturation", Metric::OxygenSaturation, "%"),
            ("Weight", Metric::Weight, "kg"),
            ("Height", Metric::Height, "m"),
            ("BodyFat", Metric::BodyFat, "%"),
            ("LeanBodyMass", Metric::LeanBodyMass, "kg"),
            ("BodyTemperature", Metric::BodyTemperature, "degC"),
            ("BloodPressureSystolic", Metric::BloodPressureSystolic, "mmHg"),
            ("BloodPressureDiastolic", Metric::BloodPressureDiastolic, "mmHg"),
            ("BloodGlucose", Metric::BloodGlucose, "mg/dL"),
            ("Hydration", Metric::Water, "mL"),
            ("NutritionEnergy", Metric::DietaryEnergy, "kcal"),
            ("NutritionProtein", Metric::DietaryProtein, "g"),
            ("NutritionCarbs", Metric::DietaryCarbs, "g"),
            ("NutritionFat", Metric::DietaryFat, "g"),
            ("NutritionFiber", Metric::DietaryFiber, "g"),
            ("NutritionSugar", Metric::DietarySugar, "g"),
            ("NutritionSodium", Metric::DietarySodium, "mg"),
            ("NutritionCaffeine", Metric::DietaryCaffeine, "mg"),
            ("MindfulnessSession", Metric::MindfulMinutes, "min"),
        ];
        assert_eq!(table.len(), ANDROID.len(), "the table here is the one in the code");
        for (kind, metric, unit) in table {
            let out = android(vec![record(kind, 42.0, unit)]);
            let s = one(&out);
            assert_eq!(s.metric, metric, "{kind}");
            assert_eq!((s.value, s.unit.as_str()), (42.0, unit), "{kind}");
            // The unit the plan gives each kind is one the vault reads.
            assert!(units::to_canonical(metric, s.value, unit).is_some(), "{kind} in {unit}");
        }
    }

    #[test]
    fn a_rides_and_a_swims_distance_are_not_walking() {
        let mut ride = record("DistanceCycling", 30_000.0, "m");
        ride.end = at("2026-11-01T09:10:00Z");
        let out = android(vec![
            record("Distance", 1_200.0, "m"),
            ride,
            record("DistanceSwimming", 1_500.0, "m"),
        ]);
        let read: Vec<(Metric, f64)> = out.samples.iter().map(|s| (s.metric, s.value)).collect();
        assert_eq!(
            read,
            [
                (Metric::WalkingRunningDistance, 1_200.0),
                (Metric::CyclingDistance, 30_000.0),
                (Metric::SwimmingDistance, 1_500.0),
            ]
        );
        for s in &out.samples {
            assert_eq!(units::to_canonical(s.metric, s.value, &s.unit), Some(s.value), "in metres");
        }
        // The names are Android's: from an iPhone they mean nothing.
        let out = ios(vec![record("DistanceCycling", 30_000.0, "m")]);
        assert!(out.samples.is_empty());
        assert_eq!(out.skipped.get("DistanceCycling"), Some(&1));
    }

    #[test]
    fn kinds_passed_over_or_unknown_are_counted_by_name() {
        let out = android(vec![
            record("HeartRateVariabilityRmssd", 45.0, "ms"),
            record("TotalCaloriesBurned", 2100.0, "kcal"),
            record("TotalCaloriesBurned", 2000.0, "kcal"),
            record("SkinTemperature", 0.3, "degC"),
            // A HealthKit name means nothing from an Android phone.
            record("HKQuantityTypeIdentifierStepCount", 10.0, "count"),
        ]);
        assert!(out.samples.is_empty());
        assert_eq!(out.skipped.get("HeartRateVariabilityRmssd"), Some(&1));
        assert_eq!(out.skipped.get("TotalCaloriesBurned"), Some(&2));
        assert_eq!(out.skipped.get("SkinTemperature"), Some(&1));
        assert_eq!(out.skipped.get("HKQuantityTypeIdentifierStepCount"), Some(&1));
        assert_eq!(out.rejected, 0);

        let out = ios(vec![
            record("HKQuantityTypeIdentifierMadeUpForTheTest", 1.0, "x"),
            record("Steps", 10.0, "count"),
            record(&"K".repeat(500), 1.0, ""),
        ]);
        assert!(out.samples.is_empty());
        assert_eq!(out.skipped.get("HKQuantityTypeIdentifierMadeUpForTheTest"), Some(&1));
        assert_eq!(out.skipped.get("Steps"), Some(&1), "an Android name means nothing from iOS");
        assert_eq!(out.skipped.get(&"K".repeat(MAX_SKIPPED_NAME)), Some(&1), "cut, still counted");
    }

    #[test]
    fn a_record_that_ends_before_it_starts_is_rejected() {
        for platform in [PhonePlatform::Ios, PhonePlatform::Android] {
            let kind = match platform {
                PhonePlatform::Ios => "HKQuantityTypeIdentifierStepCount",
                PhonePlatform::Android => "Steps",
            };
            let mut r = record(kind, 10.0, "count");
            r.end = at("2026-11-01T07:59:59Z");
            let mut instant = record(kind, 11.0, "count");
            instant.end = instant.start;
            let out = parse(&batch(platform, vec![r, instant]));
            assert_eq!(out.rejected, 1, "{platform:?}");
            assert_eq!(out.samples.len(), 1, "an instant is fine: {platform:?}");
        }
    }

    #[test]
    fn ios_workouts_are_read_by_raw_value() {
        let table = [
            (52, Activity::Walking),
            (37, Activity::Running),
            (13, Activity::Cycling),
            (46, Activity::Swimming),
            (24, Activity::Hiking),
            (35, Activity::Rowing),
            (16, Activity::Elliptical),
            (44, Activity::StairClimbing),
            (68, Activity::StairClimbing),
            (50, Activity::StrengthTraining),
            (20, Activity::FunctionalTraining),
            (59, Activity::CoreTraining),
            (63, Activity::Hiit),
            (57, Activity::Yoga),
            (66, Activity::Pilates),
            (14, Activity::Dance),
            (77, Activity::Dance),
            (78, Activity::Dance),
            (28, Activity::MartialArts),
            (48, Activity::Tennis),
            (41, Activity::Soccer),
            (6, Activity::Basketball),
            (21, Activity::Golf),
            (80, Activity::Cooldown),
            (29, Activity::Mindfulness),
        ];
        assert_eq!(table.len(), IOS_ACTIVITIES.len(), "the table here is the one in the code");
        let workouts = table.iter().map(|(raw, _)| workout(&raw.to_string())).collect();
        let out = parse(&PhoneHealthBatch {
            platform: PhonePlatform::Ios,
            records: Vec::new(),
            workouts,
            retract: Vec::new(),
        });
        assert_eq!(out.workouts.len(), table.len());
        for (w, (raw, activity)) in out.workouts.iter().zip(table) {
            assert_eq!(w.activity, activity, "{raw}");
            assert_eq!(w.name, "", "a known activity is its own name: {raw}");
        }

        let w = &out.workouts[0];
        assert_eq!((w.start, w.end), (at("2026-11-01T07:00:00Z"), at("2026-11-01T07:30:00Z")));
        assert_eq!(w.offset_min, 60);
        assert_eq!((w.active_energy_kcal, w.total_energy_kcal), (Some(250.0), Some(310.0)));
        assert_eq!((w.distance_m, w.avg_hr, w.max_hr), (Some(5000.0), Some(150.0), Some(171.0)));
        assert_eq!(w.indoor, Some(false));
        assert_eq!((w.source.as_str(), w.external_id.as_str()), ("Apple Watch", "4F2A"));
        assert!(w.route.is_empty() && w.heart_rate.is_empty());
        assert_eq!((w.elevation_up_m, w.effort), (None, None));
    }

    #[test]
    fn any_other_ios_raw_value_is_other_with_its_name_or_workout() {
        let mut named = workout("47");
        named.name = "  Table Tennis ".into();
        let out = parse(&PhoneHealthBatch {
            platform: PhonePlatform::Ios,
            records: Vec::new(),
            workouts: vec![
                named,
                workout("3000"),
                workout(" 11 "),
                workout("Running"),
                workout(""),
            ],
            retract: Vec::new(),
        });
        assert_eq!(out.workouts.len(), 3);
        let read: Vec<(Activity, &str)> =
            out.workouts.iter().map(|w| (w.activity, w.name.as_str())).collect();
        assert_eq!(read[0], (Activity::Other, "Table Tennis"));
        assert_eq!(read[1], (Activity::Other, "Workout"));
        assert_eq!(out.workouts[2].activity, Activity::Other, "trimmed, then read");
        assert_eq!(out.skipped.get("workout:Running"), Some(&1), "not a raw value");
        assert_eq!(out.rejected, 1, "no activity at all");
    }

    #[test]
    fn android_workouts_are_read_by_the_activitys_own_word() {
        let words = [
            ("walking", Activity::Walking),
            ("running", Activity::Running),
            ("cycling", Activity::Cycling),
            ("swimming", Activity::Swimming),
            ("hiking", Activity::Hiking),
            ("rowing", Activity::Rowing),
            ("elliptical", Activity::Elliptical),
            ("stair_climbing", Activity::StairClimbing),
            ("strength_training", Activity::StrengthTraining),
            ("functional_training", Activity::FunctionalTraining),
            ("core_training", Activity::CoreTraining),
            ("hiit", Activity::Hiit),
            ("yoga", Activity::Yoga),
            ("pilates", Activity::Pilates),
            ("dance", Activity::Dance),
            ("martial_arts", Activity::MartialArts),
            ("tennis", Activity::Tennis),
            ("soccer", Activity::Soccer),
            ("basketball", Activity::Basketball),
            ("golf", Activity::Golf),
            ("cooldown", Activity::Cooldown),
            ("mindfulness", Activity::Mindfulness),
            ("other", Activity::Other),
        ];
        let mut workouts: Vec<PhoneWorkout> = words.iter().map(|(w, _)| workout(w)).collect();
        workouts.push(workout(" Running "));
        workouts.push(workout("badminton"));
        workouts.push(workout("37"));
        let out = parse(&PhoneHealthBatch {
            platform: PhonePlatform::Android,
            records: Vec::new(),
            workouts,
            retract: Vec::new(),
        });
        assert_eq!(out.workouts.len(), words.len() + 1);
        for (w, (word, activity)) in out.workouts.iter().zip(words) {
            assert_eq!(w.activity, activity, "{word}");
        }
        assert_eq!(out.workouts[words.len() - 1].name, "Workout", "other, with no name of its own");
        assert_eq!(out.workouts[words.len()].activity, Activity::Running, "case and spaces aside");
        assert_eq!(out.skipped.get("workout:badminton"), Some(&1));
        assert_eq!(out.skipped.get("workout:37"), Some(&1), "an iOS raw value means nothing here");
    }

    #[test]
    fn a_batch_with_both_keeps_its_order_and_counts() {
        let out = parse(&PhoneHealthBatch {
            platform: PhonePlatform::Ios,
            records: vec![
                record("HKQuantityTypeIdentifierStepCount", 1.0, "count"),
                record("HKQuantityTypeIdentifierMadeUpForTheTest", 1.0, ""),
                record("HKQuantityTypeIdentifierStepCount", 2.0, "count"),
            ],
            workouts: vec![workout("37"), workout("nonsense")],
            retract: Vec::new(),
        });
        let values: Vec<f64> = out.samples.iter().map(|s| s.value).collect();
        assert_eq!(values, [1.0, 2.0]);
        assert_eq!(out.workouts.len(), 1);
        assert_eq!(out.skipped.values().sum::<u64>(), 2);
        assert!(out.doses.is_empty() && out.documents.is_empty());
        assert!(parse(&batch(PhonePlatform::Android, Vec::new())).is_empty());
    }
}
