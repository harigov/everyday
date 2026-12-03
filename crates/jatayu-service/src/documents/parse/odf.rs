//! OpenDocument: text, presentations and spreadsheets. See
//! `docs/plans/extraction.md`.
//!
//! `content.xml` holds the words and `meta.xml` what the document says about
//! itself. A text document is read like a Word one: `text:h` is a heading at
//! its outline level, `text:p` a paragraph (a list item inside a list), a
//! table row is one paragraph of its cells joined by ` | `, a text frame is
//! read after the paragraph it is anchored in, notes at the end under a
//! heading "Notes". A presentation is a page and a section per `draw:page`,
//! "Slide N: Title", with its speaker notes after. A spreadsheet is a section
//! per sheet, read with the limits of [`super::xlsx`].

use std::collections::HashMap;

use jatayu_core::documents::{DocBlockKind, DocFormat, DocMeta, DocText};
use roxmltree::Node;

use super::html::Run;
use super::xlsx::{Book, MAX_ROWS, Sheet};
use super::zipped::{
    Archive, Flow, MAX_DEPTH, Slides, attr, children, dom, flowing, is_named, row_block, tidy,
    words,
};
use super::{ParseError, collapse, split_keywords, split_names};

const EMPTY: &str = "This document has no text in it.";

/// An `.odt`.
pub fn parse_text(bytes: &[u8]) -> Result<DocText, ParseError> {
    let (mut zip, content) = open(bytes, "text", "an OpenDocument text document")?;
    let doc = dom(&content)?;
    let styles = styles_of(&doc);
    // Named styles live in `styles.xml`; what a converter writes into
    // `content.xml` is often an automatic style whose parent is "Heading 1".
    let named = zip.xml("styles.xml").ok().flatten().unwrap_or_default();
    let named = dom(&named).ok();
    let headings = heading_styles(&doc, named.as_ref());
    let mut flow = Flow::default();
    let mut read =
        Read { styles: &styles, headings: &headings, flow: &mut flow, notes: Vec::new() };
    if let Some(text) = body(&doc, "text") {
        read.blocks(text, false, 0);
    }
    let notes = std::mem::take(&mut read.notes);
    if !notes.is_empty() {
        let before = read.flow.blocks.len();
        read.flow.heading(1, "Notes");
        for note in notes {
            read.blocks(note, false, 0);
        }
        if read.flow.blocks.len() == before + 1 {
            read.flow.blocks.truncate(before);
        }
    }
    let meta = meta_of(&mut zip);
    Ok(flowing(DocFormat::Odt, meta, flow, EMPTY))
}

/// An `.odp`: one page per slide.
pub fn parse_presentation(bytes: &[u8]) -> Result<DocText, ParseError> {
    let (mut zip, content) = open(bytes, "presentation", "an OpenDocument presentation")?;
    let doc = dom(&content)?;
    let styles = styles_of(&doc);
    let no_headings = HashMap::new();
    let mut slides = Slides::default();
    if let Some(deck) = body(&doc, "presentation") {
        for page in deck.children().filter(|n| is_named(n, "page")) {
            let Some(start) = slides.begin() else { break };
            let mut read = Read {
                styles: &styles,
                headings: &no_headings,
                flow: &mut slides.flow,
                notes: Vec::new(),
            };
            let mut title = String::new();
            for child in children(page) {
                read.shape(child, &mut title, 0);
            }
            if let Some(notes) = page.children().find(|n| is_named(n, "notes")) {
                let at = read.flow.blocks.len();
                read.flow.heading(3, "Speaker notes");
                for frame in children(notes) {
                    // The notes placeholder; or, from a program that writes
                    // none, any plain text frame on the notes page.
                    if is_named(&frame, "frame")
                        && matches!(attr(&frame, "class"), Some("notes") | None)
                    {
                        read.blocks(frame, false, 0);
                    }
                }
                if read.flow.blocks.len() == at + 1 {
                    read.flow.blocks.truncate(at);
                }
            }
            slides.end(start, &title);
        }
    }
    let meta = meta_of(&mut zip);
    Ok(slides.finish(DocFormat::Odp, meta))
}

