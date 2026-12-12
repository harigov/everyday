// The app lock's native half on an iPhone (docs/plans/app-lock.md): asking
// who is holding the phone, knowing how long the app was away, and keeping
// the app switcher's picture blank.
//
// It decides nothing. Whether the app is locked is the shell's call
// (`jatayu-app/src/applock`); this answers four questions for it:
// `lockStatus` (can this phone ask, and how), `lockAsk` (ask now),
// `lockWatch` (start or stop noting time away and covering the picture) and
// `lockAway` (how long was it away).
//
// Tauri calls a command on its serial "ipc" queue; everything that touches
// UIKit hops to the main actor from there, as the other commands do.

import Foundation
import LocalAuthentication
import Tauri
import UIKit

// ---- arguments and answers ---------------------------------------------------

struct LockAskArgs: Decodable {
  /// Shown by the system in its prompt ("Unlock Jatayu").
  let reason: String?
}

struct LockWatchArgs: Decodable {
  let on: Bool
}

/// `{ method, reason }`. Both keys are always written, `null` included: the
/// shell reads a missing method as a phone that cannot ask at all, which is
/// what null says too, but the contract names the key.
struct LockStatusOut: Encodable {
  var method: String?
  var reason: String?

  enum CodingKeys: String, CodingKey {
    case method, reason
  }

  func encode(to encoder: Encoder) throws {
    var c = encoder.container(keyedBy: CodingKeys.self)
    try c.encode(method, forKey: .method)
    try c.encode(reason, forKey: .reason)
  }
}

/// `{ outcome, why }`: "yes", "cancelled" or "no", and a sentence or null.
struct LockAskOut: Encodable {
  var outcome: String
  var why: String?

  enum CodingKeys: String, CodingKey {
    case outcome, why
  }

  func encode(to encoder: Encoder) throws {
    var c = encoder.container(keyedBy: CodingKeys.self)
    try c.encode(outcome, forKey: .outcome)
    try c.encode(why, forKey: .why)
  }
}

struct LockAwayOut: Encodable {
  var ms: Int64
}

// ---- the arithmetic of time away ---------------------------------------------

/// How long the app has been off the screen, kept as plain numbers so that
/// it can be reasoned about without a phone. Times are milliseconds on one
/// clock the caller chooses; only differences matter.
struct Away {
  /// When it left the front, while it is away.
  private var since: Int64?
  /// Time away that has come back and not been asked for yet.
  private var kept: Int64 = 0

  /// The app left the front. A second leaving while already away (two
  /// scenes, say) does not move the start.
  mutating func left(_ now: Int64) {
    if since == nil { since = now }
  }

  /// The app came back: what it was away joins what is kept.
  mutating func back(_ now: Int64) {
    if let start = since {
      kept += max(0, now - start)
      since = nil
    }
  }

  /// Everything away since last asked, then forgotten. Still away, it counts
  /// up to `now` and goes on from there, so that coming back later adds only
  /// what has not been told.
  mutating func take(_ now: Int64) -> Int64 {
    var total = kept
    if let start = since {
      total += max(0, now - start)
      since = now
    }
    kept = 0
    return total
  }
}

// ---- the lock ----------------------------------------------------------------

/// What the person is asked, once. Answered exactly once, whichever of the
/// prompt, a newer ask or the app being put away gets there first.
@MainActor
final class LockAsk {
  let reason: String
  let invoke: Invoke
  /// The system's prompt, once shown; ended by `invalidate()`.
  var context: LAContext?
  /// Waiting for the app to be in front, before the prompt is shown.
  var waiter: NSObjectProtocol?
  private var answered = false

  init(reason: String, invoke: Invoke) {
    self.reason = reason
    self.invoke = invoke
  }

  func answer(_ outcome: String, _ why: String? = nil) {
    guard !answered else { return }
    answered = true
    stopWaiting()
    invoke.resolve(LockAskOut(outcome: outcome, why: why))
  }

  /// Ends the ask: a prompt that is up goes away, and the answer is
  /// "cancelled" unless it already had one.
  func cancel() {
    context?.invalidate()
    answer("cancelled")
  }

  func stopWaiting() {
    if let waiter {
      NotificationCenter.default.removeObserver(waiter)
    }
    waiter = nil
  }
}

@MainActor
final class AppLock: NSObject {
  /// The ask in hand, waiting or showing.
  private var current: LockAsk?

