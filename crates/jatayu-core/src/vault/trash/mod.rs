//! Recently deleted, on the vault: keeping what a delete removes, listing it,
//! putting it back, and letting it go. See [`crate::trash`] for the design.
//!
//! # The contract every trashable delete keeps
//!
//! 1. Read everything the delete is about to remove (and any record it will
//!    rewrite) into its payload -- `crate::trash::<domain>`.
//! 2. [`Vault::keep_deleted`] it. **Before** the delete: a crash between the
//!    two leaves the record and its copy, which putting back overwrites with
//!    the same thing; the other order could lose it.
//! 3. Delete exactly as before.
//!
//! Each payload's [`TrashPayload::restore`] writes every record back under
//! its own id through the vault's ordinary saves (so search indexes it and
//! `wrote` is recorded), and [`TrashPayload::release`] lets go of anything
//! the entry was holding on to -- the file references a note's pictures
//! keep, so they are not cleaned up while the note could still come back.
//! Every kind has a delete-then-restore test that checks the vault reads back
//! as it did before the delete, so a delete that starts taking something new
//! with it fails until its payload keeps that too.

mod agent;
mod events;
mod health;
mod library;
mod notes;
mod tasks;

use super::Vault;
use crate::error::{Error, Result};
use crate::files::DEFAULT_TRASH_DAYS;
use crate::id::TrashId;
use crate::trash::{TrashEntry, TrashKind, TrashSummary, Trashed};
use jiff::{SignedDuration, Timestamp};

/// What each kind's payload does when it leaves Recently deleted.
pub(crate) trait TrashPayload {
    /// Write every record back under its own id. Overwrites a record of the
    /// same id that is there already: putting back twice is putting back once.
    fn restore(self, vault: &Vault) -> Result<()>;

    /// Let go of what the entry was holding on to, now that it will never be
    /// put back. Nothing, for most kinds.
    fn release(&self, vault: &Vault) -> Result<()> {
        let _ = vault;
        Ok(())
    }
}

impl TrashPayload for Trashed {
    fn restore(self, vault: &Vault) -> Result<()> {
        match self {
            Trashed::Note(p) => p.restore(vault),
            Trashed::Template(p) => p.restore(vault),
            Trashed::WritingAssist(p) => p.restore(vault),
            Trashed::Entry(p) => p.restore(vault),
            Trashed::Journal(p) => p.restore(vault),
            Trashed::Project(p) => p.restore(vault),
            Trashed::Task(p) => p.restore(vault),
            Trashed::Block(p) => p.restore(vault),
            Trashed::Goal(p) => p.restore(vault),
            Trashed::Area(p) => p.restore(vault),
            Trashed::Tracker(p) => p.restore(vault),
            Trashed::Reading(p) => p.restore(vault),
            Trashed::Memory(p) => p.restore(vault),
            Trashed::Skill(p) => p.restore(vault),
            Trashed::Routine(p) => p.restore(vault),
            Trashed::Conversation(p) => p.restore(vault),
            Trashed::Shelf(p) => p.restore(vault),
            Trashed::Item(p) => p.restore(vault),
            Trashed::Log(p) => p.restore(vault),
            Trashed::Album(p) => p.restore(vault),
            Trashed::Medication(p) => p.restore(vault),
            Trashed::Dose(p) => p.restore(vault),
            Trashed::Allergy(p) => p.restore(vault),
            Trashed::Condition(p) => p.restore(vault),
            Trashed::Lab(p) => p.restore(vault),
            Trashed::Meal(p) => p.restore(vault),
            Trashed::Food(p) => p.restore(vault),
            Trashed::Workout(p) => p.restore(vault),
            Trashed::MoneyCategory(p) => p.restore(vault),
            Trashed::MoneyRule(p) => p.restore(vault),
            Trashed::Event(p) => p.restore(vault),
        }
    }

    fn release(&self, vault: &Vault) -> Result<()> {
        match self {
            Trashed::Note(p) => p.release(vault),
            Trashed::Template(p) => p.release(vault),
            Trashed::WritingAssist(p) => p.release(vault),
            Trashed::Entry(p) => p.release(vault),
            Trashed::Journal(p) => p.release(vault),
            Trashed::Project(p) => p.release(vault),
            Trashed::Task(p) => p.release(vault),
            Trashed::Block(p) => p.release(vault),
            Trashed::Goal(p) => p.release(vault),
            Trashed::Area(p) => p.release(vault),
            Trashed::Tracker(p) => p.release(vault),
            Trashed::Reading(p) => p.release(vault),
            Trashed::Memory(p) => p.release(vault),
            Trashed::Skill(p) => p.release(vault),
            Trashed::Routine(p) => p.release(vault),
            Trashed::Conversation(p) => p.release(vault),
            Trashed::Shelf(p) => p.release(vault),
            Trashed::Item(p) => p.release(vault),
            Trashed::Log(p) => p.release(vault),
            Trashed::Album(p) => p.release(vault),
            Trashed::Medication(p) => p.release(vault),
            Trashed::Dose(p) => p.release(vault),
            Trashed::Allergy(p) => p.release(vault),
            Trashed::Condition(p) => p.release(vault),
            Trashed::Lab(p) => p.release(vault),
            Trashed::Meal(p) => p.release(vault),
            Trashed::Food(p) => p.release(vault),
            Trashed::Workout(p) => p.release(vault),
            Trashed::MoneyCategory(p) => p.release(vault),
            Trashed::MoneyRule(p) => p.release(vault),
            Trashed::Event(p) => p.release(vault),
        }
    }
}

