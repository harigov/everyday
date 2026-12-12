// The phone's own half of Jatayu, on an iPhone: the commands the app shell
// calls from Rust (`jatayu_phone::Phone`, crates/jatayu-phone/src/lib.rs),
// answered in the JSON shapes defined there. docs/plans/phone.md is the
// contract in prose.
//
// Four things only the iPhone can do:
//
// - App usage, from Screen Time's activity data -- iOS 26.4's
//   `DeviceActivityData.activityData(filteredBy:using:)`, for a person who
//   allowed Screen Time "with data access" (UsageReader.swift).
// - The focus guard, handed to Screen Time itself: FamilyControls for the
//   authorisation and Apple's app picker, DeviceActivity for the schedules,
//   ManagedSettings (from the monitor extension) for the shields
//   (GuardPlanner.swift, GuardShared.swift).
// - Health data, read from HealthKit with one anchored query per type
//   (HealthReader.swift).
// - The app lock: who is holding the phone (Face ID, Touch ID or the
//   passcode, through LocalAuthentication), how long the app was away, and
//   a plain cover over the app switcher's picture (AppLock.swift).
//
// Nothing here talks to the computer: the shell does, over its own
// connection, and asks this plugin only to read and to apply.
//
// Tauri calls each command on its own serial dispatch queue ("ipc"), shared
// with every other plugin; a command that waits on anything (the person, a
// query, the main thread) answers from a task of its own and returns at
// once, so that queue is never held.

import DeviceActivity
import FamilyControls
import Foundation
import HealthKit
import LocalAuthentication
import Tauri
import UIKit
import UserNotifications

// ---- arguments ---------------------------------------------------------------

struct RequestArgs: Decodable {
  /// A `jatayu_phone::Permission`, camelCase.
  let kind: String
}

struct UsageArgs: Decodable {
  let sinceMs: Int64
  /// Where Android reads from to see a run still open at its last read
  /// whole. Read and not used: an iPhone reads only hours that are over, so
  /// it never leaves a run open (UsageReader.swift).
  let fromMs: Int64?
}

/// `jatayu_phone::GuardConfig`. Each limit is a `SiteLimit` passed through
/// untouched; one that does not read as a limit at all (no id) is skipped
/// rather than failing the whole hand-over.
struct GuardArgs: Decodable {
  let enabled: Bool
  let limits: [GuardLimit]

  enum CodingKeys: String, CodingKey {
    case enabled, limits
  }

  /// Decodes anything, so that a bad element can be stepped over.
  private struct Skip: Decodable {
    init(from decoder: Decoder) throws {}
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    enabled = try c.decodeIfPresent(Bool.self, forKey: .enabled) ?? false
    var limits: [GuardLimit] = []
    if c.contains(.limits), try !c.decodeNil(forKey: .limits) {
      var list = try c.nestedUnkeyedContainer(forKey: .limits)
      while !list.isAtEnd {
        if let limit = try? list.decode(GuardLimit.self) {
          limits.append(limit)
        } else {
          // A failed decode leaves the container where it was.
          _ = try list.decode(Skip.self)
        }
      }
    }
    self.limits = limits
  }
}

struct PickArgs: Decodable {
  let limitId: String
  let name: String

  enum CodingKeys: String, CodingKey {
    case limitId, name
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    limitId = try c.decode(String.self, forKey: .limitId)
    name = try c.decodeIfPresent(String.self, forKey: .name) ?? ""
  }
}

struct BadgeArgs: Decodable {
  let count: Int
}

struct CommitArgs: Decodable {
  let cursor: String
}

// ---- answers -----------------------------------------------------------------

/// `jatayu_phone::NativeStatus`. Every field Rust requires is always
/// written; `note` and `healthNote` are left out when there is nothing to
/// say.
struct NativeStatusOut: Encodable {
  var platform = "ios"
  var usageAvailable = false
  var usagePermitted = false
  var guardAvailable = false
  var guardMissing: [String] = []
  var guardRunning = false
  var guardLimits = 0
  var picked: [String: String] = [:]
  var healthAvailable = false
  var healthPermitted = false
  /// What is wrong with app usage, the guard or Screen Time.
  var note: String?
  /// What is wrong with Health alone, shown with Health's settings rather
  /// than Screen time's.
  var healthNote: String?
}

// ---- the plugin --------------------------------------------------------------

class PhonePlugin: Plugin {
  /// One store for the life of the app, as HealthKit asks.
  let healthStore = HKHealthStore()

  /// The app lock's prompt, cover and clock (AppLock.swift); its commands
  /// are in an extension there. Its `init` is `nonisolated`, as a stored
  /// property here is not on the main actor.
  let appLock = AppLock()

