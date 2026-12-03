// Health data on an iPhone: read from HealthKit a batch at a time, for the
// shell to send to the computer's Health app (docs/plans/phone.md, "Health";
// the batch is `jatayu_core::health::connect::phone::PhoneHealthBatch`).
//
// Each type is read with an `HKAnchoredObjectQuery`, whose anchor says how far
// reading has got: one anchor per type, so a type the person did not allow
// (which HealthKit answers as simply having nothing) holds up no other. The
// first read goes back 30 days and no further; the start is kept with the
// anchors, so every later read uses the same window and the anchors stay
// meaningful.
//
// A read answers the anchors it reached as an opaque cursor. They are kept
// -- in the app's own defaults, not the App Group: nothing else reads them --
// only when the shell commits the cursor, after the computer has taken the
// batch; a read never committed is read again. The vault takes a reading
// sent twice as one (it merges on metric, start and value), so reading again
// is always safe.
//
// What is sent is the samples as HealthKit has them, each in a unit the
// computer reads (`units::to_canonical`): the vault's source priority sorts
// out an iPhone and a Watch both counting the same steps. Deletions are not
// sent: the vault keeps no per-sample ids to delete by.
//
// HealthKit's store is encrypted while the phone is locked, and a query then
// fails with `errorDatabaseInaccessible`; the read fails with it, commits
// nothing, and the next sync with the phone unlocked carries on.

import Foundation
import HealthKit

/// One HealthKit type the plugin reads, and how a sample of it is sent.
struct HealthKind {
  enum Shape {
    /// A quantity, sent in `unit`, which the computer is told as `unitName`.
    case quantity(unit: HKUnit, unitName: String)
    /// A category, sent as its raw value (sleep stage, stood or idle), or
    /// 0 for a mindful session, whose duration is what counts.
    case category
    /// Workouts, sent as workouts.
    case workout
  }

  let type: HKSampleType
  let shape: Shape
}

enum HealthTypes {
  /// Every type read, in the order a read takes them. A read stops at
  /// about 5,000 samples and the next carries on where it stopped, so the
  /// few and precious come first -- workouts, sleep, measurements -- and
  /// the many last: a Watch writes thousands of heart rate and energy
  /// samples a day, and a first read of 30 days of them takes several
  /// rounds, which should not hold up last night's sleep.
  ///
  /// The quantity types are those `jatayu_core::health::metric` lists
  /// HealthKit names for, plus insulin delivery; the categories are sleep,
  /// stand hours and mindful sessions.
  static let all: [HealthKind] = {
    let bpm = HKUnit.count().unitDivided(by: HKUnit.minute())
    let kilogram = HKUnit.gramUnit(with: .kilo)
    let milligram = HKUnit.gramUnit(with: .milli)
    let millilitre = HKUnit.literUnit(with: .milli)
    let mgPerDl = HKUnit.gramUnit(with: .milli).unitDivided(by: HKUnit.literUnit(with: .deci))
    let vo2 = HKUnit.literUnit(with: .milli)
      .unitDivided(by: HKUnit.gramUnit(with: .kilo).unitMultiplied(by: HKUnit.minute()))

    func quantity(_ id: HKQuantityTypeIdentifier, _ unit: HKUnit, _ name: String) -> HealthKind {
      HealthKind(type: HKQuantityType(id), shape: .quantity(unit: unit, unitName: name))
    }
    func category(_ id: HKCategoryTypeIdentifier) -> HealthKind {
      HealthKind(type: HKCategoryType(id), shape: .category)
    }

    var kinds: [HealthKind] = [
      HealthKind(type: HKObjectType.workoutType(), shape: .workout),
      category(.sleepAnalysis),
      category(.mindfulSession),
      quantity(.bodyMass, kilogram, "kg"),
      quantity(.bodyFatPercentage, HKUnit.percent(), "%"),
      quantity(.leanBodyMass, kilogram, "kg"),
      quantity(.bodyMassIndex, HKUnit.count(), "count"),
      quantity(.height, HKUnit.meter(), "m"),
      quantity(.waistCircumference, HKUnit.meter(), "m"),
      quantity(.bloodPressureSystolic, HKUnit.millimeterOfMercury(), "mmHg"),
      quantity(.bloodPressureDiastolic, HKUnit.millimeterOfMercury(), "mmHg"),
      quantity(.bloodGlucose, mgPerDl, "mg/dL"),
      quantity(.insulinDelivery, HKUnit.internationalUnit(), "IU"),
      quantity(.bodyTemperature, HKUnit.degreeCelsius(), "degC"),
      quantity(.appleSleepingWristTemperature, HKUnit.degreeCelsius(), "degC"),
      quantity(.restingHeartRate, bpm, "count/min"),
      quantity(.walkingHeartRateAverage, bpm, "count/min"),
      quantity(.heartRateVariabilitySDNN, HKUnit.secondUnit(with: .milli), "ms"),
      quantity(.heartRateRecoveryOneMinute, bpm, "count/min"),
      quantity(.vo2Max, vo2, "mL/(kg·min)"),
      quantity(.respiratoryRate, bpm, "count/min"),
      // A fraction (0.97) under `%`; the computer reads a `%` of 1 or less
      // as one, as HealthKit's own export writes it.
      quantity(.oxygenSaturation, HKUnit.percent(), "%"),
      quantity(.dietaryEnergyConsumed, HKUnit.kilocalorie(), "kcal"),
      quantity(.dietaryCarbohydrates, HKUnit.gram(), "g"),
      quantity(.dietaryProtein, HKUnit.gram(), "g"),
      quantity(.dietaryFatTotal, HKUnit.gram(), "g"),
      quantity(.dietaryFiber, HKUnit.gram(), "g"),
      quantity(.dietarySugar, HKUnit.gram(), "g"),
      quantity(.dietarySodium, milligram, "mg"),
      quantity(.dietaryCaffeine, milligram, "mg"),
      quantity(.dietaryWater, millilitre, "mL"),
      category(.appleStandHour),
      quantity(.appleExerciseTime, HKUnit.minute(), "min"),
      quantity(.appleStandTime, HKUnit.minute(), "min"),
    ]
    if #available(iOS 17.0, *) {
      kinds.append(quantity(.timeInDaylight, HKUnit.minute(), "min"))
    }
    kinds += [
      quantity(.flightsClimbed, HKUnit.count(), "count"),
      quantity(.distanceCycling, HKUnit.meter(), "m"),
      quantity(.distanceSwimming, HKUnit.meter(), "m"),
      quantity(.stepCount, HKUnit.count(), "count"),
      quantity(.distanceWalkingRunning, HKUnit.meter(), "m"),
      quantity(.basalEnergyBurned, HKUnit.kilocalorie(), "kcal"),
      quantity(.activeEnergyBurned, HKUnit.kilocalorie(), "kcal"),
      quantity(.heartRate, bpm, "count/min"),
    ]
    return kinds
  }()

  /// What is asked to be read. Blood pressure is asked for as its two
  /// quantity types: asking for the correlation type fails.
  static let readSet: Set<HKObjectType> = Set(all.map { $0.type as HKObjectType })
}

