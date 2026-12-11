//! Nothing watches the microphone here; see "Other platforms" in the module
//! docs of [`super`].

use tauri::AppHandle;

pub(super) fn start(_app: &AppHandle) {}
