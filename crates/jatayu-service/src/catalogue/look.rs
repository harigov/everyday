//! What a file says about itself, read into what the catalogue's rules go by
//! ([`Found`]).

use jatayu_core::Vault;
use jatayu_core::documents::{ContentKind, DocFormat, DocMeta, DocText, MediaFacts, Reading};
use jatayu_core::files::{FileEntry, FileKind};
use jatayu_core::library::catalogue::{Facts, Found, MediaTags};

use crate::documents::parse::{Resource, read_resource};
use crate::documents::{DocumentsState, LoadError, readable};
use crate::error::{CommandError, CommandResult, codes};
use crate::extract::media::probe::{Placed, Probed, probe};

/// The largest file a cover is read out of, in bytes.
const MAX_COVER_SOURCE_BYTES: u64 = 128 * 1024 * 1024;

/// How many of a document's first pages are kept as [`Facts::Document`]'s
/// opening.
const OPENING_PAGES: u32 = 5;

/// The longest opening kept, in characters.
const OPENING_CHARS: usize = 8_000;

/// Where a file's own cover is, kept as a place and not as bytes: a pass
/// reads hundreds of books, and only the few that make or fill an item use
/// the picture.
#[derive(Debug, Clone)]
pub enum Cover {
    /// The bytes of a picture a cover can be made of, as the probe had them.
    Bytes(Vec<u8>),
    /// A path inside the EPUB, read when an item is going to use it.
    InEpub(String),
}

impl Cover {
    /// The bytes of a picture a cover can be made of, or `None` for a cover
    /// that cannot be read or is not one. Blocking.
    pub fn bytes(self, vault: &Vault, file: &FileEntry) -> Option<Vec<u8>> {
        match self {
            Cover::Bytes(bytes) => Some(bytes),
            Cover::InEpub(path) => epub_cover(vault, file, &path),
        }
    }
}

/// Who is looking, which decides whether what is parsed is kept in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookFor {
    /// Somebody asked: the parse is kept for whatever they do next.
    Request,
    /// The background pass, over a whole library: nothing it reads is kept,
    /// so it does not push out the book that is open in the reader.
    Pass,
}

/// A file, read.
#[derive(Debug, Clone)]
pub struct Looked {
    pub file: FileEntry,
    /// What [`jatayu_core::library::catalogue::place`] goes by.
    pub found: Found,
    /// The file's own cover -- an EPUB's, a recording's or a film's embedded
    /// picture.
    pub cover: Option<Cover>,
    /// The document's format, for a file that reads as one (a recording or a
    /// film included: `DocFormat::Audio`, `DocFormat::Video`).
    pub format: Option<DocFormat>,
    /// What the file says about itself, as a document's metadata or as a
    /// recording's tags: what "Add to library" fills an item from when the
    /// rules have no shelf for the file (`item_from_document`,
    /// `item_from_media`).
    pub meta: DocMeta,
    /// A recording's or a film's facts, as the probe found them, for the
    /// same.
    pub media: Option<MediaFacts>,
}

/// Read what `file` says about itself. Blocking: a document's first read is a
/// parse (through `documents`, so it is the index's cached parse when there
/// is one), and a recording or a film is opened, a sealed one decrypted into
/// a private copy first.
///
/// Any document that reads by parsing is parsed when `documents` is given, so
/// that "Add to library" fills an item from a Word or Markdown file's
/// metadata too; only a PDF or an EPUB becomes [`Facts::Document`], the
/// rules having no shelf for the rest, which stay [`Facts::Unread`] with
/// [`Looked::meta`] filled. A recording or a film is probed. Anything that
/// will not parse or open is [`Facts::Unread`] too, and is still placed by
/// its name. With no `documents`, a document is read as nothing. An error
/// only for a file that cannot be got at.
///
/// `by` says whether what is parsed is kept in memory ([`LookFor`]).
pub fn look(
    vault: &Vault,
    documents: Option<&DocumentsState>,
    file: &FileEntry,
    by: LookFor,
) -> CommandResult<Looked> {
    let format = DocFormat::of_file(file);
    let folder = match file.dir() {
        Some(dir) => dir.to_string(),
        None => file.folder.clone().unwrap_or_default(),
    };
    let mut looked = Looked {
        file: file.clone(),
        found: Found {
            name: file.name.clone(),
            folder,
            kind: file.kind,
            size: file.size,
            facts: Facts::Unread,
        },
        cover: None,
        format,
        meta: DocMeta::default(),
        media: None,
    };
    let recording = matches!(file.kind, FileKind::Audio | FileKind::Video)
        || format.is_some_and(|f| f.reading() == Reading::Listen);
    if recording {
        look_at_recording(vault, file, &mut looked)?;
    } else if let (Some(format), Some(documents)) = (format, documents)
        && format.reading() == Reading::Parse
    {
        look_at_document(vault, documents, file, format, by, &mut looked)?;
    }
    Ok(looked)
}

