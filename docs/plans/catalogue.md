# Files onto Library shelves, by themselves

The owner asked (Dec 3 2026): when a file in Files is a book, add a book; the same
for an audiobook, a journal article, a movie, a TV show and so on -- for all
file types -- through one reusable module used everywhere that logic is needed.

## Shape

One set of rules, three doors.

- **Rules** -- `jatayu_core::library::catalogue` (pure, no I/O):
  `place(&Found) -> Option<Placement>` decides the shelf and the work;
  `is_work` finds a work already on a shelf; `new_item` / `fill_in` build;
  `order_files` / `part_from_name` keep a work's files in reading order;
  `considers` / `needs_look` / `seen_mark` say what the pass looks at;
  name helpers (`title_from_name`, `episode_from_name`, `isbn_in`, `arxiv_in`).
- **Service** -- `jatayu_service::catalogue`:
  `look` reads a file into a `Found` (document metadata + first pages, or the
  tags of a recording/film via the extract probe) plus its own cover;
  `Catalogue::{open, plan, apply}` finds or makes the item and writes it, with
  a per-pass cache of each shelf's items and works;
  `check_shelvable`, `shelve_now` for one-off requests; `task` is the
  background pass.
- **Doors**:
  1. the background pass (`catalogue::task`, supervised task `catalogue`),
     woken with the documents index (folder changes, file commands, settings);
  2. "Add to library" (`create_item_from_file`) -- now plan/apply through the
     same module, still looking a DOI up when the caller may reach the web;
  3. the assistant's new `shelve_file` tool, through
     `Documents::shelve` (implemented by `ToolDocuments`).

## Rules (core `place`)

Folder words are matched as whole words, case-folded, on any folder segment
(nearest first), like `extract::media::probe::kind_of` does.

