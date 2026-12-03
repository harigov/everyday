//! Shelves, the things on them, and the log of what you did with them.
//!
//! The same division of labour the calendar makes, and for the same reason --
//! this is the second feature that touches a network:
//!
//!   this file        what to look up, when, and what to do with the answer
//!   websearch.rs     turning a request into bytes -- one of two sockets
//!   jatayu-core    building every URL, parsing every reply, and deciding
//!                    what a result may change about an item
//!
//! The last of those is the part with the fiddly logic in it -- five reply
//! formats, five rating scales, and the rule that metadata fills gaps and
//! never argues -- and it is testable offline precisely because it never learns
//! that a network exists.

use crate::command;
use crate::covers;
use crate::ctx::{Ctx, Scope};
use crate::documents::parse::{Resource, read_resource};
use crate::documents::{DocumentsState, readable};
use crate::error::{CommandError, CommandResult, codes};
use crate::extract::media::probe::{Placed, Probed, probe};
use crate::extract::queue::{Priority, Subject, ask};
use crate::service::{Service, blocking};
use crate::websearch;
use jatayu_core::Vault;
use jatayu_core::documents::{ContentKind, DocFormat, DocMeta, DocText, MediaFacts, Reading};
use jatayu_core::files::{FileEntry, FileOrigin, FileStatus};
use jatayu_core::id::{BlobId, FileId};
use jatayu_core::keepintouch::{KeepInTouchSettings, PassReport, PersonDue, note_from_journal};
use jatayu_core::library::{
    Item, ItemStatus, Kind, LibraryStats, LogEntry, LogEvent, doi_in, item_from_document,
    item_from_media, shelf_for_document, shelf_for_media,
};
use jatayu_core::store::library::{ItemQuery, LogQuery};
use jatayu_core::{ItemId, KindId, LogId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::Nothing;

/// A shelf, and how much is on it.
///
/// A named struct rather than widening `Kind` itself: the counts are facts
/// about storage at this instant, not properties of the shelf, and they must
/// not be written back when a caller saves one.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KindInfo {
    #[serde(flatten)]
    pub kind: Kind,
    pub items: u64,
    /// Wishlist, active and paused together: everything still ahead of you.
    pub open: u64,
}

