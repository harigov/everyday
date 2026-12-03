//! Finding or making the item a file belongs to, and writing it.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jatayu_core::Vault;
use jatayu_core::documents::{DocFormat, Reading};
use jatayu_core::files::{
    FileEntry, FileFilter, FileOrigin, FileQuery, FileStatus, FileUpdate, PropValue, StatusFilter,
};
use jatayu_core::id::{FileId, ItemId, KindId};
use jatayu_core::library::catalogue::{
    CATALOGUED_PROPERTY, PART_PROPERTY, Part, Shelf, Shelved, Shelving, WORK_PROPERTY, Work,
    fill_in, is_work, new_item, part_from_name, part_mark, part_of_mark, place, seen_mark,
    shelf_for, wants_mark,
};
use jatayu_core::library::{
    Item, Kind, doi_in, item_from_document, item_from_media, shelf_for_document, shelf_for_media,
};
use jatayu_core::store::library::ItemQuery;

use super::look::{Cover, LookFor, Looked, look};
use crate::documents::DocumentsState;
use crate::error::{CommandError, CommandResult, codes};

/// Every write of an item and its files goes one at a time, in the whole
/// process: the pass and a request each keep their own cache of the shelves,
/// and two writes to one item that each started from a read of it would
/// lose one.
static WRITING: Mutex<()> = Mutex::new(());

/// How long a shelf read by the pass is trusted: after that, a new item for a
/// work is looked for again before it is written, because somebody may have
/// added the work from a search while the pass was busy.
const SHELF_FRESH: Duration = Duration::from_secs(60);

/// How many files are read in one query.
const FILE_BATCH: usize = 200;

/// Who is putting the file on a shelf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// The pass, by itself: only on the built-in shelf the rules name, and
    /// nothing at all for a file they have no shelf for, or whose shelf the
    /// library has not got.
    Found,
    /// Somebody asked -- "Add to library", or the assistant: on `kind` when
    /// one is named, and a file the rules have no shelf for is made an item
    /// all the same, on the shelf `shelf_for_document` or `shelf_for_media`
    /// chooses, as it always was.
    Asked { kind: Option<KindId> },
}

/// What [`Catalogue::plan`] settled, before anything is written. Boxed
/// items: the answers are large, and only one is made.
#[derive(Debug)]
pub enum Plan {
    /// An item already holds the file.
    Held(Box<Item>),
    /// The file joins `item`, the work it is a part of.
    Join {
        item: Box<Item>,
        kind: Kind,
        work: Work,
        part: Part,
        /// The shelf the rules put the work on, which says whether its files
        /// are kept in order; `None` for a shelf somebody chose.
        shelf: Option<Shelf>,
        cover: Option<Cover>,
        file: FileEntry,
    },
    /// A new item: free to be changed before [`Catalogue::apply`] -- "Add to
    /// library" looks a DOI up into it.
    New {
        item: Box<Item>,
        kind: Kind,
        /// The work's key, written on the file; empty for an item made by the
        /// older rules, which is a work of one file.
        work_key: String,
        cover: Option<Cover>,
        file: FileEntry,
        /// The DOI the file names, to be looked up by whoever may.
        doi: Option<String>,
        /// A recording or a film, whose words are still to be got.
        listen: bool,
        /// What the rules settled for the file, when they did: what a
        /// request looks the work up by again before it writes.
        placed: Option<Settled>,
    },
    /// No thing for a shelf, or none to be made now. Only ever for
    /// [`How::Found`].
    Nothing { file: FileEntry, mark: Mark },
}

/// What a file that is put on no shelf is marked as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Looked at and found to be nothing, until its contents or folder change.
    Seen,
    /// A thing for this shelf, which the library lacks or hides: looked for
    /// again when the shelf is there.
    Wants(Shelf),
    /// Part of a work whose item the person deleted: placed, so that it is
    /// never made an item again.
    Deleted,
}

/// What the rules settled for a file: the work, its place in it and the shelf.
#[derive(Debug, Clone)]
pub struct Settled {
    pub work: Work,
    pub part: Part,
    /// The shelf the rules put the work on; `None` when somebody chose one.
    pub shelf: Option<Shelf>,
}

/// What one pass, or one request, knows of the shelves: each shelf's items
/// and which work each holds, read the first time the shelf is asked about
/// and kept up as this writes.
pub struct Catalogue {
    kinds: Vec<Kind>,
    /// A shelf's items, by the shelf.
    items: HashMap<KindId, Vec<Item>>,
    /// The item holding a work, by [`Work::key`].
    works: HashMap<String, ItemId>,
    /// Where each file read so far comes in its work, so that a file joining
    /// an item is put in its place without reading the item's files again.
    parts: HashMap<FileId, Part>,
    /// When each shelf's items were read.
    loaded_at: HashMap<KindId, Instant>,
    /// A few files of each work that was placed before this began, by
    /// [`Work::key`]: how a work whose item was deleted is told from one
    /// that was never made.
    placed_works: HashMap<String, Vec<FileId>>,
    /// Who the last [`Catalogue::plan`] was for: what [`Catalogue::apply`]
    /// counts as already held, and whether it marks a held file.
    how: How,
}

/// The extensions of books this app does not read but a shelf may hold, told
/// by their names alone.
const BOOK_EXTENSIONS: [&str; 10] =
    ["mobi", "azw", "azw3", "kfx", "fb2", "djvu", "cbz", "cbr", "cb7", "lit"];

fn is_book_by_name(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| BOOK_EXTENSIONS.iter().any(|b| ext.eq_ignore_ascii_case(b)))
}

