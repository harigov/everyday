//! Getting a vault's contents out of it, and back in.
//!
//! Everything in Jatayu is stored sealed, in a database, under a key one
//! person holds. That is the point of it, and it is also the thing that makes
//! a promise necessary: *your writing is yours, and you can walk away with
//! it.* An application that can only be read by itself is one you are
//! trapped in, however good its encryption.
//!
//! So this crate turns the vault into a folder of files that other programs
//! already read — Markdown with front matter, iCalendar, CSV — and reads such
//! a folder back. There is no Jatayu format anywhere in it. The archive is
//! a zip because that is what all three desktops open by double-clicking; the
//! files inside it are what they would be if you had kept your journal in a
//! text editor all along.
//!
//! # An app declares its own
//!
//! ```text
//!   Portable ── spec()    what this is, and what shape it is written in
//!            ── tally()   how many records there are to hand over
//!            ── export()  write them, into a folder that is yours alone
//!            ── import()  read them back
//! ```
//!
//! Each app implements [`Portable`] once, in `parts/`, and adds a line to
//! [`PARTS`]. Nothing else learns that it exists: the chooser in settings is
//! drawn from [`survey`], the archive's manifest and its README are generated
//! from the same specs, and the commands in the service take a list of part
//! ids they never interpret. The fifth app becomes exportable by being
//! written, not by somebody remembering to extend a match arm here — which is
//! the same reasoning that put the command table in
//! [`jatayu_service::domains`] and the change vocabulary in one enum.
//!
//! A part owns a folder in the archive and can see nothing outside it. On the
//! way out [`Files`] prefixes every name it is given; on the way back in
//! [`Part`] only offers the files under that prefix. Two apps therefore
//! cannot collide, and an app cannot read another's records by reaching into
//! its folder — which matters most for the app that will one day hold
//! passwords.
//!
//! # What is deliberately not here
//!
//! **Secrets.** The assistant's API key, the device tokens, the wrapped data
//! key, and — since `docs/plans/mail.md` phase 1 — every account's refresh
//! token, password and client secret. An export is a plaintext file that
//! will end up in a Downloads folder, and a credential in it is a credential
//! leaked. The vault's own `backup` — which copies it *sealed* — is the
//! thing that carries those, and it is a different verb on purpose.
//!
//! **Accounts and mail entirely.** Not only their secrets: the account
//! records themselves, and everything mail's later phases add under them,
//! have no part in [`PARTS`] and gain no `Portable` implementation. The
//! plan is explicit about this — "the server is the backup;
//! `jatayu-transfer` skips mail and accounts, and says so" — because a
//! folder of `.eml` files with the account that fetched them beside it in
//! plain text is a bigger leak than any other part of this crate hands
//! over, and because the provider is already keeping every message this
//! would re-export. Adding a part later is possible in principle, the same
//! way it is for anything else in [`PARTS`]; nothing about this crate's
//! design forbids it, and this paragraph is only true until somebody
//! decides otherwise and writes one.
//!
//! **A promise of perfect fidelity in both directions.** Markdown does not
//! have a node type for everything the editor can produce, and CSV has no
//! opinion about a `#rrggbb`. Where a field has nowhere to go in the format,
//! it goes in the front matter beside it; where even that would be silly, it
//! is lost, and the [`Spec`] says so in words the settings dialog shows.

mod manifest;
mod parts;
pub(crate) mod text;
pub mod zip;

use jatayu_core::store::JournalStore;
use jatayu_core::{Error, Result, Vault};
use std::collections::BTreeMap;
use std::io::Write;

pub use manifest::{Manifest, PartEntry};

/// What one app hands over, in the terms a chooser needs.
pub struct Spec {
    /// Stable id. Also the archive folder, so it may not change once shipped
    /// without making older archives unreadable by name.
    pub id: &'static str,
    /// What the app is called, as the app bar calls it.
    pub label: &'static str,
    /// What is in here, in one line, for somebody deciding whether to tick it.
    pub summary: &'static str,
    /// The format, named the way its own community names it -- "Markdown with
    /// YAML front matter", "iCalendar (.ics)" -- so a person can tell at a
    /// glance what will open it.
    pub format: &'static str,
    /// Whether ticking "include attachments" changes anything here.
    pub media: bool,
    /// Can this be read back? A part may honestly answer no: the assistant's
    /// transcripts are a record of something that happened, and writing one
    /// into a vault would be minuting a conversation nobody had.
    pub imports: bool,
}

impl Spec {
    /// The folder this part owns, trailing slash included.
    fn folder(&self) -> String {
        format!("{}/", self.id)
    }
}

/// One app's half of an export.
///
/// Implementors live in `parts/` and are registered in [`PARTS`].
pub trait Portable: Send + Sync {
    fn spec(&self) -> &'static Spec;

    /// How many records there are, or `None` when this backend cannot hold
    /// them at all.
    ///
    /// `None` and `Some(0)` are different answers and the difference is shown:
    /// a vault whose backend has no task store should say the todo app is not
    /// stored here, not that there are no tasks.
    fn tally(&self, store: &dyn JournalStore) -> Result<Option<u64>>;