  /// Where the guard's plan is read, changed and handed to DeviceActivity,
  /// one change at a time: `setGuard` from a sync and `pickApps` from the
  /// person may overlap, and each reads the plan the other writes.
  let guardQueue = DispatchQueue(label: "app.jatayu.phone.guard")

  /// Screen Time's authorisation given its moment to load, once a run (see
  /// `screenTimeStatus`); every caller in the meantime waits on the same
  /// task. Main actor only.
  var screenTimeSettling: Task<Void, Never>?

  static let usageUnavailable = "Reading app usage needs iOS 26.4 and Screen Time access with data"
  static let usageNotAllowed =
    "Screen Time has not let Jatayu read app usage: allow it, with access to the data, when Jatayu asks"
  static let noExtension = "Run xcodegen generate in gen/apple: this build has no Screen Time extension."

  // ---- status and permissions ---------------------------------------------

  @objc public func status(_ invoke: Invoke) throws {
    Task {
      let status = await self.currentStatus()
      invoke.resolve(status)
    }
  }

  /// Ask for a permission, and answer with the status once the person has
  /// answered. A refusal is not a failure: the status says what is allowed,
  /// and its note (Health's own note, for Health) why, when the system said.
  @objc public func request(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(RequestArgs.self)
    switch args.kind {
    case "familyControls":
      guard Self.screenTimeInBuild else {
        invoke.reject("This build of Jatayu has no Screen Time", code: "unsupported")
        return
      }
      Task { @MainActor in
        let note = await self.requestScreenTime()
        let status = await self.currentStatus(extra: note)
        invoke.resolve(status)
      }
    case "health":
      guard HKHealthStore.isHealthDataAvailable() else {
        invoke.reject("Health data is not available on this device", code: "unsupported")
        return
      }
      Task {
        var note: String?
        do {
          try await self.healthStore.requestAuthorization(toShare: [], read: HealthTypes.readSet)
          HealthAsked.remember()
        } catch {
          note = "Health could not ask for access: \(error.localizedDescription)."
        }
        let status = await self.currentStatus(healthExtra: note)
        invoke.resolve(status)
      }
    default:
      invoke.reject("An iPhone has no \(args.kind) permission to ask for", code: "unsupported")
    }
  }

  /// FamilyControls' authorisation for the person holding the phone, which
  /// both the guard and usage need. Answers a sentence when the system
  /// refused for a reason worth saying; nil when it was allowed, or the
  /// person cancelled.
  @MainActor
  func requestScreenTime() async -> String? {
    do {
      try await AuthorizationCenter.shared.requestAuthorization(for: .individual)
      return nil
    } catch let error as FamilyControlsError {
      switch error {
      case .authorizationCanceled:
        return nil
      default:
        return "Screen Time did not allow it: \(error.localizedDescription)."
      }
    } catch {
      return "Screen Time did not allow it: \(error.localizedDescription)."
    }
  }

  /// Screen Time's authorisation as it stands. Just after the app starts,
  /// FamilyControls has been seen to say `.notDetermined` for a moment
  /// before it has loaded what the person allowed; the first time it is
  /// asked in a run, a "not determined" is given up to a second to change.
  @MainActor
  func screenTimeStatus() async -> AuthorizationStatus {
    if screenTimeSettling == nil {
      screenTimeSettling = Task { @MainActor in
        var tries = 0
        while AuthorizationCenter.shared.authorizationStatus == .notDetermined && tries < 10 {
          try? await Task.sleep(nanoseconds: 100_000_000)
          tries += 1
        }
      }
    }
    if let settling = screenTimeSettling {
      await settling.value
    }
    return AuthorizationCenter.shared.authorizationStatus
  }

  /// Allowed, with or without access to the data (iOS 26.4's
  /// `.approvedWithDataAccess` is an approval too, and code that checks
  /// only `.approved` takes it for a refusal).
  static func isAuthorised(_ status: AuthorizationStatus) -> Bool {
    if status == .approved { return true }
    #if compiler(>=6.3)
      if #available(iOS 26.4, *), status == .approvedWithDataAccess { return true }
    #endif
    return false
  }

  /// The monitor extension is in this build. Without it Screen Time has
  /// nothing to run when a limit's time is up, so the guard is not
  /// offered: it is added to the Xcode project by `xcodegen generate`.
  static var monitorEmbedded: Bool {
    guard let plugins = Bundle.main.builtInPlugInsURL else { return false }
    return FileManager.default.fileExists(
      atPath: plugins.appendingPathComponent("JatayuMonitor.appex").path)
  }

  /// Screen Time is in this build. Its entitlements (family controls, the
  /// App Group) and its extensions are added and left out together -- they
  /// are out until Apple grants Family Controls (Distribution), see
  /// gen/apple/project.yml -- and only the extensions can be seen from here.
  /// Without it, app usage and the guard are not offered, and Screen Time is
  /// never asked: it would only refuse.
  static var screenTimeInBuild: Bool { monitorEmbedded }

