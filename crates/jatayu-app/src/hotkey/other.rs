//! Windows: every key is the plugin's, and written the way a PC keyboard
//! writes it. No portal.

use tauri::AppHandle;
use tauri_plugin_global_shortcut::Shortcut;

use super::{Binding, Inner, KeyStatus};

pub const CONTROL: &str = "Ctrl";
pub const ALT: &str = "Alt";
pub const SHIFT: &str = "Shift";
pub const SUPER: &str = "Super";
pub const JOIN: &str = "+";
pub const PALETTE: &str = "Ctrl Shift Space";

/// There is no portal to keep track of.
#[derive(Default)]
pub struct Portal;

pub fn status(_: &Inner, _: Binding) -> Option<KeyStatus> {
    None
}

/// Only a portal answers later than the call itself.
pub fn answer(_: &Portal) -> impl std::future::Future<Output = ()> + Send + 'static + use<> {
    std::future::ready(())
}

pub fn reports_releases(_: &Portal) -> bool {
    true
}

pub fn through_plugin(_: &Portal) -> bool {
    true
}

pub fn plan(_: &mut Inner) -> bool {
    false
}

pub fn raise_main(app: &AppHandle, token: Option<String>) {
    let _ = token;
    crate::tray::raise_window(app);
}

pub fn install(
    _: &AppHandle,
    _: Option<Shortcut>,
    _: Option<Shortcut>,
    _: Option<Shortcut>,
) -> bool {
    false
}