/// `jatayu_phone::HealthRead`'s cursor, decoded: where the first read
/// started, and each type's anchor, archived and in base64.
struct HealthCursor: Codable {
  var firstMs: Int64
  var anchors: [String: String]

  /// How far back the first read goes, as Health Connect does on Android.
  static let firstWindow: TimeInterval = 30 * 24 * 60 * 60

  private static let defaultsKey = "app.jatayu.phone.health.cursor"

  /// The cursor last committed, or a new one starting 30 days ago.
  static func current() -> HealthCursor {
    if let data = UserDefaults.standard.data(forKey: defaultsKey),
      let cursor = try? JSONDecoder().decode(HealthCursor.self, from: data)
    {
      return cursor
    }
    let first = Date().addingTimeInterval(-firstWindow)
    return HealthCursor(firstMs: PhonePlugin.millis(first), anchors: [:])
  }

  /// Keep `text` (a cursor a read answered) as where the next read starts.
  static func commit(_ text: String) throws {
    guard let data = text.data(using: .utf8),
      (try? JSONDecoder().decode(HealthCursor.self, from: data)) != nil
    else { throw HealthReadError.badCursor }
    UserDefaults.standard.set(data, forKey: defaultsKey)
  }

  /// Start over: the next read goes back 30 days again.
  static func reset() {
    UserDefaults.standard.removeObject(forKey: defaultsKey)
  }

  /// The anchor kept for a type. One that does not read is taken as none,
  /// which reads the type again from the start of the window: the vault
  /// takes what it already has as the same readings.
  static func anchor(from text: String?) -> HKQueryAnchor? {
    guard let text, let data = Data(base64Encoded: text) else { return nil }
    return try? NSKeyedUnarchiver.unarchivedObject(ofClass: HKQueryAnchor.self, from: data)
  }

  static func encode(_ anchor: HKQueryAnchor) -> String? {
    guard
      let data = try? NSKeyedArchiver.archivedData(
        withRootObject: anchor, requiringSecureCoding: true)
    else { return nil }
    return data.base64EncodedString()
  }

