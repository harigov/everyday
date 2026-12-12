//! The page's way in: the `app_lock_*` shell commands, the phone's alone
//! (`PHONE_COMMANDS` in `build.rs`). Each answers the [`View`] afterwards.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use jatayu_phone::{LockAnswer, LockMethod, LockOutcome, LockStatus, PhoneExt};
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use super::gate::{FILE, Gate, Settings};
use crate::phone::native::{ask, native_error};

/// The longest the phone may take over a question that shows the person
/// nothing. The page stays covered while it waits, so this is much shorter
/// than the sync's: what is asked here is answered at once or not at all.
const LIMIT: Duration = Duration::from_secs(5);

/// The lock, held in the app's state for the life of the process.
pub(crate) struct AppLock {
    gate: Mutex<Gate>,
    /// The native side was told to keep watch, and said it does. Until then
    /// it cannot say how long the app was away.
    watching: AtomicBool,
    /// How many views have been given out: see [`View::seq`].
    views: AtomicU64,
}

impl AppLock {
    fn with<T>(&self, f: impl FnOnce(&mut Gate) -> T) -> T {
        f(&mut self.gate.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// `AppLockView` in `ui/src/lib/types.ts`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Which of two views is the newer. Two commands answered at once may
    /// reach the page in either order, and an old "not locked" must not take
    /// the cover off a lock that came after it.
    seq: u64,
    on: bool,
    after_seconds: u32,
    locked: bool,
    /// How this phone asks; none when it cannot.
    method: Option<LockMethod>,
    /// Why it cannot, in a sentence.
    reason: Option<String>,
}

/// As the app starts, once the config directory is known: locked if the lock
/// is on. The page's first word ([`app_lock_returned`]) has the native side
/// keep watch.
pub(crate) fn start(app: &AppHandle) {
    let settings = Settings::load(&jatayu_vault::config_dir().join(FILE));
    app.manage(AppLock {
        gate: Mutex::new(Gate::new(settings)),
        watching: AtomicBool::new(false),
        views: AtomicU64::new(0),
    });
}

/// Whether the app is locked, and how this phone asks.
#[tauri::command]
pub async fn app_lock_status(app: AppHandle) -> View {
    view(&app).await
}

/// Ask who is holding the phone. Cancelled, the view still says it is locked;
/// refused, or with no way to ask, a sentence saying so.
#[tauri::command]
pub async fn app_lock_unlock(app: AppHandle) -> CommandResult<View> {
    if app.state::<AppLock>().with(|gate| gate.locked()) {
        prompt(&app, "Unlock Jatayu").await?;
    }
    Ok(view(&app).await)
}

/// The page is on screen, for the first time or again. Locks if the app was
/// away for longer than the person chose, or if the phone cannot say how long
/// it was. The first time counts too: the system may throw a page away in the
/// background and start it over, in an app that was open and has been gone
/// for hours.
#[tauri::command]
pub async fn app_lock_returned(app: AppHandle) -> View {
    let lock = app.state::<AppLock>();
    let (on, opened) = lock.with(|gate| (gate.settings().on, gate.opened()));
    if on {
        let away = time_away(&app).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "app lock: time away unknown; locking");
            Duration::MAX
        });
        lock.with(|gate| gate.returned(away, opened));
    }
    view(&app).await
}

/// Lock now: the Lock button, or nobody having touched the phone for as long
/// as "Lock after" says. Nothing when the lock is off.
#[tauri::command]
pub async fn app_lock_now(app: AppHandle) -> View {
    app.state::<AppLock>().with(Gate::lock);
    view(&app).await
}

/// Turn the lock on or off, or choose how long away it lets pass. Turning it
/// either way asks first: on, so that nobody turns on a lock their phone
/// cannot open; off, so that a phone lent for a minute does not come back
/// without it. Cancelled, the view says what it still is.
#[tauri::command]
pub async fn app_lock_set(app: AppHandle, on: bool, after_seconds: u32) -> CommandResult<View> {
    let lock = app.state::<AppLock>();
    let settings = Settings::new(on, after_seconds);
    let turned = lock.with(|gate| gate.settings().on) != on;
    if turned {
        let reason =
            if on { "Turn on the lock for Jatayu" } else { "Turn off the lock for Jatayu" };
        if !prompt(&app, reason).await? {
            return Ok(view(&app).await);
        }
        // Before anything is saved: a lock the phone does not keep watch for
        // would only ever ask when the app is started.
        watch(&app, on).await.map_err(native_error)?;
    }
    if let Err(e) = crate::machine_config::save(FILE, &settings) {
        if turned {
            let _ = watch(&app, !on).await;
        }
        return Err(CommandError::new(codes::IO, format!("The setting was not saved: {e}")));
    }
    lock.with(|gate| gate.set(settings));
    Ok(view(&app).await)
}

async fn watch(app: &AppHandle, on: bool) -> jatayu_phone::Result<()> {
    ask(app, Some(LIMIT), move |app| async move { app.phone().lock_watch(on).await }).await?;
    app.state::<AppLock>().watching.store(on, Ordering::Relaxed);
    Ok(())
}

/// How long the app was away. For ever, if the phone was not keeping watch
/// until now, as it is not when the app starts.
async fn time_away(app: &AppHandle) -> jatayu_phone::Result<Duration> {
    if !app.state::<AppLock>().watching.load(Ordering::Relaxed) {
        watch(app, true).await?;
        return Ok(Duration::MAX);
    }
    ask(app, Some(LIMIT), |app| async move { app.phone().lock_away().await }).await
}

/// The system's prompt: whether it was answered by the phone's owner.
async fn prompt(app: &AppHandle, reason: &'static str) -> CommandResult<bool> {
    let lock = app.state::<AppLock>();
    let number = lock.with(Gate::asking);
    let answer = ask(app, None, move |app| async move { app.phone().lock_ask(reason).await }).await;
    let yes = matches!(answer, Ok(LockAnswer { outcome: LockOutcome::Yes, .. }));
    if yes {
        // What the prompt itself kept the app away for is not time away. It
        // is dropped before the answer counts, so that a page that comes back
        // to ask about it is told of nothing.
        let _ = ask(app, Some(LIMIT), |app| async move { app.phone().lock_away().await }).await;
    }
    lock.with(|gate| gate.answered(number, yes));
    match answer.map_err(native_error)? {
        LockAnswer { outcome: LockOutcome::Yes, .. } => Ok(true),
        LockAnswer { outcome: LockOutcome::Cancelled, .. } => Ok(false),
        LockAnswer { outcome: LockOutcome::No, why } => Err(CommandError::new(
            codes::FORBIDDEN,
            why.unwrap_or_else(|| "The phone did not say it was you".into()),
        )),
    }
}

/// The gate as it stands, and what the phone says about asking now: somebody
/// may have taken the passcode off since the lock was turned on.
async fn view(app: &AppHandle) -> View {
    let status = ask(app, Some(LIMIT), |app| async move { app.phone().lock_status().await })
        .await
        .unwrap_or_else(|e| LockStatus { method: None, reason: Some(e.to_string()) });
    let lock = app.state::<AppLock>();
    lock.with(|gate| View {
        // Counted while the gate is held, so the order is the gate's.
        seq: lock.views.fetch_add(1, Ordering::Relaxed) + 1,
        on: gate.settings().on,
        after_seconds: gate.settings().after_seconds,
        locked: gate.locked(),
        method: status.method,
        reason: status.reason,
    })
}
