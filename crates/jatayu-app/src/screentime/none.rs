//! Screen time without GNOME's Shell extension: there is none to install or
//! ask about. See [`super`] for what each function is for; `linux.rs` has the
//! same ones.

use std::collections::BTreeMap;

use jatayu_focus::Backend;
use jatayu_service::error::{CommandError, CommandResult};
use jiff::Timestamp;
use tauri::AppHandle;

use super::{ExtensionStatus, ScreenTime};

pub(super) async fn extension_status(
    _backend: Backend,
    _heard: &BTreeMap<String, Timestamp>,
) -> (Option<ExtensionStatus>, Option<String>) {
    (None, None)
}

impl ScreenTime {
    pub(super) async fn install_gnome(&self, _app: &AppHandle) -> CommandResult<()> {
        Err(CommandError::new("unsupported", "the GNOME Shell extension is for GNOME on Linux"))
    }
}