/// A document, through the index's parse. One that could be got at and will
/// not parse is left unread; one that cannot be got at is the failure it was.
fn look_at_document(
    vault: &Vault,
    documents: &DocumentsState,
    file: &FileEntry,
    format: DocFormat,
    by: LookFor,
    looked: &mut Looked,
) -> CommandResult<()> {
    let text = match by {
        LookFor::Request => match documents.text(vault, file) {
            Ok(text) => text,
            Err(e) if failed_on_its_contents(vault, file) => {
                tracing::info!(error = %e, "placing a file by its name: it could not be read");
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        },
        // The pass marks what it judges by its name for good, so only a file
        // that is damaged inside is judged so; one that could not be got at
        // is tried again later.
        LookFor::Pass => match documents.load_as(vault, file, false) {
            Ok(text) => text,
            Err(LoadError::Unparsable(why)) => {
                tracing::info!(error = %why, "placing a file by its name: it could not be read");
                return Ok(());
            }
            Err(LoadError::Unreadable(e)) => {
                return Err(CommandError::new(codes::IO, e.to_string()));
            }
            Err(e) => return Err(e.into_error().into()),
        },
    };
    looked.meta = text.meta.clone();
    // Only a PDF or an EPUB is a thing for a shelf; the rest is read for what
    // an item made of it is called.
    if matches!(format, DocFormat::Pdf | DocFormat::Epub) {
        if format == DocFormat::Epub && !text.meta.cover.trim().is_empty() {
            looked.cover = Some(Cover::InEpub(text.meta.cover.clone()));
        }
        looked.found.facts = Facts::Document {
            format,
            meta: text.meta.clone(),
            pages: text.pages,
            opening: opening_of(&text),
        };
    }
    Ok(())
}

/// The words of the first pages, cut short: where an ISBN or an arXiv number
/// is printed when the metadata leaves it out.
fn opening_of(text: &DocText) -> String {
    let mut opening = String::new();
    for block in text.blocks.iter().take_while(|b| b.page <= OPENING_PAGES) {
        if block.text.trim().is_empty() {
            continue;
        }
        if !opening.is_empty() {
            opening.push('\n');
        }
        opening.push_str(block.text.trim());
        if opening.chars().count() >= OPENING_CHARS {
            break;
        }
    }
    opening.chars().take(OPENING_CHARS).collect()
}

/// A recording or a film, probed in a private copy that goes when this is
/// done. A file that opens as nothing is a recording or a film all the same,
/// by its name.
fn look_at_recording(vault: &Vault, file: &FileEntry, looked: &mut Looked) -> CommandResult<()> {
    let film = file.kind == FileKind::Video || looked.format == Some(DocFormat::Video);
    let copy = crate::speech::recording::PlainCopy::of(vault, file)?;
    let placed = Placed { name: &file.name, folder: &looked.found.folder, film };
    let probed = probe(&copy.path, placed);
    // Nothing below reads the file, so a sealed one's plaintext goes now.
    drop(copy);
    let probed = match probed {
        Ok(probed) => probed,
        // A file that could not be got at is not one that is no recording:
        // the pass tries it again, and nothing is made of it by its name.
        Err(e) if e.code == codes::NOT_FOUND || e.code == codes::IO => return Err(e),
        Err(e) => {
            tracing::info!(error = %e, "placing a recording by its name: it could not be read");
            let kind = if film { ContentKind::Video } else { ContentKind::Recording };
            looked.media = Some(MediaFacts { kind, ..Default::default() });
            return Ok(());
        }
    };
    looked.cover = probed
        .cover
        .clone()
        .filter(|bytes| {
            bytes.len() as u64 <= MAX_COVER_SOURCE_BYTES
                && matches!(
                    jatayu_core::media::sniff_mime(bytes),
                    "image/jpeg" | "image/png" | "image/gif" | "image/webp"
                )
        })
        .map(Cover::Bytes);
    looked.found.facts = Facts::Media(tags_of(&probed, film));
    looked.meta = probed.meta;
    looked.media = Some(probed.facts);
    Ok(())
}

fn tags_of(probed: &Probed, film: bool) -> MediaTags {
    MediaTags {
        kind: probed.facts.kind,
        film,
        duration_ms: probed.facts.duration_ms,
        title: probed.meta.title.clone(),
        artists: probed.meta.authors.clone(),
        album_artist: probed.album_artist.clone(),
        album: probed.facts.album.clone(),
        genre: probed.facts.genre.clone(),
        published: probed.meta.published.clone(),
        description: probed.meta.description.clone(),
        track: probed.facts.track,
        disc: probed.disc,
        show: probed.show.clone(),
        season: probed.season,
        episode: probed.episode,
        episode_title: probed.episode_title.clone(),
        network: probed.network.clone(),
        chapters: probed.chapters.len(),
    }
}

/// Did reading `file` fail on what is in it, rather than on getting at it? A
/// file that is still a document that may be read, and whose bytes are there
/// to be counted, was got at: what went wrong was inside it.
fn failed_on_its_contents(vault: &Vault, file: &FileEntry) -> bool {
    readable(file).is_ok() && vault.file_len(file.id).is_ok()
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

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::files::{FileOrigin, ImportOptions};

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

    fn sealed(vault: &Vault, name: &str, bytes: &[u8]) -> FileEntry {
        let opts = ImportOptions { encrypted: Some(true), ..ImportOptions::new(FileOrigin::Files) };
        vault.import_bytes(bytes, name, &opts).unwrap()
    }

    /// A 16 kHz mono WAV of silence, `seconds` long, with an INFO title.
    fn wav(seconds: usize, title: &str) -> Vec<u8> {
        let data = vec![0u8; seconds * 16_000 * 2];
        let mut body = title.as_bytes().to_vec();
        body.push(0);
        if body.len() % 2 == 1 {
            body.push(0);
        }
        let mut list = b"INFOINAM".to_vec();
        list.extend_from_slice(&((title.len() + 1) as u32).to_le_bytes());
        list.extend_from_slice(&body);
        let mut out = b"RIFF".to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&16_000u32.to_le_bytes());
        out.extend_from_slice(&32_000u32.to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"LIST");
        out.extend_from_slice(&(list.len() as u32).to_le_bytes());
        out.extend_from_slice(&list);
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        let size = (out.len() - 8) as u32;
        out[4..8].copy_from_slice(&size.to_le_bytes());
        out
    }

    #[test]
    fn a_recording_is_probed_for_its_tags() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "song.wav", &wav(2, "Blue in Green"));
        let looked = look(&vault, None, &file, LookFor::Request).unwrap();
        let Facts::Media(tags) = &looked.found.facts else {
            panic!("expected media facts, got {:?}", looked.found.facts)
        };
        assert_eq!(tags.title, "Blue in Green");
        assert_eq!(tags.duration_ms, Some(2_000));
        assert!(!tags.film);
        assert_eq!(looked.format, Some(DocFormat::Audio));
        assert_eq!(looked.meta.title, "Blue in Green");
        assert_eq!(looked.media.as_ref().map(|m| m.duration_ms), Some(Some(2_000)));
        assert!(looked.cover.is_none());
    }

    #[test]
    fn a_recording_that_will_not_open_is_unread_but_still_a_recording() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "broken.mp3", b"<html>Sorry, no episode here.</html>");
        let looked = look(&vault, None, &file, LookFor::Request).unwrap();
        assert!(matches!(looked.found.facts, Facts::Unread));
        let media = looked.media.unwrap();
        assert_eq!(media.kind, ContentKind::Recording);
        assert_eq!(looked.found.kind, file.kind);
    }

    #[test]
    fn anything_else_is_unread_without_being_opened() {
        let (vault, _dir) = test_vault();
        for (name, bytes) in [
            ("boat.png", &b"\x89PNG\r\n\x1a\nnot really"[..]),
            ("sheet.xlsx", b"PK\x03\x04"),
            ("notes.md", b"# Notes"),
        ] {
            let file = sealed(&vault, name, bytes);
            let looked = look(&vault, None, &file, LookFor::Request).unwrap();
            assert!(matches!(looked.found.facts, Facts::Unread), "{name}");
            assert!(looked.media.is_none() && looked.cover.is_none(), "{name}");
        }
    }

    #[test]
    fn a_document_is_read_as_nothing_without_the_index() {
        let (vault, _dir) = test_vault();
        let file = sealed(&vault, "paper.pdf", b"%PDF-1.4");
        let looked = look(&vault, None, &file, LookFor::Request).unwrap();
        assert!(matches!(looked.found.facts, Facts::Unread));
        assert_eq!(looked.format, Some(DocFormat::Pdf));
        assert_eq!(looked.found.name, "paper.pdf");
        assert_eq!(looked.found.folder, "");
    }

    #[test]
    fn the_opening_is_the_first_pages_cut_short() {
        use jatayu_core::documents::DocBlock;
        let block =
            |page: u32, text: &str| DocBlock { page, text: text.into(), ..Default::default() };
        let mut text = DocText {
            version: 1,
            format: DocFormat::Pdf,
            pages: 9,
            meta: DocMeta::default(),
            sections: Vec::new(),
            chapters: Vec::new(),
            blocks: vec![block(1, "ISBN 978-0-14-143951-8"), block(5, "Fifth"), block(6, "Sixth")],
            warnings: Vec::new(),
            media: None,
        };
        assert_eq!(opening_of(&text), "ISBN 978-0-14-143951-8\nFifth");
        text.blocks = vec![block(1, &"x".repeat(20_000))];
        assert_eq!(opening_of(&text).chars().count(), OPENING_CHARS);
    }

    #[test]
    fn only_a_picture_a_cover_can_be_made_of_is_taken() {
        let resource = |bytes: &[u8]| Resource { mime: "image/x".into(), bytes: bytes.to_vec() };
        assert!(is_cover_picture(&resource(b"\x89PNG\r\n\x1a\n....")));
        assert!(!is_cover_picture(&resource(b"<svg xmlns='http://www.w3.org/2000/svg'/>")));
    }
}
