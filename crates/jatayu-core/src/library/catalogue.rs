//! What a file in Files is, as a library sees it: a book, a journal article,
//! an audiobook, a film, a TV show's episode, a podcast's episode or a track of
//! an album -- or nothing a shelf is for.
//!
//! Every door that puts a file on a shelf goes through here, so that a book is
//! a book whichever way it came in:
//!
//! - the background pass that finds new files in the folder
//!   (`jatayu_service::catalogue::task`), which adds what it finds on its own;
//! - "Add to library" on a file (`create_item_from_file`);
//! - the assistant's `shelve_file` tool.
//!
//! This module decides and builds, and touches nothing: [`place`] says which
//! shelf a file goes on and which work it is a part of, [`new_item`] makes the
//! item for a work, [`is_work`] finds a work already on a shelf -- one made by
//! hand from a search, or by an earlier pass -- so that a second file of an
//! album, a show or a book in parts joins the first rather than making another
//! item. What a file says about itself is gathered by the service
//! (`jatayu_service::catalogue::look`), which reads the document or the tags.
//!
//! # Several files, one work
//!
//! An album is its tracks, a show its episodes, an audiobook often a file a
//! chapter or a disc. Each of those files gets the same [`Work::key`], and the
//! key is written on the file ([`WORK_PROPERTY`]) once it is placed, which is
//! how the next file of the same work finds the item. Files of a work in parts
//! ([`Shelf::in_parts`]) are kept in [`Part`] order in [`Item::files`]; the
//! first is what Play and Read open.
//!
//! # Once, and never again
//!
//! A file looked at is marked ([`CATALOGUED_PROPERTY`]). One that was placed is
//! never placed again: an item somebody deleted, or a file somebody took off an
//! item, stays as they left it. One found to be nothing is looked at again only
//! when its contents change, when it is moved to another folder (a film put
//! in `Movies/` is worth another look) or when [`CATALOGUE_VERSION`] says the
//! rules have.
//!
//! # Being sure before guessing
//!
//! A file is put on a shelf only on a positive sign. A long video is a film
//! only if it also has a title of its own, a year in its name or a films
//! folder; a PDF is a book on an ISBN printed in a long enough document, or a
//! folder that says so; names a camera, a phone or a screen recorder gave are
//! never a film or an episode. Names and titles are compared by [`fold`],
//! which ignores case, punctuation and accents.

use std::collections::BTreeMap;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

use crate::documents::{ContentKind, DocFormat, DocMeta};
use crate::files::{FileEntry, FileKind, FileOrigin, FileStatus, FilesSettings, PropValue};
use crate::id::FileId;
use crate::websearch::{join_authors, plain_text, trim_summary, year_from_text};

use super::{Item, Kind};

/// Bumped when [`place`] would decide differently about a file it has
/// already seen. Files it found nothing for are looked at again under a new
/// version; files it placed are not.
pub const CATALOGUE_VERSION: u32 = 2;

/// The property on a file that says it was looked at, and what came of it:
/// see [`seen_mark`] and [`needs_look`].
pub const CATALOGUED_PROPERTY: &str = "library.catalogued";

/// The property on a placed file naming the work it is a part of
/// ([`Work::key`]): how the next file of the same album, show or book finds
/// the item.
pub const WORK_PROPERTY: &str = "library.work";

/// The property on a placed file saying where it comes in its work
/// ([`Part`], as [`part_mark`] writes it): what orders the next file of the
/// album, show or book among those already held, whose tags are not to hand.
pub const PART_PROPERTY: &str = "library.part";

/// The built-in shelves a file can be put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shelf {
    Book,
    Article,
    Audiobook,
    Film,
    Series,
    Music,
    Podcast,
}

impl Shelf {
    /// The slug of the built-in shelf, then the plural a person may have
    /// named their own by before there was one, as [`shelf_for`] looks for
    /// them.
    pub fn names(self) -> (&'static str, &'static str) {
        match self {
            Shelf::Book => (super::BOOK_SLUG, "books"),
            Shelf::Article => (super::ARTICLE_SLUG, "articles"),
            Shelf::Audiobook => (super::AUDIOBOOK_SLUG, "audiobooks"),
            Shelf::Film => ("film", "movies"),
            Shelf::Series => ("series", "tv shows"),
            Shelf::Music => (super::MUSIC_SLUG, "music"),
            Shelf::Podcast => (super::PODCAST_SLUG, "podcasts"),
        }
    }

    /// The shelf whose built-in slug is `slug` (the inverse of
    /// [`Shelf::names`]'s first).
    pub fn from_slug(slug: &str) -> Option<Shelf> {
        [
            Shelf::Book,
            Shelf::Article,
            Shelf::Audiobook,
            Shelf::Film,
            Shelf::Series,
            Shelf::Music,
            Shelf::Podcast,
        ]
        .into_iter()
        .find(|shelf| shelf.names().0 == slug)
    }

    /// Whether a work on it is several files kept in order: an album's
    /// tracks, a show's episodes, a book read aloud a file a chapter. The
    /// files of any other work are kept in the order they came.
    pub fn in_parts(self) -> bool {
        matches!(self, Shelf::Audiobook | Shelf::Series | Shelf::Music)
    }
}

/// Everything about a file that [`place`] goes by.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The file's name, with its extension.
    pub name: String,
    /// The folder it is in, relative to the files folder, `/`-separated:
    /// `""` at the top.
    pub folder: String,
    pub kind: FileKind,
    /// Bytes.
    pub size: u64,
    pub facts: Facts,
}

/// What was read of a file.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Facts {
    /// A document the parser read (only a PDF or an EPUB is: nothing else
    /// that reads as a document is a thing for a shelf).
    Document {
        format: DocFormat,
        meta: DocMeta,
        /// How many pages: a PDF's own, an EPUB's made-up ones.
        pages: u32,
        /// The words of its first pages, cut to a few thousand characters:
        /// where an ISBN or an arXiv number is printed when the metadata
        /// leaves it out.
        opening: String,
    },
    /// A recording or a film, from its tags.
    Media(MediaTags),
    /// Nothing read: a picture, an Office file, a document that would not
    /// parse -- or a book in a format this app does not read (MOBI, AZW3,
    /// FB2, DjVu, a comic archive), which is told by its name alone.
    #[default]
    Unread,
}

/// What a recording or a film says about itself, as tagged.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaTags {
    /// What kind of recording it is, as the probe guessed from its tags, its
    /// shape and its folder (`ContentKind::Video` for anything with
    /// pictures).
    pub kind: ContentKind,
    /// Whether it is a film by the catalog (it has pictures).
    pub film: bool,
    pub duration_ms: Option<u64>,
    /// The track's, episode's or film's own title.
    pub title: String,
    /// The artists, or a book's author and its narrator, as tagged: the
    /// track artist first, then the album artist.
    pub artists: Vec<String>,
    /// The album artist alone: who an album is by.
    pub album_artist: String,
    /// The album, or the show, or the book a part belongs to.
    pub album: String,
    pub genre: String,
    /// A year, a date, a timestamp, as tagged.
    pub published: String,
    pub description: String,
    pub track: Option<u32>,
    pub disc: Option<u32>,
    /// A TV show's name, its season and episode, as an MP4 tags them.
    pub show: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: String,
    pub network: String,
    /// How many chapters it marks.
    pub chapters: usize,
}

/// Where [`place`] puts a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    pub shelf: Shelf,
    pub work: Work,
    pub part: Part,
}

/// The thing on the shelf a file is, or is a part of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Work {
    /// What the files of one work share and nothing else does: the shelf and
    /// the work's identity, folded to lower case -- `music|abbey road|the
    /// beatles`, `series|breaking bad`, `article|doi:10.1038/nature14539`.
    /// Written on each placed file as [`WORK_PROPERTY`].
    pub key: String,
    pub title: String,
    pub creator: String,
    pub year: Option<i16>,
    pub summary: String,
    /// By the field keys the built-in shelves use -- `author`, `publisher`,
    /// `isbn`, `pages`, `doi`, `artist`, `tracks`, `show`, `network`,
    /// `runtime`, `genre`, `narrator` -- of which [`new_item`] keeps those the
    /// shelf has a field for.
    pub facts: BTreeMap<String, String>,
}

/// Where a file comes in its work: by disc or season, then by track or
/// episode, then by name. Ordered as it reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Part {
    pub major: u32,
    pub minor: u32,
    /// The name, folded for a natural order ("2" before "10").
    pub name: String,
}

/// A show's episode, as a file's name says: `Breaking.Bad.S01E02.mkv`,
/// `Show - 1x02 - Title.mp4`, `Season 2/Episode 5.mkv`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Episode {
    /// The show's name as the file name gives it, tidied; empty when the name
    /// starts with the number (the folder is then the show).
    pub show: String,
    pub season: u32,
    pub episode: u32,
    /// What follows the number, tidied: the episode's own title.
    pub title: String,
}

/// How a file was put on a shelf, for whoever asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shelving {
    /// An item already held it; nothing was changed.
    Held,
    /// It was added to the item of the work it is a part of.
    Added,
    /// A new item was made for it.
    Made,
}

/// What putting a file on a shelf came to: the item that holds it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Shelved {
    pub item: Item,
    pub how: Shelving,
}

/// File extensions of books in formats this app does not read: told by the
/// name alone.
const BOOK_EXTENSIONS: &[&str] =
    &["mobi", "azw", "azw3", "kfx", "fb2", "djvu", "cbz", "cbr", "cb7", "lit"];

/// Folders a PDF is a book in.
const BOOK_FOLDERS: &[&str] = &["books", "ebooks", "e-books", "calibre", "novels", "comics"];

/// Folders a PDF is an article in.
const PAPER_FOLDERS: &[&str] = &["papers", "articles", "journals", "publications"];

/// Folders (a whole segment, folded) a film is in whatever its length.
const FILM_FOLDERS: &[&str] = &["movies", "films", "movie", "film"];

/// Folders nothing a camera, a phone, a screen recorder, a call or a lecture
/// made is a film (or an episode) in.
const CAMERA_FOLDERS: &[&str] = &[
    "dcim",
    "camera",
    "camera roll",
    "screen recordings",
    "screenshots",
    "whatsapp",
    "telegram",
    "recordings",
    "zoom",
    "meetings",
    "lectures",
    "screencasts",
    "dashcam",
    "obs",
    "teams",
];

/// What a name that a camera, a phone, a screen recorder or a call made
/// starts with (folded, then followed by no letter): `IMG_1234`, `MOV0012`,
/// `Screen Recording 2024-01-01`, `zoom_0.mp4`.
const CAMERA_NAMES: &[&str] = &[
    "screen recording",
    "screenshot",
    "screencast",
    "img",
    "vid",
    "pxl",
    "mov",
    "mvi",
    "dsc",
    "gopr",
    "gh0",
    "dji",
    "whatsapp video",
    "zoom",
    "meeting",
    "recording",
    "obs",
];

/// Folders that say what a show is among, not what it is.
const GENERIC_SHOW_FOLDERS: &[&str] = &[
    "downloads",
    "download",
    "videos",
    "video",
    "tv",
    "tv shows",
    "shows",
    "series",
    "media",
    "movies",
    "films",
    "desktop",
    "documents",
];

/// Titles that name no work: two things of one of these names are the same
/// work only when they are by the same person.
const GENERIC_TITLES: &[&str] = &[
    "unknown album",
    "untitled",
    "singles",
    "greatest hits",
    "best of",
    "the best of",
    "live",
    "demo",
    "demos",
    "misc",
    "various",
    "soundtrack",
    "audiobook",
    "podcast",
];

/// A numbered audiobook file this short is a chapter, not a whole book.
const AUDIOBOOK_CHAPTER_MAX_MS: u64 = 3 * 60 * 60_000;

/// A PDF this short is not a book whatever its folder, or what its first
/// pages print.
const ISBN_IN_TEXT_MIN_PAGES: u32 = 40;

/// A PDF this long that has a DOI and an ISBN is a book (a Springer book has
/// both), not an article.
const DOI_BOOK_MIN_PAGES: u32 = 100;

/// A PDF in a papers folder is no longer than this.
const PAPER_MAX_PAGES: u32 = 100;

/// Words in a folder or a name that say a film is not the film.
const EXTRAS_WORDS: &[&str] =
    &["sample", "samples", "trailer", "trailers", "extras", "featurette", "featurettes", "bonus"];

/// A PDF this short, in a books folder, is not a book.
const BOOK_MIN_PAGES: u32 = 20;

/// A film this long is a film.
const FILM_MIN_MS: u64 = 40 * 60_000;

/// A film of unknown length this big is a film.
const FILM_MIN_BYTES: u64 = 300_000_000;

const RESOLUTIONS: &[&str] = &["480p", "576p", "720p", "1080p", "1440p", "2160p", "4k"];
const SOURCES: &[&str] = &[
    "bluray", "blu-ray", "brrip", "bdrip", "webrip", "web-dl", "webdl", "hdtv", "dvdrip", "hdrip",
    "remux",
];
/// Release words that are also words: they end a title only before another
/// release word ("Movie.PROPER.1080p", but "A Proper Education").
const AMBIGUOUS_SOURCES: &[&str] = &["proper", "repack"];
const CODECS: &[&str] =
    &["x264", "x265", "h264", "h265", "hevc", "xvid", "divx", "aac", "ac3", "dts", "10bit"];

// ── Folding and folder words ─────────────────────────────────────────────

