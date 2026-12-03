//! The phone's own half of Jatayu: what only the phone can see or do.
//!
//! The phone app is a remote client (see `docs/mobile.md`): the vault, its
//! Screen time and its Health app live on the computer it paired with. Three
//! things only the phone itself can do, and this plugin is how the app shell
//! reaches them:
//!
//! - **App usage.** Which apps were in front, and from when to when. Android
//!   reads it from `UsageStatsManager`'s events; iOS from Screen Time's
//!   activity data (iOS 26.4 and a person who allowed the app to read it).
//!   The shell sends what it reads to the computer as screen-time heartbeats.
//! - **The focus guard.** Screen time's limits, kept on the phone. Android
//!   runs a foreground service that sees which app comes to the front and
//!   covers one that is out of time with a screen saying why; iOS hands the
//!   limits to Screen Time itself (FamilyControls, ManagedSettings and
//!   DeviceActivity), which shields the apps chosen on the iPhone.
//! - **Health data.** Health Connect on Android, HealthKit on iOS, read
//!   incrementally and sent to the computer's Health app.
//!
//! The native code is in `android/` (Kotlin) and `ios/` (Swift). Nothing here
//! talks to the computer: the shell (`jatayu-app/src/phone`) does that over
//! its existing connection, and asks this plugin only to read and to apply.
//! The shapes below are the JSON both sides agree on; `docs/plans/phone.md`
//! is the contract in prose.
//!
//! On a desktop the crate builds (it is a workspace member, and `cargo
//! clippy --workspace` reaches it) but [`init`] registers nothing and every
//! call answers [`Error::Unsupported`].

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    Manager, Runtime,
    plugin::{Builder, TauriPlugin},
};

/// The plugin's name: the `links` key without `tauri-plugin-`.
pub const NAME: &str = "jatayu-phone";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Not on this platform, or not on this phone (no Health Connect, an iOS
    /// too old for what was asked).
    #[error("{0}")]
    Unsupported(String),
    /// The native side said no: a permission missing, a read that failed.
    #[error("{0}")]
    Native(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(mobile)]
impl From<tauri::plugin::mobile::PluginInvokeError> for Error {
    fn from(error: tauri::plugin::mobile::PluginInvokeError) -> Self {
        use tauri::plugin::mobile::PluginInvokeError as E;
        match error {
            E::InvokeRejected(rejected) => {
                let message = rejected.message.unwrap_or_else(|| "the phone said no".to_string());
                if rejected.code.as_deref() == Some("unsupported") {
                    Error::Unsupported(message)
                } else {
                    Error::Native(message)
                }
            }
            other => Error::Native(other.to_string()),
        }
    }
}

// ---- the shapes ------------------------------------------------------------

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

/// One unbroken run of one app in front, as the phone saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRun {
    /// Android: the package (`com.instagram.android`); iOS: the bundle id.
    pub app: String,
    /// The name the phone shows for it ("Instagram"); empty when unknown.
    #[serde(default)]
    pub name: String,
    /// Milliseconds since the epoch.
    pub start_ms: i64,
    pub end_ms: i64,
}

/// What [`Phone::usage_since`] read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRead {
    #[serde(default)]
    pub runs: Vec<UsageRun>,
    /// Where the next read may start from, ms since the epoch. Android: the
    /// phone's clock when it read. iOS: the start of the hour it read in,
    /// since only hours that are over are read.
    pub now_ms: i64,
    /// Android: the earliest start of a run still open at `now_ms` (and so
    /// sent ending then), or none. The next read is given it back as
    /// `from_ms`, so that it sees where that run began however long ago, and
    /// sends it whole. Always none on iOS.
    #[serde(default)]
    pub open_from_ms: Option<i64>,
}

/// What the guard is to enforce. `limits` are Screen time's limits exactly
/// as the vault keeps them (`jatayu_core::screentime::SiteLimit`, camelCase
/// JSON), passed through untouched: the native side reads `id`, `name`,
/// `apps`, `enabled`, `dailyMinutes`, `sessionMinutes`, `sessionsPerDay`,
/// `cooldownMinutes`, `days`, `windowStart` and `windowEnd`, and ignores
/// `sites` (a phone cannot see which website a browser is on).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardConfig {
    pub enabled: bool,
    #[serde(default)]
    pub limits: Vec<Value>,
}

/// What [`Phone::health_read`] read: one batch to send, and the cursor to
/// commit once the computer has taken it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthRead {
    /// A `jatayu_core::health::connect::phone::PhoneHealthBatch`, as JSON:
    /// `records`, `workouts`, and the readings sent before that the phone
    /// takes back (`retract`, Android only: a record changed on the phone).
    /// Passed to the computer as it is, in several calls when it is large.
    pub batch: Value,
    /// Opaque to Rust: where the next read starts, once committed.
    pub cursor: String,
    /// More is waiting: read again after committing this one.
    #[serde(default)]
    pub more: bool,
}

// ---- the plugin --------------------------------------------------------------

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "app.jatayu.phone";

