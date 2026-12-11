//! The vault's side of [`crate::agent::changes`]: recording what the
//! assistant changed on its own, listing it, and undoing it.

use super::Vault;
use crate::agent::changes::{Change, ChangeDraft, ChangeQuery};
use crate::error::{Error, Result};
use crate::id::{ChangeId, RoutineRunId};

impl Vault {
    /// Records a change a tool has just made: stamps each record in
    /// `draft.before` and `draft.created` with its `updated_at` as it is now
    /// (`None` for one that is gone), and saves the [`Change`].
    pub fn record_change(
        &self,
        run_id: Option<RoutineRunId>,
        draft: ChangeDraft,
    ) -> Result<Change> {
        let _ = (run_id, draft);
        Err(Error::Invalid("changes are not built yet".into()))
    }

    /// Changes, newest first.
    pub fn changes(&self, query: &ChangeQuery) -> Result<Vec<Change>> {
        let _ = query;
        Err(Error::Invalid("changes are not built yet".into()))
    }

    /// Undoes a change: puts each before-image back and removes what it
    /// made. Refused as a whole, before anything is written, when one of its
    /// records has changed since (its `updated_at` is no longer the stamp)
    /// or it was already undone. Returns it, marked undone.
    pub fn undo_change(&self, id: ChangeId) -> Result<Change> {
        let _ = id;
        Err(Error::Invalid("changes are not built yet".into()))
    }

    /// Removes changes older than [`crate::agent::changes::CHANGE_DAYS`];
    /// returns how many.
    pub fn purge_changes(&self, now: jiff::Timestamp) -> Result<u64> {
        let _ = now;
        Err(Error::Invalid("changes are not built yet".into()))
    }
}