  func text() throws -> String {
    let data = try JSONEncoder().encode(self)
    return String(decoding: data, as: UTF8.self)
  }
}

enum HealthReadError: LocalizedError {
  case locked
  case badCursor
  case failed(String)

  var errorDescription: String? {
    switch self {
    case .locked:
      return "The iPhone is locked; Health is read when it is unlocked"
    case .badCursor:
      return "That health cursor could not be read"
    case .failed(let why):
      return "Health could not be read: \(why)"
    }
  }
}

// ---- the batch --------------------------------------------------------------

/// `PhoneRecord`.
struct PhoneRecordOut: Encodable {
  let kind: String
  let start: String
  let end: String
  let value: Double
  let unit: String
  let source: String
  let offsetMin: Int
  let meta: Int64?
}

/// `PhoneWorkout`.
struct PhoneWorkoutOut: Encodable {
  let activity: String
  let name: String
  let start: String
  let end: String
  let offsetMin: Int
  let activeEnergyKcal: Double?
  let totalEnergyKcal: Double?
  let distanceM: Double?
  let avgHr: Double?
  let maxHr: Double?
  let indoor: Bool?
  let source: String
  let externalId: String
}

/// `PhoneHealthBatch`.
struct PhoneHealthBatchOut: Encodable {
  var platform = "ios"
  var records: [PhoneRecordOut] = []
  var workouts: [PhoneWorkoutOut] = []
}

/// `jatayu_phone::HealthRead`.
struct HealthReadOut: Encodable {
  let batch: PhoneHealthBatchOut
  let cursor: String
  let more: Bool
}

extension PhonePlugin {
  /// About the most a read sends, records and workouts together.
  static let healthBudget = 5000

  /// RFC 3339 in UTC, to the second. ISO8601DateFormatter is safe to share
  /// between threads.
  static let rfc3339: ISO8601DateFormatter = {
    let formatter = ISO8601DateFormatter()
    formatter.formatOptions = [.withInternetDateTime]
    return formatter
  }()

  /// The next batch since the committed cursor, and the cursor to commit
  /// once the computer has taken it.
  func readHealth() async throws -> HealthReadOut {
    var cursor = HealthCursor.current()
    let first = Date(timeIntervalSince1970: TimeInterval(cursor.firstMs) / 1000)
    let predicate = HKQuery.predicateForSamples(withStart: first, end: nil, options: .strictStartDate)

    var batch = PhoneHealthBatchOut()
    var budget = Self.healthBudget
    var more = false
    var failures: [String] = []
    var answered = 0

    for kind in HealthTypes.all {
      if budget <= 0 {
        more = true
        break
      }
      let id = kind.type.identifier
      let limit = budget
      let found: (samples: [HKSample], anchor: HKQueryAnchor?)
      do {
        found = try await anchoredRead(
          kind.type, predicate: predicate, anchor: HealthCursor.anchor(from: cursor.anchors[id]),
          limit: limit)
      } catch {
        if let hk = error as? HKError, hk.code == .errorDatabaseInaccessible {
          throw HealthReadError.locked
        }
        // One type failing holds up no other; it is tried again next time
        // from where it was.
        failures.append(error.localizedDescription)
        continue
      }
      answered += 1
      budget -= found.samples.count
      if found.samples.count >= limit { more = true }
      for sample in found.samples {
        switch kind.shape {
        case .quantity(let unit, let unitName):
          if let record = Self.record(quantity: sample, id: id, unit: unit, unitName: unitName) {
            batch.records.append(record)
          }
        case .category:
          if let record = Self.record(category: sample, id: id) {
            batch.records.append(record)
          }
        case .workout:
          if let workout = sample as? HKWorkout {
            batch.workouts.append(Self.workout(workout))
          }
        }
      }
      if let anchor = found.anchor, let text = HealthCursor.encode(anchor) {
        cursor.anchors[id] = text
      }
    }

    if answered == 0, let why = failures.first {
      throw HealthReadError.failed(why)
    }
    let text = try cursor.text()
    return HealthReadOut(batch: batch, cursor: text, more: more)
  }

  /// One anchored query: up to `limit` samples of `type` added since
  /// `anchor`, and the anchor after them.
  private func anchoredRead(
    _ type: HKSampleType, predicate: NSPredicate, anchor: HKQueryAnchor?, limit: Int
  ) async throws -> (samples: [HKSample], anchor: HKQueryAnchor?) {
    try await withCheckedThrowingContinuation { continuation in
      let query = HKAnchoredObjectQuery(
        type: type, predicate: predicate, anchor: anchor, limit: limit
      ) { _, samples, _, newAnchor, error in
        if let error {
          continuation.resume(throwing: error)
        } else {
          continuation.resume(returning: (samples: samples ?? [], anchor: newAnchor))
        }
      }
      healthStore.execute(query)
    }
  }

