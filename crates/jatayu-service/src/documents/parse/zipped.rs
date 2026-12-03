//! What the Office and OpenDocument readers share: an archive opened with
//! limits, the relationships between its parts, a document's own properties,
//! and the small builders that keep each reader short.
//!
//! A `.docx`, a `.pptx`, an `.xlsx` and an OpenDocument file are all a zip of
//! XML. The zip is somebody else's, so nothing in it is trusted: a member is
//! read only up to a cap (the size it declares is not believed), the whole
//! archive has a budget, a member that unpacks to absurdly more than it
//! weighs is refused, and a path the file names is looked up in the archive's
//! own list of names, never opened on disk.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use jatayu_core::documents::{
    DocBlock, DocBlockKind, DocChapter, DocFormat, DocMeta, DocSection, DocText,
};
use roxmltree::{Document, Node};
use zip::ZipArchive;

use super::html::{MAX_BLOCKS, Run};
use super::{ParseError, UNREADABLE, collapse, decode, escape, split_keywords, split_names};

/// The most one part of an archive may unpack to.
const MEMBER_CAP: u64 = 64 * 1024 * 1024;
/// The most all the parts read from one archive may unpack to.
const ARCHIVE_CAP: u64 = 256 * 1024 * 1024;
/// More parts than this and the file is not a document.
const MAX_ENTRIES: usize = 20_000;
/// A part bigger than this that unpacks to more than `MAX_RATIO` times its
/// weight is a bomb, not a sheet of zeros somebody meant.
const RATIO_FLOOR: u64 = 1024 * 1024;
const MAX_RATIO: u64 = 500;

const TOO_BIG: &str = "This document has a part that is too large to be read.";
const TOO_MANY: &str = "This document has too many parts to be read.";

/// An archive being read, and what it has cost so far.
pub(super) struct Archive<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    /// Each part's cleaned, lowercased name, and where it is.
    index: HashMap<String, usize>,
    bytes: u64,
}

impl<'a> Archive<'a> {
    /// Open `bytes` as a zip. `what` completes "This is not ...": the answer
    /// for a file that is no archive at all.
    pub fn open(bytes: &'a [u8], what: &str) -> Result<Self, ParseError> {
        let zip = ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| ParseError(format!("This is not {what}.")))?;
        if zip.len() > MAX_ENTRIES {
            return Err(ParseError(TOO_MANY.into()));
        }
        let mut index = HashMap::new();
        for at in 0..zip.len() {
            let name = match zip.name_for_index(at) {
                Some(Ok(name)) => name.replace('\\', "/"),
                _ => continue,
            };
            // A name that climbs out of the archive names nothing we would
            // ever ask for.
            if let Some(name) = clean_name(&name) {
                index.entry(name).or_insert(at);
            }
        }
        Ok(Self { zip, index, bytes: 0 })
    }

    /// The part `name`, unpacked. `Ok(None)` when there is no such part; an
    /// error for one that is there and too big, too tangled or damaged.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, ParseError> {
        let Some(&at) = clean_name(name).and_then(|name| self.index.get(&name)) else {
            return Ok(None);
        };
        let file = self.zip.by_index(at).map_err(|_| ParseError(UNREADABLE.into()))?;
        if file.is_dir() {
            return Ok(None);
        }
        let allowed = MEMBER_CAP.min(ARCHIVE_CAP.saturating_sub(self.bytes));
        let size = file.size();
        if size > allowed {
            return Err(ParseError(TOO_BIG.into()));
        }
        if size > RATIO_FLOOR && size / file.compressed_size().max(1) > MAX_RATIO {
            return Err(ParseError(TOO_BIG.into()));
        }
        // The declared size is not believed: stop a byte past what is allowed.
        let mut out = Vec::new();
        file.take(allowed + 1).read_to_end(&mut out).map_err(|_| ParseError(UNREADABLE.into()))?;
        if out.len() as u64 > allowed {
            return Err(ParseError(TOO_BIG.into()));
        }
        self.bytes += out.len() as u64;
        Ok(Some(out))
    }

    /// The XML part `name` as text, without a byte order mark.
    pub fn xml(&mut self, name: &str) -> Result<Option<String>, ParseError> {
        Ok(self.read(name)?.map(|bytes| {
            let text = decode(&bytes, true);
            text.trim_start_matches('\u{feff}').to_owned()
        }))
    }

    /// Like [`Archive::xml`], for a part the format cannot do without.
    pub fn required(&mut self, name: &str, what: &str) -> Result<String, ParseError> {
        self.xml(name)?.ok_or_else(|| ParseError(format!("This is not {what}.")))
    }
}