    /// Write this part's files.
    fn export(&self, store: &dyn JournalStore, out: &mut Files<'_>, opts: &Options) -> Result<()>;

    /// Read them back. Never called for a part whose spec says it does not
    /// import.
    fn import(&self, store: &dyn JournalStore, src: &Part<'_>, mode: Mode) -> Result<Report> {
        let _ = (store, src, mode);
        Err(Error::Unsupported("importing this app's records"))
    }
}

/// Every app that can hand its records over, in the order the app bar lists
/// them.
///
/// The whole registry. Adding an app is a module in `parts/` and a line here.
pub static PARTS: &[&dyn Portable] = &[
    &parts::journal::JOURNAL,
    &parts::notes::NOTES,
    &parts::templates::TEMPLATES,
    &parts::tasks::TASKS,
    &parts::calendar::CALENDAR,
    &parts::library::LIBRARY,
    &parts::news::NEWS,
    &parts::money::MONEY,
    &parts::screentime::SCREENTIME,
    &parts::health::HEALTH,
    &parts::trackers::TRACKERS,
    &parts::purpose::PURPOSE,
    &parts::assistant::ASSISTANT,
    &parts::you::YOU,
];

fn find(id: &str) -> Option<&'static dyn Portable> {
    PARTS.iter().copied().find(|p| p.spec().id == id)
}

/// What to include.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Part ids. Empty means every part this vault can offer, which is what
    /// the command line does when nobody said otherwise.
    pub parts: Vec<String>,
    /// Write the photographs, video and covers as well as the words.
    ///
    /// Off is not a smaller export of the same thing -- it is an export
    /// missing the pictures -- so the settings dialog shows what the media
    /// weighs before asking.
    pub media: bool,
}

impl Options {
    fn wants(&self, spec: &Spec) -> bool {
        self.parts.is_empty() || self.parts.iter().any(|p| p == spec.id)
    }
}

/// How an import treats a record the vault already has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Add what is missing; leave what is already here exactly as it is.
    ///
    /// The default, and the right one for reading somebody else's archive or
    /// an old one of your own: nothing you have written can be lost by it.
    #[default]
    Skip,
    /// Add what is missing and overwrite what is here from the archive.
    ///
    /// What "I edited the export in a text editor and want the changes back"
    /// needs. Destructive by design, which is why the interface asks twice
    /// and the dry run says how many records it would replace.
    Replace,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "skip" => Some(Mode::Skip),
            "replace" => Some(Mode::Replace),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Skip => "skip",
            Mode::Replace => "replace",
        }
    }
}

/// What one part's import did.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub part: String,
    pub added: u64,
    pub replaced: u64,
    /// Already here, and left alone.
    pub skipped: u64,
    /// Files that could not be read, named. Not an error: one unreadable note
    /// in four hundred should not cost somebody the other three hundred and
    /// ninety-nine, and a silent skip is how people lose things without
    /// knowing.
    #[serde(default)]
    pub problems: Vec<String>,
}

impl Report {
    pub fn new(part: &str) -> Self {
        Self { part: part.to_string(), ..Default::default() }
    }

    /// Count a record, by what happened to it.
    pub fn count(&mut self, existed: bool, mode: Mode) {
        match (existed, mode) {
            (false, _) => self.added += 1,
            (true, Mode::Replace) => self.replaced += 1,
            (true, Mode::Skip) => self.skipped += 1,
        }
    }

    /// Count a record by what [`land`] decided. The same three-way split as
    /// [`Report::count`], read off the enum a call site already has rather
    /// than a hand-kept `existed` boolean it would otherwise have to carry
    /// past the point where `land` already knew the answer.
    pub fn landed<T>(&mut self, landing: &Landing<T>) {
        match landing {
            Landing::Fresh(_) => self.added += 1,
            Landing::Existing(_) => self.replaced += 1,
            Landing::Skipped => self.skipped += 1,
        }
    }

    pub fn problem(&mut self, file: &str, why: impl std::fmt::Display) {
        self.problems.push(format!("{file}: {why}"));
    }

    pub fn touched(&self) -> u64 {
        self.added + self.replaced
    }
}

/// What became of a record an import is about to write, once its id has told
/// the part whether that id is already in the vault.
///
/// Every part's import used the same four steps with a different type in the
/// middle: parse the id from the file or mint one, look it up, leave already
/// -- here alone when the mode says to, and otherwise hand back something to
/// fill in and save. `land` is those four steps, done once; `Landing` is the
/// answer, which is either a record to fill in -- new, or about to be
/// overwritten -- or nothing further to do.
pub enum Landing<T> {
    /// Nothing here yet. Filled in and saved as a new record.
    Fresh(T),
    /// Already here, and the mode allows writing over it.
    Existing(T),
    /// Already here, and [`Mode::Skip`] says to leave it exactly as it is.
    Skipped,
}