  // ---- one sample ------------------------------------------------------------

  private static func record(quantity sample: HKSample, id: String, unit: HKUnit, unitName: String)
    -> PhoneRecordOut?
  {
    // A unit that does not fit the type would raise, not return: checked.
    guard let sample = sample as? HKQuantitySample,
      sample.quantity.`is`(compatibleWith: unit)
    else { return nil }
    let value = sample.quantity.doubleValue(for: unit)
    guard value.isFinite else { return nil }
    var meta: Int64?
    if id == HKQuantityTypeIdentifier.insulinDelivery.rawValue,
      let reason = sample.metadata?[HKMetadataKeyInsulinDeliveryReason] as? NSNumber
    {
      // HKInsulinDeliveryReason: 1 basal, 2 bolus.
      meta = reason.int64Value
    }
    return PhoneRecordOut(
      kind: id, start: rfc3339.string(from: sample.startDate),
      end: rfc3339.string(from: sample.endDate), value: value, unit: unitName,
      source: sample.sourceRevision.source.name, offsetMin: offsetMinutes(sample), meta: meta)
  }

  private static func record(category sample: HKSample, id: String) -> PhoneRecordOut? {
    guard let sample = sample as? HKCategorySample else { return nil }
    let value = id == HKCategoryTypeIdentifier.mindfulSession.rawValue ? 0 : Double(sample.value)
    return PhoneRecordOut(
      kind: id, start: rfc3339.string(from: sample.startDate),
      end: rfc3339.string(from: sample.endDate), value: value, unit: "",
      source: sample.sourceRevision.source.name, offsetMin: offsetMinutes(sample), meta: nil)
  }

  private static func workout(_ workout: HKWorkout) -> PhoneWorkoutOut {
    let kilocalorie = HKUnit.kilocalorie()
    let active = sum(workout, .activeEnergyBurned, kilocalorie)
    let basal = sum(workout, .basalEnergyBurned, kilocalorie)
    var total: Double?
    if let active, let basal { total = active + basal }
    // The distance is under the type the activity counts in.
    let distanceTypes: [HKQuantityTypeIdentifier] = [
      .distanceWalkingRunning, .distanceCycling, .distanceSwimming, .distanceWheelchair,
      .distanceDownhillSnowSports,
    ]
    var distance: Double?
    for distanceType in distanceTypes {
      if let metres = sum(workout, distanceType, HKUnit.meter()) {
        distance = metres
        break
      }
    }
    let bpm = HKUnit.count().unitDivided(by: HKUnit.minute())
    let heart = workout.statistics(for: HKQuantityType(.heartRate))
    let raw = workout.workoutActivityType.rawValue
    return PhoneWorkoutOut(
      activity: String(raw),
      name: workoutNames[raw] ?? "",
      start: rfc3339.string(from: workout.startDate),
      end: rfc3339.string(from: workout.endDate),
      offsetMin: offsetMinutes(workout),
      activeEnergyKcal: active,
      totalEnergyKcal: total,
      distanceM: distance,
      avgHr: value(heart?.averageQuantity(), bpm),
      maxHr: value(heart?.maximumQuantity(), bpm),
      indoor: (workout.metadata?[HKMetadataKeyIndoorWorkout] as? NSNumber)?.boolValue,
      source: workout.sourceRevision.source.name,
      externalId: workout.uuid.uuidString)
  }

  /// A workout's total of one quantity, or nil when it has none.
  private static func sum(_ workout: HKWorkout, _ id: HKQuantityTypeIdentifier, _ unit: HKUnit)
    -> Double?
  {
    value(workout.statistics(for: HKQuantityType(id))?.sumQuantity(), unit)
  }

  private static func value(_ quantity: HKQuantity?, _ unit: HKUnit) -> Double? {
    guard let quantity, quantity.`is`(compatibleWith: unit) else { return nil }
    let value = quantity.doubleValue(for: unit)
    return value.isFinite ? value : nil
  }

  /// The UTC offset where the sample was taken, in minutes: from the time
  /// zone the writer recorded with it when it did, else the phone's own.
  private static func offsetMinutes(_ sample: HKSample) -> Int {
    let recorded = (sample.metadata?[HKMetadataKeyTimeZone] as? String).flatMap {
      TimeZone(identifier: $0)
    }
    return (recorded ?? TimeZone.current).secondsFromGMT(for: sample.startDate) / 60
  }