  /// What the phone can do and has been allowed to, now. `extra` leads the
  /// note, and `healthExtra` Health's: what the request just made came to.
  @MainActor
  func currentStatus(extra: String? = nil, healthExtra: String? = nil) async -> NativeStatusOut {
    var out = NativeStatusOut()
    var notes: [String] = []
    if let extra { notes.append(extra) }

    if Self.screenTimeInBuild {
      await screenTimePart(of: &out, notes: &notes)
    }

    var healthNotes: [String] = []
    if let healthExtra { healthNotes.append(healthExtra) }
    out.healthAvailable = HKHealthStore.isHealthDataAvailable()
    if out.healthAvailable {
      let access = await healthAccess()
      out.healthPermitted = access.permitted
      if let more = access.note { healthNotes.append(more) }
    }

    let note = notes.filter { !$0.isEmpty }.joined(separator: " ")
    out.note = note.isEmpty ? nil : note
    let healthNote = healthNotes.joined(separator: " ")
    out.healthNote = healthNote.isEmpty ? nil : healthNote
    return out
  }

  /// App usage and the guard, into `out`, and what is wrong with them, into
  /// `notes`: from Screen Time's authorisation and the guard's plan.
  @MainActor
  func screenTimePart(of out: inout NativeStatusOut, notes: inout [String]) async {
    let screenTime = await screenTimeStatus()
    let authorised = Self.isAuthorised(screenTime)

    #if compiler(>=6.3)
      if #available(iOS 26.4, *) {
        out.usageAvailable = true
        out.usagePermitted = screenTime == .approvedWithDataAccess
        if authorised && !out.usagePermitted {
          notes.append(
            "Screen Time was allowed without access to its data, so app usage cannot be read.")
        }
      }
    #endif

