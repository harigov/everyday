//! The number on the app's icon on an iPhone's Home Screen: the desktop's
//! Dock or launcher badge (`crate::badge`, a desktop's alone) for a phone.
//!
//! The same setting (`ui/src/lib/badge.svelte.ts`, Settings → Appearance)
//! and the same count: asked of the computer that holds the vault
//! (`jatayu_service::shellview`'s `badge_count`), so the phone shows the
//! number the desktop does. Recounted when the setting changes, when the
//! computer says something it counts changed (`events::WindowSink::changed`),
//! and once a minute while the app runs -- an app in the background is not
//! running, so the number is the one it last had, as a mail app's is.
//!
//! The native side asks the person to let the app badge the first time
//! there is a number (`PhonePlugin.setBadge`); refused, nothing shows.
//! Android's launchers count notifications themselves, so there the plugin
//! answers "unsupported" and this does nothing more.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use jatayu_phone::PhoneExt;
use jatayu_service::Ctx;
use jatayu_service::error::CommandResult;
use jatayu_service::shellview::BadgeSources;
use serde_json::json;
use tauri::{AppHandle, Manager};

use crate::remote::Session;
use crate::state::{AppState, SessionHandle};

/// How often the number is recounted while the app runs: "due today" rolls
/// over at midnight, and mail synced on the computer is not always announced.
const EVERY: Duration = Duration::from_secs(60);

/// What the person chose to count, and the number last put on the icon.
#[derive(Default)]
pub(crate) struct PhoneBadge {
    sources: Mutex<BadgeSources>,
    /// The number the icon shows, once iOS has taken it. Held for the whole
    /// of a recount, so recounts run one at a time and the last to finish is
    /// the last begun: a slow count never lands over a newer one.
    shown: tokio::sync::Mutex<Option<u64>>,
    /// A recount is waiting for the one running: another adds nothing, as
    /// the waiting one counts after everything that asked for it.
    queued: AtomicBool,
}

/// Keep the badge, and recount it every [`EVERY`].
pub(crate) fn start(app: &AppHandle) {
    app.manage(PhoneBadge::default());
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut every = tokio::time::interval(EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            refresh(&app).await;
        }
    });
}

/// The interface's `setBadge`: what to count, now and until it says again.
/// The desktop's command of the same name, for a phone.
#[tauri::command]
pub async fn set_badge(app: AppHandle, sources: BadgeSources) -> CommandResult<()> {
    if let Some(badge) = app.try_state::<PhoneBadge>() {
        *badge.sources.lock().unwrap_or_else(|e| e.into_inner()) = sources;
    }
    refresh(&app).await;
    Ok(())
}

/// Something the badge counts changed on the computer: recount, off this
/// thread. Nothing with nothing chosen: the icon was cleared when that was
/// chosen (`set_badge`).
pub(crate) fn schedule_refresh(app: &AppHandle) {
    let Some(badge) = app.try_state::<PhoneBadge>() else { return };
    if !badge.sources.lock().unwrap_or_else(|e| e.into_inner()).any() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move { refresh(&app).await });
}

/// Count, and put the number on the icon when it is not already there. A
/// count that failed -- the computer slow or away -- leaves the last number
/// up rather than flashing the badge off; a number iOS did not take (badges
/// not allowed yet) is tried again on the next recount.
async fn refresh(app: &AppHandle) {
    let Some(badge) = app.try_state::<PhoneBadge>() else { return };
    if badge.queued.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut shown = badge.shown.lock().await;
    badge.queued.store(false, Ordering::SeqCst);
    let sources = *badge.sources.lock().unwrap_or_else(|e| e.into_inner());
    let Some(count) = count(app, sources).await else { return };
    if *shown == Some(count) {
        return;
    }
    match app.phone().set_badge(count).await {
        Ok(()) => *shown = Some(count),
        Err(e) => tracing::debug!(error = %e, "phone: could not set the icon's badge"),
    }
}

/// `sources` added up on the computer; 0 with nothing chosen or nothing
/// paired. `None` when the computer did not answer.
async fn count(app: &AppHandle, sources: BadgeSources) -> Option<u64> {
    if !sources.any() {
        return Some(0);
    }
    let SessionHandle::Remote(remote) = app.state::<AppState>().session() else {
        return Some(0);
    };
    let session = Session::Remote(remote);
    let answer = tokio::time::timeout(
        Duration::from_secs(5),
        session.call(Ctx::window("phone-badge"), "badge_count", json!({ "sources": sources })),
    )
    .await
    .ok()?
    .ok()?;
    serde_json::from_value(answer).ok()
}