/// An `.ods`: one section per sheet.
pub fn parse_spreadsheet(bytes: &[u8]) -> Result<DocText, ParseError> {
    let (mut zip, content) = open(bytes, "spreadsheet", "an OpenDocument spreadsheet")?;
    let doc = dom(&content)?;
    let styles = HashMap::new();
    let mut book = Book::new(DocFormat::Ods);
    if let Some(sheets) = body(&doc, "spreadsheet") {
        for table in sheets.children().filter(|n| is_named(n, "table")) {
            if attr(&table, "display") == Some("false") {
                book.hidden_sheet();
                continue;
            }
            if book.full() {
                break;
            }
            let mut sheet = Sheet::begin(&mut book, attr(&table, "name").unwrap_or("Sheet"));
            let mut flow = Flow::default();
            let mut read = Read {
                styles: &styles,
                headings: &HashMap::new(),
                flow: &mut flow,
                notes: Vec::new(),
            };
            read.sheet_rows(table, &mut sheet, 0);
            sheet.finish();
        }
    }
    let meta = meta_of(&mut zip);
    Ok(book.finish(meta))
}

/// The archive and its `content.xml`, if this is a document of `kind`.
fn open<'a>(bytes: &'a [u8], kind: &str, what: &str) -> Result<(Archive<'a>, String), ParseError> {
    let mut zip = Archive::open(bytes, what)?;
    if let Ok(Some(mime)) = zip.read("mimetype") {
        let mime = String::from_utf8_lossy(&mime).to_ascii_lowercase();
        if !mime.contains("opendocument") || !mime.contains(kind) {
            return Err(ParseError(format!("This is not {what}.")));
        }
    }
    let content = zip.required("content.xml", what)?;
    Ok((zip, content))
}

/// `office:body/office:<kind>`.
fn body<'a, 'i>(doc: &'a roxmltree::Document<'i>, kind: &str) -> Option<Node<'a, 'i>> {
    doc.root_element()
        .children()
        .find(|n| is_named(n, "body"))
        .and_then(|b| b.children().find(|n| is_named(n, kind)))
}

/// What `meta.xml` says: title, creator, subject and keywords, description,
/// language and creation date.
fn meta_of(zip: &mut Archive<'_>) -> DocMeta {
    let mut meta = DocMeta::default();
    let Ok(Some(text)) = zip.xml("meta.xml") else { return meta };
    let Ok(doc) = dom(&text) else { return meta };
    let Some(section) = doc.descendants().find(|n| is_named(n, "meta")) else { return meta };
    let mut initial = String::new();
    for node in section.children().filter(|n| n.is_element()) {
        let value = collapse(node.text().unwrap_or_default());
        if value.is_empty() {
            continue;
        }
        match node.tag_name().name() {
            "title" => meta.title = value,
            "creator" => meta.authors = split_names(&value),
            "initial-creator" => initial = value,
            "subject" => {
                for word in split_keywords(&value) {
                    if !meta.subjects.contains(&word) {
                        meta.subjects.push(word);
                    }
                }
            }
            "keyword" => {
                for word in split_keywords(&value) {
                    if !meta.subjects.contains(&word) {
                        meta.subjects.push(word);
                    }
                }
            }
            "description" => meta.description = value,
            "language" => meta.language = value,
            "creation-date" => meta.published = value,
            _ => {}
        }
    }
    if meta.authors.is_empty() {
        meta.authors = split_names(&initial);
    }
    meta
}

