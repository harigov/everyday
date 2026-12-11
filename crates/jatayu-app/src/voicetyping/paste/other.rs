//! Windows and macOS: writing help's paste, which any application may do.

use tauri::AppHandle;

pub async fn paste(app: &AppHandle, text: &str, token: Option<String>) -> Result<(), String> {
    let _ = token;
    crate::writing::desktop::paste(app, None, text).await
}

pub async fn selected_text(app: &AppHandle) -> Result<String, String> {
    Ok(crate::writing::desktop::selection_for_voice(app).await.unwrap_or_default())
}

pub async fn copy(app: &AppHandle, text: &str) -> Result<(), String> {
    crate::writing::desktop::set_clipboard_text(app, text).await
}