    out.guardAvailable = Self.monitorEmbedded
    if !out.guardAvailable { notes.append(Self.noExtension) }
    if !authorised { out.guardMissing = ["familyControls"] }
    if PhoneGuard.planURL() == nil {
      notes.append(GuardPlanError.noAppGroup.errorDescription ?? "")
    }
    let plan = PhoneGuard.loadPlan() ?? GuardPlan()
    let monitored = DeviceActivityCenter().activities.filter { PhoneGuard.limitId(of: $0) != nil }
    out.guardRunning = plan.enabled && !monitored.isEmpty
    out.guardLimits = plan.enabled ? monitored.count : 0
    out.picked = Self.picked(in: plan)
    if plan.enabled { notes.append(contentsOf: plan.problems) }
  }

  /// For each limit with something chosen on this iPhone, what, in words:
  /// "3 apps, 1 category, 2 websites". The apps' names are Apple's to show,
  /// never the app's to read.
  static func picked(in plan: GuardPlan) -> [String: String] {
    var picked: [String: String] = [:]
    for id in plan.selections.keys {
      guard let selection = plan.selection(for: id) else { continue }
      var parts: [String] = []
      func count(_ n: Int, _ one: String, _ many: String) {
        if n > 0 { parts.append("\(n) \(n == 1 ? one : many)") }
      }
      count(selection.applicationTokens.count, "app", "apps")
      count(selection.categoryTokens.count, "category", "categories")
      count(selection.webDomainTokens.count, "website", "websites")
      picked[id] = parts.joined(separator: ", ")
    }
    return picked
  }

  // ---- app usage -------------------------------------------------------------

  @objc public func usageSince(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(UsageArgs.self)
    #if compiler(>=6.3)
      if #available(iOS 26.4, *) {
        Task {
          let status = await self.screenTimeStatus()
          guard status == .approvedWithDataAccess else {
            invoke.reject(Self.usageNotAllowed)
            return
          }
          do {
            let read = try await self.readUsage(sinceMs: args.sinceMs)
            invoke.resolve(read)
          } catch let error as DeviceActivityData.Error {
            switch error {
            case .unavailable:
              invoke.reject(
                "Screen Time shares app usage with apps only in some regions, and not here",
                code: "unsupported")
            case .unauthorized:
              invoke.reject(Self.usageNotAllowed)
            case .missingData:
              // Nothing recorded for those hours: nothing to send, and the
              // cursor on to the hour still going, as after any read.
              invoke.resolve(UsageReadOut(runs: [], nowMs: Self.millis(Self.hourStart(Date()))))
            @unknown default:
              invoke.reject("App usage could not be read: \(error.localizedDescription)")
            }
          } catch {
            invoke.reject("App usage could not be read: \(error.localizedDescription)")
          }
        }
        return
      }
    #endif
    invoke.reject(Self.usageUnavailable, code: "unsupported")
  }

  // ---- the guard ---------------------------------------------------------------

  /// Hand the guard Screen time's limits, or turn it off. Called on every
  /// sync with the same limits most of the time, so only what changed is
  /// handed to DeviceActivity again (see `GuardPlanner.replan`).
  @objc public func setGuard(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(GuardArgs.self)
    Task { @MainActor in
      let screenTime = await self.screenTimeStatus()
      let authorised = Self.isAuthorised(screenTime)
      let embedded = Self.monitorEmbedded
      await self.onGuardQueue {
        _ = GuardPlanner.replan(
          .limits(enabled: args.enabled, limits: args.limits),
          authorised: authorised, embedded: embedded)
      }
      let status = await self.currentStatus()
      invoke.resolve(status)
    }
  }

  /// Let the person choose, with Apple's picker, what limit `limitId`
  /// covers on this iPhone. Answers the status once the picker is closed,
  /// saved or not.
  @objc public func pickApps(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(PickArgs.self)
    Task { @MainActor in
      let before = await self.screenTimeStatus()
      if !Self.isAuthorised(before) {
        let note = await self.requestScreenTime()
        let after = await self.screenTimeStatus()
        guard Self.isAuthorised(after) else {
          let status = await self.currentStatus(
            extra: note ?? "Screen Time access is needed before apps can be chosen.")
          invoke.resolve(status)
          return
        }
      }
      self.presentPicker(limitId: args.limitId, name: args.name, invoke: invoke)
    }
  }

  /// Run `work` on the guard's queue and wait for it.
  func onGuardQueue(_ work: @escaping () -> Void) async {
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      guardQueue.async {
        work()
        continuation.resume()
      }
    }
  }

  // ---- health --------------------------------------------------------------------

  @objc public func healthRead(_ invoke: Invoke) throws {
    guard HKHealthStore.isHealthDataAvailable() else {
      invoke.reject("Health data is not available on this device", code: "unsupported")
      return
    }
    Task {
      do {
        let read = try await self.readHealth()
        invoke.resolve(read)
      } catch {
        invoke.reject(error.localizedDescription)
      }
    }
  }

  @objc public func healthCommit(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(CommitArgs.self)
    do {
      try HealthCursor.commit(args.cursor)
      invoke.resolve(Self.emptyAnswer)
    } catch {
      invoke.reject(error.localizedDescription)
    }
  }

  /// Start reading over, and forget that Health was asked: the status
  /// learns that again from HealthKit (`healthAccess`), and a phone that has
  /// new kinds of data to choose from by then is asked about them when
  /// Health is next turned on.
  @objc public func healthReset(_ invoke: Invoke) throws {
    HealthCursor.reset()
    HealthAsked.forget()
    invoke.resolve(Self.emptyAnswer)
  }

  // ---- the icon's badge -----------------------------------------------------------

  /// The number on the app's icon on the Home Screen, 0 for none: what the
  /// desktop puts on its Dock or launcher, counted the same way
  /// (`jatayu-app/src/badge.rs`). iOS shows it only for an app allowed to
  /// badge, which is notification permission's; the person is asked the
  /// first time there is a number to show -- they chose to count something,
  /// in Settings -- and never asked again once they have answered. Asked
  /// for alerts and sounds too, as the notification plugin asks: iOS asks
  /// once, so a badge-only answer would leave the app's notifications
  /// silenced with nothing left to ask. A number it may not show is refused,
  /// so the shell tries again later -- the person may allow it in Settings.
  @objc public func setBadge(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(BadgeArgs.self)
    let count = max(0, args.count)
    Task {
      let center = UNUserNotificationCenter.current()
      var allowed = await Self.mayBadge(center)
      if !allowed && count > 0,
        await center.notificationSettings().authorizationStatus == .notDetermined
      {
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
        allowed = await Self.mayBadge(center)
      }
      guard allowed || count == 0 else {
        invoke.reject("Jatayu may not put a number on its icon", code: "unsupported")
        return
      }
      do {
        try await center.setBadgeCount(count)
        invoke.resolve(Self.emptyAnswer)
      } catch {
        invoke.reject("The icon's number could not be set: \(error.localizedDescription)")
      }
    }
  }

  /// The app may put a number on its icon.
  static func mayBadge(_ center: UNUserNotificationCenter) async -> Bool {
    let settings = await center.notificationSettings()
    switch settings.authorizationStatus {
    case .authorized, .provisional, .ephemeral:
      return settings.badgeSetting == .enabled
    default:
      return false
    }
  }

  /// `{}`, for the commands that answer nothing but that they were done.
  static var emptyAnswer: JsonObject { [:] }

  // ---- shared --------------------------------------------------------------------

  /// Milliseconds since the epoch, as Rust counts them.
  static func millis(_ date: Date) -> Int64 {
    Int64((date.timeIntervalSince1970 * 1000).rounded())
  }
}

@_cdecl("init_plugin_jatayu_phone")
func initPlugin() -> Plugin {
  return PhonePlugin()
}
