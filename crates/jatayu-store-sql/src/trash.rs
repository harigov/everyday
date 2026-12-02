//! Recently deleted -- see `jatayu_core::trash`.
//!
//! One table. In the clear: the entry's id and when it was deleted, which is
//! what the sweep is queried by. Sealed, each on its own: the summary a list
//! shows (kind, title, what went with it) and the payload that puts it back.
//! A database can therefore say that something was deleted on Tuesday --
//! never what.

use jatayu_core::error::{Error, Result};
use jatayu_core::id::TrashId;
use jatayu_core::trash::{TrashEntry, TrashSummary, Trashed, trash_aad, trash_summary_aad};
use jiff::Timestamp;

use crate::conn::Sql;
use crate::{SqlStore, to_us, vals};

impl SqlStore {
    pub(crate) fn write_trashed(&self, entry: &TrashEntry) -> Result<()> {
        let id = entry.summary.id;
        let summary = self.seal(&trash_summary_aad(id), &entry.summary)?;
        let data = self.seal(&trash_aad(id), &entry.payload)?;
        let mut conn = self.write();
        conn.execute(
            "INSERT INTO trash (id, deleted_us, summary, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (id) DO UPDATE SET deleted_us = ?2, summary = ?3, data = ?4",
            &vals![id.to_string(), to_us(entry.summary.deleted_at), summary, data],
        )?;
        Ok(())
    }

    pub(crate) fn read_trashed(&self, id: TrashId) -> Result<TrashEntry> {
        let rows = self
            .read()
            .query("SELECT summary, data FROM trash WHERE id = ?1", &vals![id.to_string()])?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| Error::NotFound { kind: "deleted item", id: id.to_string() })?;
        let summary: TrashSummary = self.unseal(&trash_summary_aad(id), &row.bytes(0)?)?;
        let payload: Trashed = self.unseal(&trash_aad(id), &row.bytes(1)?)?;
        Ok(TrashEntry { summary, payload })
    }

    pub(crate) fn read_trash_list(&self) -> Result<Vec<TrashSummary>> {
        let rows = self
            .read()
            .query("SELECT id, summary FROM trash ORDER BY deleted_us DESC, id DESC", &[])?;
        // One entry that no longer opens -- a summary sealed under a key since
        // replaced, a row damaged on disk -- is left out rather than failing
        // the whole list, so Recently deleted still shows what does open and
        // the sweep (which reads ids apart from summaries) still lets it go.
        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let Ok(id) = row.text(0)?.parse::<TrashId>() else { continue };
            match self.unseal::<TrashSummary>(&trash_summary_aad(id), &row.bytes(1)?) {
                Ok(summary) => list.push(summary),
                Err(e) => {
                    tracing::warn!(%id, error = %e, "trash: an entry's summary does not open")
                }
            }
        }
        Ok(list)
    }

    pub(crate) fn forget_trashed(&self, id: TrashId) -> Result<()> {
        self.write().execute("DELETE FROM trash WHERE id = ?1", &vals![id.to_string()])?;
        Ok(())
    }

    pub(crate) fn trash_ids_before(&self, cutoff: Timestamp) -> Result<Vec<TrashId>> {
        let rows = self.read().query(
            "SELECT id FROM trash WHERE deleted_us <= ?1 ORDER BY deleted_us, id",
            &vals![to_us(cutoff)],
        )?;
        rows.into_iter()
            .map(|row| row.text(0)?.parse().map_err(|e| Error::Invalid(format!("{e}"))))
            .collect()
    }
}