/// What [`add_item`] hands back: the item, and whether the web knew it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedItem {
    pub item: Item,
    pub looked_up: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewKind {
    pub name: String,
    pub singular: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveKind {
    pub kind: Kind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KindRef {
    pub id: KindId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Items {
    pub query: ItemQuery,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemRef {
    pub id: ItemId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveItem {
    pub item: Item,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveItems {
    pub items: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddItem {
    pub kind_id: KindId,
    pub title: String,
    pub lookup: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShrinkCover {
    pub blob: BlobId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetStatus {
    pub id: ItemId,
    pub status: ItemStatus,
    pub log: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetProgress {
    pub id: ItemId,
    pub position: u32,
    #[serde(default)]
    pub total: Option<u32>,
    pub log: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Logs {
    pub query: LogQuery,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewLog {
    pub item_id: ItemId,
    pub event: LogEvent,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveLog {
    pub log: LogEntry,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRef {
    pub id: LogId,
}

/// Every shelf, with its counts, seeding the built-in set into an empty library
/// on the way.
///
/// The seeding is here, in the first call the library app makes, rather than in
/// `create_vault`. That is what makes it work for a vault somebody already had
/// before this app existed: the library appears on their next launch with
/// shelves in it rather than as an empty screen holding a "make a category"
/// button. It runs at most once per vault -- see `Vault::seed_library`, which
/// does nothing whenever there is any shelf at all, so a deleted shelf stays
/// deleted.
async fn list_kinds(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Vec<KindInfo>> {
    let vault = svc.require()?;
    blocking(move || {
        if let Err(e) = vault.seed_library() {
            // Not fatal. An unwritable vault cannot be seeded and can still be
            // read, and a library with no shelves is a screen that says so
            // rather than an error over the whole window.
            tracing::warn!(error = %e, "could not seed the library");
        }
        let mut out = Vec::new();
        for kind in vault.kinds()? {
            // Two `COUNT(*)`s over clear index columns, so listing ten shelves
            // decrypts ten records and nothing else.
            let (items, open) = vault
                .with_store(|s| {
                    s.library().map(|l| l.count_items(kind.id)).unwrap_or_else(|| Ok((0, 0)))
                })
                .unwrap_or((0, 0));
            out.push(KindInfo { kind, items, open });
        }
        Ok(out)
    })
    .await
}

/// Mint a shelf. Unsaved: fill it in and pass it to `save_kind`.
///
/// The slug is derived from the name here rather than in a client, because it
/// is the key metadata lookups and quick capture match on and it has to be
/// stable, lower case and free of spaces whatever somebody typed.
async fn new_kind(svc: Arc<Service>, _ctx: Ctx, args: NewKind) -> CommandResult<Kind> {
    let _ = svc.require()?;
    let name = args.name.trim();
    let singular = if args.singular.trim().is_empty() { name } else { args.singular.trim() };
    Ok(Kind::new(&slugify(singular), name, singular))
}

/// A stable, lower-case, hyphenless key for a name somebody typed.
///
/// Empty in, `custom` out: a shelf with no slug could never be looked up or
/// captured into, and refusing to create it over a punctuation-only name is a
/// worse answer than giving it a dull one.
fn slugify(name: &str) -> String {
    let out: String =
        name.trim().to_lowercase().chars().filter(|c| c.is_alphanumeric()).take(24).collect();
    if out.is_empty() { "custom".to_string() } else { out }
}

async fn save_kind(svc: Arc<Service>, _ctx: Ctx, args: SaveKind) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.save_kind(&args.kind)).await
}

/// Delete the shelf, everything on it, and every log row those items had.
async fn delete_kind(svc: Arc<Service>, _ctx: Ctx, args: KindRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_kind(args.id)).await
}

async fn list_items(svc: Arc<Service>, _ctx: Ctx, args: Items) -> CommandResult<Vec<Item>> {
    svc.on_vault(move |vault| vault.items(&args.query)).await
}

async fn get_item(svc: Arc<Service>, _ctx: Ctx, args: ItemRef) -> CommandResult<Item> {
    svc.on_vault(move |vault| vault.item(args.id)).await
}

async fn save_item(svc: Arc<Service>, _ctx: Ctx, args: SaveItem) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.save_item(&args.item)).await
}

/// One write for many items: what a re-ordered shelf is.
async fn save_items(svc: Arc<Service>, _ctx: Ctx, args: SaveItems) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.save_items(&args.items)).await
}

/// Delete the item and its whole log.
async fn delete_item(svc: Arc<Service>, _ctx: Ctx, args: ItemRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_item(args.id)).await
}

/// Add something to a shelf, and -- if asked -- go and find out what it is.
///
/// One command rather than create-then-enrich, because the two are not
/// independent from a caller's point of view: what it wants back is the
/// finished card, and a two-step version would either draw a blank card that
/// changes under the cursor a second later or make the caller sequence two
/// awaits and handle a failure between them.
///
/// The lookup is best-effort by design, and it happens *after* the item is on
/// disk. A network that is off, a source that is down, a title nothing has
/// heard of -- none of those should stop something being added to a list, which
/// is the entire job of this app. `looked_up` says whether anything was found,
/// so a caller can offer to search again rather than silently implying it tried.
async fn add_item(svc: Arc<Service>, ctx: Ctx, args: AddItem) -> CommandResult<AddedItem> {
    let vault = svc.require()?;
    let title = args.title.trim().to_string();
    if title.is_empty() {
        return Err(CommandError::new(codes::INVALID, "give it a name and it will be added"));
    }
    let kind_id = args.kind_id;
    let kind = {
        let vault = vault.clone();
        blocking(move || Ok(vault.kind(kind_id)?)).await?
    };
    let mut item = Item::new(kind_id, &title);

    // Written *before* the lookup, not after.
    //
    // This is the ordering the whole feature turns on. A lookup can take up to
    // the fetch timeout, and if the item were only minted in memory until it
    // came back, an app that was quit -- or a machine that ran out of battery --
    // during those seconds would lose the thing somebody was trying not to
    // forget. Enriching costs a second write; getting this backwards costs the
    // note.
    {
        let (vault, saved) = (vault.clone(), item.clone());
        blocking(move || Ok(vault.save_item(&saved)?)).await?;
    }

    // A lookup is a request leaving the machine, so it needs the scope for
    // that. Refusing the *whole command* would be the wrong answer: a client
    // that may keep a list but not reach the web should still be able to add
    // something to it, and the item is already saved.
    if !args.lookup || !ctx.holds(crate::ctx::Scope::Web) {
        return Ok(AddedItem { item, looked_up: false });
    }

    // The first of a few that can be taken for what was typed without
    // anybody looking. A catalogue's first answer always can; a general
    // source's -- an encyclopedia's, the open web's -- only when it names
    // the thing, or a beer called Pale Fire arrives with Nabokov's cover.
    // See `SearchResult::answers`.
    let hit = match websearch::lookup(&title, &kind, 3).await {
        Ok(hits) => hits.into_iter().find(|hit| hit.answers(&title)),
        // Worth a line in the log and nothing more: the item is already on
        // disk, and a network that is off is not a reason to refuse to keep a
        // list. See the doc comment.
        Err(e) => {
            tracing::info!(error = %e, "could not look up a new item");
            None
        }
    };
    let Some(hit) = hit else { return Ok(AddedItem { item, looked_up: false }) };

    websearch::apply_and_cover(&vault, &hit, &kind, &mut item, false).await;
    let (vault, saved) = (vault.clone(), item.clone());
    // The second write is the enrichment. If *it* fails, the item is still
    // there with the title that was typed, which is the outcome to prefer.
    blocking(move || Ok(vault.save_item(&saved)?)).await?;
    Ok(AddedItem { item, looked_up: true })
}

/// Make a picture already in the vault into a cover, and return the id of
/// the cover -- which is the same id when the picture was one already.
///
/// For a file chosen off the disk. It arrives through `put_blob` like any
/// attachment, because that is the one path bytes take into the vault, and
/// is then made the size every other cover is made on its way in -- see
/// `covers.rs`. The original is not deleted here: nothing refers to it once
/// the item is saved with the new id, and garbage collection takes it on the
/// usual grace period, as it takes a cover somebody replaced.
async fn shrink_cover(svc: Arc<Service>, _ctx: Ctx, args: ShrinkCover) -> CommandResult<String> {
    let vault = svc.require()?;
    blocking(move || {
        let picture = vault.blob(args.blob)?;
        Ok(match covers::shrink(&picture) {
            Some(cover) => vault.put_blob(&cover)?.to_hex(),
            None => args.blob.to_hex(),
        })
    })
    .await
}

/// Move an item to `status`, dating it and -- optionally -- logging it.
///
/// The dates and the log row are coupled here rather than left to a client
/// because they are the same act. Marking a book read is the moment "finished
/// on" is known and the moment the log gains the row that makes "what did I
/// read this year" answerable, and an interface that had to remember to do all
/// three would eventually do two.
///
/// `Vault::save_item` still does the writing, so nothing here can produce an
/// item the ordinary save path would refuse.
async fn set_item_status(svc: Arc<Service>, _ctx: Ctx, args: SetStatus) -> CommandResult<Item> {
    let vault = svc.require()?;
    let today = svc.today();
    let tz = svc.zone_name();
    blocking(move || {
        let mut item = vault.item(args.id)?;
        if item.status == args.status {
            return Ok(item);
        }
        item.set_status(args.status, today);
        vault.save_item(&item)?;

        // Only the transitions that mean something happened on a day. Moving
        // something back to the wishlist is a correction, not an event, and
        // logging it would put a line in the history saying nothing.
        let event = match args.status {
            ItemStatus::Active => Some(LogEvent::Started),
            ItemStatus::Done => Some(LogEvent::Finished),
            ItemStatus::Paused | ItemStatus::Abandoned => Some(LogEvent::Stopped),
            ItemStatus::Wishlist => None,
        };
        if args.log
            && let Some(event) = event
        {
            vault.save_log(&LogEntry::new(item.id, event, today, &tz))?;
        }
        Ok(item)
    })
    .await
}

/// Record where you have got to, and log it.
///
/// The log row is what makes a reading pace visible later; the field on the
/// item is what the card draws now. Both, from one action, for the reason given
/// on [`set_item_status`].
async fn set_item_progress(svc: Arc<Service>, _ctx: Ctx, args: SetProgress) -> CommandResult<Item> {
    let vault = svc.require()?;
    let today = svc.today();
    let tz = svc.zone_name();
    let now = svc.now();
    blocking(move || {
        let mut item = vault.item(args.id)?;
        let kind_id = item.kind_id;
        let shelf_unit = || vault.kind(kind_id).map(|k| k.progress_unit).unwrap_or_default();
        item.set_progress(args.position, args.total, shelf_unit, today);
        item.updated_at = now;
        vault.save_item(&item)?;

        if args.log {
            let mut entry = LogEntry::new(item.id, LogEvent::Progress, today, &tz);
            entry.position = Some(args.position);
            vault.save_log(&entry)?;
        }
        Ok(item)
    })
    .await
}

async fn list_logs(svc: Arc<Service>, ctx: Ctx, args: Logs) -> CommandResult<Vec<LogEntry>> {
    let journal = ctx.holds(Scope::Journals);
    let mut rows = svc.on_vault(move |vault| vault.logs(&args.query)).await?;
    // A catch-up the journal described keeps a few of its words; a client
    // given the library and not the journal does not get them this way.
    if !journal {
        for log in rows.iter_mut().filter(|l| note_from_journal(l)) {
            log.note.clear();
        }
    }
    Ok(rows)
}

/// Mint a log row dated today on the person's own calendar. Unsaved.
///
/// The date and the time zone are resolved here rather than in a webview so
/// that "what did I finish today" is decided by the same code that decides
/// which day a journal entry is filed under.
async fn new_log(svc: Arc<Service>, _ctx: Ctx, args: NewLog) -> CommandResult<LogEntry> {
    let _ = svc.require()?;
    Ok(LogEntry::new(args.item_id, args.event, svc.today(), svc.zone_name()))
}

async fn save_log(svc: Arc<Service>, _ctx: Ctx, args: SaveLog) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.save_log(&args.log)).await
}

async fn delete_log(svc: Arc<Service>, _ctx: Ctx, args: LogRef) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.delete_log(args.id)).await
}

/// What Settings draws about keeping in touch: the choices, and what the last
/// pass did. Not the record: what a pass remembers is nobody's to edit.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepInTouchStatus {
    pub settings: KeepInTouchSettings,
    pub last_run: Option<jiff::civil::Date>,
    pub last_report: Option<PassReport>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveKeepInTouch {
    pub settings: KeepInTouchSettings,
}

async fn keep_in_touch_status(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<KeepInTouchStatus> {
    svc.on_vault(move |vault| {
        let record = vault.keep_in_touch()?;
        Ok(KeepInTouchStatus {
            settings: record.settings,
            last_run: record.last_run,
            last_report: record.last_report,
        })
    })
    .await
}

async fn save_keep_in_touch_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SaveKeepInTouch,
) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.save_keep_in_touch_settings(&args.settings)).await
}

/// Everybody with a frequency, most overdue first, those with time left included.
async fn list_people_due(
    svc: Arc<Service>,
    ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<PersonDue>> {
    let now = svc.now();
    let journal = ctx.holds(Scope::Journals);
    let people = svc
        .on_vault(move |vault| {
            let tz = vault.person_tz();
            let zone = jiff::tz::TimeZone::get(&tz).unwrap_or(jiff::tz::TimeZone::UTC);
            let today = now.to_zoned(zone).date();
            vault.people_due(today, &tz)
        })
        .await?;
    Ok(if journal { people } else { people.into_iter().map(PersonDue::without_journal).collect() })
}

async fn run_keep_in_touch(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<PassReport> {
    crate::keepintouch::run_now(&svc).await
}

/// Counts for the library sidebar, as of the person's own calendar year.
async fn library_stats(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<LibraryStats> {
    let vault = svc.require()?;
    let year = svc.today().year();
    blocking(move || Ok(vault.library_stats(year)?)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemFromFile {
    pub file: FileId,
    /// The shelf; left out, an EPUB goes to Books, a PDF with a DOI to
    /// Articles, and anything else to Books.
    #[serde(default)]
    pub kind_id: Option<KindId>,
}

/// The largest EPUB read whole to take its cover out. A book is a few
/// megabytes and an illustrated one tens of them; past this, the item is
/// made without a cover rather than a vault holding a quarter of a gigabyte
/// in memory for one picture.
const MAX_COVER_SOURCE_BYTES: u64 = 128 * 1024 * 1024;

/// A new item, not yet saved, with what is still to be done about it: the
/// shelf it is for, the DOI the file names if it names one, and the cover
/// picture if it has one.
struct Made {
    item: Item,
    kind: Kind,
    doi: Option<String>,
    cover: Option<Vec<u8>>,
    /// Whether the file is a recording or a film, whose words are still to be
    /// got: the transcription is asked for once the item is kept.
    listen: bool,
}

/// What reading a file for an item settled, before anything is fetched.
enum FromFile {
    /// An item for this file is already on the shelf. Boxed, as the other
    /// answer is: both are large, and only one is ever made.
    Held(Box<Item>),
    /// A new one: an item, its shelf and what to fetch for it.
    Made(Box<Made>),
}

/// The file, checked to be one an item may be made from: not one of
/// Health's, there and not in the trash, and in a format that is read.
fn document_file(vault: &Vault, id: FileId) -> CommandResult<(FileEntry, DocFormat)> {
    let file = vault.file(id)?;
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
    match DocFormat::of_file(&file) {
        // A picture is understood, but it is not a thing for a shelf.
        Some(format) if format.reading() != Reading::Look => Ok((file, format)),
        _ => Err(CommandError::new(
            codes::UNSUPPORTED,
            "that file is not a document or a recording this app reads -- a PDF, an EPUB, an \
             Office file, Markdown, text, a web page, or sound or film -- so there is nothing to \
             make an item from",
        )),
    }
}

/// The item already on `kind`'s shelf that names `file`, if there is one.
fn held_on(vault: &Vault, kind: KindId, file: FileId) -> CommandResult<Option<Item>> {
    let on_shelf = vault.items(&ItemQuery::on_shelf(kind))?;
    Ok(on_shelf.into_iter().find(|item| item.files.contains(&file)))
}

/// Did reading `file` fail on what is in it, rather than on getting at it?
///
/// Asked after a read has failed. A file that is still a document that may be
/// read, and whose bytes are there to be counted, was got at: what went wrong
/// was inside it -- more than a document is read up to, a scan with no text, a
/// PDF the parser cannot make sense of. A refusal (Health's, in the trash, not
/// a document) or a file that cannot be reached (the folder is away, it has
/// gone from the disk, the vault is locked) is not that, and stays the
/// failure it was.
fn failed_on_its_contents(vault: &Vault, file: &FileEntry) -> bool {
    readable(file).is_ok() && vault.file_len(file.id).is_ok()
}

/// What the file says about itself, or `None` when it could be got at and not
/// read as a document: such a file is still a thing a person wants on a shelf,
/// and an item made from its name is better than none. Blocking: a document's
/// first read is a parse.
fn read_text(
    vault: &Vault,
    documents: &DocumentsState,
    file: &FileEntry,
) -> CommandResult<Option<Arc<DocText>>> {
    match documents.text(vault, file) {
        Ok(text) => Ok(Some(text)),
        Err(e) if failed_on_its_contents(vault, file) => {
            tracing::info!(error = %e, "making an item from a file's name: it could not be read");
            Ok(None)
        }
        Err(e) => Err(e.into()),
    }
}

/// Read the document and settle everything about the item that needs the
/// vault and the file but not the network. Blocking: a document's first read
/// is a parse.
///
/// A document that cannot be read is made from nothing but its name -- an empty
/// [`DocMeta`], the shelf chosen from its format alone, and no cover and no
/// DOI to look up.
fn read_for_item(
    vault: &Vault,
    documents: &DocumentsState,
    file: &FileEntry,
    format: DocFormat,
    wanted: Option<KindId>,
) -> CommandResult<FromFile> {
    let text = read_text(vault, documents, file)?;
    let unread = DocMeta::default();
    let meta = text.as_deref().map_or(&unread, |t| &t.meta);
    let kind = match wanted {
        Some(id) => vault.kind(id)?,
        None => {
            let kinds = vault.kinds()?;
            shelf_for_document(&kinds, format, meta).cloned().ok_or_else(|| {
                CommandError::new(
                    codes::NOT_FOUND,
                    "there is no shelf to put it on; make one in the library first",
                )
            })?
        }
    };
    if let Some(held) = held_on(vault, kind.id, file.id)? {
        return Ok(FromFile::Held(Box::new(held)));
    }

    let item = item_from_document(&kind, file.id, &file.name, meta);
    let cover = (format == DocFormat::Epub && !meta.cover.trim().is_empty())
        .then(|| epub_cover(vault, file, &meta.cover))
        .flatten();
    Ok(FromFile::Made(Box::new(Made { item, kind, doi: doi_in(meta), cover, listen: false })))
}

/// What a recording or a film says about itself -- its tags, its cover, how
/// long it is -- and the item that makes. Blocking: the file is opened, and a
/// sealed one is first decrypted into a private copy.
///
/// A file that could be got at and not read as a recording is made from its
/// name alone, as a document that cannot be parsed is: a person who pressed the
/// button wants it on a shelf. A file that cannot be got at is the failure it
/// was.
fn read_for_media_item(
    vault: &Vault,
    file: &FileEntry,
    wanted: Option<KindId>,
) -> CommandResult<FromFile> {
    // A private scratch copy that goes when this is done, not the shared
    // "open in another program" copy: that one would stay on disk in the
    // clear, and making it empties the folder a person may have open.
    let copy = crate::speech::recording::PlainCopy::of(vault, file)?;
    let film = format_is_film(file);
    let folder = file.dir().unwrap_or("");
    let placed = Placed { name: &file.name, folder, film };
    let probed = match probe(&copy.path, placed) {
        Ok(probed) => probed,
        Err(e) => {
            tracing::info!(error = %e, "making an item from a recording's name: it could not be read");
            let kind = if film { ContentKind::Video } else { ContentKind::Recording };
            Probed { facts: MediaFacts { kind, ..Default::default() }, ..Default::default() }
        }
    };
    // Nothing below reads the file, so a sealed one's plaintext goes now.
    drop(copy);
    let kind = match wanted {
        Some(id) => vault.kind(id)?,
        None => {
            let kinds = vault.kinds()?;
            shelf_for_media(&kinds, &probed.facts).cloned().ok_or_else(|| {
                CommandError::new(
                    codes::NOT_FOUND,
                    "there is no shelf to put it on; make one in the library first",
                )
            })?
        }
    };
    if let Some(held) = held_on(vault, kind.id, file.id)? {
        return Ok(FromFile::Held(Box::new(held)));
    }
    let item = item_from_media(&kind, file.id, &file.name, &probed.meta, &probed.facts);
    let cover = probed.cover.filter(|bytes| {
        bytes.len() as u64 <= MAX_COVER_SOURCE_BYTES
            && matches!(
                jatayu_core::media::sniff_mime(bytes),
                "image/jpeg" | "image/png" | "image/gif" | "image/webp"
            )
    });
    Ok(FromFile::Made(Box::new(Made { item, kind, doi: None, cover, listen: true })))
}

fn format_is_film(file: &FileEntry) -> bool {
    file.kind == jatayu_core::files::FileKind::Video
}

/// An EPUB's cover picture, as the bytes of a picture this app can make a
/// cover of; `None` for anything else, which is a book without a cover and
/// no worse.
fn epub_cover(vault: &Vault, file: &FileEntry, path: &str) -> Option<Vec<u8>> {
    let len = vault.file_len(file.id).ok().filter(|len| *len <= MAX_COVER_SOURCE_BYTES)?;
    let book = vault.read_file_range(file.id, 0, len).ok()?;
    read_resource(DocFormat::Epub, &book, path).filter(is_cover_picture).map(|r| r.bytes)
}

/// Is this a picture a cover can be made from? By what the bytes are, not by
/// what the book calls them: a vector cover, or one in a format nothing here
/// decodes, would be stored as it came and drawn as a broken picture.
fn is_cover_picture(resource: &Resource) -> bool {
    matches!(
        jatayu_core::media::sniff_mime(&resource.bytes),
        "image/jpeg" | "image/png" | "image/gif" | "image/webp"
    )
}

/// Put a document from the files folder on a shelf: a new item filled from
/// what the file says about itself -- an EPUB's title, authors, identifiers
/// and its own cover; a PDF's information and the DOI on its first page,
/// looked up -- with the file as its [`Item::files`]. Needs `Files` as well
/// as `Library`.
///
/// The DOI is looked up on Crossref when the connection may reach the web,
/// and what Crossref says replaces what the file says about itself: a PDF's
/// title is whatever a word processor left in it, and a DOI is the one thing
/// that names the article. Best-effort, like every lookup here: a network
/// that is off or a DOI Crossref has never heard of leaves the item as the
/// file made it.
///
/// An item for this file already on the shelf is returned as it is, so
/// pressing the button twice is one item.
async fn create_item_from_file(
    svc: Arc<Service>,
    ctx: Ctx,
    args: ItemFromFile,
) -> CommandResult<Item> {
    // The command is the library's, and reads a file: it needs the scope for
    // both, or a library-only connection could read any document by naming
    // it.
    ctx.require(Scope::Files)?;
    let vault = svc.require_unlocked()?;

    let (file, format) = {
        let (vault, id) = (vault.clone(), args.file);
        blocking(move || document_file(&vault, id)).await?
    };
    let prepared = {
        let vault = vault.clone();
        let (file, wanted) = (file.clone(), args.kind_id);
        if format.reading() == Reading::Listen {
            blocking(move || read_for_media_item(&vault, &file, wanted)).await?
        } else {
            let documents = svc.documents()?;
            blocking(move || read_for_item(&vault, &documents, &file, format, wanted)).await?
        }
    };
    let Made { mut item, kind, doi, cover, listen } = match prepared {
        FromFile::Held(item) => return Ok(*item),
        FromFile::Made(made) => *made,
    };

    if let Some(doi) = doi
        && ctx.holds(Scope::Web)
    {
        match websearch::lookup_doi(&doi).await {
            Ok(Some(mut hit)) => {
                jatayu_core::websearch::fit_to_shelf(&mut hit, &kind);
                // Over what the file said: the DOI is the better witness.
                jatayu_core::websearch::apply(&hit, &kind, &mut item, true);
            }
            Ok(None) => {}
            Err(e) => tracing::info!(error = %e, "could not look up the DOI a file names"),
        }
    }
    if let Some(bytes) = cover {
        match covers::store(&vault, bytes).await {
            Ok(blob) => item.cover = Some(blob),
            Err(e) => tracing::warn!(error = %e, "could not store a book's own cover"),
        }
    }

    let (kind_id, file_id) = (kind.id, file.id);
    let kept = blocking(move || {
        // Looked at again where the write is: a second press that began
        // while the first was fetching has not seen the first's item.
        if let Some(held) = held_on(&vault, kind_id, file_id)? {
            return Ok(held);
        }
        vault.save_item(&item)?;
        Ok(item)
    })
    .await?;
    if listen {
        // Its words are the item's words to the assistant: made now, at the
        // front of the queue, so that asking about the book finds them.
        ask(&svc, Subject::File(file_id), Priority::Asked);
    }
    Ok(kept)
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "create_item_from_file", scope: Library, effect: Write,
        change: Item / Created,
        args: ItemFromFile, returns: "Item",
        signature: &[("file", "FileId", true), ("kindId", "KindId", false)],
        run: create_item_from_file,
    },
    command! {
        name: "list_kinds", scope: Library, effect: Read,
        args: Nothing, returns: "KindInfo[]", signature: &[],
        run: list_kinds,
    },
    command! {
        name: "new_kind", scope: Library, effect: Read,
        args: NewKind, returns: "Kind",
        signature: &[("name", "string", true), ("singular", "string", true)],
        run: new_kind,
    },
    command! {
        name: "save_kind", scope: Library, effect: Write,
        change: Shelf / Updated,
        id: |a: &SaveKind| Some(a.kind.id.to_string()),
        args: SaveKind, returns: "void",
        signature: &[("kind", "Kind", true)],
        run: save_kind,
    },
    command! {
        name: "delete_kind", scope: Library, effect: Destructive,
        change: Shelf / Deleted,
        id: |a: &KindRef| Some(a.id.to_string()),
        args: KindRef, returns: "void",
        signature: &[("id", "KindId", true)],
        run: delete_kind,
    },
    command! {
        name: "list_items", scope: Library, effect: Read,
        args: Items, returns: "Item[]",
        signature: &[("query", "ItemQuery", true)],
        run: list_items,
    },
    command! {
        name: "get_item", scope: Library, effect: Read,
        args: ItemRef, returns: "Item",
        signature: &[("id", "ItemId", true)],
        run: get_item,
    },
    command! {
        name: "save_item", scope: Library, effect: Write,
        change: Item / Updated,
        id: |a: &SaveItem| Some(a.item.id.to_string()),
        args: SaveItem, returns: "void",
        signature: &[("item", "Item", true)],
        run: save_item,
    },
    command! {
        name: "save_items", scope: Library, effect: Write,
        change: Item / Updated,
        ids: |a: &SaveItems| a.items.iter().map(|i| i.id.to_string()).collect(),
        args: SaveItems, returns: "void",
        signature: &[("items", "Item[]", true)],
        run: save_items,
    },
    command! {
        name: "delete_item", scope: Library, effect: Destructive,
        change: Item / Deleted,
        id: |a: &ItemRef| Some(a.id.to_string()),
        args: ItemRef, returns: "void",
        signature: &[("id", "ItemId", true)],
        run: delete_item,
    },
    command! {
        name: "add_item", scope: Library, effect: Write,
        change: Item / Created,
        args: AddItem, returns: "AddedItem",
        signature: &[
            ("kindId", "KindId", true),
            ("title", "string", true),
            ("lookup", "boolean", true),
        ],
        run: add_item,
    },
    command! {
        name: "shrink_cover", scope: Library, effect: Write,
        args: ShrinkCover, returns: "string",
        signature: &[("blob", "string", true)],
        run: shrink_cover,
    },
    command! {
        name: "set_item_status", scope: Library, effect: Write,
        change: Item / Updated,
        id: |a: &SetStatus| Some(a.id.to_string()),
        args: SetStatus, returns: "Item",
        signature: &[("id", "ItemId", true), ("status", "ItemStatus", true), ("log", "boolean", true)],
        run: set_item_status,
    },
    command! {
        name: "set_item_progress", scope: Library, effect: Write,
        change: Item / Updated,
        id: |a: &SetProgress| Some(a.id.to_string()),
        args: SetProgress, returns: "Item",
        signature: &[
            ("id", "ItemId", true),
            ("position", "number", true),
            ("total", "number | null", false),
            ("log", "boolean", true),
        ],
        run: set_item_progress,
    },
    command! {
        name: "list_logs", scope: Library, effect: Read,
        args: Logs, returns: "LogEntry[]",
        signature: &[("query", "LogQuery", true)],
        run: list_logs,
    },
    command! {
        name: "new_log", scope: Library, effect: Read,
        args: NewLog, returns: "LogEntry",
        signature: &[("itemId", "ItemId", true), ("event", "LogEvent", true)],
        run: new_log,
    },
    command! {
        name: "save_log", scope: Library, effect: Write,
        change: Log / Updated,
        id: |a: &SaveLog| Some(a.log.id.to_string()),
        args: SaveLog, returns: "void",
        signature: &[("log", "LogEntry", true)],
        run: save_log,
    },
    command! {
        name: "delete_log", scope: Library, effect: Destructive,
        change: Log / Deleted,
        id: |a: &LogRef| Some(a.id.to_string()),
        args: LogRef, returns: "void",
        signature: &[("id", "LogId", true)],
        run: delete_log,
    },
    command! {
        name: "keep_in_touch_status", scope: Library, effect: Read,
        args: Nothing, returns: "KeepInTouchStatus", signature: &[],
        run: keep_in_touch_status,
    },
    command! {
        name: "save_keep_in_touch_settings", scope: Library, effect: Write,
        change: Settings / Updated,
        args: SaveKeepInTouch, returns: "void",
        signature: &[("settings", "KeepInTouchSettings", true)],
        run: save_keep_in_touch_settings,
    },
    command! {
        name: "list_people_due", scope: Library, effect: Read,
        args: Nothing, returns: "PersonDue[]", signature: &[],
        run: list_people_due,
    },
    command! {
        name: "run_keep_in_touch", scope: Library, effect: Write,
        change: Log / Updated,
        args: Nothing, returns: "PassReport", signature: &[],
        run: run_keep_in_touch,
    },
    command! {
        name: "library_stats", scope: Library, effect: Read,
        args: Nothing, returns: "LibraryStats", signature: &[],
        run: library_stats,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::files::ImportOptions;

    fn test_vault() -> (Arc<Vault>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig { password: None, ..Default::default() },
        )
        .unwrap();
        vault.seed_library().unwrap();
        (Arc::new(vault), dir)
    }

    /// A file in the catalog, sealed so that no files folder is needed.
    fn sealed(vault: &Vault, name: &str, bytes: &[u8], origin: FileOrigin) -> FileEntry {
        let opts = ImportOptions { encrypted: Some(true), ..ImportOptions::new(origin) };
        vault.import_bytes(bytes, name, &opts).unwrap()
    }

    #[test]
    fn only_a_document_that_is_there_and_not_healths_may_be_made_an_item() {
        let (vault, _dir) = test_vault();

        let notes = sealed(&vault, "notes.md", b"# Notes", FileOrigin::Files);
        let (found, format) = document_file(&vault, notes.id).unwrap();
        assert_eq!((found.id, format), (notes.id, DocFormat::Markdown));

        // One of Health's, though it is a PDF: refused whoever asks.
        let labs = sealed(&vault, "labs.pdf", b"%PDF-1.4 labs", FileOrigin::Health);
        let err = document_file(&vault, labs.id).unwrap_err();
        assert_eq!(err.code, codes::FORBIDDEN, "{}", err.message);
        assert!(err.message.contains("Health"), "{}", err.message);

        // A picture is not a document.
        let picture = sealed(&vault, "boat.png", b"\x89PNG\r\n\x1a\nnot really", FileOrigin::Files);
        let err = document_file(&vault, picture.id).unwrap_err();
        assert_eq!(err.code, codes::UNSUPPORTED, "{}", err.message);

        // In the trash, and not in the catalog at all.
        let old = sealed(&vault, "old.md", b"# Old", FileOrigin::Files);
        vault.trash_files(&[old.id]).unwrap();
        let err = document_file(&vault, old.id).unwrap_err();
        assert_eq!(err.code, codes::INVALID, "{}", err.message);
        let err = document_file(&vault, FileId::new()).unwrap_err();
        assert_eq!(err.code, codes::NOT_FOUND, "{}", err.message);
    }

    #[test]
    fn a_failed_read_is_the_files_own_only_when_the_file_was_got_at_and_may_be_read() {
        let (vault, _dir) = test_vault();

        // A document that is there: whatever went wrong was in its contents.
        let scan = sealed(&vault, "scan.pdf", b"not a pdf at all", FileOrigin::Files);
        assert!(failed_on_its_contents(&vault, &scan));

        // A refusal stays one: Health's, nothing anything reads, in the trash.
        let labs = sealed(&vault, "labs.pdf", b"%PDF-1.4 labs", FileOrigin::Health);
        assert!(!failed_on_its_contents(&vault, &labs));
        let archive = sealed(&vault, "photos.zip", b"PK\x03\x04not really", FileOrigin::Files);
        assert!(!failed_on_its_contents(&vault, &archive));
        let old = sealed(&vault, "old.md", b"# Old", FileOrigin::Files);
        let trashed = vault.trash_files(&[old.id]).unwrap().remove(0);
        assert!(!failed_on_its_contents(&vault, &trashed));

        // And so does a file that cannot be got at: one the catalog knows and
        // the vault cannot count, which is what a missing record looks like.
        let mut ghost = scan.clone();
        ghost.id = FileId::new();
        assert!(!failed_on_its_contents(&vault, &ghost));
    }

    #[test]
    fn the_item_already_on_a_shelf_for_a_file_is_the_one_found() {
        let (vault, _dir) = test_vault();
        let kinds = vault.kinds().unwrap();
        let shelf = |slug: &str| kinds.iter().find(|k| k.slug == slug).unwrap().id;
        let epub = sealed(&vault, "dune.epub", b"PK", FileOrigin::Files);
        let other = sealed(&vault, "other.epub", b"PK2", FileOrigin::Files);

        let mut dune = Item::new(shelf("book"), "Dune");
        dune.files = vec![other.id, epub.id];
        vault.save_item(&dune).unwrap();

        let held = held_on(&vault, shelf("book"), epub.id).unwrap().unwrap();
        assert_eq!(held.id, dune.id, "named anywhere in its files, not only first");
        // The same file on another shelf is another item's to make.
        assert!(held_on(&vault, shelf("article"), epub.id).unwrap().is_none());
        let unnamed = sealed(&vault, "third.epub", b"PK3", FileOrigin::Files);
        assert!(held_on(&vault, shelf("book"), unnamed.id).unwrap().is_none());
    }

    #[test]
    fn only_a_picture_a_cover_can_be_made_of_is_taken_from_a_book() {
        let resource = |bytes: &[u8]| Resource { mime: "image/x".into(), bytes: bytes.to_vec() };
        assert!(is_cover_picture(&resource(b"\x89PNG\r\n\x1a\n....")));
        assert!(is_cover_picture(&resource(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10])));
        assert!(is_cover_picture(&resource(b"GIF89a....")));
        // Whatever the book says it is: a vector cover would be stored as it
        // came and drawn as a broken picture, and so would a page of text.
        assert!(!is_cover_picture(&resource(b"<svg xmlns='http://www.w3.org/2000/svg'/>")));
        assert!(!is_cover_picture(&resource(b"<html>a cover page</html>")));
        assert!(!is_cover_picture(&resource(b"")));
    }
}