impl<T> Landing<T> {
    /// The record to fill in and save, or `None` when [`Mode::Skip`] means
    /// there is nothing left for the caller to do.
    ///
    /// Borrowed rather than taken, and on purpose: a site fills the record
    /// in through this and saves it while `landing` is still whole, so that
    /// [`Report::landed`] -- called once the save has actually gone through
    /// -- still knows which of the three this was. Counting a save before
    /// finding out whether it succeeded is the bug this shape does not let a
    /// call site write.
    pub fn as_mut(&mut self) -> Option<&mut T> {
        match self {
            Landing::Fresh(t) | Landing::Existing(t) => Some(t),
            Landing::Skipped => None,
        }
    }
}

/// Decide what an import site does with a record at an id it may already
/// hold. `fresh` builds a new record and is only called when there is none
/// already, so it never pays for a `Type::new(..)` about to be thrown away.
pub fn land<T>(existing: Option<T>, fresh: impl FnOnce() -> T, mode: Mode) -> Landing<T> {
    match existing {
        Some(_) if mode == Mode::Skip => Landing::Skipped,
        Some(t) => Landing::Existing(t),
        None => Landing::Fresh(fresh()),
    }
}

/// What a vault can hand over right now.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartInfo {
    pub id: String,
    pub label: String,
    pub summary: String,
    pub format: String,
    pub records: u64,
    pub media: bool,
    pub imports: bool,
}

/// Ask every app how much it has. What the settings dialog draws.
///
/// A part its backend cannot hold is left out rather than listed as empty:
/// the question the chooser answers is "what can I take with me", and an app
/// this vault has never been able to store is not an answer to it.
pub fn survey(vault: &Vault) -> Result<Vec<PartInfo>> {
    vault.with_store(|store| {
        let mut out = Vec::with_capacity(PARTS.len());
        for part in PARTS {
            let spec = part.spec();
            let Some(records) = part.tally(store)? else { continue };
            out.push(PartInfo {
                id: spec.id.into(),
                label: spec.label.into(),
                summary: spec.summary.into(),
                format: spec.format.into(),
                records,
                media: spec.media,
                imports: spec.imports,
            });
        }
        Ok(out)
    })
}

// ---- writing ------------------------------------------------------------

/// Somewhere to put a file. Implemented by the archive writer, and by a map
/// in tests.
pub trait Sink {
    fn put(&mut self, name: &str, body: &[u8]) -> Result<()>;
}

impl<W: Write> Sink for zip::Writer<W> {
    fn put(&mut self, name: &str, body: &[u8]) -> Result<()> {
        self.add(name, body)
    }
}

/// One part's view of the archive it is writing into.
///
/// Every name is prefixed with the part's own folder, so a part cannot write
/// outside it however it is implemented.
pub struct Files<'a> {
    sink: &'a mut dyn Sink,
    prefix: String,
    files: u64,
    bytes: u64,
    records: u64,
    /// Attachments already written, and the path each landed at, so an image
    /// used by three entries is one file linked three times. Blobs are
    /// content-addressed, so this is exact rather than a guess at sameness.
    blobs: BTreeMap<jatayu_core::BlobId, String>,
    /// The same, for files in the files catalog that a document refers to.
    catalogued: BTreeMap<jatayu_core::FileId, String>,
}

impl Files<'_> {
    /// Write a text file at `name`, relative to this part's folder.
    pub fn text(&mut self, name: &str, body: impl AsRef<str>) -> Result<()> {
        self.bytes_at(name, body.as_ref().as_bytes())
    }

    /// Write a text file and count it as `records` records.
    pub fn records(&mut self, name: &str, body: impl AsRef<str>, records: u64) -> Result<()> {
        self.records += records;
        self.text(name, body)
    }

    pub fn bytes_at(&mut self, name: &str, body: &[u8]) -> Result<()> {
        self.sink.put(&format!("{}{name}", self.prefix), body)?;
        self.files += 1;
        self.bytes += body.len() as u64;
        Ok(())
    }

    /// Count records written by something other than [`Files::records`].
    pub fn counted(&mut self, records: u64) {
        self.records += records;
    }

    /// Write an attachment, and answer with the path to link to it by.
    ///
    /// `Ok(None)` when attachments were not asked for, or when the blob has
    /// gone -- a link to a file that is not there is worse than prose that
    /// says the picture was not included, and one lost photograph should not
    /// cost somebody the entry it was in.
    ///
    /// A failure to *write* is a different thing and is an error: a disk that
    /// filled up half way through means the export is not what it claims to
    /// be, and an export that reports success with the pictures missing is the
    /// one outcome this whole crate exists to prevent.
    ///
    /// The name carries eight hex digits of the blob's own address, which is
    /// what keeps two photographs both called `IMG_0042.jpg` apart without
    /// inventing a counter that would differ between two exports of the same
    /// vault.
    pub fn media(
        &mut self,
        store: &dyn JournalStore,
        blob: jatayu_core::BlobId,
        filename: &str,
        opts: &Options,
    ) -> Result<Option<String>> {
        if !opts.media {
            return Ok(None);
        }
        if let Some(written) = self.blobs.get(&blob) {
            return Ok(Some(written.clone()));
        }
        let body = match store.get_blob(blob) {
            Ok(body) => body,
            Err(e) => {
                tracing::warn!(%blob, error = %e, "an attachment could not be exported");
                return Ok(None);
            }
        };
        // A record does not always know what its own file was called -- a
        // cover fetched from the web has a URL and no name -- so the type is
        // taken from the bytes when the name does not carry one. An image
        // saved as `cover` opens in nothing; `cover.png` opens in everything.
        let stem = text::safe_name(filename);
        let name = match stem.rsplit_once('.') {
            Some((_, ext)) if !ext.is_empty() && ext.len() <= 5 => stem.clone(),
            _ => format!("{stem}{}", extension(&body)),
        };
        let path = format!("media/{}-{name}", &blob.to_hex()[..8]);
        self.bytes_at(&path, &body)?;
        self.blobs.insert(blob, path.clone());
        Ok(Some(path))
    }
}