  /// HKWorkoutActivityType's raw values, in words, for the workouts the
  /// computer has no activity of its own for (it files those as Other,
  /// named). Raw values rather than the enum's cases, so that a type an
  /// older SDK does not know is still named.
  static let workoutNames: [UInt: String] = [
    1: "American football", 2: "Archery", 3: "Australian football", 4: "Badminton",
    5: "Baseball", 6: "Basketball", 7: "Bowling", 8: "Boxing", 9: "Climbing", 10: "Cricket",
    11: "Cross training", 12: "Curling", 13: "Cycling", 14: "Dance",
    15: "Dance-inspired training", 16: "Elliptical", 17: "Equestrian sports", 18: "Fencing",
    19: "Fishing", 20: "Functional strength training", 21: "Golf", 22: "Gymnastics",
    23: "Handball", 24: "Hiking", 25: "Hockey", 26: "Hunting", 27: "Lacrosse",
    28: "Martial arts", 29: "Mind and body", 30: "Mixed metabolic cardio training",
    31: "Paddle sports", 32: "Play", 33: "Preparation and recovery", 34: "Racquetball",
    35: "Rowing", 36: "Rugby", 37: "Running", 38: "Sailing", 39: "Skating", 40: "Snow sports",
    41: "Football", 42: "Softball", 43: "Squash", 44: "Stair climbing", 45: "Surfing",
    46: "Swimming", 47: "Table tennis", 48: "Tennis", 49: "Track and field",
    50: "Strength training", 51: "Volleyball", 52: "Walking", 53: "Water fitness",
    54: "Water polo", 55: "Water sports", 56: "Wrestling", 57: "Yoga", 58: "Barre",
    59: "Core training", 60: "Cross-country skiing", 61: "Downhill skiing", 62: "Flexibility",
    63: "High-intensity interval training", 64: "Jump rope", 65: "Kickboxing", 66: "Pilates",
    67: "Snowboarding", 68: "Stairs", 69: "Step training", 70: "Wheelchair walk pace",
    71: "Wheelchair run pace", 72: "Tai chi", 73: "Mixed cardio", 74: "Hand cycling",
    75: "Disc sports", 76: "Fitness gaming", 77: "Cardio dance", 78: "Social dance",
    79: "Pickleball", 80: "Cooldown", 82: "Swim, bike, run", 83: "Transition",
    84: "Underwater diving", 3000: "Workout",
  ]

  // ---- permission --------------------------------------------------------------

  static let healthMoreToChoose =
    "Apple Health has new kinds of data Jatayu can read: choose what it may read."

  /// May Health be read, as far as anyone can tell, and a sentence when the
  /// person has something new to choose. HealthKit never says what may be
  /// read -- a refusal looks like no data -- only whether asking again
  /// would show the person anything. So it may be read once the person has
  /// been asked at all: a type added since (iOS 17's time in daylight, or
  /// one a later version of the app reads) makes asking again worth it, but
  /// stops none of what was allowed, which goes on being read meanwhile.
  func healthAccess() async -> (permitted: Bool, note: String?) {
    let status = await healthRequestStatus()
    if status == .unnecessary {
      // Every type has been asked about, so Health has been asked: learnt
      // again here after `healthReset` forgot it.
      HealthAsked.remember()
      return (true, nil)
    }
    guard HealthAsked.known else { return (false, nil) }
    return (true, status == .shouldRequest ? Self.healthMoreToChoose : nil)
  }

  /// Whether asking for every type read would show the person anything;
  /// nil when HealthKit could not say.
  private func healthRequestStatus() async -> HKAuthorizationRequestStatus? {
    await withCheckedContinuation {
      (continuation: CheckedContinuation<HKAuthorizationRequestStatus?, Never>) in
      healthStore.getRequestStatusForAuthorization(toShare: [], read: HealthTypes.readSet) {
        status, error in
        continuation.resume(returning: error == nil ? status : nil)
      }
    }
  }
}

/// Whether Health has been asked on this phone, once at least: kept in the
/// app's own defaults, as the cursor is. HealthKit remembers the person's
/// answers for as long as the app is installed, and so do these defaults.
enum HealthAsked {
  private static let defaultsKey = "app.jatayu.phone.health.asked"

  static var known: Bool { UserDefaults.standard.bool(forKey: defaultsKey) }

  static func remember() {
    UserDefaults.standard.set(true, forKey: defaultsKey)
  }

  static func forget() {
    UserDefaults.standard.removeObject(forKey: defaultsKey)
  }
}
