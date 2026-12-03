// The focus guard's shared half: what the app and its Screen Time extensions
// agree on.
//
// On an iPhone the guard is Screen Time's own machinery (docs/plans/phone.md,
// "Guard, iOS"). The app hands each of Screen time's limits that has apps
// chosen on this iPhone to DeviceActivity as a daily schedule with a
// threshold event; from then on the system runs the monitor extension
// (`JatayuMonitor`) when an interval starts or ends or the threshold is
// reached, even with the app closed, and that extension shields or clears
// the limit's apps with ManagedSettings. The shield extension (`JatayuShield`)
// draws the screen over a shielded app and names the limit.
//
// None of those extensions can reach Rust, the computer, or the plugin: what
// they know is what the app last wrote into the App Group the three share,
// one small JSON file (`guard-plan.json`). This file is compiled into the
// plugin and into the extensions alike (the extensions list it by path in
// `crates/jatayu-app/gen/apple/project.yml`), so it must not import Tauri,
// and it is kept small: the monitor extension runs under a 6 MB memory cap.

import DeviceActivity
import FamilyControls
import Foundation
import ManagedSettings

/// One of Screen time's limits, as much of it as an iPhone can keep: the
/// fields of `jatayu_core::screentime::SiteLimit` the guard reads here, with
/// the same camelCase names. `sites` and `apps` are not among them (a limit
/// covers what was chosen on this iPhone, which the computer never sees),
/// nor are the session fields (sessions are not enforced on an iPhone).
///
/// Decoded leniently, the way the vault writes a limit: everything but `id`
/// may be missing, and then means what the vault's defaults mean (enabled,
/// every day, no window, no daily budget).
struct GuardLimit: Codable, Equatable {
  var id: String
  var name: String
  var enabled: Bool
  /// Minutes of use a day while the limit is in force; 0 blocks outright;
  /// none means no daily budget (a limit of sessions alone, which an iPhone
  /// does not keep).
  var dailyMinutes: Int?
  /// ISO weekdays, 1 Monday to 7 Sunday. Empty: every day.
  var days: [Int]
  /// `HH:MM`, local, both or neither. An end before the start runs over
  /// midnight, and then the small hours belong to the day it started on.
  var windowStart: String?
  var windowEnd: String?

  enum CodingKeys: String, CodingKey {
    case id, name, enabled, dailyMinutes, days, windowStart, windowEnd
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    id = try c.decode(String.self, forKey: .id)
    name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
    enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
    dailyMinutes = try c.decodeIfPresent(Int.self, forKey: .dailyMinutes)
    days = try c.decodeIfPresent([Int].self, forKey: .days) ?? []
    windowStart = try c.decodeIfPresent(String.self, forKey: .windowStart)
    windowEnd = try c.decodeIfPresent(String.self, forKey: .windowEnd)
  }

  /// Does a change from `other` to this need DeviceActivity told again?
  /// The budget, the window and the days decide what is shielded when; the
  /// name only what the shield says, which the shield extension reads from
  /// the plan each time it draws.
  func sameSchedule(as other: GuardLimit) -> Bool {
    dailyMinutes == other.dailyMinutes && days == other.days
      && windowStart == other.windowStart && windowEnd == other.windowEnd
  }
}

/// Everything the extensions need, written by the app whenever it changes.
struct GuardPlan: Codable {
  /// The guard is on. Off, nothing is monitored and nothing shielded; the
  /// extensions check it too, so a callback already on its way when the
  /// guard was turned off does nothing.
  var enabled: Bool = false
  /// Screen time's limits as the computer last handed them over.
  var limits: [GuardLimit] = []
  /// For each limit id, what was chosen on this iPhone: a
  /// `FamilyActivitySelection`, JSON-encoded. Kept as bytes so that the
  /// monitor extension decodes only the one it is called about.
  var selections: [String: Data] = [:]
  /// What went wrong when the app last planned the guard, in sentences for
  /// the settings page. The extensions ignore it.
  var problems: [String] = []