impl Files<'_> {
    /// Write a file from the files catalog that a document refers to, beside
    /// the attachments in `media/`, and answer where it went -- the same way
    /// [`Files::media`] writes a blob, so an export is whole whichever way an
    /// entry keeps its pictures. `None` when media are not exported, or the
    /// file cannot be read now (missing from the folder, the folder locked):
    /// the document is still written, with its link left as it was.
    ///
    /// A plain file is read from the folder the vault's settings name, a
    /// sealed one from the blob store. Either may be a film of gigabytes;
    /// the archive takes it as it would an attachment that size.
    pub fn catalogued(
        &mut self,
        store: &dyn JournalStore,
        id: jatayu_core::FileId,
        opts: &Options,
    ) -> Result<Option<String>> {
        if !opts.media {
            return Ok(None);
        }
        if let Some(written) = self.catalogued.get(&id) {
            return Ok(Some(written.clone()));
        }
        if store.files().is_none() {
            return Ok(None);
        }
        let (name, body) = match catalogued_bytes(store, id) {
            Ok(found) => found,
            Err(e) => {
                tracing::warn!(%id, error = %e, "a file a document refers to could not be exported");
                return Ok(None);
            }
        };
        let path = format!("media/{}-{}", id.short(), text::safe_name(&name));
        self.bytes_at(&path, &body)?;
        self.catalogued.insert(id, path.clone());
        Ok(Some(path))
    }
}

/// A catalogued file's name and bytes: a sealed one's from the blob store, a
/// plain one's from the folder the vault's settings name.
pub(crate) fn catalogued_bytes(
    store: &dyn JournalStore,
    id: jatayu_core::FileId,
) -> jatayu_core::Result<(String, Vec<u8>)> {
    let catalog = store
        .files()
        .ok_or_else(|| jatayu_core::Error::Unsupported("this vault keeps no files"))?;
    let entry = catalog.get_file(id)?;
    let body = match &entry.storage {
        jatayu_core::FileStorage::Sealed { blob } => store.get_blob(*blob)?,
        jatayu_core::FileStorage::Plain { path } => {
            let folder = catalog.files_settings()?.folder.ok_or_else(|| {
                jatayu_core::Error::Invalid("the files folder is not set up".into())
            })?;
            let folder = jatayu_core::files::disk::Folder::new(folder);
            std::fs::read(folder.resolve(path)?)
                .map_err(|e| jatayu_core::Error::io(folder.root(), e))?
        }
    };
    Ok((entry.name, body))
}

/// Put `body` into the files catalog as a sealed file from `origin`, the way
/// an archive's files come back when the record naming them is written: a
/// blob and a catalog record, nothing in the folder, so it lands whether or
/// not this vault has a folder set up. Its metadata and thumbnail are drawn
/// later, as for a file that arrived any other way.
///
/// `reuse` is the files the record being replaced held: one with the same
/// contents is that file again rather than a second copy, so importing the
/// same archive twice does not double what Files lists. `None` when the
/// store keeps no catalog.
pub(crate) fn seal_into_catalog(
    store: &dyn JournalStore,
    body: &[u8],
    name: &str,
    mime: &str,
    origin: jatayu_core::files::FileOrigin,
    reuse: &[jatayu_core::FileId],
) -> jatayu_core::Result<Option<jatayu_core::FileId>> {
    use jatayu_core::files::{FileEntry, FileKind, FileStatus, FileStorage, MediaInfo};
    let Some(catalog) = store.files() else { return Ok(None) };
    let (_, hash) = jatayu_core::files::disk::hash_reader(body)?;
    if !reuse.is_empty() {
        for held in catalog.get_files(reuse)? {
            if held.hash == hash && !held.status.is_trashed() {
                return Ok(Some(held.id));
            }
        }
    }
    // A sealed file's name is only ever shown, but it is still one name:
    // no folders in it, nothing unprintable, as long as Files allows.
    let name: String = name
        .chars()
        .map(|c| if c == '/' || c == '\\' || c.is_control() { '-' } else { c })
        .take(jatayu_core::files::MAX_NAME_LEN)
        .collect();
    let name = match name.trim() {
        "" | "." | ".." => "file".to_string(),
        named => named.to_string(),
    };
    let mime = match mime.trim() {
        "" => jatayu_core::media::sniff_mime(body).to_string(),
        typed => typed.to_string(),
    };
    let now = jiff::Timestamp::now();
    let entry = FileEntry {
        id: jatayu_core::FileId::new(),
        storage: FileStorage::Sealed { blob: store.put_blob(body)? },
        kind: FileKind::classify(&mime, &name),
        name,
        mime,
        size: body.len() as u64,
        hash,
        modified_at: now,
        added_at: now,
        updated_at: now,
        origin,
        status: FileStatus::Present,
        media: MediaInfo::default(),
        thumbnail: None,
        caption: String::new(),
        tags: Vec::new(),
        rating: None,
        favourite: false,
        hidden: false,
        people: Vec::new(),
        place: None,
        stack: None,
        properties: Default::default(),
        folder: None,
    };
    catalog.put_file(&entry)?;
    Ok(Some(entry.id))
}

