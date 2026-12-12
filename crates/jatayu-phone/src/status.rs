//! What the phone can do and has been allowed to.

use serde::{Deserialize, Serialize};
use tauri::Runtime;

use crate::{NO_ARGS, Phone, Result};

/// Which phone this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    Android,
    Ios,
}

/// What the phone can do and has been allowed to, as the native side sees
/// it now. Asked for before every sync and whenever the settings page is
/// drawn: a person may take a permission away in the system's settings at
/// any time, and nothing tells the app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeStatus {
    pub platform: Option<Platform>,
    /// App usage can be read on this phone at all (Android: always; iOS:
    /// 26.4 or later with the data-access entitlement in the build).
    pub usage_available: bool,
    /// ...and the person allowed it (Android: usage access; iOS: Screen Time
    /// authorised with data access).
    pub usage_permitted: bool,
    /// The focus guard can run here (Android: always; iOS: 16 or later and
    /// the monitor extension is in the build).
    pub guard_available: bool,
    /// What the guard still needs before it can enforce anything, as
    /// [`Permission`] names (`usageAccess`, `overlay`, `notifications`,
    /// `familyControls`). Empty when it has everything. Android may also
    /// list `battery` last: a suggestion (leave the app out of battery
    /// optimisation, so Android lets the guard come back after it is
    /// stopped), never something the guard waits for.
    #[serde(default)]
    pub guard_missing: Vec<Permission>,
    /// The guard is on and enforcing (Android: its service is running; iOS:
    /// at least one limit is being monitored).
    pub guard_running: bool,
    /// How many of the limits it was handed it is enforcing on this phone
    /// (Android: limits with an app; iOS: limits with apps chosen here).
    pub guard_limits: u32,
    /// iOS: for each limit id, what was chosen on this iPhone, in words
    /// ("3 apps, 1 category"). Empty on Android.
    #[serde(default)]
    pub picked: std::collections::BTreeMap<String, String>,
    /// Health Connect is installed and usable / HealthKit is available.
    pub health_available: bool,
    /// The person let it read Health data. Android: at least one of the
    /// types it reads is granted -- `healthRead` reads whichever are, so one
    /// is enough to sync. iOS: Health was asked at least once on this phone
    /// (kept on the phone from a request that was answered until
    /// `healthReset`), or there is nothing left to ask; HealthKit never says
    /// what may be read, only whether it was asked, and a type refused reads
    /// as empty.
    pub health_permitted: bool,
    /// Something about this phone the settings page should say, in a
    /// sentence, when the native side knows: why something above is false,
    /// for usage and the guard ("Run xcodegen generate"). Health's own
    /// sentences are [`health_note`](Self::health_note), so the Screen time
    /// page never shows one about Health.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The same, about Health alone ("Health Connect needs to be installed
    /// or updated"; on an iPhone, "Apple Health has new kinds of data Jatayu
    /// can read: choose what it may read", which does not stop a sync).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_note: Option<String>,
}

/// Something the phone's system has to be asked for, or a settings page the
/// person has to be sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    /// Android: Settings → Usage access (the `GET_USAGE_STATS` app-op).
    UsageAccess,
    /// Android: Settings → Display over other apps (`SYSTEM_ALERT_WINDOW`),
    /// which is what lets the guard bring its screen up over another app.
    Overlay,
    /// Android 13+: posting notifications, for the guard's ongoing one.
    Notifications,
    /// Android: leave the app out of battery optimisation, so the guard is
    /// not stopped. Optional.
    Battery,
    /// iOS: Screen Time authorisation for this person (FamilyControls,
    /// `.individual`), which both the guard and usage need.
    FamilyControls,
    /// Health Connect's read permissions / HealthKit's read authorisation.
    Health,
}

impl<R: Runtime> Phone<R> {
    /// What the phone can do and has been allowed to.
    pub async fn status(&self) -> Result<NativeStatus> {
        self.run("status", NO_ARGS).await
    }

    /// Ask for `permission`: the system's dialog, or its settings page. Answers
    /// once the person is back in the app, with what is true then.
    pub async fn request(&self, permission: Permission) -> Result<NativeStatus> {
        self.run("request", serde_json::json!({ "kind": permission })).await
    }
}
