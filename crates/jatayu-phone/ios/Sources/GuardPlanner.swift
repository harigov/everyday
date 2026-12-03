// The focus guard on an iPhone, the app's side: turning Screen time's limits
// into DeviceActivity schedules, and Apple's picker for what a limit covers
// here.
//
// A limit is kept on this iPhone when it is enabled, has a daily budget
// (`dailyMinutes`, 0 blocking outright -- a limit of sessions alone is not
// kept: sessions are not enforced on an iPhone) and has apps, categories or
// websites chosen here. Each such limit is one DeviceActivity activity,
// `limit.<id>`: its window, or the whole day, repeating daily, with a
// threshold event `budget` at `dailyMinutes` of use of what was chosen. The
// monitor extension does the rest (crates/jatayu-app/gen/apple/JatayuMonitor).
//
// The shell hands the limits over on every sync, ten minutes apart, nearly
// always unchanged. Telling DeviceActivity again restarts a limit's count:
// before iOS 17.4 a threshold event counts only use after monitoring
// started, so re-planning every sync would never let a budget run out. So a
// limit already monitored, whose schedule and choices are what they were, is
// left alone; only what changed is handed over again, and from iOS 17.4 its
// event counts the use earlier in the interval too.
//
// Picking: apps on an iPhone are chosen with Apple's `FamilyActivityPicker`
// and come back as opaque tokens only this iPhone can use. They never leave
// it: the computer hears only "3 apps, 1 category" through the status.

import DeviceActivity
import FamilyControls
import Foundation
import ManagedSettings
import SwiftUI
import Tauri
import UIKit

/// What changed, for `GuardPlanner.replan`.
enum GuardChange {
  /// The limits from the computer, and whether the guard is on. Turning it
  /// off keeps the last limits, so that it comes back with them.
  case limits(enabled: Bool, limits: [GuardLimit])
  /// What was chosen on this iPhone for one limit; nil when nothing is now.
  case selection(id: String, data: Data?)
}

enum GuardPlanner {
  /// Apply `change` to the plan in the App Group, and bring DeviceActivity
  /// and the shields into line with it. Run on the plugin's guard queue,
  /// one change at a time. Answers what went wrong, which is also kept in
  /// the plan for the status to report.
  ///
  /// `authorised`: Screen Time's authorisation, read on the main actor by
  /// the caller. `embedded`: the monitor extension is in the build. Without
  /// either, nothing is monitored and nothing stays shielded.
  @discardableResult
  static func replan(_ change: GuardChange, authorised: Bool, embedded: Bool) -> [String] {
    let old = PhoneGuard.loadPlan() ?? GuardPlan()
    var plan = old
    switch change {
    case .limits(let enabled, let limits):
      plan.enabled = enabled
      if enabled {
        plan.limits = limits
        // A limit deleted on the computer never comes back under its id:
        // what was chosen for it goes with it.
        let ids = Set(limits.map(\.id))
        plan.selections = plan.selections.filter { ids.contains($0.key) }
      }
    case .selection(let id, let data):
      plan.selections[id] = data
    }

    let center = DeviceActivityCenter()
    let monitored = Set(center.activities.compactMap(PhoneGuard.limitId(of:)))
    // Every limit whose store could hold a shield: only what was chosen can
    // be shielded, and whatever is monitored may have shielded.
    let touched = Set(old.selections.keys).union(plan.selections.keys).union(monitored)

    guard plan.enabled, authorised, embedded else {
      center.stopMonitoring()
      for id in touched { PhoneGuard.unshield(id) }
      plan.problems = []
      return save(plan, problems: [])
    }

    // What is to be kept here, in the computer's order, up to the system's
    // twenty.
    var problems: [String] = []
    var wanted: [(limit: GuardLimit, data: Data, selection: FamilyActivitySelection)] = []
    for limit in plan.limits where limit.enabled && limit.dailyMinutes != nil {
      guard let data = plan.selections[limit.id], let selection = plan.selection(for: limit.id)
      else { continue }
      wanted.append((limit: limit, data: data, selection: selection))
    }
    if wanted.count > PhoneGuard.maxActivities {
      let left = wanted.count - PhoneGuard.maxActivities
      let which = left == 1 ? "one is" : "\(left) are"
      problems.append(
        "An iPhone keeps at most \(PhoneGuard.maxActivities) limits at once, so \(which) not kept here.")
      wanted = Array(wanted.prefix(PhoneGuard.maxActivities))
    }
    let wantedIds = Set(wanted.map { $0.limit.id })

    // Stop what is no longer wanted, and lift its shield.
    let stale = center.activities.filter { activity in
      guard let id = PhoneGuard.limitId(of: activity) else { return true }
      return !wantedIds.contains(id)
    }
    if !stale.isEmpty { center.stopMonitoring(stale) }
    for id in touched where !wantedIds.contains(id) { PhoneGuard.unshield(id) }

    // Written before anything is monitored: an interval already under way
    // starts at once, and the extension reads the plan when it does.
    plan.problems = problems
    if let failed = write(plan) {
      return [failed]
    }

    for entry in wanted {
      let id = entry.limit.id
      let unchanged =
        old.enabled && monitored.contains(id)
        && old.limit(id)?.sameSchedule(as: entry.limit) == true
        && old.selections[id] == entry.data
      if unchanged { continue }
      // Whatever the old plan shielded is the old plan's: the new one
      // shields again from the interval's start or the threshold.
      PhoneGuard.unshield(id)
      do {
        try center.startMonitoring(
          PhoneGuard.activityName(for: id),
          during: schedule(for: entry.limit),
          events: events(for: entry.limit, entry.selection))
      } catch {
        let label = entry.limit.name.isEmpty ? "A limit" : entry.limit.name
        problems.append("\(label) could not be kept on this iPhone: \(error.localizedDescription)")
      }
    }
    return save(plan, problems: problems)
  }