/// Which character styles are bold and italic: `(bold, italic)` by name, out
/// of the document's automatic styles.
fn styles_of(doc: &roxmltree::Document<'_>) -> HashMap<String, (bool, bool)> {
    let mut out = HashMap::new();
    for style in doc.descendants().filter(|n| is_named(n, "style")) {
        let Some(name) = attr(&style, "name") else { continue };
        let Some(props) = style.children().find(|n| is_named(n, "text-properties")) else {
            continue;
        };
        let bold = attr(&props, "font-weight")
            .is_some_and(|w| w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
        let italic = attr(&props, "font-style").is_some_and(|s| matches!(s, "italic" | "oblique"));
        if bold || italic {
            out.insert(name.to_string(), (bold, italic));
        }
    }
    out
}

/// The paragraph styles that make a paragraph a heading, with its level: one
/// named "Heading N", or with a default outline level, or "Title" (a top
/// heading), and any style -- an automatic one a converter wrote, say --
/// whose parent, or its parent's parent, is one of those. A `text:h` says its
/// level itself; this is for the `text:p` that is a heading by its style.
fn heading_styles(
    content: &roxmltree::Document<'_>,
    named: Option<&roxmltree::Document<'_>>,
) -> HashMap<String, u8> {
    let mut own: HashMap<String, u8> = HashMap::new();
    let mut parent: HashMap<String, String> = HashMap::new();
    for doc in std::iter::once(content).chain(named) {
        for style in doc.descendants().filter(|n| is_named(n, "style")) {
            if attr(&style, "family") != Some("paragraph") {
                continue;
            }
            let Some(name) = attr(&style, "name") else { continue };
            if let Some(up) = attr(&style, "parent-style-name") {
                parent.insert(name.to_string(), up.to_string());
            }
            let shown = attr(&style, "display-name").unwrap_or(name).replace("_20_", " ");
            let level = attr(&style, "default-outline-level")
                .and_then(|v| v.parse::<u8>().ok())
                .or_else(|| shown.strip_prefix("Heading ").and_then(|n| n.trim().parse().ok()))
                .or_else(|| (shown == "Title").then_some(1));
            if let Some(level) = level.filter(|l| *l > 0) {
                own.insert(name.to_string(), level.min(6));
            }
        }
    }
    let mut out = HashMap::new();
    for name in parent.keys().chain(own.keys()) {
        let mut at = name.as_str();
        // A chain of parents is short; a loop in a hostile file is cut off.
        for _ in 0..16 {
            if let Some(level) = own.get(at) {
                out.insert(name.clone(), *level);
                break;
            }
            match parent.get(at) {
                Some(up) => at = up,
                None => break,
            }
        }
    }
    out
}

/// Number-of attribute, at least one and no more than a million: what a file
/// says it repeats is not believed past what could be real.
fn repeats(node: &Node<'_, '_>, name: &str) -> usize {
    attr(node, name).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 1_000_000)
}

struct Read<'s, 'f, 'a, 'i> {
    styles: &'s HashMap<String, (bool, bool)>,
    /// Paragraph styles that make a paragraph a heading: see [`heading_styles`].
    headings: &'s HashMap<String, u8>,
    flow: &'f mut Flow,
    /// The notes met so far, to be read at the end.
    notes: Vec<Node<'a, 'i>>,
}

