//! The journal domain: journals, entries, blobs and housekeeping.
//!
//! This is [`JournalStore`], the trait every backend must implement. Each
//! optional domain has a file of its own beside this one -- `notes.rs`,
//! `tasks.rs`, `calendars.rs`, `library.rs`, `trackers.rs`, `purpose.rs`,
//! `routines.rs`, `agent.rs`, `accounts.rs` -- mirroring the split
//! `jatayu_core::store` already makes between the trait and its siblings.
//! Unnumbered and unlisted by count, because both go stale the release after
//! they are written.

use jatayu_core::error::{Error, Result};
use jatayu_core::id::{BlobId, EntryId, JournalId};
use jatayu_core::model::{Entry, EntrySummary, Journal};
use jatayu_core::purpose::Purpose;
use jatayu_core::record::RecordKind;
use jatayu_core::store::accounts::AccountStore;
use jatayu_core::store::agent::AgentStore;
use jatayu_core::store::calendars::CalendarStore;
use jatayu_core::store::library::LibraryStore;
use jatayu_core::store::notes::NoteStore;
use jatayu_core::store::proposals::ProposalStore;
use jatayu_core::store::purpose::PurposeStore;
use jatayu_core::store::routines::RoutineStore;
use jatayu_core::store::secrets::SecretStore;
use jatayu_core::store::tasks::TaskStore;
use jatayu_core::store::trackers::TrackerStore;
use jatayu_core::store::{
    BackendCapabilities, EntryQuery, IntegrityJob, JournalStore, SortOrder, StoreStats, journal_aad,
};

use crate::conn::{SqlExt, ToValue, Value, Where};
use crate::purpose::{forget_purposes, set_purpose};
use crate::record::Record;
use crate::{SqlStore, to_us, vals};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

impl Record for Journal {
    const TABLE: &'static str = "journals";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("sort_order", self.sort_order.to_value()),
            ("updated_us", to_us(self.updated_at).to_value()),
        ]
    }
}

/// Only used for [`SqlStore::get`]. `put_entry` keeps its own hand-written
/// `INSERT`, because an entry's row has a `summary` column beside `data`
/// that this crate's generic upsert cannot fill in -- sealing it needs the
/// store's cipher, and [`Record::columns`] is a method on the record alone.
/// Do not reach for [`SqlStore::upsert`] with this impl; it would insert a
/// row with no summary at all.
impl Record for Entry {
    const TABLE: &'static str = "entries";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("journal_id", self.journal_id.to_string().to_value()),
            ("local_date", self.local_date.to_string().to_value()),
            ("created_us", to_us(self.created_at).to_value()),
            ("updated_us", to_us(self.updated_at).to_value()),
            ("starred", self.starred.to_value()),
        ]
    }

    fn purpose_kind() -> Option<RecordKind> {
        Some(RecordKind::Entry)
    }

    fn purpose(&self) -> Option<&Purpose> {
        self.purpose.as_ref()
    }
}