  enum CodingKeys: String, CodingKey {
    case enabled, limits, selections, problems
  }

  init() {}

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
    limits = try c.decodeIfPresent([GuardLimit].self, forKey: .limits) ?? []
    selections = try c.decodeIfPresent([String: Data].self, forKey: .selections) ?? [:]
    problems = try c.decodeIfPresent([String].self, forKey: .problems) ?? []
  }

  func limit(_ id: String) -> GuardLimit? {
    limits.first { $0.id == id }
  }

  /// What was chosen on this iPhone for limit `id`, or nil when nothing was
  /// (or what was kept no longer reads, which comes to the same thing).
  func selection(for id: String) -> FamilyActivitySelection? {
    guard let data = selections[id],
      let selection = try? JSONDecoder().decode(FamilyActivitySelection.self, from: data),
      !PhoneGuard.isEmpty(selection)
    else { return nil }
    return selection
  }
}

/// The names, the file and the shielding the app and the extensions share.
enum PhoneGuard {
  /// The App Group the app and its extensions are all entitled to
  /// (`com.apple.security.application-groups` in each one's entitlements).
  static let appGroup = "group.app.jatayu.Jatayu"

  /// DeviceActivity allows an app and its extensions twenty activities at a
  /// time (`MonitoringError.excessiveActivities` past that).
  static let maxActivities = 20

  /// A store shields at most fifty apps, fifty categories and fifty
  /// websites; past that the setting is not applied.
  static let maxTokens = 50

  /// The threshold event of a limit with a daily budget.
  static let budgetEvent = DeviceActivityEvent.Name("budget")

  private static let activityPrefix = "limit."
  private static let storePrefix = "limit-"
  private static let planFile = "guard-plan.json"

  // ---- names --------------------------------------------------------------

  /// The DeviceActivity activity that keeps limit `id`.
  static func activityName(for id: String) -> DeviceActivityName {
    DeviceActivityName(activityPrefix + id)
  }

  /// The limit an activity keeps, or nil for one that is not a limit's.
  static func limitId(of activity: DeviceActivityName) -> String? {
    let raw = activity.rawValue
    guard raw.hasPrefix(activityPrefix), raw.count > activityPrefix.count else { return nil }
    return String(raw.dropFirst(activityPrefix.count))
  }

  /// The ManagedSettings store that shields limit `id`'s choices. One store
  /// a limit, so that clearing one limit never lifts another's shield over
  /// the same app: the system applies the most restrictive of all stores.
  static func storeName(for id: String) -> ManagedSettingsStore.Name {
    ManagedSettingsStore.Name(storePrefix + id)
  }

  // ---- the plan -------------------------------------------------------------

  /// Where the plan is kept, or nil in a build without the App Group (and
  /// then the extensions could not read it anyway).
  static func planURL() -> URL? {
    FileManager.default
      .containerURL(forSecurityApplicationGroupIdentifier: appGroup)?
      .appendingPathComponent(planFile)
  }

  /// The plan as last written, or nil when there is none (or it does not
  /// read). A file rather than shared UserDefaults: it is read fresh by
  /// every process that opens it, with no cache to fall out of step.
  static func loadPlan() -> GuardPlan? {
    guard let url = planURL(), let data = try? Data(contentsOf: url) else { return nil }
    return try? JSONDecoder().decode(GuardPlan.self, from: data)
  }

