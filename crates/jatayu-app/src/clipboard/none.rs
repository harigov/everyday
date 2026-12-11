//! macOS and Windows: no picture to hand over. See the module doc of
//! [`super`].

use jatayu_service::error::CommandResult;
use tauri::AppHandle;

pub(super) async fn read(_app: &AppHandle) -> CommandResult<Vec<u8>> {
    Ok(Vec::new())
}