/// The arguments of a command that takes none: an empty object, never
/// `null`. The native side gets the payload as JSON text, and both sides'
/// readers of a command's arguments expect an object -- Tauri's Swift
/// `Invoke.getArgs` force-casts what it parsed to a dictionary, and its
/// Kotlin one builds a `JSObject` from the text, so `null` would crash the
/// one and throw in the other as soon as a command looked at its arguments.
/// What the page's own `invoke()` sends for no arguments is `{}` too.
const NO_ARGS: EmptyArgs = EmptyArgs {};

/// Serialises as `{}`.
#[derive(Serialize)]
struct EmptyArgs {}

#[cfg(target_os = "ios")]
tauri::ios_plugin_binding!(init_plugin_jatayu_phone);

/// The phone's half, reached from the app shell. Held in the app's state by
/// [`init`]; [`PhoneExt::phone`] hands it out.
pub struct Phone<R: Runtime> {
    #[cfg(mobile)]
    handle: tauri::plugin::PluginHandle<R>,
    #[cfg(not(mobile))]
    _runtime: std::marker::PhantomData<fn() -> R>,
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

    /// The runs of apps in front since `since_ms`.
    ///
    /// Android: a run already open at `since_ms` comes back whole, and one
    /// still open comes back ending now. Events are read from an hour before
    /// `since_ms`, or from `from_ms` when that is earlier -- the last read's
    /// [`UsageRead::open_from_ms`], so that an app in front for longer than
    /// an hour is still seen to have started (Android keeps about ten days
    /// of events, and nothing older is read). So consecutive reads overlap,
    /// which the vault's merge takes as the same time, not more of it.
    ///
    /// iOS ignores `from_ms`: it reads the hours that are over since
    /// `since_ms`, each app's time in an hour laid end to end with the
    /// others' from the top of the hour.
    pub async fn usage_since(&self, since_ms: i64, from_ms: Option<i64>) -> Result<UsageRead> {
        let args = serde_json::json!({ "sinceMs": since_ms, "fromMs": from_ms });
        self.run("usageSince", args).await
    }

    /// Hand the guard its limits, and turn it on or off.
    pub async fn set_guard(&self, config: &GuardConfig) -> Result<NativeStatus> {
        self.run("setGuard", config).await
    }

    /// iOS: let the person choose, on the iPhone, which apps, categories and
    /// websites limit `limit_id` covers there. Android answers
    /// [`Error::Unsupported`]: there a limit names its apps itself.
    pub async fn pick_apps(&self, limit_id: &str, name: &str) -> Result<NativeStatus> {
        self.run("pickApps", serde_json::json!({ "limitId": limit_id, "name": name })).await
    }

    /// The next batch of health data since the last committed cursor.
    pub async fn health_read(&self) -> Result<HealthRead> {
        self.run("healthRead", NO_ARGS).await
    }

    /// The computer has taken the batch `cursor` came with: read on from it.
    /// On Android the cursor holds what was sent for each record too, so a
    /// record changed later can be taken back; that moves on only here.
    pub async fn health_commit(&self, cursor: &str) -> Result<()> {
        let _: Value = self.run("healthCommit", serde_json::json!({ "cursor": cursor })).await?;
        Ok(())
    }

    /// Forget where health reading had got to, so the next read starts over
    /// (a new source on the computer, which has none of it).
    pub async fn health_reset(&self) -> Result<()> {
        let _: Value = self.run("healthReset", NO_ARGS).await?;
        Ok(())
    }

    #[cfg(mobile)]
    async fn run<T: serde::de::DeserializeOwned>(
        &self,
        command: &str,
        payload: impl Serialize,
    ) -> Result<T> {
        Ok(self.handle.run_mobile_plugin_async(command, payload).await?)
    }

    #[cfg(not(mobile))]
    async fn run<T: serde::de::DeserializeOwned>(
        &self,
        command: &str,
        _payload: impl Serialize,
    ) -> Result<T> {
        Err(Error::Unsupported(format!("{command} is for a phone")))
    }
}

/// `app.phone()`, for anything that can reach the app's state.
pub trait PhoneExt<R: Runtime> {
    fn phone(&self) -> &Phone<R>;
}

impl<R: Runtime, T: Manager<R>> PhoneExt<R> for T {
    fn phone(&self) -> &Phone<R> {
        self.state::<Phone<R>>().inner()
    }
}

/// The plugin, for `tauri::Builder::plugin`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new(NAME)
        .setup(|app, _api| {
            #[cfg(target_os = "android")]
            let handle = _api.register_android_plugin(PLUGIN_IDENTIFIER, "PhonePlugin")?;
            #[cfg(target_os = "ios")]
            let handle = _api.register_ios_plugin(init_plugin_jatayu_phone)?;
            #[cfg(mobile)]
            app.manage(Phone { handle });
            #[cfg(not(mobile))]
            app.manage(Phone::<R> { _runtime: std::marker::PhantomData });
            Ok(())
        })
        .build()
}