  /// Write the plan where the extensions read it, whole or not at all.
  /// Readable once the phone has been unlocked after starting, as the
  /// extensions may run while it is locked.
  static func savePlan(_ plan: GuardPlan) throws {
    guard let url = planURL() else { throw GuardPlanError.noAppGroup }
    let data = try JSONEncoder().encode(plan)
    try data.write(to: url, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
  }

  // ---- shielding ------------------------------------------------------------

  static func isEmpty(_ selection: FamilyActivitySelection) -> Bool {
    selection.applicationTokens.isEmpty && selection.categoryTokens.isEmpty
      && selection.webDomainTokens.isEmpty
  }

  /// Cover limit `id`'s choices: its apps, the apps and websites in its
  /// categories, and its websites.
  static func shield(_ id: String, with selection: FamilyActivitySelection) {
    let store = ManagedSettingsStore(named: storeName(for: id))
    let apps = capped(selection.applicationTokens)
    let categories = capped(selection.categoryTokens)
    let domains = capped(selection.webDomainTokens)
    store.shield.applications = apps.isEmpty ? nil : apps
    store.shield.applicationCategories = categories.isEmpty ? nil : .specific(categories)
    store.shield.webDomains = domains.isEmpty ? nil : domains
    store.shield.webDomainCategories = categories.isEmpty ? nil : .specific(categories)
  }

  /// Lift limit `id`'s shield. Another limit's store may still cover the
  /// same app, and then it stays covered.
  static func unshield(_ id: String) {
    ManagedSettingsStore(named: storeName(for: id)).clearAllSettings()
  }

  private static func capped<T: Hashable>(_ tokens: Set<T>) -> Set<T> {
    tokens.count <= maxTokens ? tokens : Set(tokens.prefix(maxTokens))
  }

  // ---- when a limit is in force --------------------------------------------

  /// A Gregorian calendar in the phone's time zone, whatever calendar the
  /// person reads dates in: the limit's days are ISO weekdays.
  private static var calendar: Calendar {
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone.current
    return calendar
  }

  /// Minutes after midnight for `HH:MM` (one or two digits of hour, two of
  /// minute), as the browser extension's `parseClock` reads it.
  static func clockMinutes(_ text: String?) -> Int? {
    guard let text else { return nil }
    let parts = text.split(separator: ":", omittingEmptySubsequences: false)
    let digits: (Character) -> Bool = { $0.isASCII && $0.isNumber }
    guard parts.count == 2,
      (1...2).contains(parts[0].count), parts[1].count == 2,
      parts[0].allSatisfy(digits), parts[1].allSatisfy(digits),
      let hour = Int(parts[0]), let minute = Int(parts[1]),
      (0..<24).contains(hour), (0..<60).contains(minute)
    else { return nil }
    return hour * 60 + minute
  }

  /// The limit's window in minutes after midnight, or nil when it has none
  /// and so is in force all day: both ends must read, and differ.
  static func window(of limit: GuardLimit) -> (start: Int, end: Int)? {
    guard let start = clockMinutes(limit.windowStart),
      let end = clockMinutes(limit.windowEnd),
      start != end
    else { return nil }
    return (start, end)
  }

  /// ISO weekday of `date` here: 1 Monday to 7 Sunday. (Foundation's own
  /// weekday is 1 for Sunday.)
  static func isoWeekday(_ date: Date) -> Int {
    let weekday = calendar.component(.weekday, from: date)
    return weekday == 1 ? 7 : weekday - 1
  }

  /// Is `date` on one of the limit's days? For a window over midnight the
  /// small hours count as the day the window began on, as in the browser
  /// extension's `inForce`: with days = Friday and 22:00 to 06:00, Saturday
  /// at 02:00 is still Friday's. Whether `date` is inside the window is the
  /// system's to say -- it starts and ends the interval -- so only the day
  /// is checked here.
  static func dayApplies(_ limit: GuardLimit, at date: Date) -> Bool {
    if limit.days.isEmpty { return true }
    var weekday = isoWeekday(date)
    if let window = window(of: limit), window.start > window.end {
      let parts = calendar.dateComponents([.hour, .minute], from: date)
      let minute = (parts.hour ?? 0) * 60 + (parts.minute ?? 0)
      if minute < window.end {
        weekday = weekday == 1 ? 7 : weekday - 1
      }
    }
    return limit.days.contains(weekday)
  }
}

enum GuardPlanError: LocalizedError {
  case noAppGroup

  var errorDescription: String? {
    switch self {
    case .noAppGroup:
      return "This build has no App Group, so the Screen Time extensions cannot read the limits."
    }
  }
}
