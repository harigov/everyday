//! Every call to the phone's native side goes through here.
//!
//! In a task of its own, with a limit on how long to wait, so that a native
//! side that never answers cannot hold a sync or a command for ever; the
//! reasons are on [`ask`].

use std::future::Future;
use std::time::Duration;

use jatayu_phone::Error as NativeError;
use jatayu_service::error::{CommandError, codes};
use tauri::AppHandle;

/// The longest a call to the native side that shows the person nothing may
/// take. None should take more than seconds; this is the difference between
/// a sync that fails and one that never ends, holding back every sync after
/// it. Not applied to asking for a permission or to Apple's app picker,
/// which wait on the person.
pub(crate) const NATIVE_LIMIT: Duration = Duration::from_secs(120);

/// Ask the native side something, in a task of its own.
///
/// Its own task because of how Tauri reaches the native side. On Android a
/// call is dispatched to the app's activity, and with none Tauri panics
/// rather than failing. As a rule there is one for as long as this process
/// lives: when the activity is destroyed -- the app swiped from Recents --
/// Tauri ends the process, and this sync with it, and Android starts the
/// guard's service again by itself, which enforces the limits it was last
/// given without any of this; nothing syncs until the app is opened again.
/// But a call that meets the activity on its way out would panic, and in a
/// task of its own that panic ends the task and comes back here as a
/// failure, rather than unwinding through the sync and the lock it holds.
/// And because a call must not be dropped while the native side may still
/// answer it, which Tauri also meets with a panic: `limit` stops waiting for
/// the task, never the task itself, which finishes whenever the native side
/// answers and its answer is thrown away.
pub(crate) async fn ask<T, F, Fut>(
    app: &AppHandle,
    limit: Option<Duration>,
    call: F,
) -> jatayu_phone::Result<T>
where
    F: FnOnce(AppHandle) -> Fut,
    Fut: Future<Output = jatayu_phone::Result<T>> + Send + 'static,
    T: Send + 'static,
{
    let task = tauri::async_runtime::spawn(call(app.clone()));
    let joined = match limit {
        Some(limit) => match tokio::time::timeout(limit, task).await {
            Ok(joined) => joined,
            Err(_) => return Err(NativeError::Native("The phone did not answer in time".into())),
        },
        None => task.await,
    };
    joined.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "phone: a call to the native side failed");
        Err(NativeError::Native("The phone's side of the app was not ready".into()))
    })
}

/// A native failure, for a command to answer with.
pub(crate) fn native_error(error: NativeError) -> CommandError {
    match error {
        NativeError::Unsupported(message) => CommandError::new(codes::UNSUPPORTED, message),
        NativeError::Native(message) => CommandError::new(codes::IO, message),
    }
}