impl Vault {
    /// Keep `payload` in Recently deleted, ahead of the delete that removes
    /// it -- step 2 of the module's contract. `title` is what a list shows;
    /// `detail` says what went with it ("with 5 tasks").
    ///
    /// `Ok(None)` when this vault's backend keeps no trash (the Markdown
    /// backend, the test store): the caller deletes as it always did. Any
    /// other failure is returned, and the caller must not delete.
    pub fn keep_deleted(
        &self,
        record_id: String,
        title: String,
        detail: Option<String>,
        payload: Trashed,
    ) -> Result<Option<TrashId>> {
        self.writable()?;
        let id = TrashId::new();
        let entry = TrashEntry {
            summary: TrashSummary {
                id,
                kind: payload.kind(),
                record_id,
                title,
                detail,
                deleted_at: Timestamp::now(),
                purge_at: None,
            },
            payload,
        };
        match self.write(|u| u.store.put_trashed(&entry)) {
            Ok(()) => Ok(Some(id)),
            Err(Error::Unsupported(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// How many days something stays in Recently deleted: the files trash's
    /// setting, one setting for both. `0` keeps everything until emptied.
    pub fn trash_retention_days(&self) -> u32 {
        self.files_settings().map(|s| s.trash_days).unwrap_or(DEFAULT_TRASH_DAYS)
    }

    /// Everything in Recently deleted, newest first, each with when the sweep
    /// will take it.
    pub fn trashed(&self) -> Result<Vec<TrashSummary>> {
        let days = self.trash_retention_days();
        let mut list = self.read(|u| u.store.list_trashed())?;
        if days > 0 {
            for s in &mut list {
                s.purge_at =
                    s.deleted_at.checked_add(SignedDuration::from_hours(24 * i64::from(days))).ok();
            }
        }
        Ok(list)
    }

    /// One entry, whole.
    pub fn trash_entry(&self, id: TrashId) -> Result<TrashEntry> {
        self.read(|u| u.store.get_trashed(id))
    }

    /// Put an entry back: every record it holds is written again under its
    /// own id, then the entry is forgotten. Returns what came back.
    ///
    /// An event on a synced calendar is not put back here -- it has to be
    /// made again on its server first; see
    /// `jatayu_service::accountcal::restore`.
    pub fn restore_trashed(&self, id: TrashId) -> Result<TrashSummary> {
        self.writable()?;
        let entry = self.trash_entry(id)?;
        let summary = entry.summary.clone();
        entry.payload.restore(self)?;
        self.write(|u| u.store.delete_trashed(id))?;
        Ok(summary)
    }

    /// Delete an entry for good, letting go of what it held.
    ///
    /// An entry that can no longer be read (a payload that stopped
    /// deserialising, a damaged row) is forgotten all the same, with nothing
    /// to release: it could never be put back, and keeping a sealed copy of
    /// what the person asked to delete for good is worse than leaving a file
    /// reference for the clean-up to find.
    pub fn delete_trashed(&self, id: TrashId) -> Result<()> {
        self.writable()?;
        match self.trash_entry(id) {
            Ok(entry) => entry.payload.release(self)?,
            Err(Error::NotFound { .. }) => return Ok(()),
            Err(e) => {
                tracing::warn!(error = %e, %id, "forgetting a deleted entry that cannot be read");
            }
        }
        self.write(|u| u.store.delete_trashed(id))
    }

    /// Delete each of `ids` for good, going on past one that fails so a single
    /// bad entry cannot hold up the rest. Returns how many went. Only when
    /// every one failed is an error returned (the first), so the caller sees a
    /// store that is wholly unwritable; single failures are logged.
    fn delete_each(&self, ids: &[TrashId]) -> Result<u64> {
        let mut gone = 0;
        let mut first_error = None;
        for id in ids {
            match self.delete_trashed(*id) {
                Ok(()) => gone += 1,
                Err(e) => {
                    tracing::warn!(error = %e, %id, "could not delete a deleted entry for good");
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if gone == 0 => Err(e),
            _ => Ok(gone),
        }
    }

    /// Delete everything in Recently deleted for good. Returns how many.
    pub fn empty_trash(&self) -> Result<u64> {
        let ids: Vec<TrashId> =
            self.read(|u| u.store.list_trashed())?.into_iter().map(|s| s.id).collect();
        self.delete_each(&ids)
    }

    /// The hourly sweep: delete for good whatever has been in Recently deleted
    /// longer than the retention period. Returns how many.
    pub fn purge_trash(&self, now: Timestamp) -> Result<u64> {
        self.writable()?;
        let days = self.trash_retention_days();
        if days == 0 {
            return Ok(0);
        }
        let Ok(cutoff) = now.checked_sub(SignedDuration::from_hours(24 * i64::from(days))) else {
            return Ok(0);
        };
        let ids = self.read(|u| u.store.trashed_before(cutoff))?;
        self.delete_each(&ids)
    }

    /// Whether this vault's backend keeps Recently deleted at all.
    pub fn keeps_trash(&self) -> bool {
        self.read(|u| Ok(u.store.keeps_trash())).unwrap_or(false)
    }
}

/// What a kind's own capture writes as its title when the record has none.
#[allow(dead_code)] // for the kinds whose records can be untitled
pub(crate) fn untitled(kind: TrashKind) -> String {
    format!("Untitled {}", kind.label().to_lowercase())
}