  /// The limit's window, or the whole day, every day. A window that ends
  /// before it starts runs over midnight, which DeviceActivity takes as it
  /// is. Which days the limit applies on is not part of the schedule (that
  /// would be one activity a weekday, against a cap of twenty): the monitor
  /// extension checks the day when the interval starts or the threshold is
  /// reached.
  ///
  /// The whole day ends at 23:59:59, the last moment before the next day's
  /// interval starts: an end of 23:59 would leave the last minute of every
  /// day outside the interval, uncounted. The monitor extension keeps the
  /// shield of a limit with no window when the interval ends, too, so the
  /// second between the two intervals does not open it either.
  static func schedule(for limit: GuardLimit) -> DeviceActivitySchedule {
    if let window = PhoneGuard.window(of: limit) {
      return DeviceActivitySchedule(
        intervalStart: DateComponents(hour: window.start / 60, minute: window.start % 60),
        intervalEnd: DateComponents(hour: window.end / 60, minute: window.end % 60),
        repeats: true)
    }
    return DeviceActivitySchedule(
      intervalStart: DateComponents(hour: 0, minute: 0),
      intervalEnd: DateComponents(hour: 23, minute: 59, second: 59),
      repeats: true)
  }

  /// The threshold event for a daily budget: `dailyMinutes` of use of what
  /// was chosen, within the interval. None for a limit that blocks outright
  /// (the extension shields it when the interval starts).
  static func events(for limit: GuardLimit, _ selection: FamilyActivitySelection)
    -> [DeviceActivityEvent.Name: DeviceActivityEvent]
  {
    guard let minutes = limit.dailyMinutes, minutes > 0 else { return [:] }
    let threshold = DateComponents(hour: minutes / 60, minute: minutes % 60)
    let event: DeviceActivityEvent
    if #available(iOS 17.4, *) {
      // The day's use so far counts: a limit handed over in the afternoon,
      // or changed, is not given a fresh budget.
      event = DeviceActivityEvent(
        applications: selection.applicationTokens,
        categories: selection.categoryTokens,
        webDomains: selection.webDomainTokens,
        threshold: threshold,
        includesPastActivity: true)
    } else {
      event = DeviceActivityEvent(
        applications: selection.applicationTokens,
        categories: selection.categoryTokens,
        webDomains: selection.webDomainTokens,
        threshold: threshold)
    }
    return [PhoneGuard.budgetEvent: event]
  }

  /// Write the plan; a sentence when it could not be.
  private static func write(_ plan: GuardPlan) -> String? {
    do {
      try PhoneGuard.savePlan(plan)
      return nil
    } catch {
      return "The focus guard's limits could not be saved: \(error.localizedDescription)"
    }
  }

  /// Keep `problems` in the plan and answer them, with the failure to save
  /// added if there was one.
  private static func save(_ plan: GuardPlan, problems: [String]) -> [String] {
    var plan = plan
    plan.problems = problems
    if let failed = write(plan) {
      return problems + [failed]
    }
    return problems
  }
}