impl<'a, 'i> Read<'_, '_, 'a, 'i> {
    /// The blocks inside `node`, in order. `list` says it is inside a list,
    /// so a paragraph is a list item.
    fn blocks(&mut self, node: Node<'a, 'i>, list: bool, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for child in children(node) {
            if self.flow.full() {
                return;
            }
            match child.tag_name().name() {
                "h" => {
                    let level = attr(&child, "outline-level")
                        .and_then(|v| v.parse::<u8>().ok())
                        .unwrap_or(1)
                        .clamp(1, 6);
                    self.paragraph(child, DocBlockKind::Heading, level, depth);
                }
                "p" => {
                    let heading = (!list)
                        .then(|| attr(&child, "style-name").and_then(|s| self.headings.get(s)))
                        .flatten();
                    match heading {
                        Some(level) => self.paragraph(child, DocBlockKind::Heading, *level, depth),
                        None => {
                            let kind =
                                if list { DocBlockKind::ListItem } else { DocBlockKind::Paragraph };
                            self.paragraph(child, kind, 0, depth);
                        }
                    }
                }
                "list" => {
                    for item in child
                        .children()
                        .filter(|n| is_named(n, "list-item") || is_named(n, "list-header"))
                    {
                        self.blocks(item, true, depth + 1);
                    }
                }
                "table" => self.table(child, depth),
                // Holders: a section, a frame and the text box in it, a group.
                "section" | "frame" | "text-box" | "g" | "custom-shape" => {
                    self.blocks(child, list, depth + 1)
                }
                // An index repeats what is elsewhere; tracked changes and
                // comments are not the document's words.
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, node: Node<'a, 'i>, kind: DocBlockKind, level: u8, depth: usize) {
        let mut run = if kind == DocBlockKind::Heading { Run::flat() } else { Run::default() };
        let mut frames = Vec::new();
        self.inline(node, &mut run, &mut frames, (false, false), depth);
        self.flow.run(&mut run, kind, level);
        for frame in frames {
            self.blocks(frame, false, depth + 1);
        }
    }

    /// The words of a paragraph, or of anything inside one. A frame met on
    /// the way is set aside in `frames`; a note is kept for the end.
    fn inline(
        &mut self,
        node: Node<'a, 'i>,
        run: &mut Run,
        frames: &mut Vec<Node<'a, 'i>>,
        (bold, italic): (bool, bool),
        depth: usize,
    ) {
        if depth > MAX_DEPTH {
            return;
        }
        for child in node.children() {
            if child.is_text() {
                words(run, child.text().unwrap_or_default(), bold, italic);
                continue;
            }
            if !child.is_element() {
                continue;
            }
            match child.tag_name().name() {
                "s" | "tab" => run.text(" "),
                "line-break" => run.line_break(),
                "span" => {
                    let (b, i) = attr(&child, "style-name")
                        .and_then(|name| self.styles.get(name))
                        .copied()
                        .unwrap_or_default();
                    self.inline(child, run, frames, (bold || b, italic || i), depth + 1);
                }
                "note" => {
                    if let Some(note) = child.children().find(|n| is_named(n, "note-body")) {
                        self.notes.push(note);
                    }
                }
                "frame" | "custom-shape" | "g" => frames.push(child),
                "annotation" | "annotation-end" | "tracked-changes" | "note-citation" => {}
                _ => self.inline(child, run, frames, (bold, italic), depth + 1),
            }
        }
    }

    fn table(&mut self, table: Node<'a, 'i>, depth: usize) {
        let mut rows = Vec::new();
        rows_of(table, &mut rows, 0);
        for row in rows {
            let cells: Vec<(String, String)> = row
                .children()
                .filter(|n| is_named(n, "table-cell"))
                .map(|cell| self.cell(cell, depth))
                .filter(|(text, _)| !text.is_empty())
                .collect();
            if let Some(block) = row_block(&cells) {
                self.flow.push(block);
            }
            if self.flow.full() {
                return;
            }
        }
    }

    /// A cell's words as one line, with whatever is nested in it.
    fn cell(&mut self, cell: Node<'a, 'i>, depth: usize) -> (String, String) {
        let mut run = Run::flat();
        self.cell_words(cell, &mut run, depth);
        match run.take_blocks(DocBlockKind::Paragraph, 0).into_iter().next() {
            Some(block) => (block.text, block.html),
            None => (String::new(), String::new()),
        }
    }

    fn cell_words(&mut self, node: Node<'a, 'i>, run: &mut Run, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for child in node.children().filter(|n| n.is_element()) {
            match child.tag_name().name() {
                "p" | "h" => {
                    let mut ignored = Vec::new();
                    self.inline(child, run, &mut ignored, (false, false), depth + 1);
                    run.line_break();
                }
                "annotation" | "tracked-changes" => {}
                _ => self.cell_words(child, run, depth + 1),
            }
        }
    }

    /// One shape on a slide: its title, or its words as blocks, or nothing if
    /// it is the page number, a footer or the date.
    fn shape(&mut self, shape: Node<'a, 'i>, title: &mut String, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match shape.tag_name().name() {
            "g" => {
                for child in children(shape) {
                    self.shape(child, title, depth + 1);
                }
            }
            "frame" | "custom-shape" => match attr(&shape, "class").unwrap_or_default() {
                "title" if title.is_empty() => {
                    let mut run = Run::flat();
                    self.cell_words(shape, &mut run, 0);
                    *title = run.plain().to_string();
                }
                "page-number" | "footer" | "date-time" | "header" | "page" | "handout"
                | "notes" => {}
                _ => self.blocks(shape, false, depth + 1),
            },
            _ => {}
        }
    }

    /// The rows of a sheet, each handed to `sheet`; false from it stops the
    /// reading.
    fn sheet_rows(&mut self, node: Node<'a, 'i>, sheet: &mut Sheet<'_>, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return true;
        }
        for child in node.children().filter(|n| n.is_element()) {
            match child.tag_name().name() {
                "table-header-rows" | "table-rows" | "table-row-group" => {
                    if !self.sheet_rows(child, sheet, depth + 1) {
                        return false;
                    }
                }
                "table-row" => {
                    let times = repeats(&child, "number-rows-repeated");
                    let cells = self.sheet_cells(child, depth);
                    if cells.iter().all(|cell| cell.is_empty()) {
                        continue;
                    }
                    for _ in 0..times.min(MAX_ROWS + 1) {
                        if !sheet.row(cells.clone()) {
                            return false;
                        }
                    }
                }
                _ => {}
            }
        }
        true
    }

    /// A row's cells. A run of empty ones is only counted, and a repeated cell
    /// with something in it is written out as often as it repeats, up to the
    /// width a sheet is read to.
    fn sheet_cells(&mut self, row: Node<'a, 'i>, depth: usize) -> Vec<String> {
        let mut cells: Vec<String> = Vec::new();
        let mut column = 0usize;
        for cell in row
            .children()
            .filter(|n| is_named(n, "table-cell") || is_named(n, "covered-table-cell"))
        {
            let times = repeats(&cell, "number-columns-repeated");
            let (text, _) = self.cell(cell, depth);
            // Cut once, before the repeats, so a huge cell is not copied whole
            // for each column it repeats over.
            let text = tidy(&text, 2000);
            if !text.is_empty() {
                cells.resize(column, String::new());
                let room = (super::xlsx::MAX_COLS + 1).saturating_sub(column);
                for _ in 0..times.min(room) {
                    cells.push(text.clone());
                }
            }
            column = column.saturating_add(times);
            if column > super::xlsx::MAX_COLS + 1 {
                break;
            }
        }
        cells
    }
}

/// The `table:table-row`s of a table, through the groups they may be in.
fn rows_of<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for child in node.children().filter(|n| n.is_element()) {
        match child.tag_name().name() {
            "table-row" => out.push(child),
            "table-header-rows" | "table-rows" | "table-row-group" => {
                rows_of(child, out, depth + 1)
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::zipped::fixtures::zipped;
    use super::*;

    const NS: &str = r#"xmlns:office="o" xmlns:text="t" xmlns:table="tb" xmlns:draw="d" xmlns:style="s" xmlns:fo="f" xmlns:presentation="p" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="m""#;

    fn package(kind: &str, mime: &str, inside: &str, meta: &str) -> Vec<u8> {
        let content = format!(
            r#"<office:document-content {NS}><office:automatic-styles>
                 <style:style style:name="T1"><style:text-properties fo:font-weight="bold"/></style:style>
                 <style:style style:name="T2"><style:text-properties fo:font-style="italic"/></style:style>
               </office:automatic-styles><office:body><office:{kind}>{inside}</office:{kind}></office:body></office:document-content>"#
        );
        let meta = format!(
            r#"<office:document-meta {NS}><office:meta>{meta}</office:meta></office:document-meta>"#
        );
        zipped(&[("mimetype", mime), ("content.xml", &content), ("meta.xml", &meta)])
    }

    #[test]
    fn a_huge_repeated_cell_is_cut_once_not_copied_whole_per_repeat() {
        let big = "word ".repeat(200_000);
        let inside = format!(
            r#"<table:table table:name="S"><table:table-row table:number-rows-repeated="1000000"><table:table-cell table:number-columns-repeated="3"><text:p>{big}</text:p></table:table-cell></table:table-row></table:table>"#
        );
        let doc = parse_spreadsheet(&package(
            "spreadsheet",
            "application/vnd.oasis.opendocument.spreadsheet",
            &inside,
            "",
        ))
        .unwrap();
        assert!(doc.blocks.iter().all(|b| b.text.len() < 7000));
        assert!(doc.warnings.iter().any(|w| w.contains("10000 rows")), "{:?}", doc.warnings);
    }

    #[test]
    fn text_has_headings_lists_tables_frames_and_notes() {
        let inside = r#"
          <text:h text:outline-level="2">Plans</text:h>
          <text:p>Some <text:span text:style-name="T1">bold</text:span><text:s/><text:span text:style-name="T2">slanted</text:span>
             <text:line-break/>after<text:note><text:note-citation>1</text:note-citation><text:note-body><text:p>Footnote words</text:p></text:note-body></text:note></text:p>
          <text:list><text:list-item><text:p>one</text:p></text:list-item><text:list-item><text:p>two</text:p></text:list-item></text:list>
          <table:table><table:table-header-rows><table:table-row><table:table-cell><text:p>Name</text:p></table:table-cell><table:table-cell><text:p>Qty</text:p></table:table-cell></table:table-row></table:table-header-rows>
            <table:table-row><table:table-cell><text:p>Tea</text:p></table:table-cell><table:table-cell><text:p>4</text:p></table:table-cell></table:table-row></table:table>
          <text:p>Anchor<draw:frame><draw:text-box><text:p>In a frame</text:p></draw:text-box></draw:frame></text:p>
          <text:table-of-content><text:index-body><text:p>Contents again</text:p></text:index-body></text:table-of-content>
          <text:tracked-changes><text:changed-region><text:p>deleted</text:p></text:changed-region></text:tracked-changes>"#;
        let meta = r#"<dc:title>My Notes</dc:title><dc:creator>Ada Lovelace</dc:creator><meta:keyword>engines</meta:keyword><meta:keyword>notes</meta:keyword><dc:language>en-US</dc:language><meta:creation-date>2024-05-01T10:00:00</meta:creation-date><dc:description>About it</dc:description>"#;
        let doc =
            parse_text(&package("text", "application/vnd.oasis.opendocument.text", inside, meta))
                .unwrap();
        let shown: Vec<(DocBlockKind, u8, &str)> =
            doc.blocks.iter().map(|b| (b.kind, b.level, b.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DocBlockKind::Heading, 2, "Plans"),
                (DocBlockKind::Paragraph, 0, "Some bold slanted\nafter"),
                (DocBlockKind::ListItem, 0, "one"),
                (DocBlockKind::ListItem, 0, "two"),
                (DocBlockKind::Paragraph, 0, "Name | Qty"),
                (DocBlockKind::Paragraph, 0, "Tea | 4"),
                (DocBlockKind::Paragraph, 0, "Anchor"),
                (DocBlockKind::Paragraph, 0, "In a frame"),
                (DocBlockKind::Heading, 1, "Notes"),
                (DocBlockKind::Paragraph, 0, "Footnote words"),
            ]
        );
        assert_eq!(doc.blocks[1].html, "Some <strong>bold</strong> <em>slanted</em><br>after");
        assert_eq!(doc.meta.title, "My Notes");
        assert_eq!(doc.meta.authors, ["Ada Lovelace"]);
        assert_eq!(doc.meta.subjects, ["engines", "notes"]);
        assert_eq!(doc.meta.language, "en-US");
        assert_eq!(doc.meta.published, "2024-05-01T10:00:00");
        assert_eq!(doc.format, DocFormat::Odt);
        assert_eq!(doc.sections.len(), 2);
    }

    #[test]
    fn a_presentation_is_a_page_and_a_section_per_slide_with_its_notes() {
        let inside = r#"
          <draw:page><draw:frame presentation:class="title"><draw:text-box><text:p>Welcome</text:p></draw:text-box></draw:frame>
            <draw:frame presentation:class="outline"><draw:text-box><text:list><text:list-item><text:p>First</text:p></text:list-item></text:list></draw:text-box></draw:frame>
            <draw:frame presentation:class="page-number"><draw:text-box><text:p>1</text:p></draw:text-box></draw:frame>
            <presentation:notes><draw:frame presentation:class="page"><draw:image/></draw:frame><draw:frame presentation:class="notes"><draw:text-box><text:p>Say hi</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>
          <draw:page><draw:frame><draw:text-box><text:p>No title here</text:p></draw:text-box></draw:frame></draw:page>"#;
        let doc = parse_presentation(&package(
            "presentation",
            "application/vnd.oasis.opendocument.presentation",
            inside,
            "",
        ))
        .unwrap();
        let shown: Vec<(DocBlockKind, u8, u32, &str)> =
            doc.blocks.iter().map(|b| (b.kind, b.level, b.page, b.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DocBlockKind::Heading, 1, 1, "Slide 1: Welcome"),
                (DocBlockKind::ListItem, 0, 1, "First"),
                (DocBlockKind::Heading, 3, 1, "Speaker notes"),
                (DocBlockKind::Paragraph, 0, 1, "Say hi"),
                // No title frame: its first short line names it.
                (DocBlockKind::Heading, 1, 2, "Slide 2: No title here"),
            ]
        );
        assert_eq!(doc.pages, 2);
        assert_eq!(doc.sections.len(), 2);
        assert_eq!(doc.chapters.len(), 2);
        assert_eq!(doc.format, DocFormat::Odp);
    }

    #[test]
    fn a_spreadsheet_expands_repeats_only_where_there_is_something() {
        let inside = r#"
          <table:table table:name="Budget">
            <table:table-row><table:table-cell><text:p>Item</text:p></table:table-cell><table:table-cell table:number-columns-repeated="1000000"/></table:table-row>
            <table:table-row table:number-rows-repeated="1048000"><table:table-cell table:number-columns-repeated="16384"/></table:table-row>
            <table:table-row><table:table-cell/><table:table-cell><text:p>gap</text:p></table:table-cell><table:table-cell table:number-columns-repeated="2"><text:p>x</text:p></table:table-cell></table:table-row>
            <table:table-row table:number-rows-repeated="3"><table:table-cell><text:p>r</text:p></table:table-cell></table:table-row>
          </table:table>
          <table:table table:name="Old" table:display="false"><table:table-row><table:table-cell><text:p>hidden</text:p></table:table-cell></table:table-row></table:table>
          <table:table table:name="Empty"><table:table-row><table:table-cell/></table:table-row></table:table>"#;
        let doc = parse_spreadsheet(&package(
            "spreadsheet",
            "application/vnd.oasis.opendocument.spreadsheet",
            inside,
            "",
        ))
        .unwrap();
        let shown: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(shown, ["Budget", "Item", " | gap | x | x", "r", "r", "r"]);
        assert_eq!(doc.sections.len(), 1);
        assert_eq!(doc.format, DocFormat::Ods);
        assert!(doc.warnings.iter().any(|w| w.contains("hidden")));
    }

    #[test]
    fn the_wrong_kind_of_file_is_refused() {
        let text = package("text", "application/vnd.oasis.opendocument.text", "", "");
        assert!(parse_presentation(&text).is_err());
        assert!(parse_spreadsheet(&text).is_err());
        assert!(parse_text(&zipped(&[("hello.txt", "hi")])).is_err());
        assert!(parse_text(b"plain").is_err());
        let empty = parse_text(&text).unwrap();
        assert!(empty.blocks.is_empty());
        assert_eq!(empty.warnings, [EMPTY]);
    }

    #[test]
    fn markup_in_the_words_stays_words() {
        let inside = r#"<text:p>&lt;script&gt;alert(1)&lt;/script&gt; &amp; <text:span text:style-name="T1">&lt;b&gt;</text:span></text:p>"#;
        let doc =
            parse_text(&package("text", "application/vnd.oasis.opendocument.text", inside, ""))
                .unwrap();
        assert_eq!(doc.blocks[0].text, "<script>alert(1)</script> & <b>");
        assert_eq!(
            doc.blocks[0].html,
            "&lt;script&gt;alert(1)&lt;/script&gt; &amp; <strong>&lt;b&gt;</strong>"
        );
    }

    #[test]
    fn a_paragraph_whose_style_comes_from_heading_1_is_a_heading() {
        // As LibreOffice writes a page it converted: an automatic style in
        // the content whose parent is "Heading 1", named in styles.xml.
        let content = format!(
            r#"<office:document-content {NS}><office:automatic-styles>
                 <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Heading_20_1"/>
               </office:automatic-styles><office:body><office:text>
                 <text:p text:style-name="P1">Garden Report</text:p>
                 <text:p text:style-name="Standard">Tomatoes did well.</text:p>
                 <text:p text:style-name="Big">Not a heading</text:p>
               </office:text></office:body></office:document-content>"#
        );
        let styles = format!(
            r#"<office:document-styles {NS}><office:styles>
                 <style:style style:name="Heading" style:family="paragraph"/>
                 <style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Heading"/>
                 <style:style style:name="Big" style:family="paragraph" style:parent-style-name="Heading"/>
               </office:styles></office:document-styles>"#
        );
        let bytes = zipped(&[
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            ("content.xml", &content),
            ("styles.xml", &styles),
        ]);
        let doc = parse_text(&bytes).unwrap();
        let shown: Vec<(DocBlockKind, u8, &str)> =
            doc.blocks.iter().map(|b| (b.kind, b.level, b.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DocBlockKind::Heading, 1, "Garden Report"),
                (DocBlockKind::Paragraph, 0, "Tomatoes did well."),
                (DocBlockKind::Paragraph, 0, "Not a heading"),
            ]
        );
    }

    #[test]
    fn notes_written_as_a_plain_frame_are_read() {
        let inside = r#"
          <draw:page><draw:frame><draw:text-box><text:p>Launch Plan</text:p></draw:text-box></draw:frame>
            <draw:frame><draw:text-box><text:p>Ship it in March and hire two more.</text:p></draw:text-box></draw:frame>
            <presentation:notes><draw:page-thumbnail presentation:class="page"/><draw:frame><draw:text-box><text:p>Mention the budget.</text:p></draw:text-box></draw:frame></presentation:notes></draw:page>"#;
        let doc = parse_presentation(&package(
            "presentation",
            "application/vnd.oasis.opendocument.presentation",
            inside,
            "",
        ))
        .unwrap();
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Slide 1: Launch Plan",
                "Ship it in March and hire two more.",
                "Speaker notes",
                "Mention the budget."
            ]
        );
    }
}