/// Files `origin` sealed that a replaced record held and the record now
/// written does not, put in the Files trash when nothing else refers to them
/// -- what the vault does when a record lets go of a file, done here because
/// an import writes to the store directly. A file somebody has since written
/// out to the folder is theirs and stays where it is.
pub(crate) fn release_into_trash(
    store: &dyn JournalStore,
    origin: jatayu_core::files::FileOrigin,
    held: &[jatayu_core::FileId],
    kept: &[jatayu_core::FileId],
) -> jatayu_core::Result<()> {
    use jatayu_core::files::FileStatus;
    let Some(catalog) = store.files() else { return Ok(()) };
    let dropped: Vec<jatayu_core::FileId> =
        held.iter().filter(|f| !kept.contains(f)).copied().collect();
    if dropped.is_empty() {
        return Ok(());
    }
    let now = jiff::Timestamp::now();
    let mut released = Vec::new();
    for mut entry in catalog.get_files(&dropped)? {
        if entry.origin == origin
            && entry.is_sealed()
            && matches!(entry.status, FileStatus::Present)
            && catalog.refs_to(entry.id)?.is_empty()
        {
            entry.status = FileStatus::Trashed { at: now, from: String::new() };
            entry.updated_at = now;
            released.push(entry);
        }
    }
    if !released.is_empty() {
        catalog.put_files(&released)?;
    }
    Ok(())
}

/// Write an archive of `vault` into `out`.
///
/// The manifest is written last of the metadata and first in reading order,
/// because it is generated from what the parts actually wrote rather than
/// from what they were asked to write.
pub fn export<W: Write>(vault: &Vault, opts: &Options, out: W) -> Result<(W, Manifest)> {
    let at = jiff::Zoned::now();
    let mut writer = zip::Writer::new(out, at.datetime());
    let manifest = write_into(vault, opts, &mut writer)?;
    Ok((writer.finish()?, manifest))
}

/// The same, into anything that can take a named file.
///
/// The command line writes a folder with this rather than a zip, which is the
/// same archive with the container taken off -- and it is why [`Sink`] is a
/// trait at all. Nothing about a part changes between the two.
pub fn write_into(vault: &Vault, opts: &Options, sink: &mut dyn Sink) -> Result<Manifest> {
    let at = jiff::Zoned::now();
    let writer = sink;
    let mut manifest = Manifest::new(&vault.name(), at.timestamp(), opts.media);

    // With every domain's write gate held, not the shared lock alone: a part
    // reads its records in several goes -- the accounts, then their
    // transactions -- and a bank sync landing between two of them would
    // leave transactions in the archive whose account it does not list.
    // The gated writers wait for the export, as they did when they were
    // exclusive; readers do not.
    vault.with_store_quiet(|store| {
        for part in PARTS {
            let spec = part.spec();
            if !opts.wants(spec) || part.tally(store)?.is_none() {
                continue;
            }
            let mut files = Files {
                sink: writer,
                prefix: spec.folder(),
                files: 0,
                bytes: 0,
                records: 0,
                blobs: BTreeMap::new(),
                catalogued: BTreeMap::new(),
            };
            part.export(store, &mut files, opts)?;
            // A part with nothing in it writes nothing and is not listed. An
            // empty folder in an archive tells the reader an app exists and
            // nothing else.
            if files.files == 0 {
                continue;
            }
            manifest.add(spec, files.records, files.files, files.bytes);
        }
        Ok(())
    })?;

    writer.put(MANIFEST, manifest.render().as_bytes())?;
    writer.put("README.md", manifest.readme().as_bytes())?;
    Ok(manifest)
}

