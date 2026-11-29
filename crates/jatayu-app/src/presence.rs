//! The assistant's senses at this desk: is the window in front, has the person
//! touched anything lately, is the screen locked, what app has the keyboard,
//! is a call holding the microphone, is Do Not Disturb on.
//!
//! Nothing here runs a probe of its own except Do Not Disturb. Focus, idle
//! and lock come from the screen-time watcher's latest sample (one watcher
//! per process, never two), the microphone from [`MicWatch`], the window from
//! Tauri. Do Not Disturb is a GSettings read that waits on a daemon, so it is
//! sampled on its own thread and the last answer cached: [`Presence::desk`]
//! is called every minute and on demand, and must never wait on a desktop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jatayu_service::Service;
use jatayu_service::agent::proactive::{DeskNow, Presence};
use tauri::{AppHandle, Manager};

use crate::micwatch::MicWatch;
use crate::screentime::ScreenTime;

/// How often Do Not Disturb is asked for again.
const DND_EVERY: Duration = Duration::from_secs(60);

/// The last Do Not Disturb answer, kept by a thread that may wait.
#[derive(Default)]
struct DndCache {
    on: AtomicBool,
}

impl DndCache {
    fn set(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }
    fn get(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }
}

/// This desk, as the assistant's [`Presence`].
pub struct DeskPresence {
    app: AppHandle,
    dnd: Arc<DndCache>,
}

impl Presence for DeskPresence {
    fn desk(&self) -> DeskNow {
        let window_focused = self
            .app
            .get_webview_window(crate::MAIN_WINDOW)
            .is_some_and(|w| w.is_visible().unwrap_or(false) && w.is_focused().unwrap_or(false));
        let (idle_seconds, locked) =
            self.app.try_state::<ScreenTime>().and_then(|s| s.input_now()).unwrap_or((None, false));
        DeskNow {
            window_focused,
            idle_seconds,
            locked,
            app: self.app.try_state::<ScreenTime>().and_then(|s| s.focused_app()),
            mic_in_use: self.app.try_state::<MicWatch>().is_some_and(|m| m.session_active()),
            dnd: self.dnd.get(),
        }
    }
}

/// The one Do Not Disturb cache this process samples into, started on first
/// use. One thread however many presences are handed out -- this computer's
/// own, and one for each computer it lends its desk to.
fn shared_dnd() -> Arc<DndCache> {
    static SHARED: OnceLock<Arc<DndCache>> = OnceLock::new();
    SHARED
        .get_or_init(|| {
            let dnd = Arc::new(DndCache::default());
            let cache = dnd.clone();
            // Its own thread: the read waits on the settings daemon.
            let spawned =
                std::thread::Builder::new().name("presence-dnd".into()).spawn(move || {
                    loop {
                        cache.set(crate::events::desktop_quiet());
                        std::thread::sleep(DND_EVERY);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "presence: Do Not Disturb will read as off");
            }
            dnd
        })
        .clone()
}

impl DeskPresence {
    /// This desk's presence, for lending to the computer holding a vault this
    /// window looks at (`crate::remote`'s desk link): the person's own
    /// keyboard and screen are the evidence, wherever the assistant is.
    pub fn new(app: &AppHandle) -> Self {
        Self { app: app.clone(), dnd: shared_dnd() }
    }
}

/// Hand the local service the desk's presence, and start sampling Do Not
/// Disturb. Once, as the app starts, beside the desk asker.
pub fn install(app: &AppHandle, service: &Service) {
    service.set_presence(Arc::new(DeskPresence::new(app)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dnd_cache_keeps_the_last_answer() {
        let c = DndCache::default();
        assert!(!c.get());
        c.set(true);
        assert!(c.get());
        c.set(false);
        assert!(!c.get());
    }
}
