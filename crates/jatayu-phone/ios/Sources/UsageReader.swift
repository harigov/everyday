// App usage on an iPhone: which apps were in front, from Screen Time.
//
// Until iOS 26.4 an app could not read usage at all -- Screen Time showed it
// only inside a sandboxed report extension that may not send anything
// anywhere. iOS 26.4's `DeviceActivityData.activityData(filteredBy:using:)`
// lets the app itself read it, "to export family activity data, for use in
// another app or platform", given two things: the build carries the
// `com.apple.developer.family-controls.app-and-website-usage` entitlement,
// and the person allowed Screen Time *with* access to the data
// (`.approvedWithDataAccess`). Apple allows that, for apps from the App
// Store and TestFlight, only on devices in the EU signed in to an EU Apple
// Account; development builds work anywhere.
//
// What it gives is how long, not when: per app, per hour of the day. So an
// hour's apps are laid end to end from the top of the hour, in bundle-id
// order, each run as long as the app was used and none past the hour's end
// (docs/plans/phone.md, "Usage"). End to end, not each from the top of the
// hour: on the computer one device's runs of different apps may not
// overlap, and where they do Screen time keeps one of them, so runs that
// all started at the hour would count only the longest.
//
// Only hours that are over are read. An hour still going would come back
// longer at the next read, laid out differently, and overlap what was sent
// of it -- and the vault takes again only a run that matches the last one it
// holds, so every other app's would be counted twice. A read answers the
// start of the current hour as its `nowMs`; the shell's cursor stops there,
// and the next read starts there, so each hour is sent once. Android's
// question of a run still open at the last read (`fromMs`, `openFromMs`)
// does not arise here: nothing is read before its hour is over.
//
// The symbols are iOS 26.4's, and an older Xcode does not know them: they are
// compiled only by a compiler that came with the 26.4 SDK (Swift 6.3, Xcode
// 26.4), and run only on iOS 26.4. Anything else answers "unsupported".

import DeviceActivity
import FamilyControls
import Foundation
import ManagedSettings

/// `jatayu_phone::UsageRun`.
struct UsageRunOut: Encodable {
  let app: String
  let name: String
  let startMs: Int64
  let endMs: Int64
}

/// `jatayu_phone::UsageRead`.
struct UsageReadOut: Encodable {
  let runs: [UsageRunOut]
  /// The start of the current hour: where the shell's cursor goes, and so
  /// where the next read starts.
  let nowMs: Int64
  /// The earliest start of a run still open at `nowMs`. Never one here,
  /// where no hour is read before it is over; left out of the JSON, which
  /// Rust reads as none.
  var openFromMs: Int64? = nil
}

extension PhonePlugin {
  /// How far back a read goes at most, whatever it is asked for. Screen
  /// Time keeps a few weeks; a cursor of 0 must not become fifty years of
  /// hourly segments.
  static let usageLookback: TimeInterval = 28 * 24 * 60 * 60

  /// The start of the hour `date` is in, by the phone's clock. Screen Time's
  /// hours are the phone's, and in a time zone a half or a quarter of an
  /// hour off UTC (India's, Nepal's) they do not start when UTC's do.
  static func hourStart(_ date: Date) -> Date {
    if let hour = Calendar.current.dateInterval(of: .hour, for: date) {
      return hour.start
    }
    let seconds = date.timeIntervalSince1970
    return Date(timeIntervalSince1970: (seconds / 3600).rounded(.down) * 3600)
  }
}

#if compiler(>=6.3)
  @available(iOS 26.4, *)
  extension PhonePlugin {
    /// The runs of apps in front in the hours that are over, from the hour
    /// `sinceMs` is in to the start of the current one: one per app per
    /// hour. `sinceMs` is a cursor this answered before, the start of an
    /// hour then still going, which is read now; or, with no cursor yet, a
    /// moment in some hour, which is read whole.
    func readUsage(sinceMs: Int64) async throws -> UsageReadOut {
      let now = Date()
      let until = Self.hourStart(now)
      let since = Date(timeIntervalSince1970: TimeInterval(sinceMs) / 1000)
      let from = min(Self.hourStart(max(since, now.addingTimeInterval(-Self.usageLookback))), until)
      guard from < until else {
        // No hour has ended since the last read.
        return UsageReadOut(runs: [], nowMs: Self.millis(until))
      }
      // No devices named: this iPhone alone, not the person's other devices
      // under the same Apple Account. No apps, categories or websites
      // named: all of them.
      let filter = DeviceActivityFilter(
        segment: .hourly(during: DateInterval(start: from, end: until)))

      var runs: [UsageRunOut] = []
      for try await data in DeviceActivityData.activityData(filteredBy: filter, using: .live) {
        for await segment in data.activitySegments {
          // Only the hours asked for, and of those only the ones over,
          // whatever Screen Time takes the interval's edges to mean.
          let hour = segment.dateInterval
          guard hour.start >= from, hour.end <= until else { continue }
          let found = await Self.runs(in: segment)
          runs.append(contentsOf: found)
        }
      }
      return UsageReadOut(runs: runs, nowMs: Self.millis(until))
    }

    /// One hour's runs, end to end from the top of the hour in bundle-id
    /// order, the last cut at the hour's end: the apps' times can add up to
    /// more than the hour (one playing picture-in-picture over another), and
    /// a run past it would overlap the next hour's. An app is listed under
    /// its category, and is added up across categories should one ever list
    /// it twice. Apps without a bundle id (the system's own, sometimes) are
    /// left out: Screen time files usage under the app's id.
    private static func runs(in segment: DeviceActivityData.ActivitySegment)
      async -> [UsageRunOut]
    {
      let hour = segment.dateInterval
      var seconds: [String: TimeInterval] = [:]
      var names: [String: String] = [:]
      for await category in segment.categories {
        for await activity in category.applications {
          guard let app = activity.application.bundleIdentifier, !app.isEmpty else { continue }
          let used = activity.totalActivityDuration
          guard used.isFinite, used > 0 else { continue }
          seconds[app, default: 0] += used
          if names[app, default: ""].isEmpty {
            names[app] = activity.application.localizedDisplayName ?? ""
          }
        }
      }
      var runs: [UsageRunOut] = []
      var start = hour.start
      for (app, used) in seconds.sorted(by: { $0.key < $1.key }) {
        guard start < hour.end else { break }
        let end = min(start.addingTimeInterval(used), hour.end)
        // Under a second is not a run (the shell drops those too).
        if end.timeIntervalSince(start) >= 1 {
          runs.append(
            UsageRunOut(
              app: app, name: names[app] ?? "", startMs: millis(start), endMs: millis(end)))
        }
        start = end
      }
      return runs
    }
  }
#endif