/// `text` with accents and forms folded away (NFKD, then the combining marks
/// dropped: "Amélie" written with one character or two is "amelie"), case
/// folded and every run of spaces and punctuation made one space: what keys
/// and titles are compared by.
fn fold(text: &str) -> String {
    let plain: String = text.nfkd().filter(|c| !is_combining_mark(*c)).collect();
    plain
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` as whole words between spaces, for [`mentions`].
fn words(text: &str) -> String {
    format!(" {} ", fold(text))
}

/// Whether `words` (from [`words`]) holds any of `phrases` as whole words.
fn mentions(words: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|p| words.contains(&format!(" {} ", fold(p))))
}

/// The segments of a folder, nearest first.
fn segments(folder: &str) -> impl Iterator<Item = &str> {
    folder.split('/').filter(|s| !s.trim().is_empty()).rev()
}

/// Whether any segment of `folder` mentions any of `phrases`.
fn folder_mentions(folder: &str, phrases: &[&str]) -> bool {
    segments(folder).any(|s| mentions(&words(s), phrases))
}

/// A name with its digit runs padded, folded, so that "2" comes before "10".
fn natural(name: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in fold(name).chars() {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&format!("{digits:0>10}"));
            digits.clear();
        }
        out.push(c);
    }
    if !digits.is_empty() {
        out.push_str(&format!("{digits:0>10}"));
    }
    out
}

/// A file's name without its extension. A name with no extension, or whose
/// last dotted part is no extension ("Dr. Strangelove"), is left whole.
fn stem_of(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.trim().is_empty()
                && (1..=5).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic()) =>
        {
            stem
        }
        _ => name,
    }
}

/// A file's extension, lower case.
fn extension_of(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// Text from a file's own tags, tidied and cut.
fn clean(text: &str) -> String {
    plain_text(text)
        .chars()
        .take(super::MAX_FILE_TITLE_CHARS)
        .collect::<String>()
        .trim()
        .to_string()
}

fn part_of_tags(major: Option<u32>, minor: Option<u32>, name: &str) -> Part {
    Part { major: major.unwrap_or(0), minor: minor.unwrap_or(0), name: natural(name) }
}

fn plain_part(name: &str) -> Part {
    Part { major: 0, minor: 0, name: natural(name) }
}

// ── What the pass looks at ───────────────────────────────────────────────

/// Whether the background pass looks at `file` at all: the switch is on
/// ([`FilesSettings::catalogue_files`]); it is a plain file somebody brought
/// into Files -- added there, found in the folder, handed to the assistant,
/// sent in a chat or saved from a mail -- present, not hidden and not a part
/// of another file's stack; under one of [`FilesSettings::index_folders`]
/// (or anywhere, when there are none) and under none of
/// [`FilesSettings::skip_folders`]; and of a kind that can be a thing for a
/// shelf: a PDF, an EPUB, a book in a format told by its name, a recording or
/// a film.
///
/// Never Health's, the Feed's (it keeps its own), a journal's or a note's
/// pictures, or what a routine wrote.
pub fn considers(settings: &FilesSettings, file: &FileEntry) -> bool {
    if !settings.catalogue_files
        || !origin_considered(file.origin)
        || !matches!(file.status, FileStatus::Present)
        || file.is_sealed()
        || file.hidden
        || file.stack.is_some()
    {
        return false;
    }
    let Some(path) = file.path() else { return false };
    let under = |folder: &String| {
        let folder = folder.trim().trim_matches('/');
        folder.is_empty() || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
    };
    if !(settings.index_folders.is_empty() || settings.index_folders.iter().any(under))
        || settings.skip_folders.iter().any(under)
    {
        return false;
    }
    let book = matches!(DocFormat::of_file(file), Some(DocFormat::Pdf | DocFormat::Epub))
        || extension_of(&file.name).is_some_and(|e| BOOK_EXTENSIONS.contains(&e.as_str()));
    book || matches!(file.kind, FileKind::Audio | FileKind::Video)
}

/// A short, stable hash of `text` (FNV-1a), for what is written on a file.
fn short_hash(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{:08x}", (hash >> 32) ^ (hash & 0xffff_ffff))
}

/// What a file's contents and place are, for telling whether either changed:
/// its hash, else its size and time; and, for a file below the top, a short
/// hash of its folded folder, so that moving it into `Movies/` or `Books/`
/// (which can change what it is) is looked at again.
fn identity(file: &FileEntry) -> String {
    let contents = if file.hash.is_empty() {
        format!("{}-{}", file.size, file.modified_at.as_microsecond())
    } else {
        file.hash.clone()
    };
    match file.dir().map(fold).filter(|d| !d.is_empty()) {
        Some(folder) => format!("{contents}@{}", short_hash(&folder)),
        None => contents,
    }
}

/// Whether the pass should look at `file` now: it has never been looked at,
/// or was found to be nothing under an older [`CATALOGUE_VERSION`], with other
/// contents or in another folder. A file that was placed never needs another
/// look.
pub fn needs_look(file: &FileEntry) -> bool {
    let Some(PropValue::Text(mark)) = file.properties.get(CATALOGUED_PROPERTY) else {
        return true;
    };
    let Some((version, rest)) = mark.split_once(':') else { return true };
    let Ok(version) = version.parse::<u32>() else { return true };
    if rest == "placed" {
        return false;
    }
    // Nothing, or placeable on a shelf the library lacked: looked at again
    // only for newer rules or other contents (the pass brings a wanted file
    // back itself when its shelf exists again).
    let seen = rest.strip_prefix("none:").or_else(|| {
        let wanted = rest.strip_prefix("wants:")?;
        wanted.split_once(':').map(|(_, seen)| seen)
    });
    match seen {
        Some(seen) => version < CATALOGUE_VERSION || seen != identity(file),
        None => true,
    }
}

/// The [`CATALOGUED_PROPERTY`] value for a file the rules put on `shelf`
/// when the library has no such shelf (or hides it): `<version>:wants:<slug>:
/// <identity>`, looked at again like a "none" but remembering which shelf
/// it waits for. See [`wanted_shelf`].
pub fn wants_mark(shelf: Shelf, file: &FileEntry) -> PropValue {
    PropValue::Text(format!("{CATALOGUE_VERSION}:wants:{}:{}", shelf.names().0, identity(file)))
}

/// The shelf `file`'s [`CATALOGUED_PROPERTY`] says it waits for ([`wants_mark`],
/// of any version), else `None`.
pub fn wanted_shelf(file: &FileEntry) -> Option<Shelf> {
    let PropValue::Text(mark) = file.properties.get(CATALOGUED_PROPERTY)? else { return None };
    let (version, rest) = mark.split_once(':')?;
    version.parse::<u32>().ok()?;
    let (slug, _) = rest.strip_prefix("wants:")?.split_once(':')?;
    Shelf::from_slug(slug)
}

/// The [`CATALOGUED_PROPERTY`] value to write on `file` once it has been
/// looked at: placed, or found to be nothing with what its contents were
/// (its hash, else its size and time) and where it was (its folder), so that
/// a change of either is looked at again.
pub fn seen_mark(placed: bool, file: &FileEntry) -> PropValue {
    PropValue::Text(if placed {
        format!("{CATALOGUE_VERSION}:placed")
    } else {
        format!("{CATALOGUE_VERSION}:none:{}", identity(file))
    })
}

// ── Placing ──────────────────────────────────────────────────────────────

/// Which shelf `found` goes on and which work it is (a part of), or `None`
/// when it is no thing for a shelf: a picture, an Office file, a voice memo,
/// a short clip, a PDF that is neither a book nor an article as far as it
/// says, a song with no album.
pub fn place(found: &Found) -> Option<Placement> {
    match &found.facts {
        Facts::Document { format, meta, pages, opening } => {
            place_document(found, *format, meta, *pages, opening)
        }
        Facts::Media(tags) => place_media(found, tags),
        Facts::Unread => place_unread(found),
    }
}

/// `shelf|title|creator`, folded.
fn work_key(shelf: Shelf, title: &str, creator: &str) -> String {
    format!("{}|{}|{}", shelf.names().0, fold(title), fold(creator))
}

/// A document's own title, else the name's: with the year the name gives, when
/// the name was used.
fn title_of(meta_title: &str, name: &str) -> (String, Option<i16>) {
    let own = clean(meta_title);
    if super::is_placeholder_title(&own) {
        let (title, year) = title_from_name(stem_of(name));
        (title.chars().take(super::MAX_FILE_TITLE_CHARS).collect(), year)
    } else {
        (own, None)
    }
}

fn authors_of(meta: &DocMeta) -> String {
    let authors: Vec<String> =
        meta.authors.iter().map(|a| plain_text(a)).filter(|a| !a.is_empty()).collect();
    join_authors(&authors)
}

/// An ISBN in what a file says about itself, as digits.
fn meta_isbn(meta: &DocMeta) -> Option<String> {
    super::identifier(meta, "isbn")
        .map(|v| v.replace(['-', ' '], "").to_ascii_lowercase())
        .filter(|v| !v.is_empty())
}

fn work_from_document(
    found: &Found,
    meta: &DocMeta,
    key: impl FnOnce(&str, &str) -> String,
) -> Work {
    let (title, name_year) = title_of(&meta.title, &found.name);
    let creator = authors_of(meta);
    let year = year_from_text(&meta.published).or(name_year);
    let mut facts = BTreeMap::new();
    if !creator.is_empty() {
        facts.insert("author".to_string(), creator.clone());
    }
    Work {
        key: key(&title, &creator),
        title,
        creator,
        year,
        summary: plain_text(&meta.description),
        facts,
    }
}

fn book_from_document(
    found: &Found,
    meta: &DocMeta,
    isbn: Option<String>,
    pages: Option<u32>,
) -> Placement {
    let mut work = work_from_document(found, meta, |t, c| work_key(Shelf::Book, t, c));
    let publisher = plain_text(&meta.publisher);
    if !publisher.is_empty() {
        work.facts.insert("publisher".to_string(), publisher);
    }
    if let Some(isbn) = isbn {
        work.facts.insert("isbn".to_string(), isbn);
    }
    if let Some(pages) = pages.filter(|p| *p > 0) {
        work.facts.insert("pages".to_string(), pages.to_string());
    }
    Placement { shelf: Shelf::Book, work, part: plain_part(&found.name) }
}

fn article_from_document(
    found: &Found,
    meta: &DocMeta,
    id: Option<String>,
    doi: Option<String>,
) -> Placement {
    let mut work = work_from_document(found, meta, |title, _| match &id {
        Some(id) => format!("article|{}", id.to_lowercase()),
        None => format!("article|{}", fold(title)),
    });
    if let Some(doi) = doi {
        work.facts.insert("doi".to_string(), doi);
    }
    Placement { shelf: Shelf::Article, work, part: plain_part(&found.name) }
}

fn place_document(
    found: &Found,
    format: DocFormat,
    meta: &DocMeta,
    pages: u32,
    opening: &str,
) -> Option<Placement> {
    match format {
        DocFormat::Epub => Some(book_from_document(found, meta, meta_isbn(meta), None)),
        DocFormat::Pdf => {
            // An ISBN the metadata gives counts at any length; one printed in
            // the opening text only in a document long enough to be a book
            // (a paper's reference list prints them too).
            let isbn = meta_isbn(meta).filter(|v| isbn_valid(v)).or_else(|| {
                (pages >= ISBN_IN_TEXT_MIN_PAGES)
                    .then(|| isbn_in(opening))
                    .flatten()
                    .and_then(|v| v.strip_prefix("isbn:").map(str::to_string))
            });
            if let Some(doi) = super::doi_in(meta) {
                if isbn.is_some() && pages >= DOI_BOOK_MIN_PAGES {
                    return Some(book_from_document(found, meta, isbn, Some(pages)));
                }
                let id = format!("doi:{}", doi.to_lowercase());
                return Some(article_from_document(found, meta, Some(id), Some(doi)));
            }
            let arxiv = super::identifier(meta, "arxiv")
                .and_then(|v| arxiv_in(&format!("arxiv:{v}")))
                .or_else(|| arxiv_stamp_in(opening));
            if arxiv.is_some() {
                return Some(article_from_document(found, meta, arxiv, None));
            }
            if isbn.is_some() {
                return Some(book_from_document(found, meta, isbn, Some(pages)));
            }
            // The nearest folder that says what the PDF is decides.
            for segment in segments(&found.folder) {
                let segment = words(segment);
                if mentions(&segment, BOOK_FOLDERS) {
                    return (pages >= BOOK_MIN_PAGES)
                        .then(|| book_from_document(found, meta, None, None));
                }
                if mentions(&segment, PAPER_FOLDERS) {
                    let titled = !super::is_placeholder_title(&clean(&meta.title))
                        || !authors_of(meta).is_empty();
                    return ((2..=PAPER_MAX_PAGES).contains(&pages) && titled)
                        .then(|| article_from_document(found, meta, None, None));
                }
            }
            None
        }
        _ => None,
    }
}

fn place_unread(found: &Found) -> Option<Placement> {
    let ext = extension_of(&found.name)?;
    if ext != "epub" && !BOOK_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    let (title, year) = title_from_name(stem_of(&found.name));
    let title: String = title.chars().take(super::MAX_FILE_TITLE_CHARS).collect();
    let work = Work { key: work_key(Shelf::Book, &title, ""), title, year, ..Work::default() };
    Some(Placement { shelf: Shelf::Book, work, part: plain_part(&found.name) })
}

fn place_media(found: &Found, tags: &MediaTags) -> Option<Placement> {
    if tags.film || tags.kind == ContentKind::Video {
        return place_video(found, tags);
    }
    match tags.kind {
        ContentKind::Audiobook => Some(place_audiobook(found, tags)),
        ContentKind::Podcast => Some(place_podcast(found, tags)),
        ContentKind::Music => place_music(found, tags),
        ContentKind::Recording | ContentKind::Picture | ContentKind::Video => None,
    }
}

/// Who a recording is by: the album artist, else the first artist.
fn creator_of(tags: &MediaTags) -> String {
    let album_artist = clean(&tags.album_artist);
    if !album_artist.is_empty() {
        return album_artist;
    }
    tags.artists.iter().map(|a| clean(a)).find(|a| !a.is_empty()).unwrap_or_default()
}

/// Whether a title is a part's -- "Chapter 3", "Part 2", "Track 05", digits --
/// and no title for the whole.
fn is_part_title(title: &str) -> bool {
    const LABELS: &[&str] = &["chapter", "part", "track", "disc", "cd", "section", "ch", "pt"];
    let folded = fold(title);
    let words: Vec<&str> = folded.split(' ').collect();
    let digits = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    if words.iter().all(|w| digits(w)) {
        return true;
    }
    if LABELS.contains(&words[0]) && (words.len() == 1 || digits(words[1])) {
        return true;
    }
    LABELS.iter().any(|label| words[0].strip_prefix(label).is_some_and(digits))
}

/// A folder that says what a file is among, not what it is: `CD 1`, `Disc 2`,
/// `Part 1`, `Audiobooks`, `Books`, `Downloads`, `Music`.
fn is_generic_folder(segment: &str) -> bool {
    let folded = fold(segment);
    if matches!(
        folded.as_str(),
        "audiobooks"
            | "audiobook"
            | "books"
            | "book"
            | "downloads"
            | "download"
            | "music"
            | "audio"
            | "cd"
            | "disc"
            | "disk"
            | "part"
            | "mp3"
    ) {
        return true;
    }
    ["cd", "disc", "disk", "part", "chapter"].iter().any(|p| {
        folded.strip_prefix(p).is_some_and(|rest| {
            let rest = rest.trim();
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
        })
    })
}

/// A folder with a trailing `CD 1`, `Disc 2`, `Disk2` or `disc01` segment
/// dropped, folded: what the files of a work in several discs share.
fn folder_without_disc(folder: &str) -> String {
    let mut parts: Vec<&str> = folder.split('/').filter(|s| !s.trim().is_empty()).collect();
    if parts.last().is_some_and(|last| is_disc_folder(last)) {
        parts.pop();
    }
    fold(&parts.join("/"))
}

/// Whether a folder is a disc's: `CD1`, `cd 2`, `Disc 1`, `Disk2`, `disc01`.
fn is_disc_folder(segment: &str) -> bool {
    let folded = fold(segment);
    ["cd", "disc", "disk"].iter().any(|p| {
        folded.strip_prefix(p).is_some_and(|rest| {
            let rest = rest.trim();
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
        })
    })
}

/// An audiobook's key: its title and who it is by -- the album artist,
/// never the track artist, which chapters tag unevenly -- else the folder it
/// is in (less a trailing disc).
fn audiobook_key(title: &str, album_artist: &str, folder: &str) -> String {
    if fold(album_artist).is_empty() {
        format!("audiobook|{}|folder:{}", fold(title), folder_without_disc(folder))
    } else {
        work_key(Shelf::Audiobook, title, album_artist)
    }
}

fn place_audiobook(found: &Found, tags: &MediaTags) -> Placement {
    let album = clean(&tags.album);
    let own = clean(&tags.title);
    let own_title = !super::is_placeholder_title(&own) && !is_part_title(&own);
    let folder = segments(&found.folder).find(|s| !is_generic_folder(s)).map(clean);
    let folder = folder.filter(|f| !fold(f).is_empty());
    // A real title tag is the book's, unless the files are short numbered
    // chapters of one ("The Boy Who Lived", track 1, no chapter marks): a
    // whole book in one m4b, or a long file, is not one of them.
    let ext = extension_of(&found.name).unwrap_or_default();
    let numbered_short = tags.track.is_some()
        && tags.chapters == 0
        && !matches!(ext.as_str(), "m4b" | "aax")
        && tags.duration_ms.is_some_and(|ms| ms < AUDIOBOOK_CHAPTER_MAX_MS);
    // With no album, the book's folder says which book a numbered file is of
    // better than its own title does (a chapter's name is not the book's).
    let title = if !album.is_empty() {
        album
    } else if (super::is_placeholder_title(&own) || is_part_title(&own) || numbered_short)
        && folder.is_some()
    {
        folder.clone().unwrap_or_default()
    } else if own_title {
        own
    } else if let Some(folder) = folder.clone() {
        folder
    } else {
        title_from_name(stem_of(&found.name)).0.chars().take(super::MAX_FILE_TITLE_CHARS).collect()
    };
    let creator = creator_of(tags);
    let mut facts = BTreeMap::new();
    if !creator.is_empty() {
        facts.insert("author".to_string(), creator.clone());
        let narrator = tags
            .artists
            .iter()
            .map(|a| clean(a))
            .find(|a| !a.is_empty() && fold(a) != fold(&creator));
        if let Some(narrator) = narrator {
            facts.insert("narrator".to_string(), narrator);
        }
    }
    Placement {
        shelf: Shelf::Audiobook,
        work: Work {
            key: audiobook_key(&title, &clean(&tags.album_artist), &found.folder),
            title,
            creator,
            year: year_from_text(&tags.published),
            summary: plain_text(&tags.description),
            facts,
        },
        part: part_of_tags(tags.disc, tags.track, &found.name),
    }
}

fn place_podcast(found: &Found, tags: &MediaTags) -> Placement {
    let own = clean(&tags.title);
    let title = if super::is_placeholder_title(&own) {
        title_from_name(stem_of(&found.name)).0.chars().take(super::MAX_FILE_TITLE_CHARS).collect()
    } else {
        own
    };
    let show = clean(&tags.album);
    let mut facts = BTreeMap::new();
    if !show.is_empty() {
        facts.insert("show".to_string(), show.clone());
    }
    Placement {
        shelf: Shelf::Podcast,
        work: Work {
            key: format!("podcast|{}|{}", fold(&show), fold(&title)),
            title,
            creator: creator_of(tags),
            year: year_from_text(&tags.published),
            summary: plain_text(&tags.description),
            facts,
        },
        part: plain_part(&found.name),
    }
}

fn place_music(found: &Found, tags: &MediaTags) -> Option<Placement> {
    let album = clean(&tags.album);
    if fold(&album).is_empty() {
        return None;
    }
    let album_artist = clean(&tags.album_artist);
    let key = if album_artist.is_empty() {
        format!("music|{}|folder:{}", fold(&album), folder_without_disc(&found.folder))
    } else {
        work_key(Shelf::Music, &album, &album_artist)
    };
    let creator = creator_of(tags);
    let mut facts = BTreeMap::new();
    if !creator.is_empty() {
        facts.insert("artist".to_string(), creator.clone());
    }
    Some(Placement {
        shelf: Shelf::Music,
        work: Work {
            key,
            title: album,
            creator,
            year: year_from_text(&tags.published),
            summary: String::new(),
            facts,
        },
        part: part_of_tags(tags.disc, tags.track, &found.name),
    })
}

/// Whether a file name or a title is one a camera, a phone, a screen recorder
/// or a call gave: `IMG_1234`, `MOV0012`, `Screen Recording 2024-01-01`.
/// ([`CAMERA_NAMES`], folded, followed by no letter; the short, ordinary words
/// among them -- "meeting", "zoom" -- only by a number.)
fn camera_named(name: &str) -> bool {
    let folded = fold(name);
    CAMERA_NAMES.iter().any(|prefix| {
        let prefix = fold(prefix);
        let Some(rest) = folded.strip_prefix(prefix.as_str()) else { return false };
        if rest.starts_with(|c: char| c.is_alphabetic()) {
            return false;
        }
        let numbered = matches!(
            prefix.as_str(),
            "img" | "vid" | "mov" | "zoom" | "meeting" | "recording" | "obs"
        );
        !numbered
            || rest.trim_start().is_empty()
            || rest.trim_start().starts_with(|c: char| c.is_ascii_digit())
    })
}

fn place_video(found: &Found, tags: &MediaTags) -> Option<Placement> {
    let stem = stem_of(&found.name);
    // What a camera, a screen recorder, a call or a lecture made, and what a
    // release ships beside the film, is neither a film nor an episode.
    if camera_named(stem)
        || folder_mentions(&found.folder, CAMERA_FOLDERS)
        || folder_mentions(&found.folder, EXTRAS_WORDS)
        || mentions(&words(stem), EXTRAS_WORDS)
    {
        return None;
    }
    let named = episode_in(stem, &found.folder).or_else(|| episode_by_folder(stem, &found.folder));
    let tagged = tags.episode.is_some() && (!tags.show.trim().is_empty() || tags.season.is_some());
    if tagged || named.is_some() {
        return place_episode(found, tags, named);
    }
    place_film(found, tags, stem)
}

/// A film's title and year: its own title tag, else the file's name -- and a
/// tag that is a release's name ("The.Matrix.1999.1080p") tidied like one.
fn film_title(tag: &str, stem: &str) -> (String, Option<i16>) {
    let own = clean(tag);
    let (title, year) = if super::is_placeholder_title(&own) || camera_named(&own) {
        title_from_name(stem)
    } else if release_like(&own) {
        title_from_name(&own)
    } else {
        (own, None)
    };
    (title.chars().take(super::MAX_FILE_TITLE_CHARS).collect(), year)
}

fn place_film(found: &Found, tags: &MediaTags, stem: &str) -> Option<Placement> {
    let films_folder = segments(&found.folder).any(|s| FILM_FOLDERS.contains(&fold(s).as_str()));
    if !films_folder {
        // Long enough, and a positive sign besides: a title of its own, or a
        // year in the name. (A long video with neither is a recording of
        // something.)
        let long = match tags.duration_ms {
            Some(ms) => ms >= FILM_MIN_MS,
            None => found.size >= FILM_MIN_BYTES,
        };
        let own = clean(&tags.title);
        let titled = !super::is_placeholder_title(&own) && !camera_named(&own);
        if !long || !(titled || title_from_name(stem).1.is_some()) {
            return None;
        }
    }
    let (title, name_year) = film_title(&tags.title, stem);
    // The tag's year, else the name's whatever the title came from: two films
    // tagged "Dune" are told apart by "(1984)" and "(2021)" in their names.
    let year = year_from_text(&tags.published).or(name_year).or_else(|| title_from_name(stem).1);
    let mut facts = BTreeMap::new();
    if let Some(minutes) = tags.duration_ms.map(|ms| (ms + 30_000) / 60_000).filter(|m| *m > 0) {
        facts.insert("runtime".to_string(), minutes.to_string());
    }
    let genre = clean(&tags.genre);
    if !genre.is_empty() {
        facts.insert("genre".to_string(), genre);
    }
    Some(Placement {
        shelf: Shelf::Film,
        work: Work {
            key: format!(
                "film|{}|{}",
                fold(&title),
                year.map(|y| y.to_string()).unwrap_or_default()
            ),
            title,
            creator: String::new(),
            year,
            summary: plain_text(&tags.description),
            facts,
        },
        part: plain_part(&found.name),
    })
}

/// The season a folder says it is: `Season 1`, `Season 01`, `Season 1
/// (1080p)`, `Series 2`, `S01`, `S1`.
fn season_of_folder(segment: &str) -> Option<u32> {
    let folded = fold(segment);
    let mut parts = folded.split(' ');
    let label = parts.next()?;
    let number = parts.next();
    let digits = |n: &str| {
        (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit())).then(|| n.parse().ok()).flatten()
    };
    match (label, number) {
        ("season", Some(n)) => digits(n),
        ("series", Some(n)) => parts.next().is_none().then(|| digits(n)).flatten(),
        (short, None) => short.strip_prefix('s').filter(|n| n.len() <= 3).and_then(digits),
        _ => None,
    }
}