/// The file extension for these bytes, dot included, or nothing.
///
/// Sniffed rather than taken from the record, on the same principle the media
/// protocol already follows: what a document *says* a file is can be wrong or
/// hostile, and what it starts with cannot.
fn extension(body: &[u8]) -> &'static str {
    match jatayu_core::media::sniff_mime(body) {
        "image/png" => ".png",
        "image/jpeg" => ".jpg",
        "image/gif" => ".gif",
        "image/webp" => ".webp",
        "image/avif" => ".avif",
        "image/heic" => ".heic",
        "image/svg+xml" => ".svg",
        "image/bmp" => ".bmp",
        "video/mp4" => ".mp4",
        "video/quicktime" => ".mov",
        "video/webm" => ".webm",
        "video/x-msvideo" => ".avi",
        "audio/mp4" => ".m4a",
        "audio/mpeg" => ".mp3",
        "audio/wav" => ".wav",
        "audio/ogg" => ".ogg",
        "audio/flac" => ".flac",
        "application/pdf" => ".pdf",
        _ => "",
    }
}

// ---- reading ------------------------------------------------------------

/// One part's view of an archive being read.
///
/// Offers the files under the part's folder and nothing else, named relative
/// to it -- the mirror of [`Files`], and for the same reason.
pub struct Part<'a> {
    archive: &'a zip::Reader,
    prefix: String,
}

impl<'a> Part<'a> {
    /// Every file in this part, as `(relative name, bytes)`, in path order.
    pub fn files(&'a self) -> impl Iterator<Item = (&'a str, &'a [u8])> {
        self.archive.under(&self.prefix)
    }

    /// Every file whose name ends in `suffix`, skipping the media folder --
    /// which is where an attachment called `notes.md` would otherwise be read
    /// as a note.
    pub fn documents(&'a self, suffix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.files().filter_map(move |(name, body)| {
            (name.ends_with(suffix) && !name.starts_with("media/"))
                .then(|| Some((name, std::str::from_utf8(body).ok()?)))
                .flatten()
        })
    }

    /// One file by relative name.
    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.archive.get(&format!("{}{name}", self.prefix))
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        std::str::from_utf8(self.get(name)?).ok()
    }

    pub fn is_empty(&self) -> bool {
        self.files().next().is_none()
    }
}

/// The manifest file at an archive's root: `jatayu.json`, or, for an
/// archive exported under a former name, that name's (`karmayoga.json`,
/// `everyday.json`), newest first.
///
/// One that reads but does not parse is passed over for an older name's
/// rather than letting a stray file hide the real one; none of the three is
/// required at all (see [`inspect`]).
fn manifest_bytes(archive: &zip::Reader) -> Option<&[u8]> {
    std::iter::once(MANIFEST)
        .chain(jatayu_core::legacy::FORMERS.iter().map(|former| former.export_manifest))
        .filter(|name| !name.is_empty())
        .filter_map(|name| archive.get(name))
        .find(|bytes| serde_json::from_slice::<serde_json::Value>(bytes).is_ok())
}

/// The manifest's name at an archive's root.
const MANIFEST: &str = "jatayu.json";

/// What is in an archive, and what importing it would touch.
///
/// The manifest is believed where there is one and the folders are believed
/// where there is not, because the second case is the one that matters most:
/// a folder of Markdown somebody wrote by hand, or dragged out of another
/// program, should import without having to be given a manifest first.
pub fn inspect(archive: &zip::Reader) -> Result<Manifest> {
    if archive.is_empty() {
        return Err(Error::Invalid("this archive is empty".into()));
    }
    let stated =
        manifest_bytes(archive).and_then(|bytes| serde_json::from_slice::<Manifest>(bytes).ok());
    let mut manifest = stated.unwrap_or_else(Manifest::unstated);

    // A format newer than this build understands is not the same problem as
    // a folder edited by hand: the layout below the version this build knows
    // may have changed in a way it would misread rather than merely miss, so
    // this is refused outright rather than attempted and half-trusted.
    if manifest.format_version > manifest::FORMAT_VERSION {
        return Err(Error::Invalid(format!(
            "this archive is in format {}, and this version of Jatayu only reads \
             up to {}; a newer version of the app is needed to open it",
            manifest.format_version,
            manifest::FORMAT_VERSION
        )));
    }

    // Whatever the manifest says, what is *there* is what can be imported.
    // An archive edited by hand -- a folder deleted, a folder added -- is the
    // ordinary case rather than a corruption.
    manifest.parts.retain(|entry| find(&entry.id).is_some_and(|p| !part_of(archive, p).is_empty()));
    for part in PARTS {
        let spec = part.spec();
        if manifest.parts.iter().any(|e| e.id == spec.id) {
            continue;
        }
        let files = part_of(archive, *part);
        if !files.is_empty() {
            let count = files.files().count() as u64;
            manifest.add(spec, 0, count, 0);
        }
    }
    // Whether a part imports is a fact about *this build*, not about the
    // archive: an old export's manifest carries whatever the version that
    // wrote it believed, and `PartEntry::imports` says it is filled in on
    // inspection rather than trusted from the file for exactly that reason.
    for entry in &mut manifest.parts {
        entry.imports = find(&entry.id).is_some_and(|p| p.spec().imports);
    }
    if manifest.parts.is_empty() {
        return Err(Error::Invalid(
            "there is nothing in this archive that Jatayu knows how to read".into(),
        ));
    }
    Ok(manifest)
}

fn part_of<'a>(archive: &'a zip::Reader, part: &dyn Portable) -> Part<'a> {
    Part { archive, prefix: part.spec().folder() }
}

