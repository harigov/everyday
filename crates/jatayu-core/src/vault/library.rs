//! Shelves, the things on them, and the log of what you did with them.
//!
//! The fourth domain, on exactly the terms of the second and third:
//! everything goes through [`Vault::with_library`], which fails with
//! `unsupported` on a backend that holds journals only.
//!
//! Note the same division of labour the calendar makes. This layer takes
//! a `SearchResult` -- something already fetched and already parsed --
//! never a query to run: the core has no socket, and
//! `crate::websearch` is built so that stays true. What the core owns is
//! the part worth testing, which is what a result does to an item once it
//! arrives.

use super::Vault;
use super::session::Domain;
use crate::error::{Error, Result};
use crate::files::{FileOrigin, RefKind, RefOwner};
use crate::id::{FileId, ItemId, KindId, LogId};
use crate::library::{
    CONTACT_SLUG, Item, ItemStatus, Kind, KindCount, LibraryStats, LogEntry, default_kinds,
    upgrade_kinds,
};
use crate::record::RecordKind;
use crate::store::library::{ItemQuery, LibraryStore, LogQuery};

impl Vault {
    /// Does this vault's backend store a library?
    pub fn supports_library(&self) -> bool {
        self.with_library(|_| Ok(())).is_ok()
    }

    pub(super) fn with_library<T>(
        &self,
        f: impl FnOnce(&dyn LibraryStore) -> Result<T>,
    ) -> Result<T> {
        self.with_domain(Domain::Library, |s| s.library().map(f))
    }