impl Catalogue {
    /// Blocking: reads the shelves' list.
    pub fn open(vault: &Vault) -> CommandResult<Self> {
        Ok(Self {
            kinds: vault.kinds()?,
            items: HashMap::new(),
            works: HashMap::new(),
            parts: HashMap::new(),
            loaded_at: HashMap::new(),
            placed_works: HashMap::new(),
            how: How::Found,
        })
    }

    /// Tell it which works already had files placed, each with a few of
    /// them, so that a work whose item the person deleted is not made again
    /// by the next file of it.
    pub fn remember_placed(&mut self, works: HashMap<String, Vec<FileId>>) {
        self.placed_works = works;
    }

    /// Whether `key` is a work that had files placed, none of which an item
    /// holds now: the person deleted it.
    fn was_deleted(&self, vault: &Vault, key: &str) -> CommandResult<bool> {
        let Some(files) = self.placed_works.get(key).filter(|f| !f.is_empty()) else {
            return Ok(false);
        };
        for id in files {
            if !vault.items_with_file(*id)?.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The shelf `id`, from the list read at [`Catalogue::open`], else from
    /// the vault.
    fn kind(&self, vault: &Vault, id: KindId) -> CommandResult<Kind> {
        match self.kinds.iter().find(|k| k.id == id) {
            Some(kind) => Ok(kind.clone()),
            None => Ok(vault.kind(id)?),
        }
    }

    /// Read `kind`'s items, and the work each file of them is marked as, the
    /// first time the shelf is asked about.
    fn load(&mut self, vault: &Vault, kind: KindId) -> CommandResult<()> {
        if self.items.contains_key(&kind) {
            return Ok(());
        }
        let items = vault.items(&ItemQuery::on_shelf(kind))?;
        let ids: Vec<FileId> = items.iter().flat_map(|i| i.files.iter().copied()).collect();
        let files: HashMap<FileId, FileEntry> =
            files_of(vault, &ids)?.into_iter().map(|f| (f.id, f)).collect();
        for item in &items {
            for id in &item.files {
                let Some(file) = files.get(id) else { continue };
                if let Some(PropValue::Text(key)) = file.properties.get(WORK_PROPERTY)
                    && !key.is_empty()
                {
                    self.works.entry(key.clone()).or_insert(item.id);
                }
                self.parts.insert(*id, part_of_file(file));
            }
        }
        self.items.insert(kind, items);
        self.loaded_at.insert(kind, Instant::now());
        Ok(())
    }

    /// Where each of `ids` comes in its work, reading those not known yet in
    /// one batch.
    fn parts_of(&mut self, vault: &Vault, ids: &[FileId]) -> CommandResult<Vec<Part>> {
        let unknown: Vec<FileId> =
            ids.iter().copied().filter(|id| !self.parts.contains_key(id)).collect();
        if !unknown.is_empty() {
            for file in files_of(vault, &unknown)? {
                self.parts.insert(file.id, part_of_file(&file));
            }
        }
        // A file that is gone sorts first, so nothing is put before it.
        Ok(ids.iter().map(|id| self.parts.get(id).cloned().unwrap_or_default()).collect())
    }

    /// The item on `kind` that is `work`: the one holding a file marked as
    /// it, else one the rules say is it.
    fn find_work(
        &mut self,
        vault: &Vault,
        kind: KindId,
        work: &Work,
    ) -> CommandResult<Option<Item>> {
        self.load(vault, kind)?;
        let items = &self.items[&kind];
        let by_key = self.works.get(&work.key).and_then(|id| items.iter().find(|i| i.id == *id));
        Ok(by_key.or_else(|| items.iter().find(|i| is_work(i, work))).cloned())
    }

    /// Decide what becomes of `looked`. Blocking.
    ///
    /// A file an item already holds is [`Plan::Held`] -- for a request that
    /// names a shelf, an item on that shelf: a PDF may be a book on one shelf
    /// and an article on another because somebody said so. The pass marks a
    /// held file as placed here (made by hand before, and left alone); a
    /// request writes nothing for a file that is already where it is going.
    pub fn plan(&mut self, vault: &Vault, looked: Looked, how: How) -> CommandResult<Plan> {
        self.how = how;
        if let Some(held) = held_by(vault, &looked.file, how)? {
            if how == How::Found
                && let Err(e) = mark(vault, &looked.file, true, "", None)
            {
                tracing::warn!(error = %e, "could not mark a file an item holds");
            }
            return Ok(Plan::Held(Box::new(held)));
        }
        let wanted = match how {
            How::Asked { kind: Some(id) } => Some(self.kind(vault, id)?),
            _ => None,
        };
        let listen = looked.media.is_some();
        // Whatever the shelf, a request keeps the DOI the file names, as it
        // always did; the pass looks for one only on an article.
        let asked_doi = matches!(how, How::Asked { .. }).then(|| doi_in(&looked.meta)).flatten();
        if let Some(placement) = place(&looked.found) {
            let kind = wanted.clone().or_else(|| {
                shelf_for(&self.kinds, placement.shelf)
                    // The pass keeps to the shelves a person sees; a request
                    // may name one they have hidden.
                    .filter(|k| how != How::Found || k.visible)
                    .cloned()
            });
            if kind.is_none() && how == How::Found {
                let mark = Mark::Wants(placement.shelf);
                return Ok(Plan::Nothing { file: looked.file, mark });
            }
            if let Some(kind) = kind {
                let shelf = wanted.is_none().then_some(placement.shelf);
                let Looked { file, cover, .. } = looked;
                let found = self.find_work(vault, kind.id, &placement.work)?;
                if found.is_none()
                    && how == How::Found
                    && self.was_deleted(vault, &placement.work.key)?
                {
                    return Ok(Plan::Nothing { file, mark: Mark::Deleted });
                }
                return Ok(match found {
                    Some(item) => Plan::Join {
                        item: Box::new(item),
                        kind,
                        work: placement.work,
                        part: placement.part,
                        shelf,
                        cover,
                        file,
                    },
                    None => {
                        let item = new_item(&kind, &placement.work, file.id);
                        let doi = asked_doi.or_else(|| {
                            (placement.shelf == Shelf::Article)
                                .then(|| placement.work.facts.get("doi").cloned())
                                .flatten()
                        });
                        let work_key = placement.work.key.clone();
                        let placed =
                            Some(Settled { work: placement.work, part: placement.part, shelf });
                        Plan::New {
                            item: Box::new(item),
                            kind,
                            work_key,
                            cover,
                            file,
                            doi,
                            listen,
                            placed,
                        }
                    }
                });
            }
        }
        if how == How::Found {
            return Ok(Plan::Nothing { file: looked.file, mark: Mark::Seen });
        }
        self.plan_asked(looked, wanted)
    }

    /// An item for a file the rules have no shelf for, made as it always was
    /// for somebody who asked.
    fn plan_asked(&self, looked: Looked, wanted: Option<Kind>) -> CommandResult<Plan> {
        let no_shelf = || {
            CommandError::new(
                codes::NOT_FOUND,
                "there is no shelf to put it on; make one in the library first",
            )
        };
        let Looked { file, cover, format, meta, media, .. } = looked;
        if let Some(media) = media {
            let kind = match wanted {
                Some(kind) => kind,
                None => shelf_for_media(&self.kinds, &media).cloned().ok_or_else(no_shelf)?,
            };
            let item = item_from_media(&kind, file.id, &file.name, &meta, &media);
            return Ok(Plan::New {
                item: Box::new(item),
                kind,
                work_key: String::new(),
                cover,
                file,
                doi: None,
                listen: true,
                placed: None,
            });
        }
        // A book told by its name has no format that is read: it is a book.
        let format = format.unwrap_or(DocFormat::Epub);
        let kind = match wanted {
            Some(kind) => kind,
            None => shelf_for_document(&self.kinds, format, &meta).cloned().ok_or_else(no_shelf)?,
        };
        let item = item_from_document(&kind, file.id, &file.name, &meta);
        Ok(Plan::New {
            item: Box::new(item),
            kind,
            work_key: String::new(),
            cover,
            file,
            doi: doi_in(&meta),
            listen: false,
            placed: None,
        })
    }

    /// Write `plan`: save the item and its cover, and mark the file as looked
    /// at ([`jatayu_core::library::catalogue::CATALOGUED_PROPERTY`], and
    /// [`jatayu_core::library::catalogue::WORK_PROPERTY`] and
    /// [`jatayu_core::library::catalogue::PART_PROPERTY`] when it was
    /// placed). Blocking, and one write at a time in the whole process.
    /// `None` for [`Plan::Nothing`].
    ///
    /// A file joins its work's item in its place among the files already
    /// there, which are not sorted again: a person's choice of which plays
    /// first stays, and files arriving in any order end up right.
    pub fn apply(&mut self, vault: &Vault, plan: Plan) -> CommandResult<Option<Shelved>> {
        let _writing = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let file = match &plan {
            Plan::Held(item) => {
                return Ok(Some(Shelved { item: (**item).clone(), how: Shelving::Held }));
            }
            Plan::Nothing { file, mark: how } => {
                match how {
                    Mark::Seen => mark(vault, file, false, "", None)?,
                    Mark::Deleted => mark(vault, file, true, "", None)?,
                    Mark::Wants(shelf) => write_mark(vault, file, wants_mark(*shelf, file))?,
                }
                return Ok(None);
            }
            Plan::Join { file, .. } | Plan::New { file, .. } => file.clone(),
        };
        // A request that raced the pass, or the pass a request, wins once.
        if let Some(held) = held_by(vault, &file, self.how)? {
            if self.how == How::Found
                && let Err(e) = mark(vault, &file, true, "", None)
            {
                tracing::warn!(error = %e, "could not mark a file an item holds");
            }
            return Ok(Some(Shelved { item: held, how: Shelving::Held }));
        }
        let plan = self.look_again(vault, plan)?;
        self.write(vault, plan)
    }

    /// Whether the shelf was read longer ago than the pass trusts it for.
    fn is_stale(&self, kind: KindId) -> bool {
        self.loaded_at.get(&kind).is_some_and(|at| at.elapsed() > SHELF_FRESH)
    }

    /// A new item, looked up once more: the work may have got an item while
    /// a request looked up a DOI, which takes seconds, or while the pass was
    /// busy with other files. A fresh read of the shelf, and the plan becomes
    /// a join when the work is found.
    fn look_again(&mut self, vault: &Vault, plan: Plan) -> CommandResult<Plan> {
        let found = match &plan {
            Plan::New { kind, placed: Some(settled), .. }
                if matches!(self.how, How::Asked { .. }) || self.is_stale(kind.id) =>
            {
                self.items.remove(&kind.id);
                self.find_work(vault, kind.id, &settled.work)?
            }
            _ => None,
        };
        Ok(match (found, plan) {
            (Some(item), Plan::New { kind, cover, file, placed: Some(settled), .. }) => {
                Plan::Join {
                    item: Box::new(item),
                    kind,
                    work: settled.work,
                    part: settled.part,
                    shelf: settled.shelf,
                    cover,
                    file,
                }
            }
            (_, plan) => plan,
        })
    }

    fn write(&mut self, vault: &Vault, plan: Plan) -> CommandResult<Option<Shelved>> {
        match plan {
            Plan::New { mut item, kind, work_key, cover, file, placed, .. } => {
                if let Some(bytes) = cover.and_then(|c| c.bytes(vault, &file)) {
                    match crate::covers::store_now(vault, bytes) {
                        Ok(blob) => item.cover = Some(blob),
                        Err(e) => tracing::warn!(error = %e, "could not store a file's own cover"),
                    }
                }
                vault.save_item(&item)?;
                if let Some(items) = self.items.get_mut(&kind.id) {
                    items.push((*item).clone());
                }
                if !work_key.is_empty() {
                    self.works.insert(work_key.clone(), item.id);
                }
                let part = placed.map(|p| p.part);
                if let Some(part) = &part {
                    self.parts.insert(file.id, part.clone());
                }
                self.finish(vault, &file, &work_key, part.as_ref());
                Ok(Some(Shelved { item: *item, how: Shelving::Made }))
            }
            Plan::Join { item, kind, work, part, shelf, cover, file } => {
                // Fresh: the cache may be behind a save made since.
                let mut item = match vault.item(item.id) {
                    Ok(item) => item,
                    Err(e) if e.code() == codes::NOT_FOUND => {
                        return self
                            .item_is_gone(vault, item.id, kind, work, part, shelf, cover, file);
                    }
                    Err(e) => return Err(e.into()),
                };
                if shelf.is_some_and(Shelf::in_parts) {
                    let held = self.parts_of(vault, &item.files)?;
                    let at = held.iter().position(|held| *held > part).unwrap_or(item.files.len());
                    item.files.insert(at, file.id);
                } else {
                    item.files.push(file.id);
                }
                fill_in(&mut item, &kind, &work);
                if item.cover.is_none()
                    && let Some(bytes) = cover.and_then(|c| c.bytes(vault, &file))
                {
                    match crate::covers::store_now(vault, bytes) {
                        Ok(blob) => item.cover = Some(blob),
                        Err(e) => tracing::warn!(error = %e, "could not store a file's own cover"),
                    }
                }
                vault.save_item(&item)?;
                if let Some(items) = self.items.get_mut(&kind.id) {
                    match items.iter_mut().find(|i| i.id == item.id) {
                        Some(cached) => *cached = item.clone(),
                        None => items.push(item.clone()),
                    }
                }
                self.works.insert(work.key.clone(), item.id);
                self.parts.insert(file.id, part.clone());
                self.finish(vault, &file, &work.key, Some(&part));
                Ok(Some(Shelved { item, how: Shelving::Added }))
            }
            Plan::Held(_) | Plan::Nothing { .. } => Ok(None),
        }
    }

    /// The item a file was to join was deleted since it was found. For the
    /// pass that is the person's answer: the work is not wanted, and the file
    /// is marked as placed so that it is not made an item again. For a
    /// request there is an item to make for the work.
    #[allow(clippy::too_many_arguments)]
    fn item_is_gone(
        &mut self,
        vault: &Vault,
        gone: ItemId,
        kind: Kind,
        work: Work,
        part: Part,
        shelf: Option<Shelf>,
        cover: Option<Cover>,
        file: FileEntry,
    ) -> CommandResult<Option<Shelved>> {
        if let Some(items) = self.items.get_mut(&kind.id) {
            items.retain(|i| i.id != gone);
        }
        self.works.remove(&work.key);
        if self.how == How::Found {
            mark(vault, &file, true, "", None)?;
            return Ok(None);
        }
        let item = new_item(&kind, &work, file.id);
        let work_key = work.key.clone();
        let placed = Some(Settled { work, part, shelf });
        let plan = Plan::New {
            item: Box::new(item),
            kind,
            work_key,
            cover,
            file,
            doi: None,
            listen: false,
            placed,
        };
        self.write(vault, plan)
    }

    /// Mark a file that was placed. The item is saved by now, so a failure
    /// here is logged: the file is then held by an item, which is what the
    /// next look finds.
    fn finish(&self, vault: &Vault, file: &FileEntry, key: &str, part: Option<&Part>) {
        if let Err(e) = mark(vault, file, true, key, part) {
            tracing::warn!(error = %e, "could not mark a file as placed on a shelf");
        }
    }
}

/// Where `file` comes in its work: as it was marked when it was placed, else
/// by its name.
fn part_of_file(file: &FileEntry) -> Part {
    file.properties
        .get(PART_PROPERTY)
        .and_then(part_of_mark)
        .unwrap_or_else(|| part_from_name(&file.name))
}

/// The files `ids` name, whatever their status or whether they are hidden,
/// read a batch at a time rather than one by one. A file that is gone is
/// absent.
fn files_of(vault: &Vault, ids: &[FileId]) -> CommandResult<Vec<FileEntry>> {
    let mut files = Vec::with_capacity(ids.len());
    for chunk in ids.chunks(FILE_BATCH) {
        let page = vault.files(&FileQuery {
            filter: FileFilter {
                ids: Some(chunk.to_vec()),
                status: StatusFilter::All,
                include_hidden: true,
                limit: Some(chunk.len() as u32),
                ..FileFilter::default()
            },
            ..FileQuery::default()
        })?;
        files.extend(page.files);
    }
    Ok(files)
}

/// Write `value` as `file`'s [`CATALOGUED_PROPERTY`].
fn write_mark(vault: &Vault, file: &FileEntry, value: PropValue) -> CommandResult<()> {
    let properties = BTreeMap::from([(CATALOGUED_PROPERTY.to_string(), Some(value))]);
    vault.update_files(&[file.id], &FileUpdate { properties, ..Default::default() })?;
    Ok(())
}

/// Write [`CATALOGUED_PROPERTY`] on `file`, and [`WORK_PROPERTY`] when there
/// is a work to name, and [`PART_PROPERTY`] for the place it has in it.
fn mark(
    vault: &Vault,
    file: &FileEntry,
    placed: bool,
    work: &str,
    part: Option<&Part>,
) -> CommandResult<()> {
    let mut properties: BTreeMap<String, Option<PropValue>> = BTreeMap::new();
    properties.insert(CATALOGUED_PROPERTY.to_string(), Some(seen_mark(placed, file)));
    if !work.is_empty() {
        properties.insert(WORK_PROPERTY.to_string(), Some(PropValue::Text(work.to_string())));
    }
    if let Some(part) = part {
        properties.insert(PART_PROPERTY.to_string(), Some(part_mark(part)));
    }
    vault.update_files(&[file.id], &FileUpdate { properties, ..Default::default() })?;
    Ok(())
}

/// The item that already holds `file`, as `how` counts it: any item for the
/// pass and for a request that names no shelf, an item on the shelf named
/// for one that does.
fn held_by(vault: &Vault, file: &FileEntry, how: How) -> CommandResult<Option<Item>> {
    let holding = vault.items_with_file(file.id)?;
    Ok(match how {
        How::Asked { kind: Some(kind) } => holding.into_iter().find(|i| i.kind_id == kind),
        How::Found | How::Asked { kind: None } => holding.into_iter().next(),
    })
}

/// Refuse a file no item may hold: one of Health's, one that is missing or
/// in the trash, and a picture or anything else that reads as nothing. The
/// sentence a person reads. What "Add to library" and the assistant check
/// before anything is read.
pub fn check_shelvable(file: &FileEntry) -> CommandResult<()> {
    // Whoever is asking, and whatever else they may reach: a lab report is
    // not a book, and an item holding one would be that report open in the
    // reader. The vault refuses to save it either way.
    if file.origin == FileOrigin::Health {
        return Err(CommandError::new(
            codes::FORBIDDEN,
            "that file is one of Health's, which a library item cannot hold",
        ));
    }
    if !matches!(file.status, FileStatus::Present) {
        return Err(CommandError::new(
            codes::INVALID,
            "that file is missing or in the trash, so there is nothing to make an item from",
        ));
    }
    match DocFormat::of_file(file) {
        // A picture is understood, but it is not a thing for a shelf.
        Some(format) if format.reading() != Reading::Look => Ok(()),
        // A book in a format that is not read is still a book.
        None if is_book_by_name(&file.name) => Ok(()),
        _ => Err(CommandError::new(
            codes::UNSUPPORTED,
            "that file is not a document or a recording this app reads -- a PDF, an EPUB, an \
             Office file, Markdown, text, a web page, or sound or film -- so there is nothing to \
             make an item from",
        )),
    }
}

/// Look, plan and apply in one, for somebody asking ([`How::Asked`]):
/// what the assistant's `shelve_file` runs. Blocking. No DOI is looked up
/// here: that is the network, which "Add to library" does itself.
pub fn shelve_now(
    vault: &Vault,
    documents: Option<&DocumentsState>,
    file: &FileEntry,
    kind: Option<KindId>,
) -> CommandResult<Shelved> {
    check_shelvable(file)?;
    let looked = look(vault, documents, file, LookFor::Request)?;
    let mut catalogue = Catalogue::open(vault)?;
    let plan = catalogue.plan(vault, looked, How::Asked { kind })?;
    catalogue.apply(vault, plan)?.ok_or_else(|| {
        CommandError::new(codes::INTERNAL, "putting that file on a shelf came to nothing")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::documents::{ContentKind, DocMeta, MediaFacts};
    use jatayu_core::files::{FileKind, ImportOptions};
    use jatayu_core::library::catalogue::{Facts, Found, MediaTags, needs_look};

    fn test_vault() -> (Vault, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig { password: None, ..Default::default() },
        )
        .unwrap();
        vault.seed_library().unwrap();
        (vault, dir)
    }

    fn sealed(vault: &Vault, name: &str, bytes: &[u8], origin: FileOrigin) -> FileEntry {
        let opts = ImportOptions { encrypted: Some(true), ..ImportOptions::new(origin) };
        vault.import_bytes(bytes, name, &opts).unwrap()
    }

    fn shelf(vault: &Vault, slug: &str) -> Kind {
        vault.kinds().unwrap().into_iter().find(|k| k.slug == slug).unwrap()
    }

    fn found(file: &FileEntry, facts: Facts) -> Found {
        Found {
            name: file.name.clone(),
            folder: String::new(),
            kind: file.kind,
            size: file.size,
            facts,
        }
    }

    fn looked(file: &FileEntry, facts: Facts) -> Looked {
        Looked {
            file: file.clone(),
            found: found(file, facts),
            cover: None,
            format: DocFormat::of_file(file),
            meta: DocMeta::default(),
            media: None,
        }
    }

    /// An EPUB the rules call a book by its title and author.
    fn epub(file: &FileEntry, title: &str, author: &str) -> Looked {
        let meta =
            DocMeta { title: title.into(), authors: vec![author.into()], ..DocMeta::default() };
        let facts = Facts::Document {
            format: DocFormat::Epub,
            meta: meta.clone(),
            pages: 300,
            opening: String::new(),
        };
        Looked { meta, ..looked(file, facts) }
    }

    /// A track of an album the rules put on Music.
    fn track(file: &FileEntry, album: &str, number: u32) -> Looked {
        let tags = MediaTags {
            kind: ContentKind::Music,
            title: format!("Track {number}"),
            artists: vec!["The Beatles".into()],
            album_artist: "The Beatles".into(),
            album: album.into(),
            track: Some(number),
            duration_ms: Some(200_000),
            ..MediaTags::default()
        };
        let mut looked = looked(file, Facts::Media(tags));
        looked.found.kind = FileKind::Audio;
        looked.media = Some(MediaFacts { kind: ContentKind::Music, ..MediaFacts::default() });
        looked
    }

    #[test]
    fn only_a_file_that_is_there_and_not_healths_and_read_may_be_shelved() {
        let (vault, _dir) = test_vault();
        let notes = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        check_shelvable(&notes).unwrap();

        let labs = sealed(&vault, "labs.pdf", b"%PDF-1.4 labs", FileOrigin::Health);
        let err = check_shelvable(&labs).unwrap_err();
        assert_eq!(err.code, codes::FORBIDDEN, "{}", err.message);
        assert!(err.message.contains("Health"), "{}", err.message);

        let picture = sealed(&vault, "boat.png", b"\x89PNG\r\n\x1a\nnot really", FileOrigin::Files);
        let err = check_shelvable(&picture).unwrap_err();
        assert_eq!(err.code, codes::UNSUPPORTED, "{}", err.message);
        let archive = sealed(&vault, "photos.zip", b"PK\x03\x04", FileOrigin::Files);
        assert_eq!(check_shelvable(&archive).unwrap_err().code, codes::UNSUPPORTED);

        let old = sealed(&vault, "old.md", b"# Old", FileOrigin::Files);
        let trashed = vault.trash_files(&[old.id]).unwrap().remove(0);
        assert_eq!(check_shelvable(&trashed).unwrap_err().code, codes::INVALID);
    }

    #[test]
    fn a_book_in_a_format_told_by_its_name_may_be_shelved() {
        let (vault, _dir) = test_vault();
        for name in [
            "a.mobi", "a.AZW3", "a.azw", "a.kfx", "a.fb2", "a.djvu", "a.cbz", "a.cbr", "a.cb7",
            "a.lit",
        ] {
            let file = sealed(&vault, name, b"BOOKMOBI", FileOrigin::Files);
            check_shelvable(&file).unwrap_or_else(|e| panic!("{name}: {}", e.message));
        }
    }

    #[test]
    fn a_file_an_item_already_holds_is_held_whoever_asks() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "dune.epub", b"PK", FileOrigin::Files);
        let mut dune = Item::new(shelf(&vault, "book").id, "Dune");
        dune.files = vec![file.id];
        vault.save_item(&dune).unwrap();

        let mut catalogue = Catalogue::open(&vault).unwrap();
        let asked = How::Asked { kind: None };
        let plan = catalogue.plan(&vault, epub(&file, "Dune", "Frank Herbert"), asked).unwrap();
        let Plan::Held(item) = plan else { panic!("expected Held, got {plan:?}") };
        assert_eq!(item.id, dune.id);
        // A request writes nothing for a file already on a shelf.
        assert!(!vault.file(file.id).unwrap().properties.contains_key(CATALOGUED_PROPERTY));
        let plan =
            catalogue.plan(&vault, epub(&file, "Dune", "Frank Herbert"), How::Found).unwrap();
        let shelved = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!((shelved.how, shelved.item.id), (Shelving::Held, dune.id));
        // Marked as looked at, so the pass leaves it alone.
        let marked = vault.file(file.id).unwrap();
        assert!(marked.properties.contains_key(CATALOGUED_PROPERTY));
        assert_eq!(vault.items(&ItemQuery::on_shelf(dune.kind_id)).unwrap().len(), 1);
    }

    #[test]
    fn a_file_the_rules_have_no_shelf_for_is_nothing_to_the_pass_and_an_item_to_a_request() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let mut catalogue = Catalogue::open(&vault).unwrap();

        let plan = catalogue.plan(&vault, looked(&file, Facts::Unread), How::Found).unwrap();
        assert!(matches!(plan, Plan::Nothing { .. }), "{plan:?}");
        assert!(catalogue.apply(&vault, plan).unwrap().is_none());
        assert!(vault.file(file.id).unwrap().properties.contains_key(CATALOGUED_PROPERTY));
        assert!(vault.items_with_file(file.id).unwrap().is_empty());

        let plan = catalogue
            .plan(&vault, looked(&file, Facts::Unread), How::Asked { kind: None })
            .unwrap();
        let Plan::New { ref work_key, listen, .. } = plan else {
            panic!("expected New, got {plan:?}")
        };
        assert!(work_key.is_empty() && !listen);
        let shelved = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!(shelved.how, Shelving::Made);
        assert_eq!(shelved.item.files, vec![file.id]);
        assert_eq!(shelved.item.title, "notes");
        assert_eq!(vault.items_with_file(file.id).unwrap().len(), 1);
    }

