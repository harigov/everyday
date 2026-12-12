//! The phone's own half of Jatayu: what only the phone can see or do.
//!
//! The phone app is a remote client (see `docs/mobile.md`): the vault, its
//! Screen time and its Health app live on the computer it paired with. Four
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
//! - **Speech** (Android only). The phone's own recogniser and voices, so
//!   that what is said and heard stays on the phone. iPhones do the same
//!   through the `jatayu-apple-speech` crate, not this one.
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

/// Whether one half of speech works on this phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechAvailability {
    pub available: bool,
    /// Why not, as a short phrase without a full stop ("needs Android 13");
    /// none when it is available.
    #[serde(default)]
    pub reason: Option<String>,
}

/// What [`Phone::speech_status`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    /// Recognising speech on the phone itself.
    pub hearing: SpeechAvailability,
    /// Speaking with a voice installed on the phone.
    pub speaking: SpeechAvailability,
}

/// One voice the phone can speak with without a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechVoice {
    /// What to pass back to [`Phone::speech_say`].
    pub id: String,
    /// Something a person can read ("English (United States) 2").
    pub name: String,
    /// BCP-47 ("en-US").
    pub language: String,
    /// The engine rates it as a high-quality voice.
    pub natural: bool,
}

/// One stretch of what was heard. Android gives no times: the stretch's
/// length is divided among the segments by how much each says, so they are
/// in order and fill it, but are only roughly where the words were.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// What [`Phone::speech_say`] spoke: 16-bit mono samples at the engine's own
/// rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenSamples {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
}

#[derive(Deserialize)]
struct VoicesAnswer {
    #[serde(default)]
    voices: Vec<SpeechVoice>,
}

#[derive(Deserialize)]
struct HeardAnswer {
    #[serde(default)]
    segments: Vec<SpeechSegment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaidAnswer {
    pcm: String,
    sample_rate: u32,
}

/// 16-bit samples as base64 of their little-endian bytes, which is how audio
/// crosses to the native side.
fn samples_to_base64(samples: &[i16]) -> String {
    use base64::Engine as _;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The inverse of [`samples_to_base64`]; an odd number of bytes is not
/// 16-bit audio.
fn samples_from_base64(text: &str) -> Result<Vec<i16>> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| Error::Native(format!("the phone's audio was not base64: {e}")))?;
    if bytes.len() % 2 != 0 {
        return Err(Error::Native("the phone's audio was not whole 16-bit samples".to_string()));
    }
    Ok(bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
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

    /// iOS: the number on the app's icon on the Home Screen, 0 for none. The
    /// person is asked to let the app badge the first time there is a
    /// number; refused, nothing shows and nothing fails. Android answers
    /// [`Error::Unsupported`]: its launchers count notifications themselves.
    pub async fn set_badge(&self, count: u64) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            let _ = count;
            Err(Error::Unsupported("an Android launcher counts notifications itself".into()))
        }
        #[cfg(not(target_os = "android"))]
        {
            let count = i64::try_from(count).unwrap_or(i64::MAX);
            let _: Value = self.run("setBadge", serde_json::json!({ "count": count })).await?;
            Ok(())
        }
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

    /// Whether the phone can recognise speech and speak on its own, each with
    /// a reason when it cannot. Android only: iPhones use the
    /// `jatayu-apple-speech` crate, so anywhere else this answers
    /// [`Error::Unsupported`].
    pub async fn speech_status(&self) -> Result<SpeechStatus> {
        self.run_android("speechStatus", NO_ARGS).await
    }

    /// The voices that speak without a network, the engine's default first.
    /// Android only (see [`Phone::speech_status`]).
    pub async fn speech_voices(&self) -> Result<Vec<SpeechVoice>> {
        let answer: VoicesAnswer = self.run_android("speechVoices", NO_ARGS).await?;
        Ok(answer.voices)
    }

    /// Fetch the on-device recogniser's language pack for `language` (the
    /// phone's own language when none) if it is missing. Answers once it is
    /// there or the download has started; says in words when the language
    /// cannot be recognised on the phone. Android only.
    pub async fn speech_prepare(&self, language: Option<&str>) -> Result<()> {
        let _: Value =
            self.run_android("speechPrepare", serde_json::json!({ "language": language })).await?;
        Ok(())
    }

    /// Recognise `samples` (16 kHz, mono, at most five minutes) on the phone,
    /// leaning towards the words in `expect`. Nothing said is an empty list,
    /// not an error. Android only.
    pub async fn speech_hear(
        &self,
        samples: &[i16],
        language: Option<&str>,
        expect: &[String],
    ) -> Result<Vec<SpeechSegment>> {
        let args = serde_json::json!({
            "pcm": samples_to_base64(samples),
            "language": language,
            "expect": expect,
        });
        let answer: HeardAnswer = self.run_android("speechHear", args).await?;
        Ok(answer.segments)
    }

    /// Speak `text` with `voice` (the engine's default when none, or when it
    /// is gone) at `speed` (1.0 is normal) and hand back the audio instead of
    /// playing it. Android only.
    pub async fn speech_say(
        &self,
        text: &str,
        voice: Option<&str>,
        speed: f32,
    ) -> Result<SpokenSamples> {
        let args = serde_json::json!({ "text": text, "voice": voice, "speed": speed });
        let answer: SaidAnswer = self.run_android("speechSay", args).await?;
        Ok(SpokenSamples {
            samples: samples_from_base64(&answer.pcm)?,
            sample_rate: answer.sample_rate,
        })
    }

    /// A command only an Android phone has: an iPhone has its own speech
    /// crate, and a computer has no phone.
    async fn run_android<T: serde::de::DeserializeOwned>(
        &self,
        command: &str,
        payload: impl Serialize,
    ) -> Result<T> {
        #[cfg(target_os = "android")]
        {
            self.run(command, payload).await
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = payload;
            Err(Error::Unsupported(format!("{command} is for an Android phone")))
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_survive_the_round_trip() {
        let samples = vec![0, 1, -1, i16::MAX, i16::MIN, 12_345, -23_456];
        assert_eq!(samples_from_base64(&samples_to_base64(&samples)).unwrap(), samples);
        assert!(samples_from_base64(&samples_to_base64(&[])).unwrap().is_empty());
    }

    #[test]
    fn samples_are_little_endian() {
        // 0x0102 then -2 (0xFFFE): bytes 02 01 FE FF.
        assert_eq!(samples_to_base64(&[0x0102, -2]), "AgH+/w==");
    }

    #[test]
    fn odd_or_broken_audio_is_refused() {
        assert!(matches!(samples_from_base64("AQID"), Err(Error::Native(_))));
        assert!(matches!(samples_from_base64("not base64!"), Err(Error::Native(_))));
    }

    #[test]
    fn answers_read_the_shapes_the_phone_sends() {
        let status: SpeechStatus = serde_json::from_str(
            r#"{"hearing":{"available":false,"reason":"needs Android 13"},"speaking":{"available":true,"reason":null}}"#,
        )
        .unwrap();
        assert!(!status.hearing.available);
        assert_eq!(status.hearing.reason.as_deref(), Some("needs Android 13"));
        assert!(status.speaking.available && status.speaking.reason.is_none());
        let heard: HeardAnswer =
            serde_json::from_str(r#"{"segments":[{"startMs":0,"endMs":900,"text":"hello"}]}"#)
                .unwrap();
        assert_eq!(heard.segments[0].end_ms, 900);
    }
}