// ---- the picker ----------------------------------------------------------------

extension PhonePlugin {
  /// Show Apple's picker for one limit over the app, and answer `invoke`
  /// with the status once it is closed. Screen Time must already be
  /// authorised (`pickApps` asks first).
  @MainActor
  func presentPicker(limitId: String, name: String, invoke: Invoke) {
    var top = manager.viewController
    while let shown = top?.presentedViewController, !shown.isBeingDismissed {
      top = shown
    }
    guard let presenter = top else {
      invoke.reject("There is no screen to show the app picker on")
      return
    }

    let current = PhoneGuard.loadPlan()?.selection(for: limitId) ?? FamilyActivitySelection()
    weak var shownSheet: UIViewController?
    var finished = false
    let sheet = GuardPickerSheet(limitName: name, selection: current) { chosen in
      // Save and Cancel can both be tapped before the sheet has gone.
      guard !finished else { return }
      finished = true
      shownSheet?.dismiss(animated: true)
      Task { @MainActor in
        var note: String?
        if let chosen {
          note = await self.keepSelection(chosen, for: limitId)
        }
        let status = await self.currentStatus(extra: note)
        invoke.resolve(status)
      }
    }
    let controller = UIHostingController(rootView: sheet)
    // Closed only by its buttons: a swipe down would leave the call to
    // pickApps unanswered.
    controller.isModalInPresentation = true
    shownSheet = controller
    presenter.present(controller, animated: true)
  }

  /// Keep what was chosen for limit `limitId` -- nothing chosen forgets
  /// what was -- and plan the guard again with it. A sentence when it could
  /// not be kept.
  @MainActor
  func keepSelection(_ selection: FamilyActivitySelection, for limitId: String) async -> String? {
    let data: Data?
    if PhoneGuard.isEmpty(selection) {
      data = nil
    } else {
      do {
        data = try JSONEncoder().encode(selection)
      } catch {
        return "What was chosen could not be kept: \(error.localizedDescription)."
      }
    }
    let screenTime = await screenTimeStatus()
    let authorised = Self.isAuthorised(screenTime)
    let embedded = Self.monitorEmbedded
    await onGuardQueue {
      _ = GuardPlanner.replan(
        .selection(id: limitId, data: data), authorised: authorised, embedded: embedded)
    }
    return nil
  }
}

/// Apple's picker for one limit, with Cancel and Save. What it shows (the
/// apps' names and icons) is drawn by the system; the app gets back only
/// tokens.
struct GuardPickerSheet: View {
  let limitName: String
  let finish: (FamilyActivitySelection?) -> Void
  @State private var selection: FamilyActivitySelection

  init(
    limitName: String, selection: FamilyActivitySelection,
    finish: @escaping (FamilyActivitySelection?) -> Void
  ) {
    self.limitName = limitName
    self.finish = finish
    self._selection = State(initialValue: selection)
  }

  var body: some View {
    NavigationStack {
      FamilyActivityPicker(
        headerText: limitName.isEmpty ? nil : limitName,
        footerText: "Kept on this iPhone. Your computer never learns which apps these are.",
        selection: $selection
      )
      .navigationTitle("Choose on this iPhone")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { finish(nil) }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Save") { finish(selection) }
        }
      }
    }
  }
}
