//! The phone's own half of Jatayu: what only the phone can see or do.
//!
//! The phone app is a remote client (see `docs/mobile.md`): the vault, its
//! Screen time and its Health app live on the computer it paired with. A few
//! things only the phone itself can do, and this plugin is how the app shell
//! reaches them. Each has a module of its own, with the shapes it sends and
//! the methods on [`Phone`] that ask for it:
//!
//! - `status`: what the phone can do and has been allowed to, and asking
//!   for a permission.
//! - `usage`: **app usage.** Which apps were in front, and from when to
//!   when. Android reads it from `UsageStatsManager`'s events; iOS from
//!   Screen Time's activity data (iOS 26.4 and a person who allowed the app
//!   to read it). The shell sends what it reads to the computer as
//!   screen-time heartbeats.
//! - `guard`: **the focus guard.** Screen time's limits, kept on the phone.
//!   Android runs a foreground service that sees which app comes to the front
//!   and covers one that is out of time with a screen saying why; iOS hands
//!   the limits to Screen Time itself (FamilyControls, ManagedSettings and
//!   DeviceActivity), which shields the apps chosen on the iPhone.
//! - `health`: **health data.** Health Connect on Android, HealthKit on
//!   iOS, read incrementally and sent to the computer's Health app.
//! - `badge`: the number on the app's icon (iOS).
//! - `speech`: **speech** (Android only). The phone's own recogniser and
//!   voices, so that what is said and heard stays on the phone. iPhones do
//!   the same through the `jatayu-apple-speech` crate, not this one.
//! - `lock`: **the app lock.** Asking who is holding the phone, with the
//!   system's own prompt, and noting how long the app was out of sight.
//!
//! The native code is in `android/` (Kotlin) and `ios/` (Swift). Nothing here
//! talks to the computer: the shell (`jatayu-app/src/phone`) does that over
//! its existing connection, and asks this plugin only to read and to apply.
//! The shapes in the modules are the JSON both sides agree on;
//! `docs/plans/phone.md` is the contract in prose.
//!
//! On a desktop the crate builds (it is a workspace member, and `cargo
//! clippy --workspace` reaches it) but [`init`] registers nothing and every
//! call answers [`Error::Unsupported`].

mod badge;
mod guard;
mod health;
mod lock;
mod speech;
mod status;
mod usage;

pub use guard::GuardConfig;
pub use health::HealthRead;
pub use lock::{LockAnswer, LockMethod, LockOutcome, LockStatus};
pub use speech::{SpeechAvailability, SpeechSegment, SpeechStatus, SpeechVoice, SpokenSamples};
pub use status::{NativeStatus, Permission, Platform};
pub use usage::{UsageRead, UsageRun};

use serde::Serialize;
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
