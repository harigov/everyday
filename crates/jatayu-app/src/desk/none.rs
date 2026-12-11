//! The desk on a system with no module of its own: only what the shell does.
//!
//! Opening a link, a file, one of Jatayu's own apps, copying text and
//! ringing a timer are the shell's own and work here. Everything else is the
//! desktop's, and is answered honestly: [`abilities`] names only what is
//! there, and a call that arrives anyway is told it "isn't available on this
//! computer yet". Windows has its own ways to do every one of these and is the
//! obvious next module.

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use jatayu_service::desk::{
    Abilities, DeskSetting, InstalledApp, MediaAction, NowPlaying, Volume, VolumeChange,
};
use tauri::AppHandle;

/// What this system can do: what the shell does, and nothing else.
pub(super) fn abilities() -> Abilities {
    Abilities { files: true, sections: true, copy: true, ..Abilities::default() }
}

/// The answer of a call this platform cannot make, in words for the person.
///
/// Not what is offered -- [`Abilities`] says that, and an assistant is never
/// offered what it cannot do -- but what a call that arrives regardless is
/// answered with, rather than a panic or a silence.
fn unavailable<T: Send + 'static>(what: &str) -> BoxFuture<'static, Result<T, String>> {
    let message = format!("{what} isn't available on this computer yet.");
    async move { Err(message) }.boxed()
}

pub(super) fn installed_apps() -> BoxFuture<'static, Result<Vec<InstalledApp>, String>> {
    unavailable("Listing applications")
}

pub(super) fn launch_app(_app: AppHandle, _id: String) -> BoxFuture<'static, Result<(), String>> {
    unavailable("Opening applications")
}

pub(super) fn control_media(
    _app: AppHandle,
    _action: MediaAction,
) -> BoxFuture<'static, Result<Option<NowPlaying>, String>> {
    unavailable("Controlling the music")
}

pub(super) fn change_volume(_change: VolumeChange) -> BoxFuture<'static, Result<Volume, String>> {
    unavailable("Changing the volume")
}

pub(super) fn apply_setting(
    _setting: DeskSetting,
    _on: Option<bool>,
) -> BoxFuture<'static, Result<bool, String>> {
    unavailable("Changing desktop settings")
}

pub(super) fn lock_screen() -> BoxFuture<'static, Result<(), String>> {
    unavailable("Locking the screen")
}

pub(super) fn set_input_muted(_muted: bool) -> Result<(), String> {
    Err("Muting the microphone isn't available on this computer yet.".into())
}

pub(super) fn input_muted() -> Result<bool, String> {
    Err("Muting the microphone isn't available on this computer yet.".into())
}