| What | Shelf | Work key | Work |
|---|---|---|---|
| EPUB | Book | `book\|<title>\|<creator>` | title (meta, else name), authors, year, summary, facts author/publisher/isbn |
| PDF with a DOI (meta) or an arXiv id (opening text) | Article | `article\|doi:<doi>` / `article\|arxiv:<id>` | title, authors, year, facts author/doi |
| PDF with an ISBN (meta or opening text) | Book | as EPUB | + facts pages |
| PDF in a books folder (`books`, `ebooks`, `e-books`, `calibre`, `novels`, `comics`, `library`), ≥ 20 pages | Book | as EPUB | |
| PDF in a papers folder (`papers`, `articles`, `research`, `journals`, `publications`) | Article | `article\|<title>` | |
| Any other PDF, any other document | none | | |
| MOBI, AZW, AZW3, KFX, FB2, DjVu, CBZ, CBR, CB7, LIT (by extension) | Book | as EPUB | title from the name (`title_from_name`) |
| Recording, `ContentKind::Audiobook` | Audiobook | `audiobook\|<title>\|<creator>` | title = album; else the title tag unless it is a part's ("Chapter 3", "Part 2", "Track 05", digits); else the nearest folder that is not generic (`CD 1`, `Disc 2`, `Part 1`, `Audiobooks`, `Books`, `Downloads`, `Music`); else the name. creator = album artist, else first artist. facts author (+ narrator when a second artist is tagged). Part = (disc, track, name). |
| Recording, `ContentKind::Podcast` | Podcast | `podcast\|<show>\|<title>` | one item an episode (the shelf's singular is Episode): title tag else name; facts show = album |
| Recording, `ContentKind::Music`, with an album | Music | `music\|<album>\|<album artist>`, or `music\|<album>\|folder:<folder>` with no album artist (a compilation stays one album) | title album, creator album artist else artist; facts artist; Part = (disc, track, name) |
| Music without an album, `Recording`, `Picture` | none | | |
| Film whose tags (show + episode, or season/episode) or name (`episode_from_name`) say it is an episode | Series | `series\|<show>` | title = show (tag, else the name's, else the nearest folder that is not `Season N`/`Specials`); facts network; Part = (season, episode, name) |
| Other film: ≥ 40 minutes, or unknown length and ≥ 300 MB, or in a films folder (`movies`, `films`, `movie`, `film`); never in a camera/screen folder (`dcim`, `camera`, `camera roll`, `screen recordings`, `screenshots`, `whatsapp`, `telegram`, `recordings`) or named/foldered `sample`, `trailer`, `extras`, `featurettes`, `bonus` | Film | `film\|<title>\|<year>` | title tag unless a placeholder, else `title_from_name`; year tag else name's; facts runtime (minutes), genre |

Titles are tidied (`plain_text`, at most 300 characters). Keys fold case and
collapse spaces and punctuation, so "Abbey Road" and "abbey  road" are one.

**Matching a work already on the shelf** (`Catalogue::plan`): first an item
holding a file whose `library.work` is the key; else an item for which
`is_work` holds (same folded title; creators not both present and different;
years not both present and more than one apart). So a film put on the
wishlist from a search gets its file; a second track joins the album.

**Never twice**: `library.catalogued` on every file looked at --
`"<version>:placed"` or `"<version>:none:<identity>"` (identity = hash, else
`size-modified`). Placed files are never looked at again, so a deleted item
or a file taken off an item stays that way. A file an item already holds
(made by hand before) is marked placed and left alone.

**What the pass looks at** (`considers`): `catalogue_files` on; origin Files,
Found, Assistant, Chat or Mail; present; plain (not sealed); not hidden; not
a stack member; under `index_folders` (or anywhere when empty) and not under
`skip_folders`; a PDF, an EPUB, a book extension, or audio/video. Then
`needs_look`.

### After review (CATALOGUE_VERSION 2)

The table above is the first cut; review tightened it:

- **Folding** is accent- and form-insensitive (NFKD, combining marks dropped),
  so a name a Mac decomposed matches the same name in a tag.
- **Films** need a positive sign besides length or size: a real title tag, a
  year in the name, or a folder that *is* `Movies`/`Films`/`Movie`/`Film`.
  Camera and screen names (`IMG_`, `VID_`, `PXL_`, `Screen Recording`,
  `zoom`, `WhatsApp Video`...) and folders (`zoom`, `meetings`, `lectures`,
  `dashcam`, `obs`, `teams`...) are never films or episodes; samples, trailers
  and extras are never episodes either. A release-style title tag is tidied.
- **Episodes**: `SxxEyy` and `NxNN` anywhere; a bare `Episode N`/`Ep N` only
  with a `Season` word or under a season folder (`Season 1`, `Season 01 (1080p)`,
  `S01`, `Specials`); a file under a season folder is an episode by its
  leading number. A show named by a folder skips generic folders (`Downloads`,
  `Videos`, `TV Shows`...) and drops its year and quality, so
  `Breaking Bad (2008)/Season 1/S01E01.mkv` joins `Breaking.Bad.S01E02.mkv`.
- **PDFs**: an arXiv number from the text counts only as the margin stamp
  (`arXiv:2101.00001v2 [cs.LG]`), never a citation; an ISBN from the text only
  for a PDF of 40 pages or more; a DOI with an ISBN and 100+ pages is a book.
  Folder words: books, ebooks, e-books, calibre, novels, comics; papers,
  articles, journals, publications (2–100 pages and a real title or author).
- **Names**: with spaces and no release word only a bracketed year is a year
  ("Wonder Woman 1984" stays whole); `proper`/`repack` cut only before another
  release word.
- **Audiobooks** with no album take the folder over a numbered or part-like
  title tag; keyed by album artist, else by folder (disc folders dropped), never
  by the track artist. **Music** with no album artist drops a trailing
  `CD1`/`Disc 2` folder from its key.
- **`is_work`** never matches an empty title, and a generic one ("Greatest
  Hits", "Untitled", "Singles"...) only with both creators equal.
- **"Nothing" marks** include the folder, so moving a file into `Movies/` or
  `Books/` looks at it again.
- **Order**: each placed file carries `library.part`; a joining file is
  inserted before the first held file with a greater part, never re-sorting
  (a person's "play first" choice stays).
- **Service**: transient errors (`BACKEND`, `BUSY`, `INTERNAL`, `UNREACHABLE`,
  `IO`, `NOT_FOUND`) leave a file for later, retried after 30 minutes, and do
  not hold up the rest; PDFs and EPUBs wait while the documents' state cannot
  open; the pass lists only plain, present documents, recordings and films;
  its parses are not kept in memory and an EPUB's cover is read only when an
  item will use it; writes are serialised process-wide, a request's new item
  joins a work that got one meanwhile, and a join whose item was deleted is
  respected by the pass. "Add to library" fills a Word, Markdown or web page's
  item from the document as before, looks up the DOI on any shelf, and asks
  for a transcript of a recording that was made or added. `shelve_file` is
  offered only to a caller allowed Files and Library.

### After /code-review

- A film's year is the tag's, else the name's, whatever gave the title, so
  remakes stay apart; an audiobook takes its folder over a real title tag only
  for a part-like title or a short numbered chapter file (not an `.m4b`, no
  chapters, under three hours), so `Author/Book.m4b` books stay apart;
  podcast episodes join only within their show.
- A file the rules place on a shelf the library lacks or hides is marked
  `wants:<slug>` and brought back when the shelf is there and shown.
- No pass while the files folder is away; a document the pass cannot get at
  is left for later, one that will not parse is judged by its name.
- A pass re-reads a shelf older than a minute before making an item, re-reads
  the settings and the file before each one (switching off stops it), and
  never brings back a work somebody deleted: a new file of a work whose
  earlier files are placed and held by no item is marked placed.

## Service (`look`, `Catalogue`, `task`)

- `look`: PDF/EPUB → `documents.text()` (the index's cached parse), `Facts::
  Document { format, meta, pages, opening }` where opening = the text of the
  blocks on the first 5 pages, cut to 8,000 chars; EPUB cover via the same
  path `domains/library.rs::epub_cover` takes. Audio/video → `PlainCopy` +
  `extract::media::probe` (extended to return album artist, disc, show,
  season, episode, episode title, network), `Facts::Media`; cover = the
  embedded picture when it sniffs as jpeg/png/gif/webp and ≤ the cover cap.
  Anything else → `Facts::Unread`. A parse/probe failure → `Unread`.
- `Catalogue::plan`: `items_with_file(file)` non-empty → `Held` (first one).
  `How::Asked { kind: Some(k) }`: the work goes on `k` (the same matching on
  `k`), and a file the rules have no placement for gets the older
  `item_from_document` / `item_from_media` item. `How::Asked { kind: None }`
  with no placement: `shelf_for_document` / `shelf_for_media` as before.
  `How::Found` with no placement, or no such shelf in the library →
  `Nothing`. Otherwise `Join` (matching above) or `New`.
- `Catalogue::apply`: re-check `items_with_file` (a request racing the pass
  wins once); `New` → store cover (`covers::store_now`), save; `Join` → add
  the file (ordered by `order_files` with parts from the new file's `Part`
  and `part_from_name` for the files already held, only for `in_parts`
  shelves; else appended), `fill_in`, set the cover when the item has none,
  save. Mark the file: `library.catalogued` (+ `library.work` when placed)
  through `vault.update_files`. `Nothing` → mark it none. Update the cache.
- `task`: like `documents::task`: FIRST 40 s, EVERY 5 min, SOON 5 s after a
  `wake`; only with the write claim, a catalog and a library
  (`vault.supports_files()`, `vault.supports_library()`); a pass lists the
  catalog in pages (as `documents::task::each_document`), keeps what
  `considers` and `needs_look` say, newest first, at most 300 files a pass
  (the next pass carries on: woken again at once when there were more), with
  a short pause between files and a stop check; each file look → plan →
  apply in one `blocking`; then `svc.events().changed(Change::new(Kind::Item,
  Op::Created))` when anything was made, `Op::Updated` when only added.
  An error on one file is logged and that file marked none (so a damaged
  file is not retried every pass) unless the vault locked / the file could
  not be got at (then left for the next pass).

## Ownership

| Agent | Owns (edits only these) |
|---|---|
| A core rules | `crates/jatayu-core/src/library/catalogue.rs` (all bodies + unit tests) |
| B look + file | `crates/jatayu-service/src/catalogue/look.rs`, `.../catalogue/file.rs`, `crates/jatayu-service/src/extract/media/probe.rs` |
| C pass + doors | `crates/jatayu-service/src/catalogue/task.rs`, `crates/jatayu-service/src/domains/library.rs`, `crates/jatayu-service/src/documents/mod.rs` (only the `Documents for ToolDocuments` impl), `crates/jatayu-service/tests/library_from_file.rs`, new `crates/jatayu-service/tests/catalogue.rs` |
| D tool + UI + docs | `crates/jatayu-core/src/agent/tools/library.rs`, `crates/jatayu-service/src/agent/prompt.rs` (one line where library tools are described, if any), `ui/src/components/FilesSettingsPanel.svelte`, `ui/src/components/ItemDetail.svelte`, `README.md` (the Files/Library section) |

Already laid (the supervisor's, do not edit): the core module's types and
signatures, `FilesSettings::catalogue_files` (+ TS `catalogueFiles`, mock
default), `Documents::shelve` (default refuses), the service module's types
and signatures, `UserState::catalogue_wake`, the wake calls (files reconciler,
file commands, settings save), `ensure_task` in `start_refreshers`,
`covers::store_now`, the public `PODCAST_SLUG`/`MUSIC_SLUG`.

Agents run no full suites: `~/.cache/ky-checks/hcougar/agent-cargo.sh check -p
<crate>` and `agent-cargo.sh test -p <crate> --lib <filter>` (or `--test
<name>`) only, which queue behind one lock. UI: `~/.cache/ky-checks/hcougar/
agent-ui.sh`. Report anything needed outside your files instead of making it.
