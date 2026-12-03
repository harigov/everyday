// What a shielded app or website shows on an iPhone: "Time's up", and the
// name of the limit in Screen time that covered it.
//
// The system asks this extension how to draw the shield whenever a shielded
// app is opened (or a shielded website visited) and draws it itself; the
// extension may not reach the network or the app, only the App Group, and
// must answer quickly or the system draws its own. The shield is reached by
// the app's token -- or its category's, or the website's -- so the limit is
// found by looking for that token among what was chosen for each limit in
// the guard's plan (GuardShared.swift). When two limits cover the same app,
// the one whose store is shielding it now is named.

import FamilyControls
import ManagedSettings
import ManagedSettingsUI
import UIKit

final class ShieldConfigurationExtension: ShieldConfigurationDataSource {
  override func configuration(shielding application: Application) -> ShieldConfiguration {
    shield(naming: limitName(application: application.token, category: nil, webDomain: nil))
  }

  override func configuration(shielding application: Application, in category: ActivityCategory)
    -> ShieldConfiguration
  {
    shield(
      naming: limitName(application: application.token, category: category.token, webDomain: nil))
  }

  override func configuration(shielding webDomain: WebDomain) -> ShieldConfiguration {
    shield(naming: limitName(application: nil, category: nil, webDomain: webDomain.token))
  }

  override func configuration(shielding webDomain: WebDomain, in category: ActivityCategory)
    -> ShieldConfiguration
  {
    shield(naming: limitName(application: nil, category: category.token, webDomain: webDomain.token))
  }

  /// The shield, in the system's own adaptive colours so it reads in light
  /// and dark alike. Its one button closes the app (JatayuShieldAction).
  private func shield(naming name: String?) -> ShieldConfiguration {
    let subtitle: String
    if let name, !name.isEmpty {
      subtitle = name
    } else {
      subtitle = "A limit you set in Jatayu"
    }
    return ShieldConfiguration(
      backgroundBlurStyle: .systemThickMaterial,
      backgroundColor: nil,
      icon: nil,
      title: ShieldConfiguration.Label(text: "Time's up", color: .label),
      subtitle: ShieldConfiguration.Label(text: subtitle, color: .secondaryLabel),
      primaryButtonLabel: ShieldConfiguration.Label(text: "Close", color: .white),
      primaryButtonBackgroundColor: .systemBlue,
      secondaryButtonLabel: nil)
  }

  /// The name of the limit that covers the app, category or website, or nil
  /// when no limit in the plan does (the plan changed since the shield went
  /// up, or it is not the guard's).
  private func limitName(
    application: ApplicationToken?, category: ActivityCategoryToken?, webDomain: WebDomainToken?
  ) -> String? {
    guard let plan = PhoneGuard.loadPlan(), plan.enabled else { return nil }
    var covering: [GuardLimit] = []
    for limit in plan.limits where limit.enabled {
      guard let selection = plan.selection(for: limit.id) else { continue }
      let covers =
        (application.map { selection.applicationTokens.contains($0) } ?? false)
        || (category.map { selection.categoryTokens.contains($0) } ?? false)
        || (webDomain.map { selection.webDomainTokens.contains($0) } ?? false)
      if covers { covering.append(limit) }
    }
    if covering.count > 1,
      let shielding = covering.first(where: {
        isShielding($0.id, application: application, category: category, webDomain: webDomain)
      })
    {
      return shielding.name
    }
    return covering.first?.name
  }

  /// Is limit `id`'s store shielding this app, category or website now?
  private func isShielding(
    _ id: String, application: ApplicationToken?, category: ActivityCategoryToken?,
    webDomain: WebDomainToken?
  ) -> Bool {
    let shield = ManagedSettingsStore(named: PhoneGuard.storeName(for: id)).shield
    if let application, shield.applications?.contains(application) == true { return true }
    if let webDomain, shield.webDomains?.contains(webDomain) == true { return true }
    if let category {
      if case .specific(let tokens, _)? = shield.applicationCategories, tokens.contains(category) {
        return true
      }
      if case .specific(let tokens, _)? = shield.webDomainCategories, tokens.contains(category) {
        return true
      }
    }
    return false
  }
}