impl JournalStore for SqlStore {
    fn backend(&self) -> &'static str {
        self.driver.backend_id()
    }

    fn backend_capabilities(&self) -> BackendCapabilities {
        SqlStore::backend_capabilities(self)
    }

    fn tasks(&self) -> Option<&dyn TaskStore> {
        Some(self)
    }

    fn calendars(&self) -> Option<&dyn CalendarStore> {
        Some(self)
    }

    fn library(&self) -> Option<&dyn LibraryStore> {
        Some(self)
    }

    fn trackers(&self) -> Option<&dyn TrackerStore> {
        Some(self)
    }

    fn purpose(&self) -> Option<&dyn PurposeStore> {
        Some(self)
    }

    fn notes(&self) -> Option<&dyn NoteStore> {
        Some(self)
    }

    fn routines(&self) -> Option<&dyn RoutineStore> {
        Some(self)
    }

    fn jobs(&self) -> Option<&dyn jatayu_core::store::jobs::JobStore> {
        Some(self)
    }

    fn writing(&self) -> Option<&dyn jatayu_core::store::writing::WritingStore> {
        Some(self)
    }

    fn proposals(&self) -> Option<&dyn ProposalStore> {
        Some(self)
    }

    fn agent(&self) -> Option<&dyn AgentStore> {
        Some(self)
    }

    fn secrets(&self) -> Option<&dyn SecretStore> {
        Some(self)
    }

    fn accounts(&self) -> Option<&dyn AccountStore> {
        Some(self)
    }

    fn mail(&self) -> Option<&dyn jatayu_core::store::mail::MailStore> {
        Some(self)
    }

    fn mail_packs(&self) -> Option<&dyn jatayu_core::packstore::PackStore> {
        Some(self)
    }

    fn meetings(&self) -> Option<&dyn jatayu_core::store::meetings::MeetingStore> {
        Some(self)
    }

    fn news(&self) -> Option<&dyn jatayu_core::store::news::NewsStore> {
        Some(self)
    }

    fn money(&self) -> Option<&dyn jatayu_core::store::money::MoneyStore> {
        Some(self)
    }

    fn screentime(&self) -> Option<&dyn jatayu_core::store::screentime::ScreenTimeStore> {
        Some(self)
    }

    fn files(&self) -> Option<&dyn jatayu_core::store::files::FilesStore> {
        Some(self)
    }

    fn health(&self) -> Option<&dyn jatayu_core::store::health::HealthStore> {
        Some(self)
    }

    fn profile(&self) -> Result<jatayu_core::profile::Profile> {
        self.read_profile()
    }

    fn put_profile(&self, profile: &jatayu_core::profile::Profile) -> Result<()> {
        self.write_profile(profile)
    }

    fn model_settings(&self) -> Result<Option<jatayu_core::llm::ModelSettings>> {
        self.read_model_settings()
    }

    fn put_model_settings(&self, settings: &jatayu_core::llm::ModelSettings) -> Result<()> {
        self.write_model_settings(settings)
    }

    fn backup_settings(&self) -> Result<Option<jatayu_core::backup::BackupSettings>> {
        self.read_backup_settings()
    }

    fn put_backup_settings(&self, settings: &jatayu_core::backup::BackupSettings) -> Result<()> {
        self.write_backup_settings(settings)
    }

    fn backup_status(&self) -> Result<Option<jatayu_core::backup::BackupStatus>> {
        self.read_backup_status()
    }

    fn put_backup_status(&self, status: &jatayu_core::backup::BackupStatus) -> Result<()> {
        self.write_backup_status(status)
    }

    fn karma_book(&self) -> Result<Option<jatayu_core::karma::KarmaBook>> {
        self.read_karma_book()
    }

    fn put_karma_book(&self, book: &jatayu_core::karma::KarmaBook) -> Result<()> {
        self.write_karma_book(book)
    }

    fn assistant_book(&self) -> Result<Option<jatayu_core::agent::proactive::AssistantBook>> {
        self.read_assistant_book()
    }

    fn put_assistant_book(
        &self,
        book: &jatayu_core::agent::proactive::AssistantBook,
    ) -> Result<()> {
        self.write_assistant_book(book)
    }

    fn setup_progress(&self) -> Result<Option<jatayu_core::setup::SetupProgress>> {
        self.read_setup_progress()
    }

    fn put_setup_progress(&self, progress: &jatayu_core::setup::SetupProgress) -> Result<()> {
        self.write_setup_progress(progress)
    }

    fn keeps_trash(&self) -> bool {
        true
    }

    fn put_trashed(&self, entry: &jatayu_core::trash::TrashEntry) -> Result<()> {
        self.write_trashed(entry)
    }

    fn get_trashed(&self, id: jatayu_core::id::TrashId) -> Result<jatayu_core::trash::TrashEntry> {
        self.read_trashed(id)
    }

    fn list_trashed(&self) -> Result<Vec<jatayu_core::trash::TrashSummary>> {
        self.read_trash_list()
    }

    fn delete_trashed(&self, id: jatayu_core::id::TrashId) -> Result<()> {
        self.forget_trashed(id)
    }

    fn trashed_before(&self, cutoff: jiff::Timestamp) -> Result<Vec<jatayu_core::id::TrashId>> {
        self.trash_ids_before(cutoff)
    }

    fn connection_settings(&self) -> Result<Option<jatayu_core::connection::ConnectionSettings>> {
        self.read_connection_settings()
    }

    fn put_connection_settings(
        &self,
        settings: &jatayu_core::connection::ConnectionSettings,
    ) -> Result<()> {
        self.write_connection_settings(settings)
    }

    fn connection_states(&self) -> Result<Option<jatayu_core::connection::ConnectionStates>> {
        self.read_connection_states()
    }

    fn put_connection_states(
        &self,
        states: &jatayu_core::connection::ConnectionStates,
    ) -> Result<()> {
        self.write_connection_states(states)
    }

    fn notice_settings(&self) -> Result<Option<jatayu_core::notice::NoticeSettings>> {
        self.read_notice_settings()
    }

    fn put_notice_settings(&self, settings: &jatayu_core::notice::NoticeSettings) -> Result<()> {
        self.write_notice_settings(settings)
    }

    fn notice_log(&self) -> Result<Option<jatayu_core::notice::NoticeLog>> {
        self.read_notice_log()
    }

    fn put_notice_log(&self, log: &jatayu_core::notice::NoticeLog) -> Result<()> {
        self.write_notice_log(log)
    }

    // ---- journals -------------------------------------------------------

    fn list_journals(&self) -> Result<Vec<Journal>> {
        let rows =
            self.read().records("SELECT id, data FROM journals ORDER BY sort_order, id", &[])?;
        self.collect(rows, journal_aad)
    }

    fn get_journal(&self, id: JournalId) -> Result<Journal> {
        self.get(id)
    }

    fn put_journal(&self, j: &Journal) -> Result<()> {
        self.upsert(j)
    }

    fn delete_journal(&self, id: JournalId) -> Result<()> {
        // The readings survive and are only detached, in the same
        // transaction as the journal's own row -- see
        // `TrackerStore::detach_readings_in` for why the two used to be
        // separate transactions and are not any more.
        //
        // They used to be deleted here, because a tracker was a field inside
        // the journal record about to go, so its numbers had no meaning
        // without it. Trackers are vault records now: a reading belongs to
        // the tracker, and the journal is only where it was ticked.
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        self.detach_readings_in_tx(tx.as_mut(), id)?;

        let args = vals![id.to_string()];
        let doomed: Vec<String> = tx
            .query("SELECT id FROM entries WHERE journal_id = ?1", &args)?
            .into_iter()
            .map(|r| r.text(0))
            .collect::<Result<_>>()?;
        tx.execute("DELETE FROM entries WHERE journal_id = ?1", &args)?;
        tx.execute("DELETE FROM journals WHERE id = ?1", &args)?;
        forget_purposes(tx.as_mut(), RecordKind::Entry, &doomed)?;
        tx.commit()
    }

    // ---- entries --------------------------------------------------------

    fn list_entries(&self, query: &EntryQuery) -> Result<Vec<EntrySummary>> {
        // Push down what the indexes can answer. Two things cannot be pushed
        // down, because they live inside the sealed payload:
        //
        //   * tag filtering  - tags are encrypted
        //   * title ordering - titles are encrypted
        //
        // When either is in play we fetch the filtered set and finish in
        // memory via `EntryQuery::apply`, which is the same code path the
        // other backends use, so results stay identical across backends.
        let needs_memory_pass = !query.tags.is_empty() || query.sort == SortOrder::TitleAsc;

        let mut w = Where::new();
        if let Some(j) = query.journal_id {
            w = w.eq("journal_id", j.to_string());
        }
        if let Some(j) = query.not_journal {
            w = w.ne("journal_id", j.to_string());
        }
        if let Some(from) = query.from {
            w = w.gte("local_date", from.to_string());
        }
        if let Some(to) = query.to {
            w = w.lte("local_date", to.to_string());
        }
        if let Some(starred) = query.starred {
            w = w.eq("starred", starred);
        }
        let (where_sql, args) = w.finish();
        let mut sql = format!("SELECT id, summary FROM entries WHERE {where_sql}");

        if !needs_memory_pass {
            // The chosen sort and nothing before it. The entry list used to
            // put `pinned DESC` first, and no longer does -- see
            // `jatayu_core::store::sort_summaries`, which is the in-memory
            // pass this has to agree with exactly.
            self.page(
                &mut sql,
                match query.sort {
                    SortOrder::DateDesc => "local_date DESC, created_us DESC",
                    SortOrder::DateAsc => "local_date ASC, created_us ASC",
                    SortOrder::UpdatedDesc => "updated_us DESC",
                    SortOrder::CreatedDesc => "created_us DESC",
                    SortOrder::TitleAsc => unreachable!("handled by the in-memory pass"),
                },
                query.limit,
                query.offset,
            );
        }

        let rows = self.read().records(&sql, &args)?;
        let mut out = Vec::with_capacity(rows.len());
        for (id, sealed) in rows {
            let id = EntryId::parse(&id).map_err(|e| Error::Invalid(e.to_string()))?;
            out.push(self.open_summary(id, &sealed)?);
        }

        Ok(if needs_memory_pass { query.apply(out) } else { out })
    }

    fn count_entries_in(&self, journal: JournalId) -> Result<u64> {
        let n = self.read().scalar_i64(
            "SELECT COUNT(*) FROM entries WHERE journal_id = ?1",
            &vals![journal.to_string()],
        )?;
        Ok(n.max(0) as u64)
    }

    fn get_entry(&self, id: EntryId) -> Result<Entry> {
        self.get(id)
    }

    fn put_entry(&self, e: &Entry) -> Result<()> {
        let (data, summary) = self.seal_entry(e)?;
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        tx.execute(
            "INSERT INTO entries
                (id, journal_id, local_date, created_us, updated_us, starred, data, summary)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (id) DO UPDATE SET
                journal_id = ?2, local_date = ?3, created_us = ?4, updated_us = ?5,
                starred = ?6, data = ?7, summary = ?8",
            &vals![
                e.id.to_string(),
                e.journal_id.to_string(),
                e.local_date.to_string(),
                to_us(e.created_at),
                to_us(e.updated_at),
                e.starred,
                data,
                summary,
            ],
        )?;
        set_purpose(tx.as_mut(), RecordKind::Entry, &e.id.to_string(), e.purpose.as_ref())?;
        tx.commit()
    }

    /// One statement, so the check and the write cannot be separated.
    ///
    /// The shared default in `jatayu_core::store` reads, compares and then
    /// writes, which leaves a window another *process* can slip through --
    /// and cross-process is exactly the case this guards. Both forms below
    /// are conditional in SQL and report the conflict from the row count, so
    /// there is no window at all.
    fn put_entry_if(&self, e: &Entry, expect: Option<jiff::Timestamp>) -> Result<()> {
        let (data, summary) = self.seal_entry(e)?;

        // The check and the write stay one statement; the transaction around
        // them is here only so the pointer index cannot land without the row
        // it indexes, or survive a write that lost the race.
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        let changed = match expect {
            // Updating: only if `updated_us` is still what the caller read.
            // A row that has moved on, or has been deleted, matches nothing
            // and changes nothing.
            Some(want) => tx.execute(
                "UPDATE entries SET
                    journal_id = ?2, local_date = ?3, created_us = ?4, updated_us = ?5,
                    starred = ?6, data = ?7, summary = ?8
                 WHERE id = ?1 AND updated_us = ?9",
                &vals![
                    e.id.to_string(),
                    e.journal_id.to_string(),
                    e.local_date.to_string(),
                    to_us(e.created_at),
                    to_us(e.updated_at),
                    e.starred,
                    data,
                    summary,
                    to_us(want),
                ],
            )?,
            // Creating: `DO NOTHING` turns the primary-key clash into zero
            // rows rather than an error, so both branches report a conflict
            // the same way.
            None => tx.execute(
                "INSERT INTO entries
                    (id, journal_id, local_date, created_us, updated_us,
                     starred, data, summary)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT (id) DO NOTHING",
                &vals![
                    e.id.to_string(),
                    e.journal_id.to_string(),
                    e.local_date.to_string(),
                    to_us(e.created_at),
                    to_us(e.updated_at),
                    e.starred,
                    data,
                    summary,
                ],
            )?,
        };

        if changed == 0 {
            // Dropped without committing, so the losing writer leaves no
            // trace at all -- including in the pointer table.
            return Err(Error::Conflict { kind: "entry" });
        }
        set_purpose(tx.as_mut(), RecordKind::Entry, &e.id.to_string(), e.purpose.as_ref())?;
        tx.commit()
    }

    fn delete_entry(&self, id: EntryId) -> Result<()> {
        // Readings survive the entry they were logged beside, and are
        // detached from it rather than deleted with it, in the same
        // transaction as the entry's own row. Deleting the paragraph you
        // wrote about a run does not undo the run, and the number is the
        // part a year of charts is made of. What must not survive is the
        // *pointer*: a reading naming an entry that is gone is a link the
        // next feature to follow it would trip over.
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        self.detach_readings_from(tx.as_mut(), id)?;
        tx.execute("DELETE FROM entries WHERE id = ?1", &vals![id.to_string()])?;
        forget_purposes(tx.as_mut(), RecordKind::Entry, &[id.to_string()])?;
        tx.commit()
    }

    fn all_entries(&self) -> Result<Vec<Entry>> {
        let rows = self.read().records(
            "SELECT id, data FROM entries ORDER BY local_date DESC, created_us DESC",
            &[],
        )?;
        let open = |(id, sealed): &(String, Vec<u8>)| -> Result<Entry> {
            let id = EntryId::parse(id).map_err(|e| Error::Invalid(e.to_string()))?;
            self.open_entry(id, sealed)
        };
        open_in_parallel(&rows, open)
    }

    // ---- blobs ----------------------------------------------------------
    //
    // Where these land depends on the backend, not on the domain: a local
    // database keeps them in files beside itself and a remote one keeps them
    // in a table, because attachments on one laptop are not in a vault two
    // machines share. Both hold the same sealed bytes. See `blobs.rs`.

    fn put_blob(&self, bytes: &[u8]) -> Result<BlobId> {
        self.blob_put(bytes)
    }

    fn put_blob_file(&self, path: &std::path::Path) -> Result<BlobId> {
        self.blob_put_file(path)
    }

    fn get_blob(&self, id: BlobId) -> Result<Vec<u8>> {
        self.blob_get(id)
    }

    fn blob_len(&self, id: BlobId) -> Result<u64> {
        SqlStore::blob_len(self, id)
    }

    fn get_blob_range(&self, id: BlobId, offset: u64, len: u64) -> Result<Vec<u8>> {
        self.blob_range(id, offset, len)
    }

    fn has_blob(&self, id: BlobId) -> Result<bool> {
        self.blob_has(id)
    }

    fn blob_age(&self, id: BlobId) -> Result<Option<std::time::Duration>> {
        SqlStore::blob_age(self, id)
    }

    fn delete_blob(&self, id: BlobId) -> Result<()> {
        self.blob_delete(id)
    }

    fn list_blobs(&self) -> Result<Vec<BlobId>> {
        self.blob_list()
    }

    // ---- housekeeping ---------------------------------------------------

    fn stats(&self) -> Result<StoreStats> {
        let counts = self.counts()?;
        let (blobs, blob_bytes) = self.blob_stats()?;
        Ok(StoreStats { blobs, blob_bytes, ..counts })
    }

    /// The two counts alone. `stats` adds the media figures, which for a
    /// local vault means a look at every file in the media folder.
    fn counts(&self) -> Result<StoreStats> {
        let (journals, entries) = {
            let mut conn = self.read();
            (
                conn.scalar_i64("SELECT COUNT(*) FROM journals", &[])?,
                conn.scalar_i64("SELECT COUNT(*) FROM entries", &[])?,
            )
        };
        Ok(StoreStats {
            journals: journals as u64,
            entries: entries as u64,
            blobs: 0,
            blob_bytes: 0,
            assistant_entries: 0,
        })
    }

    fn flush(&self) -> Result<()> {
        let mut conn = self.write();
        self.driver.flush(conn.as_mut())
    }

    fn check_integrity(&self) -> Result<Vec<String>> {
        let mut conn = self.write();
        self.driver.check_integrity(conn.as_mut())
    }

    fn background_integrity_check(&self, cancel: Arc<AtomicBool>) -> Result<Option<IntegrityJob>> {
        self.driver.background_integrity_check(cancel)
    }

    fn snapshot(&self, dir: &std::path::Path) -> Result<()> {
        let mut conn = self.write();
        self.driver.snapshot(conn.as_mut(), &self.root, dir)
    }

    fn backup_job(&self) -> Result<jatayu_core::backup::BackupJob> {
        self.driver.backup_job(&self.root)
    }
}

