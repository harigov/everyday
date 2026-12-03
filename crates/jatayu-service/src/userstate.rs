//! What used to be process-wide and is really one person's.
//!
//! A `Service` is one person's vault and everything that runs over it. Before
//! a server held several people, a few pieces of that person's session state
//! lived in `static`s -- one per process, which was the same thing as one per
//! person. With several `Service`s in one process that stops being true: a
//! cache keyed only by a blob id answers the wrong person, one person locking
//! closes everybody's browsers, one scheduler's wake goes to another's.
//!
//! Each such piece now lives here, one per `Service`, created with it and
//! dropped with it. A personal installation has one `Service`, so for it
//! nothing changes but where the state is kept.
//!
//! What stays process-wide on purpose -- the local model engines, the
//! public-API pacing, the HTTP pools, the shared public-only proxy -- is
//! machine state, not anybody's; see the `Machine` notes in
//! `docs/plans/multi-user.md`.

use std::sync::Arc;

/// See the module docs.
#[derive(Default)]
pub(crate) struct UserState {
    /// Live assistant turns, so a dream waits for this person's chat and
    /// nobody else's. See [`crate::agent::LiveTurns`].
    pub live_turns: crate::agent::LiveTurns,
    /// The scheduler's wake and its once-in-a-while marks. See
    /// [`crate::scheduler::SchedulerMarks`].
    pub sched: crate::scheduler::SchedulerMarks,
    /// The top bar's cached counts. See [`crate::glance::GlanceCache`].
    pub glance: crate::glance::GlanceCache,
    /// Automatic filing in flight. See [`crate::filing::FilingState`].
    pub filing: Arc<crate::filing::FilingState>,
    /// Mail threads whose deadline reading is resting after a model failure.
    pub deadlines_rested: crate::mail::deadlines::Rested,
    /// Medication-dose and quiet-source notices already raised. Not cleared
    /// when the vault locks: main kept it for the process, and a notice sent
    /// once a day must not come again after a lock and an unlock.
    pub health_announced: crate::health::reminders::Announced,
    /// The Apple Health import running, and its cancel flag.
    pub health_import: Arc<crate::health::import::ImportSlot>,
    /// Wakes the Files reconciler (the folder watcher rings it too).
    pub files_wake: Arc<tokio::sync::Notify>,
    /// Wakes the documents indexer.
    pub documents_wake: Arc<tokio::sync::Notify>,
    /// Wakes the catalogue's pass. See [`crate::catalogue::task`].
    pub catalogue_wake: Arc<tokio::sync::Notify>,
    /// What waits to be listened to or looked at, and what is at work. See
    /// [`crate::extract::queue`].
    pub extract: crate::extract::queue::QueueState,
    /// The backup running for this person, its wake and what was said.
    pub backup: Arc<crate::backup::BackupSlot>,
    /// Decrypted, scaled copies of pictures. See [`crate::covers::Covers`].
    pub covers: crate::covers::Covers,
    /// Remote pictures being fetched for mail bodies, and their write-back.
    pub mail_pictures: crate::mail::view::RemotePictures,
    /// The same for Feed stories.
    pub news_pictures: crate::mail::view::RemotePictures,
    /// Newsletter source-making turns.
    pub newsletters: crate::news::newsletters::NewsletterState,
    /// The assistant's browser sessions and their approvals.
    pub browser: Arc<crate::browser::BrowserState>,
    /// Live MCP clients.
    pub hub: Arc<crate::connections::Hub>,
    /// Search-index opens in flight, which closing waits for.
    pub search_opens: Arc<crate::mail::sync::wiring::Opens>,
}

impl UserState {
    /// The vault locked or closed: drop everything that holds plaintext or a
    /// credential read from it -- this person's, and only this person's.
    pub fn on_lock(&self) {
        self.covers.forget();
        self.browser.close_all();
        self.hub.close_all();
        self.backup.cancel();
        self.extract.clear();
    }
}
