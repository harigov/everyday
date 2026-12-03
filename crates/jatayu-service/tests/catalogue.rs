//! The catalogue's background pass, end to end against a real vault with a
//! files folder: what it puts on the shelves by itself, what it leaves alone,
//! and that it never does either twice.
//!
//! Nothing here touches the network. The recordings are tiny WAV files made
//! in the test, tagged in the RIFF `LIST`/`INFO` chunk that the tag reader
//! understands.

use std::io::{Cursor, Write};
use std::sync::Arc;

use jatayu_core::Vault;
use jatayu_core::files::{FileEntry, FileOrigin, ImportOptions};
use jatayu_core::library::{ARTICLE_SLUG, AUDIOBOOK_SLUG, BOOK_SLUG, Item, MUSIC_SLUG};
use jatayu_core::store::library::ItemQuery;
use jatayu_service::Service;
use jatayu_service::catalogue::task::{PassReport, pass_now};
use jatayu_service::ctx::Ctx;
use serde_json::json;

#[allow(dead_code)]
mod support;

/// A service whose vault has the library seeded and a files folder.
fn open() -> (Arc<Service>, Arc<Vault>, tempfile::TempDir) {
    let (svc, dir) = support::vault::service(None);
    let vault = svc.require().unwrap();
    vault.seed_library().unwrap();
    let folder = dir.path().join("files");
    assert!(vault.set_up_files_folder(Some(&folder)).unwrap().is_available());
    (svc, vault, dir)
}

/// A plain file of the person's, in `dir` of the files folder.
fn put(vault: &Vault, dir: &str, name: &str, bytes: &[u8]) -> FileEntry {
    let opts = ImportOptions {
        dir: Some(dir.to_string()),
        encrypted: Some(false),
        ..ImportOptions::new(FileOrigin::Files)
    };
    vault.import_bytes(bytes, name, &opts).unwrap()
}

/// What is on the shelf with this slug.
fn on_shelf(vault: &Vault, slug: &str) -> Vec<Item> {
    let kind = vault.kinds().unwrap().into_iter().find(|k| k.slug == slug).unwrap();
    vault.items(&ItemQuery::on_shelf(kind.id)).unwrap()
}

fn all_items(vault: &Vault) -> usize {
    vault
        .kinds()
        .unwrap()
        .iter()
        .map(|k| vault.items(&ItemQuery::on_shelf(k.id)).unwrap().len())
        .sum()
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// A small EPUB with a title and an author.
fn epub(title: &str, author: &str) -> Vec<u8> {
    let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
    let opf = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
 <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:identifier id="id">urn:uuid:1234-5678</dc:identifier>
  <dc:title>{title}</dc:title>
  <dc:creator>{author}</dc:creator>
  <dc:language>en</dc:language>
 </metadata>
 <manifest>
  <item id="c1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
 </manifest>
 <spine><itemref idref="c1"/></spine>
</package>"#
    );
    let chapter = r#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>Chapter One</h1><p>It was a dark night, and the rain fell.</p></body></html>"#;
    zip_of(&[
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
        ("OEBPS/ch1.xhtml", chapter.as_bytes()),
    ])
}

/// One `INFO` sub-chunk: its id, its length, its text and the byte that pads
/// it to an even length.
fn info(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut data = text.as_bytes().to_vec();
    data.push(0);
    let mut out = id.to_vec();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(&data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
    out
}

/// A tenth of a second of silence as a WAV file, tagged.
fn wav(tags: &[(&[u8; 4], &str)]) -> Vec<u8> {
    let mut list = b"INFO".to_vec();
    for (id, text) in tags {
        list.extend(info(id, text));
    }
    let samples = vec![0u8; 1_600];
    let mut body = b"WAVE".to_vec();
    body.extend(b"fmt ");
    body.extend(16u32.to_le_bytes());
    body.extend(1u16.to_le_bytes()); // PCM
    body.extend(1u16.to_le_bytes()); // mono
    body.extend(8_000u32.to_le_bytes());
    body.extend(16_000u32.to_le_bytes());
    body.extend(2u16.to_le_bytes());
    body.extend(16u16.to_le_bytes());
    body.extend(b"LIST");
    body.extend((list.len() as u32).to_le_bytes());
    body.extend(&list);
    body.extend(b"data");
    body.extend((samples.len() as u32).to_le_bytes());
    body.extend(&samples);
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}

#[tokio::test]
async fn an_epub_is_put_on_books_with_its_title_and_is_not_looked_at_twice() {
    let (svc, vault, _dir) = open();
    let file = put(&vault, "Reading", "dark-night.epub", &epub("A Dark Night", "Ann Author"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!((report.looked, report.made), (1, 1), "{report:?}");
    let books = on_shelf(&vault, BOOK_SLUG);
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].title, "A Dark Night");
    assert_eq!(books[0].creator, "Ann Author");
    assert_eq!(books[0].files, vec![file.id]);
    assert_eq!(all_items(&vault), 1);

    // A second pass has nothing new to look at, and changes nothing.
    let again = pass_now(&svc).await.unwrap();
    assert_eq!(again, PassReport::default());
    assert_eq!(on_shelf(&vault, BOOK_SLUG)[0].updated_at, books[0].updated_at);
}

#[tokio::test]
async fn an_item_that_was_deleted_does_not_come_back() {
    let (svc, vault, _dir) = open();
    put(&vault, "", "dark-night.epub", &epub("A Dark Night", "Ann Author"));
    pass_now(&svc).await.unwrap();
    let made = on_shelf(&vault, BOOK_SLUG).remove(0);

    vault.delete_item(made.id).unwrap();
    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.made, 0, "{report:?}");
    assert_eq!(all_items(&vault), 0, "a file that was placed once is never placed again");
}

