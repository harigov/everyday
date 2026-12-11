//! The clipboard through `arboard`, for Windows and macOS. Compiled on Linux
//! too, unused there, so that it is at least built where it is developed.

use super::Saved;
use std::time::{Duration, Instant};
use tauri::AppHandle;

async fn with<T: Send + 'static>(
    f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        f(&mut clipboard).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn text() -> Option<String> {
    with(|c| c.get_text()).await.ok().filter(|t| !t.is_empty())
}

pub async fn save(_app: &AppHandle) -> Saved {
    if let Some(text) = text().await {
        return Saved::Text(text);
    }
    match with(|c| c.get_image()).await {
        Ok(image) => Saved::Rgba(image.to_owned_img()),
        Err(_) => Saved::Nothing,
    }
}

pub async fn set_text(_app: &AppHandle, text: String) -> Result<(), String> {
    with(move |c| c.set_text(text)).await
}

pub async fn restore(_app: &AppHandle, saved: Saved) {
    let _ = match saved {
        Saved::Text(text) => with(move |c| c.set_text(text)).await,
        Saved::Rgba(image) => with(move |c| c.set_image(image)).await,
        // Only ever made by GTK's clipboard, which only Linux uses.
        Saved::Png(_) | Saved::Nothing => Ok(()),
    };
}

/// The text selected right now: copied with a pressed Ctrl+C (Cmd+C) --
/// or, `quietly`, whatever [`super::press_copy`] presses for a caller
/// nobody pressed a key for -- with the clipboard as it was put back
/// afterwards.
pub async fn selection(app: &AppHandle, quietly: bool) -> Option<String> {
    let before = save(app).await;
    // A marker the copy has to replace, so a copy that does nothing --
    // no selection, or an application that ignores the key -- reads as
    // nothing rather than as whatever was on the clipboard already.
    // Only where what it replaces can be put back afterwards: never
    // clear what cannot be restored.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let marker = format!("jatayu-writing-help-{stamp}");
    if before.restorable() {
        let _ = set_text(app, marker.clone()).await;
    }
    let pressed = super::on_main(app, move || super::press_copy(quietly)).await;
    let mut copied = None;
    if matches!(pressed, Ok(Ok(()))) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(600) {
            tokio::time::sleep(Duration::from_millis(30)).await;
            if let Some(text) = text().await.filter(|t| *t != marker) {
                copied = Some(text);
                break;
            }
        }
    }
    restore(app, before).await;
    copied
}
