//! Linux and Windows, which have no engines of their own here: Linux has
//! none to speak of, and Windows' are older than the models Settings → Models
//! downloads.

use std::sync::Arc;

use jatayu_service::speech::builtin::BuiltinSpeech;
use tauri::AppHandle;

pub const DEVICE: &str = "computer";

pub fn engines(_app: &AppHandle) -> Option<Arc<dyn BuiltinSpeech>> {
    None
}
