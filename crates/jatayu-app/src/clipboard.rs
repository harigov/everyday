//! The picture on the system clipboard, for a paste the webview did not
//! hand over.
//!
//! Pasting a screenshot into the journal, a note, a message or the assistant
//! is the editors' `paste` handler reading `clipboardData.files`. WebKitGTK --
//! the webview Tauri uses on Linux -- does not fill that in. Measured against
//! WebKitGTK 2.52 under Xvfb, a clipboard holding only `image/png` (what a
//! screenshot tool leaves) reaches the page as a paste event with no types,
//! no files and no items at all; one holding `text/html` of an `<img>` beside
//! the picture (what a browser's "Copy image" leaves) reaches it as that HTML
//! and nothing else, which a rich text schema with no plain image node then
//! drops. The page has nothing to look at, so it asks the shell: the shell
//! may read the clipboard through GTK, which has no such limit.
//!
//! The page asks only *after* a real paste event that carried no files and
//! looked as though it might have been a picture
//! (`ui/src/lib/clipboard-picture.ts`), and the shell answers only a window
//! that has the keyboard -- the one somebody just pressed paste in. A window
//! in the background, or a script that asks on a timer from one, is told
//! there is no picture.
//!
//! The picture is handed over as the program that copied it offered it --
//! PNG first, then JPEG, WebP or GIF -- and never decoded here: decoding is
//! the main thread's time, and a clipboard can hold a picture of any size in
//! any format. The page tells the formats apart by their first bytes.
//!
//! The other desktops do not need this. The WebKit on macOS and WebView2 on
//! Windows hand a pasted picture over as a file, and so does a browser, so
//! there the answer is always "no picture" and the page's own path runs.

use jatayu_service::error::CommandResult;
use tauri::AppHandle;

/// The picture on the system clipboard, as the bytes of the file it was
/// offered as, or no bytes at all when the clipboard holds no picture, the
/// asking window does not have the keyboard, or this desktop's webview hands
/// pastes over itself.
///
/// Raw bytes rather than JSON, for the reason `put_blob` takes them: a
/// `Vec<u8>` serialised as JSON is an array of numbers, and a screenshot is a
/// few million of them. A `tauri::ipc::Response` is sent as
/// `application/octet-stream` and arrives in the page as an `ArrayBuffer`.
///
/// An error only when there *was* a picture and it could not be had -- too
/// large, or the owner of the clipboard did not answer in time -- so the page
/// can tell the person why nothing appeared.
#[tauri::command]
pub async fn clipboard_image(
    app: AppHandle,
    webview: tauri::Webview,
) -> CommandResult<tauri::ipc::Response> {
    // Pressing paste is done in the window that has the keyboard, so any
    // other window asking is not pasting.
    if !webview.window().is_focused().unwrap_or(false) {
        return Ok(tauri::ipc::Response::new(Vec::new()));
    }
    platform::read(&app).await.map(tauri::ipc::Response::new)
}

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(not(target_os = "linux"))]
mod none;
#[cfg(not(target_os = "linux"))]
use none as platform;