/// A part's name as the index keeps it: forward slashes, no leading slash,
/// lowercase, and `None` if it climbs above the archive's root.
fn clean_name(name: &str) -> Option<String> {
    let name = name.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            other => parts.push(other),
        }
    }
    Some(parts.join("/").to_ascii_lowercase())
}

/// XML text parsed. A file that declares a DTD is refused (roxmltree's
/// default), which is what keeps entity bombs out.
pub(super) fn dom(text: &str) -> Result<Document<'_>, ParseError> {
    Document::parse(text).map_err(|_| ParseError(UNREADABLE.into()))
}

// ---- relationships ----------------------------------------------------------

/// One entry of a part's `_rels` file.
pub(super) struct Rel {
    pub id: String,
    /// The relationship's type, a URL: what it ends with says what it is.
    pub kind: String,
    /// The part it points to, as a path from the archive's root.
    pub target: String,
}

/// The relationships of `part` ("" for the package itself), the parts they
/// point to resolved against it. Those that point outside the archive are
/// left out.
pub(super) fn rels(zip: &mut Archive<'_>, part: &str) -> Vec<Rel> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let path = match (dir.is_empty(), file.is_empty()) {
        (_, true) => "_rels/.rels".to_string(),
        (true, false) => format!("_rels/{file}.rels"),
        (false, false) => format!("{dir}/_rels/{file}.rels"),
    };
    let Ok(Some(text)) = zip.xml(&path) else { return Vec::new() };
    let Ok(doc) = dom(&text) else { return Vec::new() };
    let mut out = Vec::new();
    for node in doc.descendants().filter(|n| is_named(n, "Relationship")) {
        if node.attribute("TargetMode").is_some_and(|mode| mode.eq_ignore_ascii_case("external")) {
            continue;
        }
        let (Some(id), Some(kind), Some(target)) =
            (node.attribute("Id"), node.attribute("Type"), node.attribute("Target"))
        else {
            continue;
        };
        if let Some(target) = resolve(dir, &unescape_percent(target)) {
            out.push(Rel { id: id.to_string(), kind: kind.to_string(), target });
        }
    }
    out
}

/// The relationship whose type ends with `suffix`.
pub(super) fn rel_of_kind<'r>(rels: &'r [Rel], suffix: &str) -> Option<&'r Rel> {
    rels.iter().find(|rel| rel.kind.ends_with(suffix))
}

/// The part the package's own relationships name as its main one, else
/// `default`.
pub(super) fn main_part(zip: &mut Archive<'_>, default: &str) -> String {
    let package = rels(zip, "");
    rel_of_kind(&package, "/officeDocument")
        .map(|rel| rel.target.clone())
        .unwrap_or_else(|| default.to_string())
}

