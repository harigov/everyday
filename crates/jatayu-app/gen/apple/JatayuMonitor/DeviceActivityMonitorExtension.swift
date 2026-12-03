// The focus guard's enforcer on an iPhone: Screen Time runs this extension
// when one of the guard's activities starts or ends an interval, or reaches
// its threshold -- with the app closed, too.
//
// The app (the jatayu-phone plugin's GuardPlanner) plans one activity per
// limit, `limit.<id>`: the limit's window, or the whole day, every day, with
// a threshold event `budget` at the limit's daily minutes. Here:
//
// - an interval starts: yesterday's spent budget no longer holds, so the
//   limit's shield is lifted; a limit that blocks outright (0 minutes) is
//   shielded at once, if today is one of its days;
// - the threshold is reached: the day's budget is used up, so the limit's
//   choices are shielded, if today is one of its days;
// - an interval ends: the shield is lifted -- unless the limit has no
//   window. Its interval is the whole day, ending at 23:59:59, and the next
//   day's starts straight after and sorts the shield out itself; lifting it
//   here would open a limit that blocks outright, or whose budget is spent,
//   until then. The app lifts the shield on its own whenever it stops or
//   replaces a limit's activity, so none is left up by this.
//
// What a limit is, and what was chosen for it, come from the plan the app
// wrote to the App Group (GuardShared.swift, compiled in from
// crates/jatayu-phone/ios/Sources). Each callback reads it afresh and does
// one small thing: the system ends the extension as soon as a callback
// returns, and kills it past 6 MB of memory.

import DeviceActivity
import FamilyControls
import Foundation
import ManagedSettings

final class DeviceActivityMonitorExtension: DeviceActivityMonitor {
  override func intervalDidStart(for activity: DeviceActivityName) {
    super.intervalDidStart(for: activity)
    guard let id = PhoneGuard.limitId(of: activity) else { return }
    PhoneGuard.unshield(id)
    guard let plan = PhoneGuard.loadPlan(), plan.enabled,
      let limit = plan.limit(id), limit.enabled,
      limit.dailyMinutes == 0,
      PhoneGuard.dayApplies(limit, at: Date()),
      let selection = plan.selection(for: id)
    else { return }
    PhoneGuard.shield(id, with: selection)
  }

  override func intervalDidEnd(for activity: DeviceActivityName) {
    super.intervalDidEnd(for: activity)
    guard let id = PhoneGuard.limitId(of: activity) else { return }
    if let plan = PhoneGuard.loadPlan(), plan.enabled,
      let limit = plan.limit(id), limit.enabled,
      PhoneGuard.window(of: limit) == nil
    {
      return
    }
    PhoneGuard.unshield(id)
  }

  override func eventDidReachThreshold(
    _ event: DeviceActivityEvent.Name, activity: DeviceActivityName
  ) {
    super.eventDidReachThreshold(event, activity: activity)
    guard event == PhoneGuard.budgetEvent,
      let id = PhoneGuard.limitId(of: activity),
      let plan = PhoneGuard.loadPlan(), plan.enabled,
      let limit = plan.limit(id), limit.enabled,
      let minutes = limit.dailyMinutes, minutes > 0,
      PhoneGuard.dayApplies(limit, at: Date()),
      let selection = plan.selection(for: id)
    else { return }
    PhoneGuard.shield(id, with: selection)
  }
}