    #[test]
    fn a_request_names_the_shelf_it_wants() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let article = shelf(&vault, "article");
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let plan = catalogue
            .plan(&vault, looked(&file, Facts::Unread), How::Asked { kind: Some(article.id) })
            .unwrap();
        let shelved = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!(shelved.item.kind_id, article.id);
    }

    #[test]
    fn what_an_item_got_while_the_plan_waited_is_the_one_kept() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let plan = catalogue
            .plan(&vault, looked(&file, Facts::Unread), How::Asked { kind: None })
            .unwrap();

        let mut other = Item::new(shelf(&vault, "book").id, "Made by hand");
        other.files = vec![file.id];
        vault.save_item(&other).unwrap();

        let shelved = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!((shelved.how, shelved.item.id), (Shelving::Held, other.id));
        assert_eq!(vault.items_with_file(file.id).unwrap().len(), 1);
    }

    #[test]
    fn nothing_for_a_shelf_that_is_asked_for_and_not_there_is_refused_in_a_sentence() {
        let (vault, _dir) = test_vault();
        for kind in vault.kinds().unwrap() {
            vault.delete_kind(kind.id).unwrap();
        }
        let file = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let err = catalogue
            .plan(&vault, looked(&file, Facts::Unread), How::Asked { kind: None })
            .unwrap_err();
        assert_eq!(err.code, codes::NOT_FOUND, "{}", err.message);
    }

    #[test]
    fn shelving_now_makes_an_item_and_a_second_press_is_the_same_item() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let first = shelve_now(&vault, None, &file, None).unwrap();
        assert_eq!(first.how, Shelving::Made);
        let second = shelve_now(&vault, None, &file, None).unwrap();
        assert_eq!((second.how, second.item.id), (Shelving::Held, first.item.id));

        let labs = sealed(&vault, "labs.pdf", b"%PDF-1.4", FileOrigin::Health);
        assert_eq!(shelve_now(&vault, None, &labs, None).unwrap_err().code, codes::FORBIDDEN);
    }

    // The tests below go by the core's rules for a book and an album, so they
    // are right once those are real.

    #[test]
    fn a_second_file_of_the_same_book_joins_the_first_item() {
        let (vault, _dir) = test_vault();
        let (a, b) = (
            sealed(&vault, "dune.epub", b"PK-a", FileOrigin::Files),
            sealed(&vault, "dune copy.epub", b"PK-b", FileOrigin::Files),
        );
        let mut catalogue = Catalogue::open(&vault).unwrap();

        let plan = catalogue.plan(&vault, epub(&a, "Dune", "Frank Herbert"), How::Found).unwrap();
        let Plan::New { ref work_key, ref kind, .. } = plan else {
            panic!("expected New, got {plan:?}")
        };
        assert_eq!(kind.slug, "book");
        assert!(!work_key.is_empty());
        let key = work_key.clone();
        let made = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!(made.how, Shelving::Made);
        assert_eq!(made.item.title, "Dune");
        let marked = vault.file(a.id).unwrap();
        assert!(marked.properties.contains_key(CATALOGUED_PROPERTY));
        assert_eq!(marked.properties.get(WORK_PROPERTY), Some(&PropValue::Text(key)));

        // The same pass, and a pass of its own later, both find the item.
        for mut catalogue in [catalogue, Catalogue::open(&vault).unwrap()] {
            let plan =
                catalogue.plan(&vault, epub(&b, "Dune", "Frank Herbert"), How::Found).unwrap();
            let Plan::Join { ref item, .. } = plan else { panic!("expected Join, got {plan:?}") };
            assert_eq!(item.id, made.item.id);
            // Dropped, not applied: the second pass starts from the same place.
        }
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let plan = catalogue.plan(&vault, epub(&b, "Dune", "Frank Herbert"), How::Found).unwrap();
        let added = catalogue.apply(&vault, plan).unwrap().unwrap();
        assert_eq!(added.how, Shelving::Added);
        assert_eq!(added.item.id, made.item.id);
        assert_eq!(added.item.files, vec![a.id, b.id]);
        assert_eq!(vault.items(&ItemQuery::on_shelf(made.item.kind_id)).unwrap().len(), 1);
    }

    #[test]
    fn the_tracks_of_an_album_are_kept_in_track_order() {
        let (vault, _dir) = test_vault();
        let two = sealed(&vault, "02 Something.mp3", b"two", FileOrigin::Files);
        let one = sealed(&vault, "01 Come Together.mp3", b"one", FileOrigin::Files);
        let three = sealed(&vault, "03 Maxwell.mp3", b"three", FileOrigin::Files);
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let mut last = None;
        for (file, number) in [(&two, 2), (&one, 1), (&three, 3)] {
            let plan =
                catalogue.plan(&vault, track(file, "Abbey Road", number), How::Found).unwrap();
            last = catalogue.apply(&vault, plan).unwrap();
        }
        let item = last.unwrap().item;
        assert_eq!(item.files, vec![one.id, two.id, three.id]);
        assert_eq!(item.kind_id, shelf(&vault, "music").id);
        let on_shelf = vault.items(&ItemQuery::on_shelf(item.kind_id)).unwrap();
        assert_eq!(on_shelf.len(), 1);
        assert_eq!(on_shelf[0].files, item.files);
    }

    /// Place `file` as track `number` of Abbey Road, as the pass would.
    fn place_track(
        catalogue: &mut Catalogue,
        vault: &Vault,
        file: &FileEntry,
        number: u32,
    ) -> Shelved {
        let plan = catalogue.plan(vault, track(file, "Abbey Road", number), How::Found).unwrap();
        catalogue.apply(vault, plan).unwrap().unwrap()
    }

    #[test]
    fn a_track_that_arrives_before_the_first_is_put_in_its_place() {
        let (vault, _dir) = test_vault();
        let two = sealed(&vault, "x.mp3", b"two", FileOrigin::Files);
        let one = sealed(&vault, "y.mp3", b"one", FileOrigin::Files);
        let mut catalogue = Catalogue::open(&vault).unwrap();
        place_track(&mut catalogue, &vault, &two, 2);
        let item = place_track(&mut catalogue, &vault, &one, 1).item;
        // By the tracks' numbers, not by their names, which say nothing.
        assert_eq!(item.files, vec![one.id, two.id]);
        let marked = vault.file(two.id).unwrap();
        let part = marked.properties.get(PART_PROPERTY).and_then(part_of_mark).unwrap();
        assert_eq!(part.minor, 2);
    }

    #[test]
    fn a_file_moved_to_play_first_stays_first_after_another_joins() {
        let (vault, _dir) = test_vault();
        let files: Vec<FileEntry> = (1..=3)
            .map(|n| sealed(&vault, &format!("{n}.mp3"), &[n as u8], FileOrigin::Files))
            .collect();
        let mut catalogue = Catalogue::open(&vault).unwrap();
        place_track(&mut catalogue, &vault, &files[0], 1);
        let mut item = place_track(&mut catalogue, &vault, &files[1], 2).item;
        // The person chose to play track 2 first.
        item.files = vec![files[1].id, files[0].id];
        vault.save_item(&item).unwrap();

        // A pass of its own later, so nothing is remembered from before.
        let mut later = Catalogue::open(&vault).unwrap();
        let item = place_track(&mut later, &vault, &files[2], 3).item;
        assert_eq!(item.files, vec![files[1].id, files[0].id, files[2].id]);
    }

    #[test]
    fn a_requests_new_item_joins_the_work_that_got_an_item_while_it_waited() {
        let (vault, _dir) = test_vault();
        let (a, b) = (
            sealed(&vault, "dune.epub", b"PK-a", FileOrigin::Files),
            sealed(&vault, "dune copy.epub", b"PK-b", FileOrigin::Files),
        );
        let mut request = Catalogue::open(&vault).unwrap();
        let asked = How::Asked { kind: None };
        let plan = request.plan(&vault, epub(&a, "Dune", "Frank Herbert"), asked).unwrap();
        assert!(matches!(plan, Plan::New { .. }), "{plan:?}");

        // The pass puts the other copy on a shelf while the request looks up
        // a DOI.
        let mut pass = Catalogue::open(&vault).unwrap();
        let other = pass.plan(&vault, epub(&b, "Dune", "Frank Herbert"), How::Found).unwrap();
        let made = pass.apply(&vault, other).unwrap().unwrap();
        assert_eq!(made.how, Shelving::Made);

        let shelved = request.apply(&vault, plan).unwrap().unwrap();
        assert_eq!((shelved.how, shelved.item.id), (Shelving::Added, made.item.id));
        assert_eq!(shelved.item.files, vec![b.id, a.id]);
        assert_eq!(vault.items(&ItemQuery::on_shelf(made.item.kind_id)).unwrap().len(), 1);
    }

    #[test]
    fn an_item_deleted_while_a_join_waited_is_not_made_again_by_the_pass_but_is_for_a_request() {
        let (vault, _dir) = test_vault();
        let (a, b, c) = (
            sealed(&vault, "dune.epub", b"PK-a", FileOrigin::Files),
            sealed(&vault, "dune copy.epub", b"PK-b", FileOrigin::Files),
            sealed(&vault, "dune again.epub", b"PK-c", FileOrigin::Files),
        );
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let plan = catalogue.plan(&vault, epub(&a, "Dune", "Frank Herbert"), How::Found).unwrap();
        let made = catalogue.apply(&vault, plan).unwrap().unwrap();

        let pass_plan =
            catalogue.plan(&vault, epub(&b, "Dune", "Frank Herbert"), How::Found).unwrap();
        let asked = How::Asked { kind: None };
        let mut request = Catalogue::open(&vault).unwrap();
        let request_plan = request.plan(&vault, epub(&c, "Dune", "Frank Herbert"), asked).unwrap();
        assert!(
            matches!(pass_plan, Plan::Join { .. }) && matches!(request_plan, Plan::Join { .. })
        );
        vault.delete_item(made.item.id).unwrap();

        // The person deleted the work: the pass leaves the file alone for good.
        assert!(catalogue.apply(&vault, pass_plan).unwrap().is_none());
        assert!(vault.items_with_file(b.id).unwrap().is_empty());
        let marked = vault.file(b.id).unwrap();
        assert!(marked.properties.contains_key(CATALOGUED_PROPERTY));
        assert!(!needs_look(&marked));

        // Somebody asking for the file wants an item for it.
        let shelved = request.apply(&vault, request_plan).unwrap().unwrap();
        assert_eq!(shelved.how, Shelving::Made);
        assert_eq!(shelved.item.files, vec![c.id]);
    }

    #[test]
    fn a_request_keeps_the_doi_a_file_names_on_any_shelf() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "dune.epub", b"PK", FileOrigin::Files);
        let mut with_doi = epub(&file, "Dune", "Frank Herbert");
        with_doi.meta.identifiers.push("doi:10.1000/182".into());
        let mut catalogue = Catalogue::open(&vault).unwrap();
        let plan = catalogue.plan(&vault, with_doi.clone(), How::Asked { kind: None }).unwrap();
        let Plan::New { doi, .. } = plan else { panic!("expected New, got {plan:?}") };
        assert_eq!(doi.as_deref(), Some("10.1000/182"));
        // The pass looks for one only on an article.
        let plan = catalogue.plan(&vault, with_doi, How::Found).unwrap();
        let Plan::New { doi, .. } = plan else { panic!("expected New, got {plan:?}") };
        assert_eq!(doi, None);
    }
}