/// Read `parts` of `archive` into `vault`.
///
/// One report per part, in the order the parts are registered. A part that
/// fails outright is reported as a problem against itself rather than
/// abandoning the ones after it: an archive whose calendar folder is damaged
/// should still deliver the journal.
pub fn import(
    vault: &Vault,
    archive: &zip::Reader,
    parts: &[String],
    mode: Mode,
) -> Result<Vec<Report>> {
    if !vault.is_writable() {
        return Err(Error::Unsupported("importing into a read-only vault"));
    }
    // Writing: gated writers (autosave, heartbeats, health and money) must
    // not land between this import's reads and its writes.
    let reports = vault.with_store_writing(|store| {
        let mut reports = Vec::new();
        for part in PARTS {
            let spec = part.spec();
            if !spec.imports || !parts.iter().any(|p| p == spec.id) {
                continue;
            }
            let src = part_of(archive, *part);
            if src.is_empty() {
                continue;
            }
            reports.push(match part.import(store, &src, mode) {
                Ok(report) => report,
                Err(e) => {
                    let mut report = Report::new(spec.id);
                    report.problem(spec.label, e);
                    report
                }
            });
        }
        Ok(reports)
    })?;

    // Entries and notes are searched through an index built at unlock time,
    // and nothing below the vault knows how to add to it. Rebuilding once,
    // after everything has landed, is both cheaper than maintaining it per
    // record and the only thing that gets a bulk import into search at all.
    if reports.iter().any(|r| r.touched() > 0) {
        vault.reindex()?;
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_part_is_registered_twice() {
        let mut seen = std::collections::BTreeSet::new();
        for part in PARTS {
            assert!(seen.insert(part.spec().id), "{} is registered twice", part.spec().id);
        }
    }

    #[test]
    fn a_part_id_is_a_plain_folder_name() {
        for part in PARTS {
            let id = part.spec().id;
            assert!(
                id.chars().all(|c| c.is_ascii_lowercase() || c == '-') && !id.is_empty(),
                "{id} would not make a tidy folder"
            );
        }
    }

    #[test]
    fn every_part_says_what_shape_it_is_in() {
        for part in PARTS {
            let spec = part.spec();
            assert!(!spec.summary.is_empty(), "{} has no summary", spec.id);
            assert!(!spec.format.is_empty(), "{} does not name its format", spec.id);
        }
    }

    #[test]
    fn a_report_counts_by_what_happened() {
        let mut r = Report::new("journal");
        r.count(false, Mode::Skip);
        r.count(true, Mode::Skip);
        r.count(true, Mode::Replace);
        assert_eq!((r.added, r.skipped, r.replaced), (1, 1, 1));
        assert_eq!(r.touched(), 2);
    }

    #[test]
    fn landing_makes_the_same_three_way_split_as_count() {
        // The point of `land` is that a call site stops writing this
        // three-way branch by hand -- so the branch it replaces is the
        // fixture that proves it still lands the same way.
        assert!(matches!(land(None::<i32>, || 1, Mode::Skip), Landing::Fresh(1)));
        assert!(matches!(land(None::<i32>, || 1, Mode::Replace), Landing::Fresh(1)));
        assert!(matches!(land(Some(2), || 1, Mode::Skip), Landing::Skipped));
        assert!(matches!(land(Some(2), || 1, Mode::Replace), Landing::Existing(2)));

        let mut r = Report::new("journal");
        r.landed(&land(None::<i32>, || 1, Mode::Skip));
        r.landed(&land(Some(2), || 1, Mode::Skip));
        r.landed(&land(Some(2), || 1, Mode::Replace));
        assert_eq!((r.added, r.skipped, r.replaced), (1, 1, 1));
    }

    #[test]
    fn landings_fresh_closure_never_runs_for_a_record_already_here() {
        let mut ran = false;
        let landing = land(
            Some(2),
            || {
                ran = true;
                1
            },
            Mode::Replace,
        );
        assert!(matches!(landing, Landing::Existing(2)));
        assert!(!ran, "`fresh` was called for a record that already existed");
    }

    /// Every part used to keep its own copy of an enum's wire strings; now
    /// each part calls the enum's own `as_str`/`parse` in core. This is the
    /// test that copy would have caught it losing sync with a new variant:
    /// one round trip per enum this crate reads or writes, so a variant
    /// added to core without a matching `parse` arm fails here rather than
    /// as a silent drop on import.
    #[test]
    fn every_enum_a_part_writes_reads_its_own_wire_names_back() {
        use jatayu_core::calendar::CalendarProvider;
        use jatayu_core::library::{FieldType, ItemStatus, LogEvent};
        use jatayu_core::purpose::GoalStatus;
        use jatayu_core::task::{BlockKind, Priority, ProjectStatus, TaskStatus};
        use jatayu_core::tracker::{Period, TrackerKind};

        for v in FieldType::ALL {
            assert_eq!(FieldType::parse(v.as_str()), Some(v));
        }
        for v in ItemStatus::ALL {
            assert_eq!(ItemStatus::parse(v.as_str()), Some(v));
        }
        for v in LogEvent::ALL {
            assert_eq!(LogEvent::parse(v.as_str()), Some(v));
        }
        for v in CalendarProvider::ALL {
            assert_eq!(CalendarProvider::parse(v.as_str()), Some(v));
        }
        for v in TaskStatus::ALL {
            assert_eq!(TaskStatus::parse(v.as_str()), Some(v));
        }
        for v in ProjectStatus::ALL {
            assert_eq!(ProjectStatus::parse(v.as_str()), Some(v));
        }
        for v in Priority::ALL {
            assert_eq!(Priority::parse(v.as_str()), Some(v));
        }
        for v in BlockKind::ALL {
            assert_eq!(BlockKind::parse(v.as_str()), Some(v));
        }
        for v in TrackerKind::ALL {
            assert_eq!(TrackerKind::parse(v.as_str()), Some(v));
        }
        for v in Period::ALL {
            assert_eq!(Period::parse(v.as_str()), Some(v));
        }
        for v in GoalStatus::ALL {
            assert_eq!(GoalStatus::parse(v.as_str()), Some(v));
        }
    }

    /// A minimal archive: one file under a real part's folder, and whatever
    /// `manifest_json` says `jatayu.json` holds. Enough for `inspect` to
    /// have both a stated manifest and something real to check it against.
    fn archive_with_manifest(manifest_json: &str) -> zip::Reader {
        let mut w = zip::Writer::new(Vec::new(), jiff::civil::date(2026, 9, 10).at(9, 0, 0, 0));
        w.add(
            "notes/A-note.md",
            b"# A note
",
        )
        .unwrap();
        w.add("jatayu.json", manifest_json.as_bytes()).unwrap();
        let bytes = w.finish().unwrap();
        zip::Reader::open(&bytes).unwrap()
    }

    /// An archive with these files beside a note, read back.
    fn archive_of(files: &[(&str, &[u8])]) -> zip::Reader {
        let mut w = zip::Writer::new(Vec::new(), jiff::civil::date(2026, 9, 10).at(9, 0, 0, 0));
        w.add("notes/A-note.md", b"# A note\n").unwrap();
        for (name, bytes) in files {
            w.add(name, bytes).unwrap();
        }
        zip::Reader::open(&w.finish().unwrap()).unwrap()
    }

    /// An archive exported under either former name -- Karma Yoga's
    /// `karmayoga.json`, Every Day's `everyday.json` -- has its manifest read.
    #[test]
    fn inspect_reads_the_manifest_of_an_archive_exported_before_either_rename() {
        for former in jatayu_core::legacy::FORMERS {
            let stated = format!(
                r#"{{"application":"{}","formatVersion":999999,"parts":[]}}"#,
                former.product
            );
            let archive = archive_of(&[(former.export_manifest, stated.as_bytes())]);
            // Refused for its version, which it can only be if its manifest
            // was read: an archive with none is never refused.
            let err = inspect(&archive).unwrap_err().to_string();
            assert!(err.contains("999999"), "{}: {err}", former.product);
        }
    }

    /// The newest name's manifest is the one read when an archive somehow
    /// has two, and one that is not JSON does not hide an older one that is.
    #[test]
    fn the_newest_readable_manifest_is_the_one_believed() {
        let newer = br#"{"application":"Jatayu","formatVersion":999999,"parts":[]}"#;
        let older = br#"{"application":"Karma Yoga","formatVersion":1,"parts":[]}"#;
        let both = archive_of(&[(MANIFEST, newer), ("karmayoga.json", older)]);
        assert!(inspect(&both).unwrap_err().to_string().contains("999999"));

        let broken = archive_of(&[(MANIFEST, b"not json"), ("karmayoga.json", newer)]);
        assert!(inspect(&broken).unwrap_err().to_string().contains("999999"));
    }

    #[test]
    fn inspect_refuses_a_format_newer_than_this_build_reads() {
        let archive =
            archive_with_manifest(r#"{"application":"Jatayu","formatVersion":999999,"parts":[]}"#);
        let err = inspect(&archive).unwrap_err().to_string();
        assert!(err.contains("999999"), "{err}");
        assert!(err.contains(&manifest::FORMAT_VERSION.to_string()), "{err}");
    }

    #[test]
    fn inspect_fills_in_imports_from_this_builds_own_specs_rather_than_the_file() {
        // A manifest can only have been written by a build with an opinion
        // about whether "notes" imports; whatever it wrote, this build's own
        // answer -- true, today -- is the one that ends up on the entry,
        // because it is `inspect`'s job to say what *this* build can do.
        let archive = archive_with_manifest(
            r#"{"application":"Jatayu","formatVersion":1,"parts":[
                {"id":"notes","label":"Notes","format":"Markdown","imports":false}
            ]}"#,
        );
        let manifest = inspect(&archive).unwrap();
        let notes = manifest.parts.iter().find(|p| p.id == "notes").unwrap();
        assert!(notes.imports, "inspect should have corrected this from the live spec");
    }
}