  private var watching = false
  private var away = Away()
  /// The plain views over the windows while the app is away.
  private var covers: [UIView] = []
  /// Bumped each time the app is covered, so that a cover scheduled to come
  /// off does not take off a newer one.
  private var coverEpoch = 0

  /// `nonisolated` so that `PhonePlugin`, which is not on the main actor,
  /// can hold one in a stored property.
  nonisolated override init() {
    super.init()
  }

  // ---- status -----------------------------------------------------------------

  /// Whether the phone can ask who is holding it, and with what. Passcode or
  /// better is the bar: the system's prompt falls back to the passcode, so
  /// that is what the lock can always rely on.
  func status() -> LockStatusOut {
    var error: NSError?
    let owner = LAContext()
    guard owner.canEvaluatePolicy(.deviceOwnerAuthentication, error: &error) else {
      return LockStatusOut(method: nil, reason: Self.sentence(for: error))
    }
    let bio = LAContext()
    var ignored: NSError?
    guard bio.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &ignored) else {
      return LockStatusOut(method: "passcode", reason: nil)
    }
    switch bio.biometryType {
    case .faceID:
      return LockStatusOut(method: "faceId", reason: nil)
    case .touchID:
      return LockStatusOut(method: "touchId", reason: nil)
    default:
      if #available(iOS 17.0, *), bio.biometryType == .opticID {
        return LockStatusOut(method: "opticId", reason: nil)
      }
      return LockStatusOut(method: "passcode", reason: nil)
    }
  }

  private static var device: String {
    UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
  }

  /// A sentence for a person about why the phone cannot ask.
  private static func sentence(for error: Error?) -> String {
    if let la = error as? LAError, la.code == .passcodeNotSet {
      return "Set a passcode on this \(device) first"
    }
    if let error {
      return error.localizedDescription
    }
    return "This \(device) cannot ask who is holding it"
  }

  // ---- asking -----------------------------------------------------------------

  /// Asks the person. A prompt already up is ended (its ask answers
  /// "cancelled"). Asked while the app is still coming forward, it waits: a
  /// prompt shown before the app is active is refused by the system.
  func ask(reason: String?, invoke: Invoke) {
    current?.cancel()
    let said = (reason?.trimmingCharacters(in: .whitespacesAndNewlines)).flatMap {
      $0.isEmpty ? nil : $0
    }
    let ask = LockAsk(reason: said ?? "Open Jatayu", invoke: invoke)
    current = ask
    if UIApplication.shared.applicationState == .active {
      show(ask)
    } else {
      ask.waiter = NotificationCenter.default.addObserver(
        forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main
      ) { [weak self, weak ask] _ in
        Task { @MainActor [weak self, weak ask] in
          guard let self, let ask, self.current === ask else { return }
          ask.stopWaiting()
          self.show(ask)
        }
      }
    }
  }

  private func show(_ ask: LockAsk) {
    let context = LAContext()
    ask.context = context
    Task { @MainActor in
      do {
        // A false with no error is not documented to happen, and is not a
        // yes if it does.
        let owner = try await context.evaluatePolicy(
          .deviceOwnerAuthentication, localizedReason: ask.reason)
        ask.answer(owner ? "yes" : "no")
      } catch {
        // An ask that was ended has answered already; this is its late echo.
        if let la = error as? LAError {
          switch la.code {
          case .userCancel, .appCancel, .systemCancel, .invalidContext, .notInteractive:
            ask.answer("cancelled")
          case .passcodeNotSet:
            ask.answer("no", Self.sentence(for: la))
          default:
            ask.answer("no", la.localizedDescription)
          }
        } else {
          ask.answer("no", error.localizedDescription)
        }
      }
      if self.current === ask { self.current = nil }
    }
  }

  // ---- watching ---------------------------------------------------------------

  func watch(on: Bool) {
    guard on != watching else { return }
    watching = on
    let center = NotificationCenter.default
    if on {
      center.addObserver(
        self, selector: #selector(sceneDidEnterBackground),
        name: UIScene.didEnterBackgroundNotification, object: nil)
      center.addObserver(
        self, selector: #selector(sceneWillEnterForeground),
        name: UIScene.willEnterForegroundNotification, object: nil)
      center.addObserver(
        self, selector: #selector(sceneDidActivate),
        name: UIScene.didActivateNotification, object: nil)
    } else {
      center.removeObserver(self, name: UIScene.didEnterBackgroundNotification, object: nil)
      center.removeObserver(self, name: UIScene.willEnterForegroundNotification, object: nil)
      center.removeObserver(self, name: UIScene.didActivateNotification, object: nil)
      away = Away()
      coverEpoch += 1
      removeCovers(animated: false)
    }
  }

  /// Milliseconds away since last asked, then forgotten.
  func takeAway() -> Int64 {
    away.take(Self.nowMs())
  }

  /// Milliseconds on `CLOCK_MONOTONIC`, which on Apple systems goes on
  /// while the phone sleeps. `ProcessInfo.systemUptime` stops during sleep
  /// and would call a night in the pocket a few seconds.
  private static func nowMs() -> Int64 {
    var ts = timespec()
    clock_gettime(CLOCK_MONOTONIC, &ts)
    return Int64(ts.tv_sec) * 1000 + Int64(ts.tv_nsec) / 1_000_000
  }

  // Posted on the main thread, synchronously, which the cover needs: the
  // app switcher's picture is taken straight after the scene enters the
  // background.

  @objc private func sceneDidEnterBackground(_ note: Notification) {
    away.left(Self.nowMs())
    coverEpoch += 1
    addCovers()
  }

  @objc private func sceneWillEnterForeground(_ note: Notification) {
    away.back(Self.nowMs())
  }

  /// The scene is in front and the page has covered itself by now; the plain
  /// cover can go, after a moment's grace and a short fade.
  @objc private func sceneDidActivate(_ note: Notification) {
    guard !covers.isEmpty else { return }
    let epoch = coverEpoch
    Task { @MainActor [weak self] in
      try? await Task.sleep(nanoseconds: 200_000_000)
      guard let self, self.coverEpoch == epoch else { return }
      self.removeCovers(animated: true)
    }
  }

  // ---- the cover --------------------------------------------------------------

  private func addCovers() {
    for case let scene as UIWindowScene in UIApplication.shared.connectedScenes {
      for window in scene.windows where !covers.contains(where: { $0.superview === window }) {
        let cover = Self.makeCover(frame: window.bounds)
        window.addSubview(cover)
        covers.append(cover)
      }
    }
  }

  private func removeCovers(animated: Bool) {
    let old = covers
    covers = []
    if animated {
      UIView.animate(
        withDuration: 0.15,
        animations: { old.forEach { $0.alpha = 0 } },
        completion: { _ in old.forEach { $0.removeFromSuperview() } })
    } else {
      old.forEach { $0.removeFromSuperview() }
    }
  }

  /// Nothing but the system's background and a lock: no text, so that
  /// nothing is read aloud over it and nothing leaks into the picture.
  private static func makeCover(frame: CGRect) -> UIView {
    let cover = UIView(frame: frame)
    cover.backgroundColor = .systemBackground
    cover.autoresizingMask = [.flexibleWidth, .flexibleHeight]
    cover.isAccessibilityElement = false
    let config = UIImage.SymbolConfiguration(pointSize: 44, weight: .regular)
    let lock = UIImageView(image: UIImage(systemName: "lock.fill", withConfiguration: config))
    lock.tintColor = .secondaryLabel
    lock.sizeToFit()
    lock.center = CGPoint(x: frame.midX, y: frame.midY)
    lock.autoresizingMask = [
      .flexibleLeftMargin, .flexibleRightMargin, .flexibleTopMargin, .flexibleBottomMargin,
    ]
    lock.isAccessibilityElement = false
    cover.addSubview(lock)
    return cover
  }
}

// ---- the commands ------------------------------------------------------------

extension PhonePlugin {
  @objc public func lockStatus(_ invoke: Invoke) throws {
    Task { @MainActor in
      invoke.resolve(self.appLock.status())
    }
  }

  /// Shows the system's prompt and answers `{ outcome, why }` once, whatever
  /// ends it. The ask is held by the lock, not by this call, which returns
  /// at once so that the "ipc" queue is not.
  @objc public func lockAsk(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(LockAskArgs.self)
    Task { @MainActor in
      self.appLock.ask(reason: args.reason, invoke: invoke)
    }
  }

  @objc public func lockWatch(_ invoke: Invoke) throws {
    let args = try invoke.parseArgs(LockWatchArgs.self)
    Task { @MainActor in
      self.appLock.watch(on: args.on)
      invoke.resolve(Self.emptyAnswer)
    }
  }

  @objc public func lockAway(_ invoke: Invoke) throws {
    Task { @MainActor in
      invoke.resolve(LockAwayOut(ms: self.appLock.takeAway()))
    }
  }
}