fn is_season_folder(segment: &str) -> bool {
    season_of_folder(segment).is_some() || matches!(fold(segment).as_str(), "specials" | "special")
}

/// A folder that says what a show is among, not which show it is.
fn is_generic_show_folder(segment: &str) -> bool {
    GENERIC_SHOW_FOLDERS.contains(&fold(segment).as_str())
}

/// The episode of a file with no episode pattern in its name that is under a
/// season folder: its leading number is the episode (`Season 1/01 - Pilot.mkv`),
/// or none, when the files are told apart by their names.
fn episode_by_folder(stem: &str, folder: &str) -> Option<Episode> {
    if !segments(folder).any(is_season_folder) {
        return None;
    }
    let chars: Vec<char> = stem.chars().collect();
    let (episode, end) = digits_at(&chars, 0, 1, 3)
        .filter(|(_, end)| chars.get(*end).is_none_or(|c| !c.is_alphanumeric()))
        .unwrap_or((0, 0));
    let rest: String = chars[end..].iter().collect();
    Some(Episode { show: String::new(), season: 0, episode, title: tidy_name(&rest, false).0 })
}

fn place_episode(found: &Found, tags: &MediaTags, named: Option<Episode>) -> Option<Placement> {
    let tag_show = clean(&tags.show);
    let show = if !tag_show.is_empty() {
        tag_show
    } else if let Some(show) = named.as_ref().map(|n| n.show.clone()).filter(|s| !s.is_empty()) {
        show
    } else {
        // The nearest folder that is neither a season nor a place shows are
        // kept, tidied as a name is ("Breaking Bad (2008)").
        let folder =
            segments(&found.folder).find(|s| !is_season_folder(s) && !is_generic_show_folder(s))?;
        title_from_name(&clean(folder)).0
    };
    if fold(&show).is_empty() {
        return None;
    }
    let season = tags
        .season
        .or(named.as_ref().map(|n| n.season).filter(|s| *s > 0))
        .or_else(|| segments(&found.folder).find_map(season_of_folder))
        .unwrap_or(0);
    let episode = tags.episode.or(named.as_ref().map(|n| n.episode)).or(tags.track).unwrap_or(0);
    let mut facts = BTreeMap::new();
    let network = clean(&tags.network);
    if !network.is_empty() {
        facts.insert("network".to_string(), network);
    }
    Some(Placement {
        shelf: Shelf::Series,
        work: Work {
            key: format!("series|{}", fold(&show)),
            title: show,
            creator: String::new(),
            year: None,
            summary: String::new(),
            facts,
        },
        part: Part { major: season, minor: episode, name: natural(&found.name) },
    })
}

// ── Shelves, items and order ─────────────────────────────────────────────

/// The library's shelf for `shelf`: the built-in one by its slug, else one a
/// person named by its plural. `None` when the library has neither -- the
/// pass then leaves the file be rather than put a film among the books.
///
/// `kinds` is in sidebar order.
pub fn shelf_for(kinds: &[Kind], shelf: Shelf) -> Option<&Kind> {
    let (slug, plural) = shelf.names();
    kinds
        .iter()
        .find(|k| k.slug == slug)
        .or_else(|| kinds.iter().find(|k| k.slug == plural || k.name.eq_ignore_ascii_case(plural)))
}