/// Below this many rows, decrypting them one after another is quicker than
/// starting threads to share the work.
const PARALLEL_FROM: usize = 64;
/// The most threads one read shares its rows between.
const MAX_THREADS: usize = 8;

/// `open` over every row, in order, the rows shared between a few threads.
///
/// Every entry is decrypted and parsed on each unlock, to build the search
/// index, and that is the part of `all_entries` that takes the time. The
/// answer is exactly the sequential one: the same order, and the first
/// failing row's error, because each thread takes a run of consecutive rows
/// and the runs are joined back in order.
fn open_in_parallel<R: Sync, T: Send>(
    rows: &[R],
    open: impl Fn(&R) -> Result<T> + Sync,
) -> Result<Vec<T>> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS);
    if rows.len() < PARALLEL_FROM || threads < 2 {
        return rows.iter().map(&open).collect();
    }
    enum Run<'s, T> {
        Opened(Result<Vec<T>>),
        Opening(std::thread::ScopedJoinHandle<'s, Result<Vec<T>>>),
    }
    let length = rows.len().div_ceil(threads);
    let open = &open;
    std::thread::scope(|scope| {
        let runs: Vec<Run<'_, T>> = rows
            .chunks(length)
            .map(|run| {
                let work = move || run.iter().map(open).collect::<Result<Vec<T>>>();
                // A thread that cannot be had is a run opened here instead.
                match std::thread::Builder::new().spawn_scoped(scope, work) {
                    Ok(thread) => Run::Opening(thread),
                    Err(_) => Run::Opened(work()),
                }
            })
            .collect();
        let mut out = Vec::with_capacity(rows.len());
        for run in runs {
            let opened = match run {
                Run::Opened(opened) => opened,
                Run::Opening(thread) => {
                    thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                }
            };
            out.extend(opened?);
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_opened_in_parallel_come_back_in_order_with_the_first_error() {
        let rows: Vec<u32> = (0..1000).collect();
        let doubled = open_in_parallel(&rows, |n| Ok(n * 2)).unwrap();
        assert_eq!(doubled, rows.iter().map(|n| n * 2).collect::<Vec<_>>());

        let failed = open_in_parallel(&rows, |n| {
            if *n == 300 || *n == 900 { Err(Error::Invalid(format!("row {n}"))) } else { Ok(*n) }
        });
        assert_eq!(failed.unwrap_err().to_string(), Error::Invalid("row 300".into()).to_string());

        let few: Vec<u32> = (0..3).collect();
        assert_eq!(open_in_parallel(&few, |n| Ok(*n)).unwrap(), few);
    }
}