/// `target`, as a relationship in a part inside `dir` gives it, as a path
/// from the archive's root. `None` if it climbs out of the archive.
pub(super) fn resolve(dir: &str, target: &str) -> Option<String> {
    let joined = if let Some(rooted) = target.strip_prefix('/') {
        rooted.to_string()
    } else if dir.is_empty() {
        target.to_string()
    } else {
        format!("{dir}/{target}")
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// `%20` and its kind in a target, as the bytes they stand for.
fn unescape_percent(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[at] == b'%'
            && at + 2 < bytes.len()
            && let (Some(high), Some(low)) = (hex(bytes[at + 1]), hex(bytes[at + 2]))
        {
            out.push((high * 16 + low) as u8);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---- reading XML ------------------------------------------------------------

/// Whether `node` is an element whose name, without its namespace, is `name`.
pub(super) fn is_named(node: &Node<'_, '_>, name: &str) -> bool {
    node.is_element() && node.tag_name().name() == name
}

/// The attribute called `name` whatever its namespace: `w:val`, `r:id`.
pub(super) fn attr<'a>(node: &Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// `r:id`: the attribute named `id` that is in the relationships namespace.
pub(super) fn rel_id<'a>(node: &Node<'a, '_>) -> Option<&'a str> {
    node.attributes()
        .find(|a| {
            a.name() == "id" && a.namespace().is_some_and(|ns| ns.ends_with("/relationships"))
        })
        .map(|a| a.value())
}

/// The children of `node` that are elements, with a markup-compatibility
/// `AlternateContent` replaced by the children of its `Choice`, or failing
/// that its `Fallback`, and never both: a text box or a picture is written
/// twice there, once for each kind of reader.
pub(super) fn children<'a, 'i>(node: Node<'a, 'i>) -> Vec<Node<'a, 'i>> {
    let mut out = Vec::new();
    expand(node, &mut out, 0);
    out
}

fn expand<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    for child in node.children().filter(|c| c.is_element()) {
        if child.tag_name().name() == "AlternateContent" && depth < 8 {
            let chosen = child
                .children()
                .find(|c| is_named(c, "Choice"))
                .or_else(|| child.children().find(|c| is_named(c, "Fallback")));
            if let Some(chosen) = chosen {
                expand(chosen, out, depth + 1);
            }
        } else {
            out.push(child);
        }
    }
}

/// How deep any reader goes into nested elements: a legitimate document is
/// nowhere near it, and a recursion without a floor is a stack to overflow.
pub(super) const MAX_DEPTH: usize = 64;

// ---- a document's own properties ---------------------------------------------

/// What `docProps/core.xml` says: title, creator, keywords, subject,
/// description, creation date and language.
pub(super) fn core_meta(zip: &mut Archive<'_>) -> DocMeta {
    let package = rels(zip, "");
    let path = rel_of_kind(&package, "/core-properties")
        .map(|rel| rel.target.clone())
        .unwrap_or_else(|| "docProps/core.xml".to_string());
    let mut meta = DocMeta::default();
    let Ok(Some(text)) = zip.xml(&path) else { return meta };
    let Ok(doc) = dom(&text) else { return meta };
    for node in doc.root_element().children().filter(|n| n.is_element()) {
        let value = collapse(&node.text().unwrap_or_default().replace(['\u{0}', '\u{1}'], ""));
        if value.is_empty() {
            continue;
        }
        match node.tag_name().name() {
            "title" => meta.title = value,
            "creator" => meta.authors = split_names(&value),
            "keywords" => meta.subjects = split_keywords(&value),
            "subject" => {
                for word in split_keywords(&value) {
                    if !meta.subjects.contains(&word) {
                        meta.subjects.push(word);
                    }
                }
            }
            "description" => meta.description = value,
            "created" => meta.published = value,
            "language" => meta.language = value,
            _ => {}
        }
    }
    meta
}

// ---- building ---------------------------------------------------------------

/// Blocks in reading order, up to the limit every reader keeps to.
#[derive(Default)]
pub(super) struct Flow {
    pub blocks: Vec<DocBlock>,
    /// The limit was reached and the rest left unread.
    pub capped: bool,
}

impl Flow {
    pub fn full(&mut self) -> bool {
        if self.blocks.len() >= MAX_BLOCKS {
            self.capped = true;
        }
        self.capped
    }

    pub fn push(&mut self, block: DocBlock) {
        if !self.full() {
            self.blocks.push(block);
        }
    }

    /// What `run` has gathered, as a block of `kind` (if it has words).
    pub fn run(&mut self, run: &mut Run, kind: DocBlockKind, level: u8) {
        for block in run.take_blocks(kind, level) {
            self.push(block);
        }
    }

    /// A heading of `level` with `text` for its words.
    pub fn heading(&mut self, level: u8, text: &str) {
        self.push(DocBlock {
            kind: DocBlockKind::Heading,
            level,
            text: text.to_string(),
            html: escape(text),
            ..DocBlock::default()
        });
    }
}

/// `text` added to `run`, in strong and emphasis if asked. The whitespace at
/// either end is left outside the tags, so a bold word is bold and its
/// neighbours' spaces are not.
pub(super) fn words(run: &mut Run, text: &str, bold: bool, italic: bool) {
    let trimmed = text.trim();
    if trimmed.is_empty() || !(bold || italic) {
        run.text(text);
        return;
    }
    if text.starts_with(char::is_whitespace) {
        run.text(" ");
    }
    if bold {
        run.open("strong");
    }
    if italic {
        run.open("em");
    }
    run.text(trimmed);
    if italic {
        run.close("em");
    }
    if bold {
        run.close("strong");
    }
    if text.ends_with(char::is_whitespace) {
        run.text(" ");
    }
}

/// A row of cells as one paragraph: the words joined by ` | `. `None` when
/// every cell is empty. Each cell is its plain text and its html.
pub(super) fn row_block(cells: &[(String, String)]) -> Option<DocBlock> {
    if cells.iter().all(|(text, _)| text.is_empty()) {
        return None;
    }
    let join = |pick: fn(&(String, String)) -> &str| {
        cells.iter().map(pick).collect::<Vec<_>>().join(" | ")
    };
    Some(DocBlock {
        kind: DocBlockKind::Paragraph,
        text: join(|cell| &cell.0),
        html: join(|cell| &cell.1),
        ..DocBlock::default()
    })
}

/// A cell's or a name's words made safe to put in a sentence: whitespace
/// folded, control characters gone, and no longer than `limit` characters.
pub(super) fn tidy(text: &str, limit: usize) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control() || c.is_whitespace()).collect();
    let clean = collapse(&clean);
    if clean.chars().count() > limit {
        let cut: String = clean.chars().take(limit).collect();
        format!("{cut}...")
    } else {
        clean
    }
}

/// The whole of a document as one chapter, if it has any blocks.
pub(super) fn one_chapter(doc: &mut DocText) {
    if !doc.blocks.is_empty() {
        doc.chapters.push(DocChapter {
            first_block: 0,
            blocks: doc.blocks.len() as u32,
            href: String::new(),
        });
    }
}

/// The ending every flowing document has: its blocks and warnings put in,
/// one chapter, the headings for contents, made-up pages.
pub(super) fn flowing(format: DocFormat, meta: DocMeta, flow: Flow, empty: &str) -> DocText {
    let mut doc = DocText::new(format);
    doc.meta = meta;
    if flow.capped {
        doc.warnings.push(format!(
            "This document is very long; only the first {MAX_BLOCKS} blocks were read."
        ));
    }
    doc.blocks = flow.blocks;
    if doc.blocks.is_empty() {
        doc.warnings.push(empty.to_string());
    }
    one_chapter(&mut doc);
    super::finish_flow(&mut doc);
    doc
}

/// A deck: a page, a level-1 section and a chapter for each slide.
#[derive(Default)]
pub(super) struct Slides {
    pub flow: Flow,
    sections: Vec<DocSection>,
    chapters: Vec<DocChapter>,
    count: u32,
}

impl Slides {
    /// Begin the next slide: its heading is in place (its words are set when
    /// the title is known) and its number is the one returned. `None` when
    /// the document has no room for more.
    pub fn begin(&mut self) -> Option<usize> {
        if self.flow.full() {
            return None;
        }
        self.count += 1;
        let start = self.flow.blocks.len();
        self.flow.blocks.push(DocBlock {
            kind: DocBlockKind::Heading,
            level: 1,
            ..DocBlock::default()
        });
        Some(start)
    }

    /// The slide that began at block `start` is done: it is called "Slide N:
    /// title", or "Slide N" without one.
    pub fn end(&mut self, start: usize, title: &str) {
        let mut title = tidy(title, 300);
        // A slide drawn without a title placeholder -- as some programs
        // export one -- is named by its first line, when that is a short
        // paragraph of its own: it is what the slide says at the top.
        if title.is_empty()
            && let Some(first) = self.flow.blocks.get(start + 1)
            && first.kind == DocBlockKind::Paragraph
            && !first.text.trim().is_empty()
            && !first.text.contains('\n')
            && first.text.chars().count() <= 80
        {
            title = first.text.trim().to_string();
            self.flow.blocks.remove(start + 1);
        }
        let name = if title.is_empty() {
            format!("Slide {}", self.count)
        } else {
            format!("Slide {}: {title}", self.count)
        };
        let blocks = &mut self.flow.blocks;
        blocks[start].html = escape(&name);
        blocks[start].text = name.clone();
        for block in &mut blocks[start..] {
            block.page = self.count;
        }
        self.sections.push(DocSection {
            title: name,
            level: 1,
            page: self.count,
            block: start as u32,
            parent: None,
            at_ms: None,
        });
        self.chapters.push(DocChapter {
            first_block: start as u32,
            blocks: (blocks.len() - start) as u32,
            href: String::new(),
        });
    }

    pub fn finish(self, format: DocFormat, meta: DocMeta) -> DocText {
        let mut doc = DocText::new(format);
        doc.meta = meta;
        if self.flow.capped {
            doc.warnings.push(format!(
                "This presentation is very long; only the first {} slides were read.",
                self.count
            ));
        }
        doc.pages = self.count;
        doc.blocks = self.flow.blocks;
        doc.sections = self.sections;
        doc.chapters = self.chapters;
        if doc.blocks.is_empty() {
            doc.warnings.push("This presentation has no slides in it.".into());
        }
        doc.link_sections();
        doc
    }
}

#[cfg(test)]
pub(super) mod fixtures {
    use std::io::Write;

    use zip::write::SimpleFileOptions;

    /// A zip of `parts` (name, content), built in memory.
    pub fn zipped(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
            for (name, content) in parts {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::zipped;
    use super::*;

    #[test]
    fn a_path_is_resolved_against_its_part_and_never_leaves_the_archive() {
        assert_eq!(resolve("ppt", "slides/slide1.xml").as_deref(), Some("ppt/slides/slide1.xml"));
        assert_eq!(
            resolve("ppt/slides", "../notesSlides/n.xml").as_deref(),
            Some("ppt/notesSlides/n.xml")
        );
        assert_eq!(resolve("ppt", "/docProps/core.xml").as_deref(), Some("docProps/core.xml"));
        assert_eq!(resolve("", "a/./b").as_deref(), Some("a/b"));
        assert_eq!(resolve("ppt", "../../etc/passwd"), None);
        assert_eq!(unescape_percent("my%20slides.xml"), "my slides.xml");
        assert_eq!(unescape_percent("100%"), "100%");
    }

    #[test]
    fn parts_are_found_by_a_cleaned_name_and_capped() {
        let bytes = zipped(&[("Word/Document.xml", "<a/>"), ("../evil.xml", "<b/>")]);
        let mut zip = Archive::open(&bytes, "a thing").unwrap();
        assert!(zip.read("WORD/document.xml").unwrap().is_some());
        assert_eq!(zip.xml("/word\\document.xml").unwrap().as_deref(), Some("<a/>"));
        assert!(zip.read("evil.xml").unwrap().is_none());
        assert!(zip.read("../evil.xml").unwrap().is_none());
        assert!(zip.read("missing.xml").unwrap().is_none());
        assert!(Archive::open(b"not a zip", "a thing").is_err());
    }

    #[test]
    fn a_part_that_unpacks_to_far_more_than_it_weighs_is_refused() {
        let zeros = "0".repeat(4 * 1024 * 1024);
        let mut zip_bytes = Vec::new();
        {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut zip_bytes));
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("stored.xml", stored).unwrap();
            zip.write_all(zeros.as_bytes()).unwrap();
            zip.start_file("packed.xml", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(zeros.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        let mut zip = Archive::open(&zip_bytes, "a thing").unwrap();
        assert_eq!(zip.read("stored.xml").unwrap().unwrap().len(), zeros.len());
        assert!(zip.read("packed.xml").is_err());
    }

    #[test]
    fn alternate_content_is_read_once() {
        let xml = r#"<root xmlns:mc="m"><mc:AlternateContent><mc:Choice><a/></mc:Choice><mc:Fallback><b/></mc:Fallback></mc:AlternateContent><c/></root>"#;
        let doc = dom(xml).unwrap();
        let names: Vec<&str> =
            children(doc.root_element()).iter().map(|n| n.tag_name().name()).collect();
        assert_eq!(names, ["a", "c"]);
    }

    #[test]
    fn words_keep_their_spaces_outside_the_emphasis() {
        let mut run = Run::default();
        words(&mut run, "a ", false, false);
        words(&mut run, " bold ", true, false);
        words(&mut run, "end", false, false);
        let blocks = run.take_blocks(DocBlockKind::Paragraph, 0);
        assert_eq!(blocks[0].text, "a bold end");
        assert_eq!(blocks[0].html, "a <strong>bold</strong> end");
    }

    #[test]
    fn a_row_is_its_cells_joined() {
        let cells = [("a".to_string(), "a".to_string()), ("b<".to_string(), "b&lt;".to_string())];
        let block = row_block(&cells).unwrap();
        assert_eq!((block.text.as_str(), block.html.as_str()), ("a | b<", "a | b&lt;"));
        assert!(row_block(&[(String::new(), String::new())]).is_none());
        assert_eq!(tidy("a\u{0}\n b", 10), "a b");
        assert_eq!(tidy("abcdef", 3), "abc...");
    }
}