/// A person's name as the words in it, so that "Dickens, Charles" is
/// "Charles Dickens".
fn name_words(name: &str) -> std::collections::BTreeSet<String> {
    fold(name).split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// Whether `item`, already on the shelf, is `work`: the same title, folded,
/// and nothing to say otherwise -- not two different creators, not years
/// more than one apart. A film found in the folder joins the one put on the
/// wishlist from a search; "Greatest Hits" by one band does not join another's.
///
/// A title that names no work -- "Greatest Hits", "Untitled", "Live",
/// "Soundtrack" ([`GENERIC_TITLES`]) -- is the same work only when both are by
/// somebody and by the same person.
pub fn is_work(item: &Item, work: &Work) -> bool {
    let title = fold(&work.title);
    if title.is_empty() || title != fold(&item.title) {
        return false;
    }
    let (a, b) = (name_words(&item.creator), name_words(&work.creator));
    if !a.is_empty() && !b.is_empty() && a != b {
        return false;
    }
    if GENERIC_TITLES.contains(&title.as_str()) && (a.is_empty() || b.is_empty()) {
        return false;
    }
    // Episodes of different podcasts are not one work, whatever they are
    // called ("Trailer").
    if work.key.starts_with("podcast|") {
        let show = |item: &Item| item.facts.get("show").map(|s| fold(s)).unwrap_or_default();
        let wanted = work.facts.get("show").map(|s| fold(s)).unwrap_or_default();
        if show(item) != wanted {
            return false;
        }
    }
    match (item.year, work.year) {
        (Some(a), Some(b)) => (i32::from(a) - i32::from(b)).abs() <= 1,
        _ => true,
    }
}

/// A new item on `kind` for `work`, holding `file`: on the wishlist, from
/// [`super::FILE_SOURCE`], with the facts `kind` has a field for. Not saved,
/// and without a cover.
pub fn new_item(kind: &Kind, work: &Work, file: FileId) -> Item {
    let mut item = Item::new(kind.id, work.title.clone());
    item.creator = work.creator.clone();
    item.year = work.year;
    item.summary = trim_summary(&work.summary);
    item.files = vec![file];
    item.source = super::FILE_SOURCE.to_string();
    for (key, value) in &work.facts {
        if !value.trim().is_empty() && kind.fields.iter().any(|f| f.key == *key) {
            item.facts.insert(key.clone(), value.clone());
        }
    }
    item
}

/// Fill in what `item` leaves blank from `work` -- creator, year, summary,
/// the facts `kind` has a field for -- and never change what somebody wrote.
/// Whether anything changed.
pub fn fill_in(item: &mut Item, kind: &Kind, work: &Work) -> bool {
    let mut changed = false;
    if item.creator.trim().is_empty() && !work.creator.trim().is_empty() {
        item.creator = work.creator.clone();
        changed = true;
    }
    if item.year.is_none() && work.year.is_some() {
        item.year = work.year;
        changed = true;
    }
    let summary = trim_summary(&work.summary);
    if item.summary.trim().is_empty() && !summary.is_empty() {
        item.summary = summary;
        changed = true;
    }
    for (key, value) in &work.facts {
        let blank = item.facts.get(key).is_none_or(|v| v.trim().is_empty());
        if blank && !value.trim().is_empty() && kind.fields.iter().any(|f| f.key == *key) {
            item.facts.insert(key.clone(), value.clone());
            changed = true;
        }
    }
    changed
}

/// Put `files` in reading order by `part_of`, keeping the order of files
/// whose parts are equal. For a work in parts ([`Shelf::in_parts`]).
pub fn order_files(files: &mut [FileId], part_of: impl Fn(FileId) -> Part) {
    files.sort_by_cached_key(|f| part_of(*f));
}

/// The [`PART_PROPERTY`] value for `part`: `"<major>:<minor>:<name>"`.
pub fn part_mark(part: &Part) -> PropValue {
    PropValue::Text(format!("{}:{}:{}", part.major, part.minor, part.name))
}

/// The [`Part`] a [`PART_PROPERTY`] value names, or `None` for one that is
/// not [`part_mark`]'s.
pub fn part_of_mark(mark: &PropValue) -> Option<Part> {
    let PropValue::Text(text) = mark else { return None };
    let mut fields = text.splitn(3, ':');
    let major = fields.next()?.parse().ok()?;
    let minor = fields.next()?.parse().ok()?;
    let name = fields.next()?.to_string();
    Some(Part { major, minor, name })
}

/// A file's place in its work from its name alone: `S01E02`, `1x02`, a
/// leading track number ("03 - Song.mp3", "Part 2"), then the name. What
/// orders the files an item already holds, whose tags are not to hand.
pub fn part_from_name(name: &str) -> Part {
    let stem = stem_of(name);
    if let Some(e) = episode_from_name(stem) {
        return Part { major: e.season, minor: e.episode, name: natural(name) };
    }
    let trimmed = stem.trim_start();
    let lower = trimmed.to_ascii_lowercase();
    let number_in = |s: &str| -> Option<u32> {
        let digits: String = s.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    };
    let track = number_in(trimmed).or_else(|| {
        ["part", "chapter", "track", "episode", "ep"].iter().find_map(|label| {
            let rest = lower.strip_prefix(label)?;
            number_in(rest.trim_start_matches([' ', '.', '_', '-', ':', '#']))
        })
    });
    Part { major: 0, minor: track.unwrap_or(0), name: natural(name) }
}

// ── Names ────────────────────────────────────────────────────────────────

/// Whether the token is a year as a release writes one.
fn year_token(token: &str) -> Option<i16> {
    let bare = token.trim_matches(|c: char| "()[]{},;.".contains(c));
    let year: i16 = bare.parse().ok()?;
    (bare.len() == 4 && (1900..=2099).contains(&year)).then_some(year)
}

/// Whether the token is a year in brackets, which a release writes only for
/// the year.
fn bracketed_year(token: &str) -> Option<i16> {
    (token.starts_with(['(', '[']) && token.ends_with([')', ']'])).then(|| year_token(token))?
}

/// Whether the token is a release's resolution, source or codec. ("Proper" and
/// "repack" are not: see [`release_at`].)
fn release_word(token: &str) -> bool {
    let word = token.trim_matches(|c: char| "()[]{},;".contains(c)).to_ascii_lowercase();
    if RESOLUTIONS.contains(&word.as_str()) || SOURCES.contains(&word.as_str()) {
        return true;
    }
    let head = word.split('-').next().unwrap_or("");
    CODECS.iter().any(|codec| {
        head.strip_prefix(codec).is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
    })
}

/// Whether the token at `at` marks where a release's own words begin: a
/// [`release_word`], or "proper"/"repack" when another release word follows
/// ("Movie.PROPER.720p", not "A Proper Education").
fn release_at(tokens: &[&str], at: usize) -> bool {
    let token = tokens[at];
    if release_word(token) {
        return true;
    }
    let word = token.trim_matches(|c: char| "()[]{},;".contains(c)).to_ascii_lowercase();
    AMBIGUOUS_SOURCES.contains(&word.as_str())
        && at + 1 < tokens.len()
        && release_at(tokens, at + 1)
}

/// Whether `title` reads like a release's name rather than a title: words
/// joined by dots or underscores, or a release word among them.
fn release_like(title: &str) -> bool {
    let chars: Vec<char> = title.chars().collect();
    let joined = chars
        .windows(3)
        .any(|w| w[0].is_alphanumeric() && matches!(w[1], '.' | '_') && w[2].is_alphanumeric());
    let spaced: String =
        title.chars().map(|c| if matches!(c, '.' | '_') { ' ' } else { c }).collect();
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    joined || (0..tokens.len()).any(|i| release_at(&tokens, i))
}

/// A name's words: dots and underscores between them made spaces, and
/// everything from the year (when `years`), the resolution, the source, the
/// codec or a bracketed release group on dropped.
///
/// A year in brackets is always the year. A bare one is only when the name is
/// a release's (words joined by dots or underscores, no spaces) or a release
/// word follows it: "Wonder Woman 1984" is a title, "Wonder.Woman.1984.2020"
/// a release of one.
fn tidy_name(raw: &str, years: bool) -> (String, Option<i16>) {
    let raw = raw.trim();
    let spaced = raw.contains(' ');
    let text: String = raw
        .chars()
        .map(|c| match c {
            '_' => ' ',
            '.' if !spaced => ' ',
            c => c,
        })
        .collect();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    // A group in front, as an anime release puts it: "[Group] Show - 01".
    let start = tokens
        .iter()
        .take_while(|t| t.starts_with('[') && t.ends_with(']'))
        .count()
        .min(tokens.len());
    let n = tokens.len();
    // Where the release's own words begin: the first of them after the title's
    // first word (the title itself is "Web" or "1917" at times). "Web" alone is
    // one only when something that is one follows it.
    let first = if years { start + 1 } else { start };
    let marker = (first..n).find(|&i| {
        let t = tokens[i];
        release_at(&tokens, i)
            || (t.starts_with('[') && bracketed_year(t).is_none())
            || (t.eq_ignore_ascii_case("web") && tokens.get(i + 1).is_some_and(|t| release_word(t)))
    });
    let limit = marker.unwrap_or(n);
    let mut cut = limit;
    let mut year = None;
    if years {
        let bracketed = (start + 1..limit).find_map(|i| bracketed_year(tokens[i]).map(|y| (i, y)));
        let bare = (start + 1..limit).rev().find_map(|i| {
            let by_release = !spaced || tokens.get(i + 1).is_some_and(|t| release_word(t));
            year_token(tokens[i]).filter(|_| by_release).map(|y| (i, y))
        });
        if let Some((i, y)) = bracketed.or(bare) {
            cut = i;
            year = Some(y);
        }
    }
    let title = tokens[start.min(cut)..cut].join(" ");
    let title = title
        .trim_matches(|c: char| c.is_whitespace() || "-_.,:;".contains(c))
        .trim_end_matches(['(', '['])
        .trim_end()
        .to_string();
    (title, year)
}

/// A film's or a book's title and year from a file name without its
/// extension: `The.Matrix.1999.1080p.BluRay.x264` is "The Matrix", 1999;
/// `Great_Expectations` is "Great Expectations". Dots and underscores between
/// words become spaces, and everything from a release's year, resolution,
/// source or codec on is dropped.
pub fn title_from_name(stem: &str) -> (String, Option<i16>) {
    let (title, year) = tidy_name(stem, true);
    if title.is_empty() { (stem.trim().to_string(), year) } else { (title, year) }
}

/// The digits at `at`, as a number and where they end, when there are
/// `min..=max` of them.
fn digits_at(chars: &[char], at: usize, min: usize, max: usize) -> Option<(u32, usize)> {
    let len = chars[at.min(chars.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
    if len < min || len > max {
        return None;
    }
    let number = chars[at..at + len].iter().collect::<String>().parse().ok()?;
    Some((number, at + len))
}

fn separator(c: char) -> bool {
    matches!(c, ' ' | '.' | '_' | '-' | ',')
}

fn skip_separators(chars: &[char], mut at: usize) -> usize {
    while chars.get(at).is_some_and(|c| separator(*c)) {
        at += 1;
    }
    at
}

fn word_at(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let end = at + word.chars().count();
    (end <= chars.len() && chars[at..end].iter().copied().eq(word.chars())).then_some(end)
}

/// The episode a lower-case name says it is at `at`: where it ends, with the
/// season and the episode.
fn episode_at(lower: &[char], at: usize, bare: bool) -> Option<(u32, u32, usize)> {
    let ends_word = |end: usize| lower.get(end).is_none_or(|c| !c.is_alphanumeric());
    // S01E02, s1e2, S01E02E03 (the first of them).
    if lower[at] == 's'
        && let Some((season, after_s)) = digits_at(lower, at + 1, 1, 3)
        && lower.get(after_s) == Some(&'e')
        && let Some((episode, mut end)) = digits_at(lower, after_s + 1, 1, 3)
    {
        loop {
            let next = if lower.get(end) == Some(&'-') { end + 1 } else { end };
            if lower.get(next) == Some(&'e')
                && let Some((_, more)) = digits_at(lower, next + 1, 1, 3)
            {
                end = more;
            } else {
                break;
            }
        }
        return ends_word(end).then_some((season, episode, end));
    }
    // 1x02.
    if let Some((season, after)) = digits_at(lower, at, 1, 2)
        && lower.get(after) == Some(&'x')
        && let Some((episode, end)) = digits_at(lower, after + 1, 2, 3)
    {
        return ends_word(end).then_some((season, episode, end));
    }
    // Season 1 Episode 2.
    if let Some(after) = word_at(lower, at, "season")
        && let Some((season, after)) = digits_at(lower, skip_separators(lower, after), 1, 4)
    {
        let next = skip_separators(lower, after);
        let label = word_at(lower, next, "episode").or_else(|| word_at(lower, next, "ep"))?;
        let (episode, end) = digits_at(lower, skip_separators(lower, label), 1, 4)?;
        return Some((season, episode, end));
    }
    // Episode 5, with the season left to the folder: only where a season is
    // said (a season folder, a "Season" in the name), as "Star Wars Episode 1"
    // and "My Trip Ep 3" are not episodes of a show.
    if !bare {
        return None;
    }
    let label = word_at(lower, at, "episode").or_else(|| word_at(lower, at, "ep"))?;
    let (episode, end) = digits_at(lower, skip_separators(lower, label), 1, 4)?;
    Some((0, episode, end))
}

/// The episode a file's name (without its extension) says it is. A bare
/// "Episode 5" counts only with a "Season" in the name: see [`episode_in`].
pub fn episode_from_name(stem: &str) -> Option<Episode> {
    episode_in(stem, "")
}

/// The episode a file's name (without its extension) says it is, in `folder`:
/// `S01E02` and `1x02` anywhere; a bare `Episode 5` or `Ep 5` only when the
/// name has a "Season" in it or a season folder is above the file.
pub fn episode_in(stem: &str, folder: &str) -> Option<Episode> {
    let bare = mentions(&words(stem), &["season"]) || segments(folder).any(is_season_folder);
    let chars: Vec<char> = stem.chars().collect();
    let lower: Vec<char> = chars.iter().map(char::to_ascii_lowercase).collect();
    for at in 0..chars.len() {
        if at > 0 && chars[at - 1].is_alphanumeric() {
            continue;
        }
        if let Some((season, episode, end)) = episode_at(&lower, at, bare) {
            let before: String = chars[..at].iter().collect();
            let after: String = chars[end..].iter().collect();
            return Some(Episode {
                show: tidy_name(&before, true).0,
                season,
                episode,
                title: tidy_name(&after, false).0,
            });
        }
    }
    None
}

/// Whether `digits` (nothing but digits, with a trailing X for a ten) is an
/// ISBN by its check digit.
fn isbn_valid(digits: &str) -> bool {
    let chars: Vec<char> = digits.to_ascii_lowercase().chars().collect();
    match chars.len() {
        13 => {
            if !chars.iter().all(char::is_ascii_digit)
                || !(digits.starts_with("978") || digits.starts_with("979"))
            {
                return false;
            }
            let sum: u32 = chars
                .iter()
                .enumerate()
                .map(|(i, c)| c.to_digit(10).unwrap_or(0) * if i % 2 == 0 { 1 } else { 3 })
                .sum();
            sum.is_multiple_of(10)
        }
        10 => {
            let mut sum = 0;
            for (i, c) in chars.iter().enumerate() {
                let value = match c {
                    'x' if i == 9 => 10,
                    c => match c.to_digit(10) {
                        Some(d) => d,
                        None => return false,
                    },
                };
                sum += value * (10 - i as u32);
            }
            sum % 11 == 0
        }
        _ => false,
    }
}

/// The ISBN that starts `text`, which may run on into other numbers.
fn isbn_at(text: &str) -> Option<String> {
    let cleaned: String = text
        .trim_start_matches([':', ' ', '\t', '#'])
        .chars()
        .take(40)
        .take_while(|c| c.is_ascii_digit() || matches!(c, '-' | ' ' | 'x' | 'X'))
        .filter(|c| !matches!(c, '-' | ' '))
        .collect::<String>()
        .to_ascii_lowercase();
    let head = |n: usize| cleaned.get(..n).filter(|h| isbn_valid(h));
    head(13).or_else(|| head(10)).map(str::to_string)
}

/// What follows "ISBN" with a "10" or a "13" in between taken out, when
/// there is one: "ISBN-13: 978…", "ISBN 10 014…".
fn after_isbn_label(rest: &str) -> Option<&str> {
    let rest = rest.strip_prefix(['-', ' ']).unwrap_or(rest);
    let rest = rest.strip_prefix("10").or_else(|| rest.strip_prefix("13"))?;
    (!rest.starts_with(|c: char| c.is_ascii_digit() || c == '-')).then_some(rest)
}

/// The first ISBN printed in `text` ("ISBN 978-0-14-143951-8", "ISBN-10:
/// 0141439513"), checked by its check digit, as `isbn:<digits>`.
pub fn isbn_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("isbn") {
        let after = from + found + 4;
        from = after;
        let rest = &text[after..];
        let digits = after_isbn_label(rest).and_then(isbn_at).or_else(|| isbn_at(rest));
        if let Some(digits) = digits {
            return Some(format!("isbn:{digits}"));
        }
    }
    None
}

/// The arXiv identifier at the start of `text`, without a version.
fn arxiv_id(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    // 2101.00001v2: four digits for the year and month, then four or five.
    if let Some((_, dot)) = digits_at(&chars, 0, 4, 4)
        && chars.get(dot) == Some(&'.')
        && let Some((_, end)) = digits_at(&chars, dot + 1, 4, 5)
    {
        let month: u32 = chars[2..4].iter().collect::<String>().parse().ok()?;
        if !(1..=12).contains(&month) {
            return None;
        }
        return Some(chars[..end].iter().collect());
    }
    // hep-th/9901001, math.GT/0309136.
    let archive = chars.iter().take_while(|c| c.is_ascii_lowercase() || **c == '-').count();
    if archive == 0 {
        return None;
    }
    let mut at = archive;
    if chars.get(at) == Some(&'.')
        && chars.get(at + 1).is_some_and(char::is_ascii_lowercase)
        && chars.get(at + 2).is_some_and(char::is_ascii_lowercase)
    {
        at += 3;
    }
    if chars.get(at) != Some(&'/') {
        return None;
    }
    let (_, end) = digits_at(&chars, at + 1, 7, 7)?;
    Some(chars[..end].iter().collect())
}

/// The first arXiv identifier printed in `text` ("arXiv:2101.00001v2",
/// "arXiv:hep-th/9901001"), without its version, as `arxiv:<id>`.
pub fn arxiv_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    ["arxiv:", "arxiv.org/abs/"].iter().find_map(|needle| {
        let mut from = 0;
        while let Some(found) = lower[from..].find(needle) {
            let start = from + found + needle.len();
            from = start;
            if let Some(id) = arxiv_id(lower[start..].trim_start()) {
                return Some(format!("arxiv:{id}"));
            }
        }
        None
    })
}

/// The arXiv identifier of a paper's own stamp, which arXiv prints down the
/// side of page one: `arXiv:1706.03762v5 [cs.CL] 6 Dec 2017` -- the number,
/// then (after an optional version) a bracketed category. A citation in the
/// text ("see arXiv:2101.00001") is not the paper's own number, so it is not
/// one. As `arxiv:<id>`, without its version.
fn arxiv_stamp_in(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("arxiv:") {
        let start = from + found + "arxiv:".len();
        from = start;
        let rest = lower[start..].trim_start();
        let Some(id) = arxiv_id(rest) else { continue };
        let after = &rest[id.len()..];
        // An optional version.
        let after = match after.strip_prefix('v') {
            Some(v) if v.starts_with(|c: char| c.is_ascii_digit()) => {
                v.trim_start_matches(|c: char| c.is_ascii_digit())
            }
            _ => after,
        };
        let Some(bracketed) =
            after.strip_prefix(char::is_whitespace).and_then(|a| a.trim_start().strip_prefix('['))
        else {
            continue;
        };
        if let Some((category, _)) = bracketed.split_once(']')
            && !category.is_empty()
            && category.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        {
            return Some(format!("arxiv:{id}"));
        }
    }
    None
}

/// The origins whose files the pass looks at: what somebody brought into
/// Files themselves. See [`considers`].
pub fn origin_considered(origin: FileOrigin) -> bool {
    matches!(
        origin,
        FileOrigin::Files
            | FileOrigin::Found
            | FileOrigin::Assistant
            | FileOrigin::Chat
            | FileOrigin::Mail
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::{FileStorage, MediaInfo};
    use crate::id::BlobId;
    use crate::library::default_kinds;
    use jiff::Timestamp;

    // ---- builders ------------------------------------------------------

    fn entry(path: &str) -> FileEntry {
        let name = path.rsplit('/').next().unwrap_or(path);
        let at = Timestamp::from_second(1_700_000_000).unwrap();
        FileEntry {
            id: FileId::new(),
            storage: FileStorage::Plain { path: path.to_string() },
            name: name.to_string(),
            kind: FileKind::Document,
            mime: "application/octet-stream".into(),
            size: 10,
            hash: "abc".into(),
            modified_at: at,
            added_at: at,
            updated_at: at,
            origin: FileOrigin::Files,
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
            properties: BTreeMap::new(),
            folder: None,
        }
    }

    fn found(name: &str, folder: &str, kind: FileKind, facts: Facts) -> Found {
        Found { name: name.into(), folder: folder.into(), kind, size: 0, facts }
    }

    fn doc(
        name: &str,
        folder: &str,
        format: DocFormat,
        meta: DocMeta,
        pages: u32,
        opening: &str,
    ) -> Found {
        found(
            name,
            folder,
            FileKind::Document,
            Facts::Document { format, meta, pages, opening: opening.into() },
        )
    }

    fn meta(title: &str, authors: &[&str]) -> DocMeta {
        DocMeta {
            title: title.into(),
            authors: authors.iter().map(|a| a.to_string()).collect(),
            ..DocMeta::default()
        }
    }

    fn tags(kind: ContentKind) -> MediaTags {
        MediaTags { kind, ..MediaTags::default() }
    }

    fn audio(name: &str, folder: &str, tags: MediaTags) -> Found {
        found(name, folder, FileKind::Audio, Facts::Media(tags))
    }

    fn video(name: &str, folder: &str, minutes: Option<u64>, mut t: MediaTags) -> Found {
        t.kind = ContentKind::Video;
        t.film = true;
        t.duration_ms = minutes.map(|m| m * 60_000);
        found(name, folder, FileKind::Video, Facts::Media(t))
    }

    fn placed(found: &Found) -> Placement {
        place(found).expect("a placement")
    }

    fn shelf_kind(slug: &str) -> Kind {
        default_kinds().into_iter().find(|k| k.slug == slug).expect("built-in shelf")
    }

    fn work(title: &str, creator: &str, year: Option<i16>) -> Work {
        Work { title: title.into(), creator: creator.into(), year, ..Work::default() }
    }

    fn item(title: &str, creator: &str, year: Option<i16>) -> Item {
        let mut item = Item::new(shelf_kind("book").id, title);
        item.creator = creator.into();
        item.year = year;
        item
    }

    // ---- folding -------------------------------------------------------

    #[test]
    fn keys_fold_case_spaces_and_punctuation() {
        assert_eq!(fold("  Abbey   Road! "), "abbey road");
        assert_eq!(fold("Abbey-Road"), fold("abbey road"));
        let mut a = tags(ContentKind::Music);
        a.album = "Abbey Road".into();
        a.album_artist = "The Beatles".into();
        let mut b = a.clone();
        b.album = "abbey  road".into();
        b.album_artist = "the beatles.".into();
        let one = placed(&audio("a.mp3", "x", a)).work.key;
        let two = placed(&audio("b.mp3", "y", b)).work.key;
        assert_eq!(one, "music|abbey road|the beatles");
        assert_eq!(one, two);
    }

    #[test]
    fn natural_order_pads_digit_runs() {
        assert!(natural("Track 2.mp3") < natural("Track 10.mp3"));
        assert!(natural("a1.mp3") < natural("a02.mp3"));
    }

    // ---- documents -----------------------------------------------------

    #[test]
    fn an_epub_is_a_book() {
        let mut m = meta("Great Expectations", &["Charles Dickens"]);
        m.publisher = "Penguin".into();
        m.published = "1861-01-01".into();
        m.identifiers = vec!["isbn:978-0-14-143951-8".into()];
        m.description = "<p>A boy.</p>".into();
        let p = placed(&doc("ge.epub", "", DocFormat::Epub, m, 300, ""));
        assert_eq!(p.shelf, Shelf::Book);
        assert_eq!(p.work.key, "book|great expectations|charles dickens");
        assert_eq!(p.work.title, "Great Expectations");
        assert_eq!(p.work.creator, "Charles Dickens");
        assert_eq!(p.work.year, Some(1861));
        assert_eq!(p.work.summary, "A boy.");
        assert_eq!(p.work.facts["author"], "Charles Dickens");
        assert_eq!(p.work.facts["publisher"], "Penguin");
        assert_eq!(p.work.facts["isbn"], "9780141439518");
        assert!(!p.work.facts.contains_key("pages"));
    }

    #[test]
    fn an_epub_with_no_title_is_named_by_its_file() {
        let p = placed(&doc(
            "Great_Expectations.epub",
            "",
            DocFormat::Epub,
            meta("Untitled", &[]),
            1,
            "",
        ));
        assert_eq!(p.work.title, "Great Expectations");
        assert_eq!(p.work.key, "book|great expectations|");
    }

    #[test]
    fn titles_are_tidied_and_cut() {
        let long = "x".repeat(500);
        let p = placed(&doc(
            "a.epub",
            "",
            DocFormat::Epub,
            meta(&format!("<i>{long}</i>"), &[]),
            1,
            "",
        ));
        assert_eq!(p.work.title.chars().count(), 300);
    }

    #[test]
    fn a_pdf_with_a_doi_is_an_article() {
        let mut m = meta("Deep learning", &["LeCun", "Bengio"]);
        m.identifiers = vec!["doi:10.1038/NATURE14539".into()];
        m.published = "2015".into();
        let p = placed(&doc("dl.pdf", "Books", DocFormat::Pdf, m, 400, ""));
        assert_eq!(p.shelf, Shelf::Article);
        assert_eq!(p.work.key, "article|doi:10.1038/nature14539");
        assert_eq!(p.work.facts["doi"], "10.1038/NATURE14539");
        assert_eq!(p.work.facts["author"], "LeCun, Bengio");
        assert_eq!(p.work.year, Some(2015));
    }

    #[test]
    fn a_pdf_with_an_arxiv_number_in_its_opening_is_an_article() {
        let p = placed(&doc(
            "p.pdf",
            "",
            DocFormat::Pdf,
            meta("Attention", &[]),
            15,
            "Attention Is All You Need arXiv:1706.03762v5 [cs.CL] 6 Dec 2017",
        ));
        assert_eq!(p.shelf, Shelf::Article);
        assert_eq!(p.work.key, "article|arxiv:1706.03762");
        assert!(!p.work.facts.contains_key("doi"));
    }

    #[test]
    fn a_pdf_with_an_isbn_is_a_book() {
        let p = placed(&doc(
            "x.pdf",
            "",
            DocFormat::Pdf,
            meta("Some Book", &["A. Writer"]),
            250,
            "Copyright. ISBN 978-0-14-143951-8. First printing",
        ));
        assert_eq!(p.shelf, Shelf::Book);
        assert_eq!(p.work.facts["isbn"], "9780141439518");
        assert_eq!(p.work.facts["pages"], "250");
        assert_eq!(p.work.key, "book|some book|a writer");
    }

    #[test]
    fn a_pdf_isbn_in_meta_must_be_valid() {
        let mut m = meta("Some Book", &[]);
        m.identifiers = vec!["isbn:9780141439519".into()];
        assert!(place(&doc("x.pdf", "", DocFormat::Pdf, m.clone(), 250, "")).is_none());
        m.identifiers = vec!["isbn:0141439513".into()];
        let p = placed(&doc("x.pdf", "", DocFormat::Pdf, m, 250, ""));
        assert_eq!(p.work.facts["isbn"], "0141439513");
    }

    #[test]
    fn a_long_pdf_in_a_books_folder_is_a_book() {
        for folder in ["Books", "Reading/eBooks", "calibre/Author", "Comics", "Novels", "E-Books"] {
            let p = placed(&doc("x.pdf", folder, DocFormat::Pdf, meta("T", &[]), 20, ""));
            assert_eq!(p.shelf, Shelf::Book, "{folder}");
        }
        assert!(place(&doc("x.pdf", "Books", DocFormat::Pdf, meta("T", &[]), 19, "")).is_none());
        assert!(
            place(&doc("x.pdf", "Bookshop", DocFormat::Pdf, meta("T", &[]), 400, "")).is_none()
        );
        // A folder called Library says nothing.
        assert!(
            place(&doc("x.pdf", "My Library", DocFormat::Pdf, meta("T", &[]), 400, "")).is_none()
        );
    }

    #[test]
    fn a_pdf_in_a_papers_folder_is_an_article_by_title() {
        for folder in ["Papers", "Journals", "publications", "Articles"] {
            let p = placed(&doc("x.pdf", folder, DocFormat::Pdf, meta("On Things", &[]), 3, ""));
            assert_eq!(p.shelf, Shelf::Article, "{folder}");
            assert_eq!(p.work.key, "article|on things");
        }
    }

    #[test]
    fn the_nearest_folder_decides_a_pdf() {
        let p = placed(&doc("x.pdf", "Books/Papers", DocFormat::Pdf, meta("T", &[]), 3, ""));
        assert_eq!(p.shelf, Shelf::Article);
        assert!(
            place(&doc("x.pdf", "Papers/Books", DocFormat::Pdf, meta("T", &[]), 3, "")).is_none()
        );
    }

    #[test]
    fn any_other_pdf_or_document_is_nothing() {
        assert!(
            place(&doc("x.pdf", "Taxes", DocFormat::Pdf, meta("Return", &[]), 300, "")).is_none()
        );
        assert!(
            place(&doc("x.docx", "", DocFormat::Docx, meta("T", &[]), 3, "ISBN 0141439513"))
                .is_none()
        );
        assert!(
            place(&doc("x.md", "Books", DocFormat::Markdown, meta("T", &[]), 30, "")).is_none()
        );
        assert!(place(&found("x.docx", "", FileKind::Document, Facts::Unread)).is_none());
        assert!(place(&found("x.pdf", "Books", FileKind::Document, Facts::Unread)).is_none());
    }

    #[test]
    fn books_in_formats_not_read_are_told_by_name() {
        for ext in ["mobi", "azw", "azw3", "kfx", "fb2", "djvu", "cbz", "cbr", "cb7", "lit", "MOBI"]
        {
            let p = placed(&found(
                &format!("Dune_(1965).{ext}"),
                "",
                FileKind::Document,
                Facts::Unread,
            ));
            assert_eq!(p.shelf, Shelf::Book, "{ext}");
            assert_eq!(p.work.title, "Dune");
            assert_eq!(p.work.year, Some(1965));
            assert_eq!(p.work.key, "book|dune|");
        }
        let p = placed(&found("Broken.epub", "", FileKind::Document, Facts::Unread));
        assert_eq!(p.work.title, "Broken");
    }

    // ---- audiobooks ----------------------------------------------------

    fn book_tags() -> MediaTags {
        let mut t = tags(ContentKind::Audiobook);
        t.album = "Dune".into();
        t.title = "Chapter 3".into();
        t.album_artist = "Frank Herbert".into();
        t.artists = vec!["Scott Brick".into(), "Frank Herbert".into()];
        t.track = Some(3);
        t.disc = Some(1);
        t
    }

    #[test]
    fn an_audiobook_is_titled_by_its_album() {
        let p = placed(&audio("03.mp3", "Audiobooks/Dune", book_tags()));
        assert_eq!(p.shelf, Shelf::Audiobook);
        assert_eq!(p.work.title, "Dune");
        assert_eq!(p.work.creator, "Frank Herbert");
        assert_eq!(p.work.key, "audiobook|dune|frank herbert");
        assert_eq!(p.work.facts["author"], "Frank Herbert");
        assert_eq!(p.work.facts["narrator"], "Scott Brick");
        assert_eq!(p.part.major, 1);
        assert_eq!(p.part.minor, 3);
    }

    #[test]
    fn an_audiobook_without_an_album_takes_its_title_tag_unless_a_parts() {
        let mut t = tags(ContentKind::Audiobook);
        t.title = "The Hobbit".into();
        t.artists = vec!["Tolkien".into()];
        assert_eq!(placed(&audio("a.m4b", "", t.clone())).work.title, "The Hobbit");
        for part in ["Chapter 3", "Part 2", "Track 05", "05", "Disc 1", "chapter 12: The Road"] {
            t.title = part.into();
            let p = placed(&audio("a.mp3", "Audiobooks/The Hobbit/CD 1", t.clone()));
            assert_eq!(p.work.title, "The Hobbit", "{part}");
        }
        assert_eq!(
            placed(&audio("a.mp3", "", {
                t.title = "Part Time Indian".into();
                t
            }))
            .work
            .title,
            "Part Time Indian"
        );
    }

    #[test]
    fn an_audiobook_falls_back_to_the_folder_then_the_name() {
        let t = tags(ContentKind::Audiobook);
        let p = placed(&audio("01.mp3", "Downloads/Music/Moby Dick/Disc 2", t.clone()));
        assert_eq!(p.work.title, "Moby Dick");
        assert_eq!(p.work.creator, "");
        let p = placed(&audio("Moby_Dick_Part_1.mp3", "Audiobooks", t.clone()));
        assert_eq!(p.work.title, "Moby Dick Part 1");
        let p = placed(&audio("Moby.Dick.mp3", "", t));
        assert_eq!(p.work.title, "Moby Dick");
    }

    #[test]
    fn an_audiobooks_creator_is_the_first_artist_without_an_album_artist() {
        let mut t = book_tags();
        t.album_artist.clear();
        t.artists = vec!["Frank Herbert".into(), "Scott Brick".into()];
        let p = placed(&audio("a.mp3", "", t));
        assert_eq!(p.work.creator, "Frank Herbert");
        assert_eq!(p.work.facts["narrator"], "Scott Brick");
    }

    #[test]
    fn audiobook_files_of_one_book_share_a_key_and_order_by_disc_and_track() {
        let mut a = book_tags();
        a.track = Some(2);
        a.title = "Part 2".into();
        let mut b = book_tags();
        b.track = Some(10);
        b.title = "Part 10".into();
        let (pa, pb) = (placed(&audio("2.mp3", "d", a)), placed(&audio("10.mp3", "d", b)));
        assert_eq!(pa.work.key, pb.work.key);
        assert!(pa.part < pb.part);
    }

    // ---- podcasts and music --------------------------------------------

    #[test]
    fn a_podcast_is_one_item_an_episode() {
        let mut t = tags(ContentKind::Podcast);
        t.album = "Hardcore History".into();
        t.title = "Blitz".into();
        let a = placed(&audio("a.mp3", "", t.clone()));
        assert_eq!(a.shelf, Shelf::Podcast);
        assert_eq!(a.work.key, "podcast|hardcore history|blitz");
        assert_eq!(a.work.title, "Blitz");
        assert_eq!(a.work.facts["show"], "Hardcore History");
        t.title = "Wrath of the Khans".into();
        assert_ne!(placed(&audio("b.mp3", "", t)).work.key, a.work.key);
    }

    #[test]
    fn a_podcast_without_a_title_takes_the_name() {
        let mut t = tags(ContentKind::Podcast);
        t.album = "Show".into();
        t.title = "Document".into();
        assert_eq!(placed(&audio("Ep_12.mp3", "", t)).work.title, "Ep 12");
    }

    fn song(album: &str, album_artist: &str, artist: &str, track: u32) -> MediaTags {
        let mut t = tags(ContentKind::Music);
        t.album = album.into();
        t.album_artist = album_artist.into();
        t.artists = vec![artist.into()];
        t.track = Some(track);
        t.published = "1969-09-26".into();
        t
    }

    #[test]
    fn an_album_is_keyed_by_album_and_album_artist() {
        let p = placed(&audio(
            "01.mp3",
            "Music/Beatles",
            song("Abbey Road", "The Beatles", "John Lennon", 1),
        ));
        assert_eq!(p.shelf, Shelf::Music);
        assert_eq!(p.work.title, "Abbey Road");
        assert_eq!(p.work.creator, "The Beatles");
        assert_eq!(p.work.year, Some(1969));
        assert_eq!(p.work.facts["artist"], "The Beatles");
        assert_eq!(p.work.key, "music|abbey road|the beatles");
        assert_eq!(p.part.minor, 1);
    }

    #[test]
    fn a_compilation_is_one_album_by_folder() {
        let a = placed(&audio("01.mp3", "Music/Now 99", song("Now 99", "", "Adele", 1)));
        let b = placed(&audio("02.mp3", "Music/Now 99", song("Now 99", "", "Drake", 2)));
        let c = placed(&audio("01.mp3", "Music/Other", song("Now 99", "", "Adele", 1)));
        assert_eq!(a.work.key, "music|now 99|folder:music now 99");
        assert_eq!(a.work.key, b.work.key);
        assert_ne!(a.work.key, c.work.key);
        assert_eq!(a.work.creator, "Adele");
    }

    #[test]
    fn music_without_an_album_and_other_recordings_are_nothing() {
        assert!(place(&audio("a.mp3", "", song("", "X", "Y", 1))).is_none());
        assert!(place(&audio("memo.m4a", "", tags(ContentKind::Recording))).is_none());
        assert!(place(&audio("pic.jpg", "", tags(ContentKind::Picture))).is_none());
        assert!(place(&found("a.mp3", "", FileKind::Audio, Facts::Unread)).is_none());
    }

    // ---- films ---------------------------------------------------------

    #[test]
    fn a_long_film_is_a_film() {
        let mut t = tags(ContentKind::Video);
        t.title = "The Matrix".into();
        t.published = "1999-03-31".into();
        t.genre = "Sci-Fi".into();
        t.description = "A hacker.".into();
        let p = placed(&video("matrix.mkv", "Downloads", Some(136), t));
        assert_eq!(p.shelf, Shelf::Film);
        assert_eq!(p.work.key, "film|the matrix|1999");
        assert_eq!(p.work.year, Some(1999));
        assert_eq!(p.work.facts["runtime"], "136");
        assert_eq!(p.work.facts["genre"], "Sci-Fi");
        assert_eq!(p.work.summary, "A hacker.");
    }

    #[test]
    fn a_film_without_tags_is_named_by_its_file() {
        let p = placed(&video(
            "The.Matrix.1999.1080p.BluRay.x264-GRP.mkv",
            "",
            Some(100),
            MediaTags::default(),
        ));
        assert_eq!(p.work.title, "The Matrix");
        assert_eq!(p.work.year, Some(1999));
        assert_eq!(p.work.key, "film|the matrix|1999");
        let t = MediaTags { title: "Untitled".into(), ..MediaTags::default() };
        let p = placed(&video("Heat (1995).mp4", "", Some(100), t));
        assert_eq!(p.work.title, "Heat");
        assert_eq!(p.work.year, Some(1995));
    }

    #[test]
    fn a_films_length_decides() {
        let titled = || MediaTags { title: "Heat".into(), ..MediaTags::default() };
        assert!(place(&video("x.mp4", "", Some(39), titled())).is_none());
        assert!(place(&video("x.mp4", "", Some(40), titled())).is_some());
        let mut f = video("x.mp4", "", None, titled());
        f.size = 299_000_000;
        assert!(place(&f).is_none());
        f.size = 300_000_000;
        assert!(place(&f).is_some());
        // A films folder says it is whatever the length.
        assert!(place(&video("x.mp4", "Movies", Some(5), MediaTags::default())).is_some());
        assert!(place(&video("x.mp4", "Films/Short", None, MediaTags::default())).is_some());
    }

    #[test]
    fn camera_folders_and_extras_are_not_films() {
        for folder in [
            "DCIM/100APPLE",
            "Camera Roll",
            "Screen Recordings",
            "Screenshots",
            "WhatsApp/Media",
            "Telegram",
            "Recordings",
        ] {
            assert!(
                place(&video("x.mp4", folder, Some(120), MediaTags::default())).is_none(),
                "{folder}"
            );
            assert!(
                place(&video(
                    "x.mp4",
                    &format!("Movies/{folder}"),
                    Some(120),
                    MediaTags::default()
                ))
                .is_none()
            );
        }
        for name in [
            "Movie-sample.mkv",
            "Movie Trailer.mp4",
            "Movie.Featurettes.mkv",
            "bonus.mkv",
            "Extras.mkv",
        ] {
            assert!(
                place(&video(name, "Movies", Some(120), MediaTags::default())).is_none(),
                "{name}"
            );
        }
        for folder in
            ["Movies/Sample", "Movies/Extras", "Movie/Bonus", "Movie/Trailers", "Featurettes"]
        {
            assert!(
                place(&video("a.mkv", folder, Some(120), MediaTags::default())).is_none(),
                "{folder}"
            );
        }
        // Whole words only.
        assert!(place(&video("Sampler.mkv", "Movies", Some(120), MediaTags::default())).is_some());
    }

    // ---- series --------------------------------------------------------

    #[test]
    fn an_episode_by_its_name_is_a_series() {
        let p = placed(&video(
            "Breaking.Bad.S01E02.Cats.in.the.Bag.720p.HDTV.x264-GRP.mkv",
            "TV",
            Some(47),
            MediaTags::default(),
        ));
        assert_eq!(p.shelf, Shelf::Series);
        assert_eq!(p.work.title, "Breaking Bad");
        assert_eq!(p.work.key, "series|breaking bad");
        assert_eq!((p.part.major, p.part.minor), (1, 2));
    }

    #[test]
    fn an_episode_by_its_tags_is_a_series() {
        let t = MediaTags {
            show: "Severance".into(),
            season: Some(2),
            episode: Some(5),
            network: "Apple TV+".into(),
            ..MediaTags::default()
        };
        let p = placed(&video("x.mp4", "", Some(50), t));
        assert_eq!(p.work.key, "series|severance");
        assert_eq!(p.work.facts["network"], "Apple TV+");
        assert_eq!((p.part.major, p.part.minor), (2, 5));
        let t = MediaTags { season: Some(1), episode: Some(1), ..MediaTags::default() };
        assert!(place(&video("x.mp4", "", Some(50), t.clone())).is_none());
        let p = placed(&video("x.mp4", "Shows/Lost", Some(50), t));
        assert_eq!(p.work.title, "Lost");
    }

    #[test]
    fn a_shows_folder_skips_season_folders() {
        let p =
            placed(&video("Episode 5.mkv", "TV/The Wire/Season 2", Some(55), MediaTags::default()));
        assert_eq!(p.work.title, "The Wire");
        assert_eq!((p.part.major, p.part.minor), (2, 5));
        let p = placed(&video("1x03 - Pilot.mkv", "The Wire/Specials", None, MediaTags::default()));
        assert_eq!(p.work.title, "The Wire");
        // Nothing to say whose it is.
        assert!(place(&video("S01E01.mkv", "", Some(40), MediaTags::default())).is_none());
        assert!(place(&video("S01E01.mkv", "Season 1", Some(40), MediaTags::default())).is_none());
    }

    #[test]
    fn a_short_episode_is_still_an_episode() {
        let p = placed(&video("Show.S01E01.mkv", "", Some(22), MediaTags::default()));
        assert_eq!(p.shelf, Shelf::Series);
    }

    #[test]
    fn the_tagged_show_beats_the_name_and_the_folder() {
        let t = MediaTags { show: "Real Show".into(), episode: Some(1), ..MediaTags::default() };
        let p = placed(&video("Other.Name.S01E01.mkv", "Folder", Some(30), t));
        assert_eq!(p.work.title, "Real Show");
    }

    // ---- names ---------------------------------------------------------

    #[test]
    fn release_names_become_titles() {
        let cases = [
            ("The.Matrix.1999.1080p.BluRay.x264", "The Matrix", Some(1999)),
            ("Great_Expectations", "Great Expectations", None),
            ("Blade Runner (1982)", "Blade Runner", Some(1982)),
            ("Blade Runner [1982] [1080p]", "Blade Runner", Some(1982)),
            (
                "Blade.Runner.2049.2017.2160p.WEB-DL.DDP5.1.HEVC-GRP",
                "Blade Runner 2049",
                Some(2017),
            ),
            ("Dune.Part.Two.2024.720p.WEBRip.x265", "Dune Part Two", Some(2024)),
            ("2001 A Space Odyssey (1968)", "2001 A Space Odyssey", Some(1968)),
            ("1917.2019.1080p", "1917", Some(2019)),
            ("Movie 720p BluRay", "Movie", None),
            ("Movie.REPACK.2012", "Movie REPACK", Some(2012)),
            ("Movie.REPACK.1080p", "Movie", None),
            ("Charlotte's Web", "Charlotte's Web", None),
            ("Web.of.Lies.x264", "Web of Lies", None),
            ("Movie.Name.WEB.x264-GRP", "Movie Name", None),
            ("Dr. Strangelove", "Dr. Strangelove", None),
            ("Movie - 1999", "Movie - 1999", None),
            ("Movie.2019.HDRip.XviD.AC3-GRP", "Movie", Some(2019)),
            ("[Group] Show Name", "Show Name", None),
            ("Movie [YTS.MX]", "Movie", None),
            ("Movie.1080p", "Movie", None),
            ("Movie.4K.HDR", "Movie", None),
            ("Movie (Director's Cut) (2001)", "Movie (Director's Cut)", Some(2001)),
            ("The_Movie_2010_DVDRip", "The Movie", Some(2010)),
            ("Plain Title", "Plain Title", None),
        ];
        for (stem, title, year) in cases {
            assert_eq!(title_from_name(stem), (title.to_string(), year), "{stem}");
        }
    }

    #[test]
    fn a_title_is_never_empty() {
        assert_eq!(title_from_name("1080p").0, "1080p");
        assert_eq!(title_from_name("(1999)").0, "(1999)");
        assert_eq!(title_from_name("2019").0, "2019");
    }

    #[test]
    fn episodes_are_read_from_names() {
        let e = episode_from_name("Breaking.Bad.S01E02.Cats.in.the.Bag.720p.HDTV.x264").unwrap();
        assert_eq!(
            e,
            Episode {
                show: "Breaking Bad".into(),
                season: 1,
                episode: 2,
                title: "Cats in the Bag".into()
            }
        );
        let e = episode_from_name("Show - 1x02 - The Title").unwrap();
        assert_eq!(
            (e.show.as_str(), e.season, e.episode, e.title.as_str()),
            ("Show", 1, 2, "The Title")
        );
        let e = episode_from_name("show s1e2").unwrap();
        assert_eq!((e.show.as_str(), e.season, e.episode), ("show", 1, 2));
        let e = episode_from_name("Show S01E02E03").unwrap();
        assert_eq!((e.season, e.episode, e.title.as_str()), (1, 2, ""));
        let e = episode_from_name("Show.S01E02-E03.Two.Parter").unwrap();
        assert_eq!((e.season, e.episode, e.title.as_str()), (1, 2, "Two Parter"));
        let e = episode_from_name("The Show Season 3 Episode 12 - Finale").unwrap();
        assert_eq!(
            (e.show.as_str(), e.season, e.episode, e.title.as_str()),
            ("The Show", 3, 12, "Finale")
        );
        let e = episode_from_name("S02E10").unwrap();
        assert_eq!((e.show.as_str(), e.season, e.episode), ("", 2, 10));
        // A bare "Episode 5" needs a season said: see `episode_in`.
        assert_eq!(episode_from_name("Episode 5"), None);
        let e = episode_in("Episode 5", "Show/Season 2").unwrap();
        assert_eq!((e.show.as_str(), e.season, e.episode), ("", 0, 5));
        let e = episode_from_name("Doctor Who (2005) S01E01 720p").unwrap();
        assert_eq!((e.show.as_str(), e.title.as_str()), ("Doctor Who", ""));
    }

    #[test]
    fn what_is_not_an_episode_is_not_read_as_one() {
        for stem in [
            "The Matrix 1999",
            "Movie 1920x1080",
            "Movie.x264",
            "Passes1x",
            "Disc 1",
            "Assassin",
            "Rep 5",
            "Some S1E",
            "S1x02a",
            "Season 2 Finale",
        ] {
            assert_eq!(episode_from_name(stem), None, "{stem}");
        }
    }

    #[test]
    fn a_files_part_comes_from_its_name() {
        let part = |n: &str| {
            let p = part_from_name(n);
            (p.major, p.minor)
        };
        assert_eq!(part("Show.S02E05.mkv"), (2, 5));
        assert_eq!(part("1x03.mkv"), (1, 3));
        assert_eq!(part("03 - Song.mp3"), (0, 3));
        assert_eq!(part("Part 2.mp3"), (0, 2));
        assert_eq!(part("chapter_11.mp3"), (0, 11));
        assert_eq!(part("Track05.mp3"), (0, 5));
        assert_eq!(part("Prologue.mp3"), (0, 0));
        assert!(part_from_name("Track 2.mp3") < part_from_name("Track 10.mp3"));
        assert!(part_from_name("b.mp3") > part_from_name("a.mp3"));
    }

    // ---- identifiers ---------------------------------------------------

    #[test]
    fn isbns_are_found_and_checked() {
        let cases = [
            ("ISBN 978-0-14-143951-8", Some("isbn:9780141439518")),
            ("isbn: 9780141439518", Some("isbn:9780141439518")),
            ("ISBN-13: 978-0-14-143951-8", Some("isbn:9780141439518")),
            ("ISBN-10: 0141439513", Some("isbn:0141439513")),
            ("ISBN 10 0141439513", Some("isbn:0141439513")),
            ("ISBN 0-306-40615-2", Some("isbn:0306406152")),
            ("ISBN 0 8044 2957 X", Some("isbn:080442957x")),
            ("ISBN 080442957x.", Some("isbn:080442957x")),
            ("ISBN 0141439513 2003 printing", Some("isbn:0141439513")),
            ("ISBN 978 0 14 143951 8 Penguin", Some("isbn:9780141439518")),
            ("ISBN 9780141439519", None),
            ("ISBN 0141439514", None),
            ("ISBN 0804429578", None),
            ("ISBN 1234567890123", None),
            ("ISBN 123", None),
            ("no number here", None),
            ("9780141439518 without a label", None),
        ];
        for (text, want) in cases {
            assert_eq!(isbn_in(text).as_deref(), want, "{text}");
        }
        assert_eq!(
            isbn_in("ISBN 9780141439519 (bad) then ISBN 0141439513").as_deref(),
            Some("isbn:0141439513")
        );
    }

    #[test]
    fn arxiv_numbers_are_found_without_versions() {
        let cases = [
            ("arXiv:2101.00001v2", Some("arxiv:2101.00001")),
            ("see arXiv: 1706.03762 [cs.CL]", Some("arxiv:1706.03762")),
            ("ARXIV:0704.0001", Some("arxiv:0704.0001")),
            ("arXiv:hep-th/9901001", Some("arxiv:hep-th/9901001")),
            ("arXiv:hep-th/9901001v3", Some("arxiv:hep-th/9901001")),
            ("arXiv:math.GT/0309136", Some("arxiv:math.gt/0309136")),
            ("https://arxiv.org/abs/2101.00001v1", Some("arxiv:2101.00001")),
            ("arXiv:2113.00001", None),
            ("arXiv:210.00001", None),
            ("arXiv:2101.000", None),
            ("arXiv:2101.000012", None),
            ("arXiv:hep-th/99010", None),
            ("arXiv", None),
            ("2101.00001", None),
        ];
        for (text, want) in cases {
            assert_eq!(arxiv_in(text).as_deref(), want, "{text}");
        }
    }

    // ---- shelves, works and items ---------------------------------------

    #[test]
    fn a_shelf_is_found_by_slug_then_by_plural() {
        let kinds = default_kinds();
        assert_eq!(shelf_for(&kinds, Shelf::Film).unwrap().slug, "film");
        assert_eq!(shelf_for(&kinds, Shelf::Series).unwrap().slug, "series");
        for shelf in [
            Shelf::Book,
            Shelf::Article,
            Shelf::Audiobook,
            Shelf::Film,
            Shelf::Series,
            Shelf::Music,
            Shelf::Podcast,
        ] {
            assert!(shelf_for(&kinds, shelf).is_some(), "{shelf:?}");
        }
        let mut named = Kind::new("mine", "Movies", "Movie");
        named.visible = true;
        let only = vec![shelf_kind("book"), named];
        assert_eq!(shelf_for(&only, Shelf::Film).unwrap().slug, "mine");
        let mut by_slug = Kind::new("tv shows", "Shows", "Show");
        by_slug.visible = true;
        assert_eq!(shelf_for(&[by_slug], Shelf::Series).unwrap().name, "Shows");
        // No other shelf stands in.
        assert!(shelf_for(&[shelf_kind("book")], Shelf::Film).is_none());
        assert!(shelf_for(&[], Shelf::Book).is_none());
    }

    #[test]
    fn a_slug_beats_a_plural_name() {
        let mut other = Kind::new("mine", "Movies", "Movie");
        other.visible = true;
        let kinds = vec![other, shelf_kind("film")];
        assert_eq!(shelf_for(&kinds, Shelf::Film).unwrap().slug, "film");
    }

    #[test]
    fn a_work_is_the_item_with_its_title() {
        assert!(is_work(&item("Dune", "", None), &work("dune", "Frank Herbert", Some(1965))));
        assert!(is_work(&item("The  Matrix!", "", Some(1999)), &work("The Matrix", "", None)));
        assert!(!is_work(&item("Dune", "", None), &work("Dune Messiah", "", None)));
        assert!(!is_work(&item("", "", None), &work("", "", None)));
        assert!(!is_work(&item("Dune", "", None), &work("", "", None)));
    }

    #[test]
    fn creators_are_compared_as_sets_of_words() {
        assert!(is_work(
            &item("Great Expectations", "Dickens, Charles", None),
            &work("Great Expectations", "Charles Dickens", None)
        ));
        assert!(!is_work(
            &item("Greatest Hits", "Queen", None),
            &work("Greatest Hits", "ABBA", None)
        ));
        // A title that names no work is not enough without somebody to go by.
        assert!(!is_work(&item("Greatest Hits", "", None), &work("Greatest Hits", "ABBA", None)));
        assert!(!is_work(&item("Greatest Hits", "Queen", None), &work("Greatest Hits", "", None)));
        assert!(is_work(&item("Dune", "", None), &work("Dune", "Frank Herbert", None)));
    }

    #[test]
    fn years_may_differ_by_one() {
        assert!(is_work(&item("Heat", "", Some(1995)), &work("Heat", "", Some(1996))));
        assert!(is_work(&item("Heat", "", Some(1995)), &work("Heat", "", Some(1994))));
        assert!(!is_work(&item("Heat", "", Some(1995)), &work("Heat", "", Some(1997))));
        assert!(is_work(&item("Heat", "", None), &work("Heat", "", Some(1997))));
        assert!(is_work(&item("Heat", "", Some(1995)), &work("Heat", "", None)));
    }

    #[test]
    fn a_new_item_is_a_wishlist_item_from_a_file() {
        let kind = shelf_kind("book");
        let file = FileId::new();
        let mut w = work("Dune", "Frank Herbert", Some(1965));
        w.summary = "x".repeat(2000);
        w.facts.insert("author".into(), "Frank Herbert".into());
        w.facts.insert("isbn".into(), "9780441013593".into());
        w.facts.insert("pages".into(), "412".into());
        w.facts.insert("narrator".into(), "Not on books".into());
        w.facts.insert("runtime".into(), "90".into());
        w.facts.insert("publisher".into(), "  ".into());
        let item = new_item(&kind, &w, file);
        assert_eq!(item.kind_id, kind.id);
        assert_eq!(item.title, "Dune");
        assert_eq!(item.creator, "Frank Herbert");
        assert_eq!(item.year, Some(1965));
        assert_eq!(item.status, crate::library::ItemStatus::Wishlist);
        assert_eq!(item.source, crate::library::FILE_SOURCE);
        assert_eq!(item.files, vec![file]);
        assert!(item.summary.chars().count() <= 481);
        assert_eq!(item.facts.len(), 3);
        assert_eq!(item.facts["isbn"], "9780441013593");
        assert!(!item.facts.contains_key("narrator"));
        assert!(!item.facts.contains_key("runtime"));
        assert!(!item.facts.contains_key("publisher"));
    }

    #[test]
    fn facts_are_kept_by_the_shelfs_own_fields() {
        let mut w = work("Show", "", None);
        for key in
            ["network", "runtime", "genre", "show", "artist", "author", "narrator", "doi", "tracks"]
        {
            w.facts.insert(key.into(), "v".into());
        }
        let keys = |slug: &str| -> Vec<String> {
            new_item(&shelf_kind(slug), &w, FileId::new()).facts.into_keys().collect()
        };
        assert_eq!(keys("series"), ["network"]);
        assert_eq!(keys("film"), ["genre", "runtime"]);
        assert_eq!(keys("podcast"), ["show"]);
        assert_eq!(keys("music"), ["artist", "tracks"]);
        assert_eq!(keys("audiobook"), ["author", "narrator"]);
        assert_eq!(keys("article"), ["author", "doi"]);
    }

    #[test]
    fn filling_in_never_overwrites() {
        let kind = shelf_kind("book");
        let mut w = work("Dune", "Frank Herbert", Some(1965));
        w.summary = "A desert.".into();
        w.facts.insert("isbn".into(), "9780441013593".into());
        w.facts.insert("author".into(), "Frank Herbert".into());
        w.facts.insert("runtime".into(), "1".into());

        let mut blank = item("Dune", "", None);
        assert!(fill_in(&mut blank, &kind, &w));
        assert_eq!(blank.creator, "Frank Herbert");
        assert_eq!(blank.year, Some(1965));
        assert_eq!(blank.summary, "A desert.");
        assert_eq!(blank.facts["isbn"], "9780441013593");
        assert!(!blank.facts.contains_key("runtime"));
        assert_eq!(blank.title, "Dune");
        assert!(!fill_in(&mut blank, &kind, &w));

        let mut mine = item("Dune", "Herbert", Some(1966));
        mine.summary = "Mine.".into();
        mine.facts.insert("isbn".into(), "own".into());
        mine.facts.insert("author".into(), "Me".into());
        let before = mine.clone();
        assert!(!fill_in(&mut mine, &kind, &w));
        assert_eq!(mine, before);

        // A blank fact is filled.
        mine.facts.insert("author".into(), " ".into());
        assert!(fill_in(&mut mine, &kind, &w));
        assert_eq!(mine.facts["author"], "Frank Herbert");
    }

    #[test]
    fn files_are_ordered_by_part_and_stay_put_when_equal() {
        let ids: Vec<FileId> = (0..5).map(|_| FileId::new()).collect();
        let part = |id: FileId| {
            let n = ids.iter().position(|i| *i == id).unwrap();
            match n {
                0 => Part { major: 1, minor: 3, name: String::new() },
                1 => Part { major: 1, minor: 1, name: String::new() },
                2 => Part { major: 0, minor: 9, name: String::new() },
                _ => Part { major: 2, minor: 0, name: String::new() },
            }
        };
        let mut files = ids.clone();
        order_files(&mut files, part);
        assert_eq!(files, vec![ids[2], ids[1], ids[0], ids[3], ids[4]]);
    }

    // ---- the pass ------------------------------------------------------

    fn settings() -> FilesSettings {
        FilesSettings::default()
    }

    fn book_file(path: &str) -> FileEntry {
        entry(path)
    }

    #[test]
    fn the_pass_looks_at_books_recordings_and_films() {
        let s = settings();
        assert!(considers(&s, &book_file("Books/a.pdf")));
        assert!(considers(&s, &book_file("a.epub")));
        assert!(considers(&s, &book_file("a.MOBI")));
        assert!(considers(&s, &book_file("a.cbz")));
        let mut f = entry("a.mp3");
        f.kind = FileKind::Audio;
        assert!(considers(&s, &f));
        f.kind = FileKind::Video;
        assert!(considers(&s, &f));
        // By its type when the name says nothing.
        let mut f = entry("download");
        f.mime = "application/pdf".into();
        assert!(considers(&s, &f));
    }

    #[test]
    fn the_pass_skips_what_is_no_thing_for_a_shelf() {
        let s = settings();
        assert!(!considers(&s, &book_file("a.docx")));
        assert!(!considers(&s, &book_file("a.txt")));
        let mut f = entry("a.jpg");
        f.kind = FileKind::Image;
        assert!(!considers(&s, &f));
        assert!(!considers(&s, &entry("a.bin")));
    }

    #[test]
    fn the_pass_goes_by_the_switch_origin_and_state() {
        let mut s = settings();
        assert!(considers(&s, &entry("a.pdf")));
        s.catalogue_files = false;
        assert!(!considers(&s, &entry("a.pdf")));
        s.catalogue_files = true;

        for origin in [
            FileOrigin::Files,
            FileOrigin::Found,
            FileOrigin::Assistant,
            FileOrigin::Chat,
            FileOrigin::Mail,
        ] {
            let mut f = entry("a.pdf");
            f.origin = origin;
            assert!(considers(&s, &f), "{origin:?}");
            assert!(origin_considered(origin));
        }
        for origin in [
            FileOrigin::Journal,
            FileOrigin::Notes,
            FileOrigin::Jobs,
            FileOrigin::Health,
            FileOrigin::Feed,
        ] {
            let mut f = entry("a.pdf");
            f.origin = origin;
            assert!(!considers(&s, &f), "{origin:?}");
        }

        let mut f = entry("a.pdf");
        f.status = FileStatus::Missing { since: f.added_at };
        assert!(!considers(&s, &f));
        let mut f = entry("a.pdf");
        f.hidden = true;
        assert!(!considers(&s, &f));
        let mut f = entry("a.pdf");
        f.stack = Some(FileId::new());
        assert!(!considers(&s, &f));
        let mut f = entry("a.pdf");
        f.storage = FileStorage::Sealed { blob: BlobId::of(b"x") };
        assert!(!considers(&s, &f));
    }

    #[test]
    fn the_pass_goes_by_the_folders() {
        let mut s = settings();
        s.index_folders = vec!["Books".into(), "/Media/".into()];
        s.skip_folders = vec!["Books/Private".into()];
        assert!(considers(&s, &entry("Books/a.pdf")));
        assert!(considers(&s, &entry("Books/Deep/a.pdf")));
        assert!(considers(&s, &entry("Media/a.pdf")));
        assert!(!considers(&s, &entry("Bookshelf/a.pdf")));
        assert!(!considers(&s, &entry("a.pdf")));
        assert!(!considers(&s, &entry("Books/Private/a.pdf")));
        assert!(!considers(&s, &entry("Books/Private/Deeper/a.pdf")));
        s.index_folders.clear();
        assert!(considers(&s, &entry("Anywhere/a.pdf")));
        assert!(!considers(&s, &entry("Books/Private/a.pdf")));
    }

    #[test]
    fn a_file_is_looked_at_once_unless_it_was_nothing_and_changed() {
        let mut f = entry("a.pdf");
        assert!(needs_look(&f));

        f.properties.insert(CATALOGUED_PROPERTY.into(), seen_mark(true, &f));
        assert_eq!(
            f.properties[CATALOGUED_PROPERTY],
            PropValue::Text(format!("{CATALOGUE_VERSION}:placed"))
        );
        assert!(!needs_look(&f));
        // Never again, whatever changes.
        f.hash = "changed".into();
        assert!(!needs_look(&f));
        f.properties.insert(CATALOGUED_PROPERTY.into(), PropValue::Text("0:placed".into()));
        assert!(!needs_look(&f));

        let mut f = entry("a.pdf");
        f.properties.insert(CATALOGUED_PROPERTY.into(), seen_mark(false, &f));
        assert_eq!(
            f.properties[CATALOGUED_PROPERTY],
            PropValue::Text(format!("{CATALOGUE_VERSION}:none:abc"))
        );
        assert!(!needs_look(&f));
        f.hash = "def".into();
        assert!(needs_look(&f));
    }

    #[test]
    fn a_file_without_a_hash_is_known_by_size_and_time() {
        let mut f = entry("a.pdf");
        f.hash.clear();
        let mark = seen_mark(false, &f);
        f.properties.insert(CATALOGUED_PROPERTY.into(), mark.clone());
        let PropValue::Text(text) = &mark else { panic!("text") };
        assert!(text.starts_with(&format!("{CATALOGUE_VERSION}:none:10-")));
        assert!(!needs_look(&f));
        f.size = 11;
        assert!(needs_look(&f));
        f.size = 10;
        f.modified_at = Timestamp::from_second(1_700_000_001).unwrap();
        assert!(needs_look(&f));
    }

    #[test]
    fn a_nothing_is_looked_at_again_under_a_newer_version() {
        let mut f = entry("a.pdf");
        f.properties.insert(CATALOGUED_PROPERTY.into(), PropValue::Text("0:none:abc".into()));
        assert!(needs_look(&f));
        f.properties.insert(
            CATALOGUED_PROPERTY.into(),
            PropValue::Text(format!("{CATALOGUE_VERSION}:none:abc")),
        );
        assert!(!needs_look(&f));
        f.properties.insert(
            CATALOGUED_PROPERTY.into(),
            PropValue::Text(format!("{}:none:abc", CATALOGUE_VERSION + 1)),
        );
        assert!(!needs_look(&f));
    }

    #[test]
    fn an_unreadable_mark_means_a_look() {
        let mut f = entry("a.pdf");
        for mark in ["", "placed", "x:placed", "1:", "1:maybe", "1:none"] {
            f.properties.insert(CATALOGUED_PROPERTY.into(), PropValue::Text(mark.into()));
            assert!(needs_look(&f), "{mark}");
        }
        f.properties.insert(CATALOGUED_PROPERTY.into(), PropValue::Bool(true));
        assert!(needs_look(&f));
    }

    // ---- the rules after review ----------------------------------------

    fn long_video(name: &str, folder: &str, t: MediaTags) -> Found {
        video(name, folder, Some(120), t)
    }

    #[test]
    fn folding_ignores_accents_and_forms() {
        assert_eq!(fold("Amélie"), "amelie");
        assert_eq!(fold("Ame\u{301}lie"), "amelie");
        assert_eq!(fold("Amélie"), fold("Ame\u{301}lie"));
        assert_eq!(fold("ﬁlm Noël"), "film noel");
        assert_eq!(fold("Dvořák: Symphony No. 9"), "dvorak symphony no 9");
        let mut a = tags(ContentKind::Music);
        a.album = "Amélie".into();
        a.album_artist = "Yann Tiersen".into();
        let mut b = a.clone();
        b.album = "Ame\u{301}lie".into();
        assert_eq!(
            placed(&audio("a.mp3", "", a)).work.key,
            placed(&audio("b.mp3", "", b)).work.key
        );
        assert!(is_work(&item("Amélie", "", None), &work("Ame\u{301}lie", "", None)));
    }

    #[test]
    fn a_long_video_needs_a_sign_that_it_is_a_film() {
        // Nothing but its length: a recording of something.
        assert!(place(&long_video("clip.mp4", "Downloads", MediaTags::default())).is_none());
        let placeholder = MediaTags { title: "Untitled".into(), ..MediaTags::default() };
        assert!(place(&long_video("clip.mp4", "", placeholder)).is_none());
        let camera = MediaTags { title: "IMG_2041".into(), ..MediaTags::default() };
        assert!(place(&long_video("clip.mp4", "", camera)).is_none());
        // A title of its own, a year in the name, a films folder.
        let own = MediaTags { title: "Heat".into(), ..MediaTags::default() };
        assert!(place(&long_video("clip.mp4", "", own)).is_some());
        assert!(place(&long_video("Heat (1995).mp4", "", MediaTags::default())).is_some());
        assert!(place(&long_video("Heat.1995.mp4", "", MediaTags::default())).is_some());
        assert!(place(&long_video("clip.mp4", "Movies", MediaTags::default())).is_some());
        // By size, the same.
        let mut f = video("clip.mp4", "", None, MediaTags::default());
        f.size = 900_000_000;
        assert!(place(&f).is_none());
        f.name = "Heat (1995).mp4".into();
        assert!(place(&f).is_some());
    }

    #[test]
    fn a_films_folder_is_a_whole_segment() {
        for folder in ["Movies", "films", "Media/Movie", "Film/Noir"] {
            assert!(
                place(&long_video("clip.mp4", folder, MediaTags::default())).is_some(),
                "{folder}"
            );
        }
        for folder in ["Film Studies", "Movies I Recorded", "Home Movies"] {
            assert!(
                place(&long_video("clip.mp4", folder, MediaTags::default())).is_none(),
                "{folder}"
            );
        }
        // Whatever the length, in one.
        assert!(place(&video("clip.mp4", "Movies", Some(3), MediaTags::default())).is_some());
        assert!(place(&video("clip.mp4", "Film Studies", Some(3), MediaTags::default())).is_none());
    }

    #[test]
    fn what_a_camera_or_a_screen_recorder_made_is_not_a_film_or_an_episode() {
        let own = || MediaTags { title: "Something".into(), ..MediaTags::default() };
        for name in [
            "Screen Recording 2024-01-05.mp4",
            "Screenshot 2024.mp4",
            "screencast from 2024.webm",
            "IMG_1234.MOV",
            "VID_20240105.mp4",
            "PXL_20240105.mp4",
            "MOV0012.mp4",
            "MVI_0012.mp4",
            "DSC00123.mp4",
            "GOPR0123.mp4",
            "GH010123.mp4",
            "DJI_0001.mp4",
            "WhatsApp Video 2024-01-05.mp4",
            "zoom_0.mp4",
            "Meeting 2024-01-05.mp4",
            "Recording 3.mp4",
            "OBS 2024.mkv",
            "IMG_1234 S01E02.mp4",
        ] {
            assert!(place(&long_video(name, "Movies", own())).is_none(), "{name}");
        }
        // Whole prefixes: a film called "Zoom" or "Meeting Evil" is not one.
        assert!(place(&long_video("Zoom - The Film (2015).mkv", "Movies", own())).is_some());
        assert!(place(&long_video("Meeting Evil (2012).mkv", "Movies", own())).is_some());
        assert!(place(&long_video("Movie Night (2012).mkv", "", own())).is_some());
        assert!(place(&long_video("Imagine (2012).mkv", "", own())).is_some());
        for folder in [
            "Zoom",
            "Work/Meetings",
            "Lectures/Week 1",
            "Screencasts",
            "Dashcam",
            "OBS",
            "Teams",
            "Movies/Zoom",
        ] {
            assert!(place(&long_video("a.mp4", folder, own())).is_none(), "{folder}");
            assert!(place(&long_video("Show.S01E01.mp4", folder, own())).is_none(), "{folder}");
        }
    }

    #[test]
    fn samples_and_extras_are_not_episodes_either() {
        for name in ["Show.S01E01.sample.mkv", "Show.S01E01.Trailer.mkv"] {
            assert!(place(&long_video(name, "TV", MediaTags::default())).is_none(), "{name}");
        }
        for folder in ["Show/Season 1/Extras", "Show/Featurettes", "Show/Sample"] {
            assert!(place(&long_video("S01E01.mkv", folder, MediaTags::default())).is_none());
        }
    }

    #[test]
    fn a_title_tag_that_is_a_release_name_is_tidied() {
        let t = MediaTags { title: "The.Matrix.1999.1080p.BluRay".into(), ..MediaTags::default() };
        let p = placed(&long_video("a.mkv", "", t));
        assert_eq!((p.work.title.as_str(), p.work.year), ("The Matrix", Some(1999)));
        assert_eq!(p.work.key, "film|the matrix|1999");
        let t = MediaTags { title: "Some_Film_720p".into(), ..MediaTags::default() };
        assert_eq!(placed(&long_video("a.mkv", "", t)).work.title, "Some Film");
        // An ordinary title stays as it is.
        let t = MediaTags { title: "Dr. Strangelove".into(), ..MediaTags::default() };
        assert_eq!(placed(&long_video("a.mkv", "", t)).work.title, "Dr. Strangelove");
        let t = MediaTags { title: "A Proper Education".into(), ..MediaTags::default() };
        assert_eq!(placed(&long_video("a.mkv", "", t)).work.title, "A Proper Education");
    }

    #[test]
    fn a_bare_episode_number_needs_a_season() {
        for name in ["Star Wars Episode 1 - The Phantom Menace", "My Trip Ep 3"] {
            assert_eq!(episode_in(name, "Movies"), None, "{name}");
            assert!(
                place(&long_video(&format!("{name}.mkv"), "Movies", MediaTags::default()))
                    .is_none()
                    || place(&long_video(&format!("{name}.mkv"), "Movies", MediaTags::default()))
                        .is_some_and(|p| p.shelf == Shelf::Film)
            );
        }
        // Still an episode wherever it is written so.
        assert!(episode_in("Show S01E02", "").is_some());
        assert!(episode_in("Show 1x02", "Movies").is_some());
        assert!(episode_in("Show Season 2 Episode 3", "").is_some());
        // With a season folder above, or a season in the name.
        let e = episode_in("Episode 5", "Show/Season 2").unwrap();
        assert_eq!(e.episode, 5);
        assert!(episode_in("Show Season 3 - Ep 4", "").is_some());
        let p = placed(&long_video("Ep 3.mkv", "Show/Season 1", MediaTags::default()));
        assert_eq!((p.shelf, p.part.major, p.part.minor), (Shelf::Series, 1, 3));
        let p = placed(&long_video("Star Wars Episode 1.mkv", "Movies", MediaTags::default()));
        assert_eq!(p.shelf, Shelf::Film);
    }

    #[test]
    fn season_folders_are_read_as_they_are_written() {
        for (folder, season) in [
            ("Season 1", Some(1)),
            ("Season 01", Some(1)),
            ("season 12", Some(12)),
            ("Season 1 (1080p)", Some(1)),
            ("Season.2.720p.WEB", Some(2)),
            ("S01", Some(1)),
            ("S1", Some(1)),
            ("s03", Some(3)),
            ("Series 2", Some(2)),
            ("Seasons", None),
            ("Season", None),
            ("Season Two", None),
            ("Shows", None),
            ("S", None),
            ("Sample", None),
        ] {
            assert_eq!(season_of_folder(folder), season, "{folder}");
        }
        assert!(is_season_folder("Specials"));
        assert!(!is_season_folder("Extras"));
    }

    #[test]
    fn a_file_under_a_season_folder_is_an_episode_by_its_leading_number() {
        let p =
            placed(&long_video("01 - Pilot.mkv", "Breaking Bad/Season 1", MediaTags::default()));
        assert_eq!(p.shelf, Shelf::Series);
        assert_eq!(p.work.title, "Breaking Bad");
        assert_eq!((p.part.major, p.part.minor), (1, 1));
        let p = placed(&long_video("12.mkv", "Breaking Bad/S02", MediaTags::default()));
        assert_eq!((p.part.major, p.part.minor), (2, 12));
        // No number: told apart by name.
        let a = placed(&long_video("Alpha.mkv", "Show/Season 1", MediaTags::default()));
        let b = placed(&long_video("Beta.mkv", "Show/Season 1", MediaTags::default()));
        assert_eq!(a.work.key, "series|show");
        assert_eq!((a.part.major, a.part.minor), (1, 0));
        assert!(a.part < b.part);
        // A resolution is no episode number.
        let p = placed(&long_video("1080p Special.mkv", "Show/Season 1", MediaTags::default()));
        assert_eq!(p.part.minor, 0);
        // Nothing to say which show.
        assert!(place(&long_video("01 - Pilot.mkv", "Season 1", MediaTags::default())).is_none());
    }

    #[test]
    fn a_shows_name_from_a_folder_is_tidied_and_skips_generic_folders() {
        let a = placed(&long_video(
            "S01E01.mkv",
            "TV Shows/Breaking Bad (2008)/Season 1",
            MediaTags::default(),
        ));
        let b = placed(&long_video("Breaking.Bad.S01E02.mkv", "Downloads", MediaTags::default()));
        assert_eq!(a.work.title, "Breaking Bad");
        assert_eq!(a.work.key, "series|breaking bad");
        assert_eq!(a.work.key, b.work.key);
        let c = placed(&long_video("Breaking Bad (2008) S01E03.mkv", "", MediaTags::default()));
        assert_eq!(c.work.key, a.work.key);
        let d = placed(&long_video("S01E04.mkv", "Breaking Bad 1080p", MediaTags::default()));
        assert_eq!(d.work.key, a.work.key);
        for folder in [
            "Downloads",
            "Videos",
            "video",
            "TV",
            "TV Shows",
            "Shows",
            "Series",
            "Media",
            "Movies",
            "Films",
            "Desktop",
            "Documents",
            "Downloads/Season 2",
            "",
        ] {
            assert!(
                place(&long_video("S01E01.mkv", folder, MediaTags::default())).is_none(),
                "{folder}"
            );
        }
    }

    #[test]
    fn a_pdf_is_an_article_by_arxiv_only_from_its_stamp_or_its_metadata() {
        let opening = |text: &str| doc("p.pdf", "", DocFormat::Pdf, meta("Paper", &[]), 12, text);
        for text in [
            "Attention arXiv:1706.03762v5 [cs.CL] 6 Dec 2017",
            "arXiv:2101.00001 [hep-th]",
            "arXiv:hep-th/9901001v2 [hep-th] 5 Jan 1999",
            "arXiv:2101.00001v3  [math.GT]",
        ] {
            assert_eq!(placed(&opening(text)).shelf, Shelf::Article, "{text}");
        }
        for text in [
            "As shown in arXiv:2101.00001 we",
            "See arXiv:2101.00001, section 3 [1]",
            "arXiv:2101.00001v2 and more [cs.LG]",
            "arxiv.org/abs/2101.00001 [cs.LG]",
            "arXiv:2101.00001 []",
        ] {
            assert!(place(&opening(text)).is_none(), "{text}");
        }
        assert_eq!(
            arxiv_stamp_in("x arXiv:2101.00001v2 [cs.LG] y").as_deref(),
            Some("arxiv:2101.00001")
        );
        assert_eq!(arxiv_stamp_in("arXiv:2101.00001"), None);
        // In the metadata, no stamp is needed.
        let mut m = meta("Paper", &[]);
        m.identifiers = vec!["arxiv:2101.00001".into()];
        let p = placed(&doc("p.pdf", "", DocFormat::Pdf, m, 12, ""));
        assert_eq!(p.work.key, "article|arxiv:2101.00001");
        // `arxiv_in` still finds any.
        assert_eq!(arxiv_in("see arXiv:2101.00001").as_deref(), Some("arxiv:2101.00001"));
    }

    #[test]
    fn an_isbn_in_the_text_needs_a_long_pdf() {
        let text = "ISBN 978-0-14-143951-8";
        assert!(place(&doc("x.pdf", "", DocFormat::Pdf, meta("T", &[]), 39, text)).is_none());
        let p = placed(&doc("x.pdf", "", DocFormat::Pdf, meta("T", &[]), 40, text));
        assert_eq!(p.shelf, Shelf::Book);
        // In the metadata, at any length.
        let mut m = meta("T", &[]);
        m.identifiers = vec!["isbn:9780141439518".into()];
        let p = placed(&doc("x.pdf", "", DocFormat::Pdf, m, 5, ""));
        assert_eq!(p.shelf, Shelf::Book);
        assert_eq!(p.work.facts["isbn"], "9780141439518");
    }

    #[test]
    fn a_doi_with_an_isbn_in_a_long_pdf_is_a_book() {
        let mut m = meta("Springer Book", &["A. Writer"]);
        m.identifiers = vec!["doi:10.1007/978-3-030-00000-0".into(), "isbn:9780141439518".into()];
        let p = placed(&doc("b.pdf", "", DocFormat::Pdf, m.clone(), 100, ""));
        assert_eq!(p.shelf, Shelf::Book);
        assert_eq!(p.work.facts["isbn"], "9780141439518");
        assert_eq!(p.work.key, "book|springer book|a writer");
        // Shorter, an article.
        let p = placed(&doc("b.pdf", "", DocFormat::Pdf, m, 99, ""));
        assert_eq!(p.shelf, Shelf::Article);
        // No ISBN, an article whatever the length.
        let mut m = meta("Big Paper", &[]);
        m.identifiers = vec!["doi:10.1038/nature14539".into()];
        assert_eq!(placed(&doc("b.pdf", "", DocFormat::Pdf, m, 500, "")).shelf, Shelf::Article);
    }

    #[test]
    fn a_papers_folder_needs_a_short_pdf_that_says_something() {
        let m = || meta("On Things", &[]);
        let p = |pages, m: DocMeta| place(&doc("x.pdf", "Papers", DocFormat::Pdf, m, pages, ""));
        assert!(p(1, m()).is_none());
        assert!(p(2, m()).is_some());
        assert!(p(100, m()).is_some());
        assert!(p(101, m()).is_none());
        // Nothing to name it by.
        assert!(p(10, meta("Untitled", &[])).is_none());
        assert!(p(10, meta("scan.pdf", &[])).is_none());
        assert!(p(10, meta("", &["Someone"])).is_some());
    }

    #[test]
    fn a_year_alone_in_a_spaced_name_is_part_of_the_title() {
        assert_eq!(title_from_name("Wonder Woman 1984"), ("Wonder Woman 1984".to_string(), None));
        assert_eq!(title_from_name("Heat (1995)"), ("Heat".to_string(), Some(1995)));
        assert_eq!(
            title_from_name("Wonder.Woman.1984.2020.1080p"),
            ("Wonder Woman 1984".to_string(), Some(2020))
        );
        assert_eq!(
            title_from_name("Wonder Woman 1984 1080p"),
            ("Wonder Woman".to_string(), Some(1984))
        );
        assert_eq!(title_from_name("Movie_2010_DVDRip"), ("Movie".to_string(), Some(2010)));
        assert_eq!(title_from_name("Movie.2010"), ("Movie".to_string(), Some(2010)));
        assert_eq!(title_from_name("Movie [2010]"), ("Movie".to_string(), Some(2010)));
        // proper and repack cut only before another release word.
        assert_eq!(title_from_name("A Proper Education"), ("A Proper Education".to_string(), None));
        assert_eq!(title_from_name("Movie.PROPER.720p"), ("Movie".to_string(), None));
        assert_eq!(
            title_from_name("Movie.2010.REPACK.1080p.BluRay"),
            ("Movie".to_string(), Some(2010))
        );
        let p = placed(&video("Wonder Woman 1984.mkv", "Movies", Some(150), MediaTags::default()));
        assert_eq!((p.work.title.as_str(), p.work.year), ("Wonder Woman 1984", None));
    }

    #[test]
    fn an_audiobook_without_an_album_prefers_the_folder_for_a_numbered_file() {
        let mut t = tags(ContentKind::Audiobook);
        t.title = "The Beginning".into();
        t.track = Some(4);
        t.duration_ms = Some(20 * 60_000);
        let p = placed(&audio("04.mp3", "Audiobooks/Moby Dick", t.clone()));
        assert_eq!(p.work.title, "Moby Dick");
        // No folder: the title tag.
        assert_eq!(placed(&audio("04.mp3", "Audiobooks", t.clone())).work.title, "The Beginning");
        // No track number and a title of its own: the title.
        t.track = None;
        assert_eq!(
            placed(&audio("a.mp3", "Audiobooks/Moby Dick", t.clone())).work.title,
            "The Beginning"
        );
        // A part's title: the folder.
        t.title = "Chapter 4".into();
        assert_eq!(placed(&audio("a.mp3", "Audiobooks/Moby Dick", t)).work.title, "Moby Dick");
    }

    #[test]
    fn audiobook_keys_never_use_the_track_artist() {
        let mut a = tags(ContentKind::Audiobook);
        a.album = "Dune".into();
        a.artists = vec!["Scott Brick".into()];
        let mut b = a.clone();
        b.artists = vec!["Frank Herbert".into()];
        let (pa, pb) =
            (placed(&audio("1.mp3", "Dune", a.clone())), placed(&audio("2.mp3", "Dune", b)));
        assert_eq!(pa.work.key, "audiobook|dune|folder:dune");
        assert_eq!(pa.work.key, pb.work.key);
        // With an album artist, that.
        a.album_artist = "Frank Herbert".into();
        assert_eq!(
            placed(&audio("1.mp3", "x", a.clone())).work.key,
            "audiobook|dune|frank herbert"
        );
        // A disc folder is not part of the book's.
        a.album_artist.clear();
        let one = placed(&audio("1.mp3", "Books/Dune/CD1", a.clone())).work.key;
        let two = placed(&audio("1.mp3", "Books/Dune/CD2", a)).work.key;
        assert_eq!(one, "audiobook|dune|folder:books dune");
        assert_eq!(one, two);
    }

    #[test]
    fn a_two_disc_compilation_is_one_album() {
        let a = placed(&audio("01.mp3", "Music/Now 99/CD1", song("Now 99", "", "Adele", 1)));
        let b = placed(&audio("01.mp3", "Music/Now 99/CD 2", song("Now 99", "", "Drake", 1)));
        assert_eq!(a.work.key, "music|now 99|folder:music now 99");
        assert_eq!(a.work.key, b.work.key);
        for disc in ["disc 1", "Disc01", "disk2", "CD 12"] {
            let c = placed(&audio(
                "01.mp3",
                &format!("Music/Now 99/{disc}"),
                song("Now 99", "", "X", 1),
            ));
            assert_eq!(c.work.key, a.work.key, "{disc}");
        }
        // Only a trailing disc, and only a disc.
        let d = placed(&audio("01.mp3", "Music/CD1/Now 99", song("Now 99", "", "X", 1)));
        assert_ne!(d.work.key, a.work.key);
        let e = placed(&audio("01.mp3", "Music/Now 99/Bonus", song("Now 99", "", "X", 1)));
        assert_ne!(e.work.key, a.work.key);
    }

    #[test]
    fn a_generic_title_is_a_work_only_for_one_creator() {
        for title in [
            "Greatest Hits",
            "Unknown Album",
            "Untitled",
            "Singles",
            "Best Of",
            "The Best of",
            "Live",
            "Demo",
            "Demos",
            "Misc",
            "Various",
            "Soundtrack",
            "Audiobook",
            "Podcast",
        ] {
            assert!(!is_work(&item(title, "", None), &work(title, "", None)), "{title}");
            assert!(!is_work(&item(title, "Queen", None), &work(title, "", None)), "{title}");
            assert!(!is_work(&item(title, "", None), &work(title, "Queen", None)), "{title}");
            assert!(!is_work(&item(title, "Queen", None), &work(title, "ABBA", None)), "{title}");
            assert!(is_work(&item(title, "Queen", None), &work(title, "queen", None)), "{title}");
        }
        // Any other title is as before.
        assert!(is_work(&item("Abbey Road", "", None), &work("Abbey Road", "", None)));
        assert!(!is_work(&item("", "Queen", None), &work("", "Queen", None)));
    }

    #[test]
    fn a_file_moved_to_another_folder_is_looked_at_again() {
        let mut f = entry("Downloads/clip.mp4");
        f.properties.insert(CATALOGUED_PROPERTY.into(), seen_mark(false, &f));
        assert!(!needs_look(&f));
        // Moved into Movies/: another look.
        f.storage = FileStorage::Plain { path: "Movies/clip.mp4".into() };
        assert!(needs_look(&f));
        f.properties.insert(CATALOGUED_PROPERTY.into(), seen_mark(false, &f));
        assert!(!needs_look(&f));
        // And back; and to the top.
        f.storage = FileStorage::Plain { path: "Downloads/clip.mp4".into() };
        assert!(needs_look(&f));
        f.storage = FileStorage::Plain { path: "clip.mp4".into() };
        assert!(needs_look(&f));
        // The same folder, spelt another way, is the same.
        f.properties
            .insert(CATALOGUED_PROPERTY.into(), seen_mark(false, &entry("Movies/clip.mp4")));
        f.storage = FileStorage::Plain { path: "movies/clip.mp4".into() };
        assert!(!needs_look(&f));
        // A placed file stays placed wherever it goes.
        f.properties.insert(CATALOGUED_PROPERTY.into(), seen_mark(true, &f));
        f.storage = FileStorage::Plain { path: "Books/clip.mp4".into() };
        assert!(!needs_look(&f));
    }

    #[test]
    fn films_of_one_title_are_told_apart_by_the_year_in_the_name() {
        let t = || MediaTags { title: "Dune".into(), ..MediaTags::default() };
        let a = placed(&long_video("Dune (1984).mkv", "Movies", t()));
        let b = placed(&long_video("Dune (2021).mkv", "Movies", t()));
        assert_eq!((a.work.year, b.work.year), (Some(1984), Some(2021)));
        assert_eq!(a.work.key, "film|dune|1984");
        assert_ne!(a.work.key, b.work.key);
        // The tag's own year wins.
        let tagged = MediaTags { published: "1985".into(), ..t() };
        assert_eq!(placed(&long_video("Dune (1984).mkv", "Movies", tagged)).work.year, Some(1985));
    }

    fn chapter(title: &str, folder: &str, name: &str, minutes: Option<u64>) -> Found {
        let mut t = tags(ContentKind::Audiobook);
        t.title = title.into();
        t.track = Some(1);
        t.duration_ms = minutes.map(|m| m * 60_000);
        audio(name, folder, t)
    }

    #[test]
    fn whole_audiobooks_keep_their_own_title_and_short_chapters_group_by_folder() {
        // One book a file, tagged with a title and a track: not the folder's.
        for (title, name) in [("It", "It.m4b"), ("The Shining", "The Shining.m4b")] {
            let p = placed(&chapter(title, "Audiobooks/Stephen King", name, Some(900)));
            assert_eq!(p.work.title, title);
        }
        // An mp3 of a whole book: long.
        assert_eq!(
            placed(&chapter("It", "Audiobooks/Stephen King", "It.mp3", Some(900))).work.title,
            "It"
        );
        // Unknown length, or marked chapters: the title.
        assert_eq!(
            placed(&chapter("It", "Audiobooks/Stephen King", "It.mp3", None)).work.title,
            "It"
        );
        let mut t = tags(ContentKind::Audiobook);
        t.title = "It".into();
        t.track = Some(1);
        t.duration_ms = Some(60 * 60_000);
        t.chapters = 20;
        assert_eq!(placed(&audio("It.mp3", "Audiobooks/Stephen King", t)).work.title, "It");
        // Short numbered chapter files with titles of their own: the folder.
        let p =
            placed(&chapter("The Boy Who Lived", "Audiobooks/Harry Potter", "01.mp3", Some(25)));
        assert_eq!(p.work.title, "Harry Potter");
        // An m4b is never one of them.
        let p =
            placed(&chapter("The Boy Who Lived", "Audiobooks/Harry Potter", "01.m4b", Some(25)));
        assert_eq!(p.work.title, "The Boy Who Lived");
        // Part-like and placeholder titles still go to the folder.
        let p = placed(&chapter("Chapter 1", "Audiobooks/Harry Potter", "01.m4b", Some(900)));
        assert_eq!(p.work.title, "Harry Potter");
        let p = placed(&chapter("Untitled", "Audiobooks/Harry Potter", "01.m4b", None));
        assert_eq!(p.work.title, "Harry Potter");
    }

    #[test]
    fn podcast_episodes_of_different_shows_are_not_one_work() {
        let episode = |show: &str| {
            let mut t = tags(ContentKind::Podcast);
            t.album = show.into();
            t.title = "Trailer".into();
            placed(&audio("a.mp3", "", t)).work
        };
        let (a, b) = (episode("Serial"), episode("Radiolab"));
        let mut held = item("Trailer", "", None);
        assert!(!is_work(&held, &a));
        held.facts.insert("show".into(), "Serial".into());
        assert!(is_work(&held, &a));
        held.facts.insert("show".into(), "SERIAL!".into());
        assert!(is_work(&held, &a));
        assert!(!is_work(&held, &b));
        // No show on the work: only an item with none.
        let mut bare = a.clone();
        bare.facts.clear();
        assert!(!is_work(&held, &bare));
        assert!(is_work(&item("Trailer", "", None), &bare));
    }

    #[test]
    fn a_file_waiting_for_a_shelf_is_marked_and_found() {
        for shelf in [
            Shelf::Book,
            Shelf::Article,
            Shelf::Audiobook,
            Shelf::Film,
            Shelf::Series,
            Shelf::Music,
            Shelf::Podcast,
        ] {
            assert_eq!(Shelf::from_slug(shelf.names().0), Some(shelf));
        }
        assert_eq!(Shelf::from_slug("nonsense"), None);

        let mut f = entry("Movies/a.mkv");
        f.properties.insert(CATALOGUED_PROPERTY.into(), wants_mark(Shelf::Film, &f));
        let PropValue::Text(text) = &f.properties[CATALOGUED_PROPERTY] else { panic!("text") };
        assert!(text.starts_with(&format!("{CATALOGUE_VERSION}:wants:film:abc@")));
        assert_eq!(wanted_shelf(&f), Some(Shelf::Film));
        assert!(!needs_look(&f));
        // Other contents, another folder, or older rules: another look.
        let mut changed = f.clone();
        changed.hash = "def".into();
        assert!(needs_look(&changed));
        let mut moved = f.clone();
        moved.storage = FileStorage::Plain { path: "Other/a.mkv".into() };
        assert!(needs_look(&moved));
        let mut older = f.clone();
        older.properties.insert(
            CATALOGUED_PROPERTY.into(),
            PropValue::Text(text.replacen(&format!("{CATALOGUE_VERSION}:"), "0:", 1)),
        );
        assert!(needs_look(&older));
        assert_eq!(wanted_shelf(&older), Some(Shelf::Film));
        // Not a wanted mark.
        let mut g = entry("a.pdf");
        assert_eq!(wanted_shelf(&g), None);
        for mark in [
            seen_mark(true, &g),
            seen_mark(false, &g),
            PropValue::Text("1:wants:nope:x".into()),
            PropValue::Text("wants:film:x".into()),
            PropValue::Bool(true),
        ] {
            g.properties.insert(CATALOGUED_PROPERTY.into(), mark);
            assert_eq!(wanted_shelf(&g), None);
        }
    }
}
