// What the shield's button does on an iPhone: "Close" closes the app.
//
// The shield (JatayuShield) has one button. Nothing else on it can be
// pressed today, but the system may add ways to (iOS 26.4 added a menu under
// a second button); anything other than the button redraws the shield as it
// was. There is no "a few more minutes": sessions are not enforced on an
// iPhone, and the limit is changed in Screen time, not past its shield.

import ManagedSettings

final class ShieldActionExtension: ShieldActionDelegate {
  override func handle(
    action: ShieldAction, for application: ApplicationToken,
    completionHandler: @escaping (ShieldActionResponse) -> Void
  ) {
    completionHandler(Self.response(to: action))
  }

  override func handle(
    action: ShieldAction, for webDomain: WebDomainToken,
    completionHandler: @escaping (ShieldActionResponse) -> Void
  ) {
    completionHandler(Self.response(to: action))
  }

  override func handle(
    action: ShieldAction, for category: ActivityCategoryToken,
    completionHandler: @escaping (ShieldActionResponse) -> Void
  ) {
    completionHandler(Self.response(to: action))
  }

  private static func response(to action: ShieldAction) -> ShieldActionResponse {
    switch action {
    case .primaryButtonPressed:
      return .close
    default:
      return .`defer`
    }
  }
}