#[tokio::test]
async fn a_pdf_with_nothing_to_say_it_is_a_book_or_an_article_is_left_alone_and_marked() {
    let (svc, vault, _dir) = open();
    put(&vault, "Documents", "invoice.pdf", b"%PDF-1.4 not much of a document");

    let report = pass_now(&svc).await.unwrap();
    assert_eq!((report.looked, report.made, report.nothing), (1, 0, 1), "{report:?}");
    assert_eq!(all_items(&vault), 0);

    // Marked as seen, so it is not read again while it is as it was.
    let again = pass_now(&svc).await.unwrap();
    assert_eq!(again.looked, 0, "{again:?}");
}

#[tokio::test]
async fn with_the_switch_off_nothing_is_looked_at() {
    let (svc, vault, _dir) = open();
    let mut settings = vault.files_settings().unwrap();
    settings.catalogue_files = false;
    vault.save_files_settings(&settings).unwrap();
    put(&vault, "", "dark-night.epub", &epub("A Dark Night", "Ann Author"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report, PassReport::default());
    assert_eq!(all_items(&vault), 0);

    // Switched on again, the same file is found.
    settings.catalogue_files = true;
    vault.save_files_settings(&settings).unwrap();
    assert_eq!(pass_now(&svc).await.unwrap().made, 1);
}

#[tokio::test]
async fn a_file_outside_the_folders_that_are_read_is_not_looked_at() {
    let (svc, vault, _dir) = open();
    let mut settings = vault.files_settings().unwrap();
    settings.index_folders = vec!["Reading".to_string()];
    vault.save_files_settings(&settings).unwrap();
    put(&vault, "Elsewhere", "dark-night.epub", &epub("A Dark Night", "Ann Author"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report, PassReport::default());
    assert_eq!(all_items(&vault), 0);
}

#[tokio::test]
async fn a_file_an_item_holds_already_is_not_made_an_item_a_second_time() {
    let (svc, vault, _dir) = open();
    let file = put(&vault, "", "dark-night.epub", &epub("A Dark Night", "Ann Author"));
    let made = svc
        .call(Ctx::local(), "create_item_from_file", json!({ "file": file.id.to_string() }))
        .await
        .unwrap();
    assert_eq!(on_shelf(&vault, BOOK_SLUG).len(), 1);

    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.made, 0, "{report:?}");
    let books = on_shelf(&vault, BOOK_SLUG);
    assert_eq!(books.len(), 1, "no duplicate");
    assert_eq!(books[0].id.to_string(), made["id"].as_str().unwrap());
    assert_eq!(all_items(&vault), 1);
}

#[tokio::test]
async fn the_parts_of_an_audiobook_are_one_item_in_track_order() {
    let (svc, vault, _dir) = open();
    let tags = |title: &'static str, track: &'static str| {
        wav(&[
            (b"INAM", title),
            (b"IART", "Ann Author"),
            (b"IPRD", "A Long Story"),
            (b"ITRK", track),
        ])
    };
    // Put in the wrong order, and still kept in the right one.
    let second = put(&vault, "Audiobooks/Some Book", "b.wav", &tags("Chapter 2", "2"));
    let first = put(&vault, "Audiobooks/Some Book", "a.wav", &tags("Chapter 1", "1"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.looked, 2, "{report:?}");
    assert_eq!((report.made, report.added), (1, 1), "{report:?}");
    let shelf = on_shelf(&vault, AUDIOBOOK_SLUG);
    assert_eq!(shelf.len(), 1, "one book, not a book a chapter");
    assert_eq!(shelf[0].title, "A Long Story");
    assert_eq!(shelf[0].files, vec![first.id, second.id]);
    assert_eq!(all_items(&vault), 1);
}

#[tokio::test]
async fn the_tracks_of_an_album_are_one_item_on_music() {
    let (svc, vault, _dir) = open();
    let tags = |title: &'static str, track: &'static str| {
        wav(&[
            (b"INAM", title),
            (b"IART", "The Band"),
            (b"IPRD", "Abbey Road"),
            (b"ITRK", track),
            (b"IGNR", "Rock"),
        ])
    };
    let one = put(
        &vault,
        "Music/The Band/Abbey Road",
        "01 Come Together.wav",
        &tags("Come Together", "1"),
    );
    let two = put(&vault, "Music/The Band/Abbey Road", "02 Something.wav", &tags("Something", "2"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!((report.looked, report.made, report.added), (2, 1, 1), "{report:?}");
    let shelf = on_shelf(&vault, MUSIC_SLUG);
    assert_eq!(shelf.len(), 1, "an album, not a song a row");
    assert_eq!(shelf[0].title, "Abbey Road");
    assert_eq!(shelf[0].creator, "The Band");
    assert_eq!(shelf[0].files, vec![one.id, two.id]);
    assert!(on_shelf(&vault, ARTICLE_SLUG).is_empty());
}

#[tokio::test]
async fn add_to_library_fills_a_markdown_files_item_from_its_own_heading() {
    let (svc, vault, _dir) = open();
    let file = put(&vault, "Notes", "scratch.md", b"# The Great Heading\n\nSome words.\n");
    let made = svc
        .call(Ctx::local(), "create_item_from_file", json!({ "file": file.id.to_string() }))
        .await
        .unwrap();
    assert_eq!(made["title"], "The Great Heading");

    let page = put(
        &vault,
        "Notes",
        "page.html",
        b"<html><head><title>A Web Page</title></head><body><p>Hello there.</p></body></html>",
    );
    let made = svc
        .call(Ctx::local(), "create_item_from_file", json!({ "file": page.id.to_string() }))
        .await
        .unwrap();
    assert_eq!(made["title"], "A Web Page");
}

#[tokio::test]
async fn the_pass_leaves_a_markdown_file_alone() {
    let (svc, vault, _dir) = open();
    put(&vault, "Notes", "scratch.md", b"# The Great Heading\n\nSome words.\n");
    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.made, 0, "{report:?}");
    assert_eq!(all_items(&vault), 0);
}

#[tokio::test]
async fn tracks_put_in_any_order_are_kept_in_place_and_a_chosen_first_stays_first() {
    let (svc, vault, _dir) = open();
    let tags = |title: &'static str, track: &'static str| {
        wav(&[(b"INAM", title), (b"IART", "The Band"), (b"IPRD", "Abbey Road"), (b"ITRK", track)])
    };
    let dir = "Music/The Band/Abbey Road";
    let two = put(&vault, dir, "02 Something.wav", &tags("Something", "2"));
    let one = put(&vault, dir, "01 Come Together.wav", &tags("Come Together", "1"));
    pass_now(&svc).await.unwrap();
    let mut album = on_shelf(&vault, MUSIC_SLUG).remove(0);
    assert_eq!(album.files, vec![one.id, two.id]);

    // The person plays track 2 first; a third track arriving does not undo it.
    album.files = vec![two.id, one.id];
    vault.save_item(&album).unwrap();
    let three = put(&vault, dir, "03 Maxwell.wav", &tags("Maxwell", "3"));
    let report = pass_now(&svc).await.unwrap();
    assert_eq!((report.made, report.added), (0, 1), "{report:?}");
    assert_eq!(on_shelf(&vault, MUSIC_SLUG)[0].files, vec![two.id, one.id, three.id]);
}

#[tokio::test]
async fn a_deleted_album_does_not_come_back_with_its_next_track() {
    let (svc, vault, _dir) = open();
    let tags = |title: &'static str, track: &'static str| {
        wav(&[(b"INAM", title), (b"IART", "The Band"), (b"IPRD", "Abbey Road"), (b"ITRK", track)])
    };
    let dir = "Music/The Band/Abbey Road";
    put(&vault, dir, "01 Come Together.wav", &tags("Come Together", "1"));
    put(&vault, dir, "02 Something.wav", &tags("Something", "2"));
    pass_now(&svc).await.unwrap();
    let album = on_shelf(&vault, MUSIC_SLUG).remove(0);
    vault.delete_item(album.id).unwrap();

    put(&vault, dir, "03 Maxwell.wav", &tags("Maxwell", "3"));
    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.made, 0, "{report:?}");
    assert_eq!(all_items(&vault), 0, "the person deleted the album");
    assert_eq!(pass_now(&svc).await.unwrap().looked, 0, "and it is not looked at again");
}

#[tokio::test]
async fn a_book_for_a_hidden_shelf_waits_and_is_shelved_when_the_shelf_is_shown() {
    let (svc, vault, _dir) = open();
    let mut books = vault.kinds().unwrap().into_iter().find(|k| k.slug == BOOK_SLUG).unwrap();
    books.visible = false;
    vault.save_kind(&books).unwrap();
    put(&vault, "", "dark-night.epub", &epub("A Dark Night", "Ann Author"));

    let report = pass_now(&svc).await.unwrap();
    assert_eq!((report.made, report.nothing), (0, 1), "{report:?}");
    assert_eq!(all_items(&vault), 0);
    assert_eq!(pass_now(&svc).await.unwrap().looked, 0);

    books.visible = true;
    vault.save_kind(&books).unwrap();
    let report = pass_now(&svc).await.unwrap();
    assert_eq!(report.made, 1, "{report:?}");
    assert_eq!(on_shelf(&vault, BOOK_SLUG).len(), 1);
}