    pub fn kinds(&self) -> Result<Vec<Kind>> {
        self.with_library(|l| {
            let mut kinds = l.list_kinds()?;
            kinds.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| a.name.cmp(&b.name)));
            Ok(kinds)
        })
    }

    pub fn kind(&self, id: KindId) -> Result<Kind> {
        self.with_library(|l| l.get_kind(id))
    }

    pub fn save_kind(&self, kind: &Kind) -> Result<()> {
        self.writable()?;
        if kind.name.trim().is_empty() {
            return Err(Error::Invalid("a shelf needs a name".into()));
        }
        if kind.slug.trim().is_empty() {
            return Err(Error::Invalid("a shelf needs a short name to look things up by".into()));
        }
        self.with_library(|l| l.put_kind(kind))?;
        self.wrote(RecordKind::Kind, kind.id);
        Ok(())
    }

    /// Delete the shelf, everything on it and every log row those items had.
    /// Only the shelf itself is recorded as touched -- the cascade has no
    /// ids in hand here to name individually. The files its items referred to
    /// are forgotten by them, though: the ids are read first, since the
    /// cascade leaves nothing to read them from afterwards.
    ///
    /// The shelf, its items and their logs are kept in Recently deleted first.
    pub fn delete_kind(&self, id: KindId) -> Result<()> {
        self.writable()?;
        self.keep_deleted_shelf(id)?;
        let items = self.with_library(|l| {
            // Housekeeping, not the deletion: a shelf that cannot be listed
            // is still deleted, and the references are for a rebuild to put
            // right.
            let items: Vec<ItemId> = match l.list_items(&ItemQuery::on_shelf(id)) {
                Ok(items) => items.into_iter().map(|i| i.id).collect(),
                Err(e) => {
                    tracing::warn!(error = %e, "could not list a shelf's items before deleting it");
                    Vec::new()
                }
            };
            l.delete_kind(id)?;
            Ok(items)
        })?;
        for item in items {
            self.drop_file_refs(RefOwner::new(RefKind::Item, item));
        }
        self.wrote(RecordKind::Kind, id);
        Ok(())
    }

    /// Put the built-in shelves in an empty library, or bring an existing
    /// one's up to date. Returns how many shelves were written.
    ///
    /// Called on unlock rather than at creation, which is what makes it work
    /// for the vault somebody already had before this app existed: the
    /// library appears on their next launch with shelves in it rather than
    /// as an empty screen with a "make a category" button.
    ///
    /// The emptiness test is deliberately "no kinds at all", not "no kind
    /// with this slug". Somebody who deletes the Movies shelf has said
    /// something, and an application that puts it back every time it starts
    /// is an application that is arguing.
    ///
    /// A library that already has shelves gets [`upgrade_kinds`] instead,
    /// which renames and adds what later releases changed, once.
    pub fn seed_library(&self) -> Result<usize> {
        if !self.supports_library() || !self.is_writable() {
            return Ok(0);
        }
        self.with_library(|l| {
            let existing = l.list_kinds()?;
            if !existing.is_empty() {
                let upgraded = upgrade_kinds(existing);
                for kind in &upgraded {
                    l.put_kind(kind)?;
                }
                return Ok(upgraded.len());
            }
            let seeds = default_kinds();
            for kind in &seeds {
                l.put_kind(kind)?;
            }
            Ok(seeds.len())
        })
    }

    pub fn items(&self, query: &ItemQuery) -> Result<Vec<Item>> {
        self.with_library(|l| l.list_items(query))
    }

    pub fn item(&self, id: ItemId) -> Result<Item> {
        self.with_library(|l| l.get_item(id))
    }

    /// The items that have `file` among their files, found through the files'
    /// references table rather than by reading every item: what a reader that
    /// reports where somebody is in a book asks on every page turn.
    ///
    /// An owner the table names that is no longer there, or no longer names
    /// the file (the table is kept up by saves, and can be a row behind a
    /// record removed some other way), is left out.
    pub fn items_with_file(&self, file: FileId) -> Result<Vec<Item>> {
        let owners = self.with_files(|s| s.refs_to(file))?;
        let mut items = Vec::new();
        for owner in owners.into_iter().filter(|o| o.kind == RefKind::Item) {
            let Ok(id) = ItemId::parse(&owner.id) else { continue };
            match self.item(id) {
                Ok(item) if item.files.contains(&file) => items.push(item),
                Ok(_) | Err(Error::NotFound { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(items)
    }

    pub fn save_item(&self, item: &Item) -> Result<()> {
        self.writable()?;
        if item.title.trim().is_empty() {
            return Err(Error::Invalid("an item needs a title".into()));
        }
        // A rating is stored out of a hundred. Anything above that is a
        // caller that has not read `library::from_stars`, and silently
        // clamping it would hide the bug rather than the number.
        if item.rating.is_some_and(|r| r > 100) {
            return Err(Error::Invalid("a rating runs from 0 to 100".into()));
        }
        self.refuse_health_files(std::slice::from_ref(item))?;
        // An item on a shelf that does not exist has no fields, no verbs and
        // nowhere to be drawn. Checked here rather than by a foreign key so
        // that every backend enforces it, including the ones that have no
        // such thing.
        self.with_library(|l| {
            l.get_kind(item.kind_id)?;
            l.put_item(item)
        })?;
        self.track_item_files(item);
        self.wrote(RecordKind::Item, item.id);
        Ok(())
    }

    /// One write for many items: a re-ordered shelf, or a bulk status change.
    pub fn save_items(&self, items: &[Item]) -> Result<()> {
        self.writable()?;
        if let Some(bad) = items.iter().find(|i| i.title.trim().is_empty()) {
            return Err(Error::Invalid(format!("item {} has no title", bad.id)));
        }
        self.refuse_health_files(items)?;
        self.with_library(|l| l.put_items(items))?;
        for item in items {
            self.track_item_files(item);
            self.wrote(RecordKind::Item, item.id);
        }
        Ok(())
    }

    /// Delete the item and its whole log, and forget the files it referred to.
    /// Only the item itself is recorded as touched -- the cascade has no ids in
    /// hand here to name individually.
    ///
    /// The item and its log are kept in Recently deleted first; the files
    /// are not touched, and are held by it again once it is put back.
    pub fn delete_item(&self, id: ItemId) -> Result<()> {
        self.writable()?;
        self.keep_deleted_item(id)?;
        self.with_library(|l| l.delete_item(id))?;
        self.drop_file_refs(RefOwner::new(RefKind::Item, id));
        self.wrote(RecordKind::Item, id);
        Ok(())
    }

    /// Keep a shelf, everything on it and every log row those items had in
    /// Recently deleted, ahead of the delete that removes them. A shelf that
    /// is not there, or cannot be read, keeps nothing and is deleted as ever.
    fn keep_deleted_shelf(&self, id: KindId) -> Result<()> {
        use crate::trash::{Trashed, library::TrashedShelf};
        let Ok(shelf) = self.kind(id) else { return Ok(()) };
        let items = self.items(&ItemQuery::on_shelf(id))?;
        let mut logs = Vec::new();
        for item in &items {
            logs.extend(self.logs(&LogQuery::for_item(item.id))?);
        }
        let detail = match (items.len(), logs.len()) {
            (0, _) => None,
            (n, 0) => Some(format!("with {n} {}", if n == 1 { "item" } else { "items" })),
            (n, l) => Some(format!(
                "with {n} {} and {l} log {}",
                if n == 1 { "item" } else { "items" },
                if l == 1 { "entry" } else { "entries" }
            )),
        };
        let title = if shelf.name.trim().is_empty() {
            super::trash::untitled(crate::trash::TrashKind::Shelf)
        } else {
            shelf.name.clone()
        };
        self.keep_deleted(
            id.to_string(),
            title,
            detail,
            Trashed::Shelf(TrashedShelf { shelf, items, logs }),
        )?;
        Ok(())
    }

    /// The same for one item and its log.
    fn keep_deleted_item(&self, id: ItemId) -> Result<()> {
        use crate::trash::{Trashed, library::TrashedItem};
        let Ok(item) = self.item(id) else { return Ok(()) };
        let logs = self.logs(&LogQuery::for_item(id))?;
        let detail = match logs.len() {
            0 => None,
            1 => Some("and 1 log entry".to_string()),
            n => Some(format!("and {n} log entries")),
        };
        let title = if item.title.trim().is_empty() {
            super::trash::untitled(crate::trash::TrashKind::Item)
        } else {
            item.title.clone()
        };
        self.keep_deleted(
            id.to_string(),
            title,
            detail,
            Trashed::Item(TrashedItem { item, logs }),
        )?;
        Ok(())
    }

    /// The same for one log row, named by the item it hangs from and what it
    /// recorded.
    fn keep_deleted_log(&self, id: LogId) -> Result<()> {
        use crate::trash::{Trashed, library::TrashedLog};
        let Ok(log) = self.log(id) else { return Ok(()) };
        let item = self.item(log.item_id).map(|i| i.title).unwrap_or_default();
        let title = match item.trim() {
            "" => format!("Log entry, {}", log.date),
            item => format!("{item}: {}, {}", log.event.as_str(), log.date),
        };
        self.keep_deleted(id.to_string(), title, None, Trashed::Log(TrashedLog { log }))?;
        Ok(())
    }

    /// Record that `item` refers to exactly the files it names. A file the
    /// catalog does not hold stays in [`Item::files`] -- it may be a file
    /// still arriving from another device -- and is not referenced, as
    /// [`Vault::set_file_refs`] has it.
    fn track_item_files(&self, item: &Item) {
        self.track_file_refs(RefOwner::new(RefKind::Item, item.id), item.files.iter().copied());
    }

    /// Refuse an item that names one of Health's files.
    ///
    /// A clinical document's page or a meal's photograph is reached through
    /// Health, under Health's own gates, and a shelf is not one of them: a
    /// book with a lab report as its file would be that report open in the
    /// reader, and held there by a reference that stops Health letting go of
    /// it. Checked on every save, so no client has to remember to.
    ///
    /// A file that is not in the catalog is let through, as everything else
    /// about it is, and so is a backend that keeps no catalog.
    fn refuse_health_files(&self, items: &[Item]) -> Result<()> {
        let named: Vec<FileId> = items.iter().flat_map(|i| i.files.iter().copied()).collect();
        if named.is_empty() {
            return Ok(());
        }
        let held = match self.with_files(|s| s.get_files(&named)) {
            Ok(held) => held,
            Err(Error::Unsupported(_)) => return Ok(()),
            Err(e) => return Err(e),
        };
        match held.iter().find(|f| f.origin == FileOrigin::Health) {
            Some(file) => Err(Error::Invalid(format!(
                "{} is one of Health's files, which a library item cannot hold",
                file.name
            ))),
            None => Ok(()),
        }
    }

    pub fn logs(&self, query: &LogQuery) -> Result<Vec<LogEntry>> {
        self.with_library(|l| l.list_logs(query))
    }

    pub fn log(&self, id: LogId) -> Result<LogEntry> {
        self.with_library(|l| l.get_log(id))
    }

    pub fn save_log(&self, log: &LogEntry) -> Result<()> {
        self.writable()?;
        if log.rating.is_some_and(|r| r > 100) {
            return Err(Error::Invalid("a rating runs from 0 to 100".into()));
        }
        // The same argument as `save_item`: a log row pointing at nothing is
        // a date with no sentence attached.
        self.with_library(|l| {
            l.get_item(log.item_id)?;
            l.put_log(log)
        })?;
        self.wrote(RecordKind::Log, log.id);
        Ok(())
    }

    pub fn delete_log(&self, id: LogId) -> Result<()> {
        self.writable()?;
        self.keep_deleted_log(id)?;
        // A row something other than the person wrote, deleted, is that thing
        // being told it was wrong. See `KeepInTouch::dismissed`.
        if let Ok(log) = self.log(id)
            && log.source.is_some()
        {
            self.dismiss_catch_up(&log)?;
        }
        self.with_library(|l| l.delete_log(id))?;
        self.wrote(RecordKind::Log, id);
        Ok(())
    }

    /// Counts for the library sidebar, as of the calendar year `year`.
    ///
    /// One pass over the items and one over the year's completions, done in
    /// the core rather than in the interface for the reason `task_stats` is:
    /// a sidebar counting the rows it happens to be showing says "3" for a
    /// shelf of four hundred.
    pub fn library_stats(&self, year: i16) -> Result<LibraryStats> {
        self.with_library(|l| {
            let kinds = l.list_kinds()?;
            let items = l.list_items(&ItemQuery::default())?;

            let mut stats = LibraryStats {
                kinds: kinds.len() as u64,
                items: items.len() as u64,
                ..Default::default()
            };
            let mut rated_total: u64 = 0;
            let mut by_kind: std::collections::BTreeMap<KindId, KindCount> = kinds
                .iter()
                .map(|k| (k.id, KindCount { kind_id: k.id, ..Default::default() }))
                .collect();

            for item in &items {
                match item.status {
                    ItemStatus::Wishlist => stats.wishlist += 1,
                    ItemStatus::Active => stats.active += 1,
                    ItemStatus::Done => stats.done += 1,
                    _ => {}
                }
                if let Some(rating) = item.rating {
                    stats.rated += 1;
                    rated_total += u64::from(rating);
                }
                // An item whose shelf has been deleted under it is counted in
                // the totals and in no shelf, which is honest: it is still in
                // the vault, and the sidebar has nowhere to put it.
                if let Some(count) = by_kind.get_mut(&item.kind_id) {
                    count.items += 1;
                    if item.status.is_open() {
                        count.open += 1;
                    }
                    if item.status == ItemStatus::Active {
                        count.active += 1;
                    }
                }
            }

            stats.mean_rating =
                (stats.rated > 0).then(|| (rated_total / stats.rated).min(100) as u8);

            let (from, to) = (jiff::civil::date(year, 1, 1), jiff::civil::date(year, 12, 31));
            // People are not something anybody gets through: a catch-up is a
            // completion to the log, and no answer to "what did I finish".
            let people: std::collections::BTreeSet<ItemId> = {
                let shelf = kinds.iter().find(|k| k.slug == CONTACT_SLUG).map(|k| k.id);
                items.iter().filter(|i| Some(i.kind_id) == shelf).map(|i| i.id).collect()
            };
            stats.finished_this_year = l
                .list_logs(&LogQuery::completions(from, to))?
                .iter()
                .filter(|log| !people.contains(&log.item_id))
                .count() as u64;

            // Sidebar order, so the interface can render the counts against
            // the shelves without a join.
            let mut counts: Vec<KindCount> = by_kind.into_values().collect();
            let order: std::collections::BTreeMap<KindId, (i32, String)> =
                kinds.iter().map(|k| (k.id, (k.sort_order, k.name.clone()))).collect();
            counts.sort_by(|a, b| order.get(&a.kind_id).cmp(&order.get(&b.kind_id)));
            stats.by_kind = counts;
            Ok(stats)
        })
    }
}
