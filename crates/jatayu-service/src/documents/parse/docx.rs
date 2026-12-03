//! Reading a Word document (`.docx`). See `docs/plans/extraction.md`.
//!
//! The text is `word/document.xml`: paragraphs of runs. A paragraph is a
//! heading when its style is one (through `word/styles.xml`) or it carries an
//! outline level, a list item when it is numbered, and a table row is one
//! paragraph of its cells joined by ` | `. A text box is read after the
//! paragraph it is anchored in, footnotes and endnotes after a heading
//! "Notes". Only the parts of a run that are words are read: tracked
//! deletions, field codes, headers and footers are not.

use std::collections::HashMap;

use jatayu_core::documents::{DocBlockKind, DocFormat, DocText};
use roxmltree::Node;

use super::ParseError;
use super::html::Run;
use super::zipped::{
    Archive, Flow, MAX_DEPTH, attr, children, core_meta, dom, flowing, is_named, main_part,
    rel_of_kind, rels, row_block, words,
};

const NOT_DOCX: &str = "a Word document";
const EMPTY: &str = "This document has no text in it.";

/// What a paragraph style makes of a paragraph.
#[derive(Clone, Copy, Default)]
struct Style {
    /// A heading's level.
    heading: Option<u8>,
    list: bool,
}

/// Read a file's bytes as a document.
pub fn parse(bytes: &[u8]) -> Result<DocText, ParseError> {
    let mut zip = Archive::open(bytes, NOT_DOCX)?;
    let main = main_part(&mut zip, "word/document.xml");
    let text = zip.required(&main, NOT_DOCX)?;
    let doc = dom(&text)?;
    if doc.root_element().tag_name().name() != "document" {
        return Err(ParseError(format!("This is not {NOT_DOCX}.")));
    }

    let package = rels(&mut zip, &main);
    let part = |suffix: &str, default: &str| {
        rel_of_kind(&package, suffix).map(|r| r.target.clone()).unwrap_or_else(|| default.into())
    };
    let styles_text = zip.xml(&part("/styles", "word/styles.xml")).ok().flatten();
    let styles = styles_text.as_deref().map(styles_of).unwrap_or_default();
    let notes = [
        zip.xml(&part("/footnotes", "word/footnotes.xml")).ok().flatten(),
        zip.xml(&part("/endnotes", "word/endnotes.xml")).ok().flatten(),
    ];

    let mut read = Reading { styles: &styles, flow: Flow::default() };
    if let Some(body) = doc.root_element().children().find(|n| is_named(n, "body")) {
        read.body(body, 0);
    }
    // Notes: footnotes, then endnotes, under one heading if either has words.
    let before = read.flow.blocks.len();
    read.flow.heading(1, "Notes");
    let heading = read.flow.blocks.len();
    for note in notes.iter().flatten() {
        let Ok(doc) = dom(note) else { continue };
        for entry in children(doc.root_element()) {
            let kind = attr(&entry, "type").unwrap_or_default();
            if matches!(kind, "separator" | "continuationSeparator" | "continuationNotice") {
                continue;
            }
            read.body(entry, 0);
        }
    }
    if read.flow.blocks.len() == heading {
        read.flow.blocks.truncate(before);
    }

    let meta = core_meta(&mut zip);
    Ok(flowing(DocFormat::Docx, meta, read.flow, EMPTY))
}

/// The paragraph styles that make headings and list items.
fn styles_of(text: &str) -> HashMap<String, Style> {
    let Ok(doc) = dom(text) else { return HashMap::new() };
    // (id, based on, what it is itself)
    let mut found: Vec<(String, Option<String>, Style)> = Vec::new();
    for style in doc.descendants().filter(|n| is_named(n, "style")) {
        if attr(&style, "type") != Some("paragraph") {
            continue;
        }
        let Some(id) = attr(&style, "styleId") else { continue };
        let name = style
            .children()
            .find(|n| is_named(n, "name"))
            .and_then(|n| attr(&n, "val"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let based = style.children().find(|n| is_named(n, "basedOn")).and_then(|n| attr(&n, "val"));
        let mut own = Style::default();
        if name == "title" {
            own.heading = Some(1);
        } else if let Some(level) = name.strip_prefix("heading ") {
            own.heading = level.trim().parse::<u8>().ok().filter(|n| (1..=9).contains(n));
        } else if let Some(level) = style
            .descendants()
            .find(|n| is_named(n, "outlineLvl"))
            .and_then(|n| attr(&n, "val"))
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|n| *n < 9)
        {
            own.heading = Some(level + 1);
        }
        own.list = name.starts_with("list bullet") || name.starts_with("list number");
        found.push((id.to_string(), based.map(str::to_string), own));
    }
    let mut out: HashMap<String, Style> =
        found.iter().map(|(id, _, own)| (id.clone(), *own)).collect();
    // What a style is based on is what it is, unless it says otherwise.
    for _ in 0..5 {
        for (id, based, _) in &found {
            let Some(parent) = based.as_ref().and_then(|b| out.get(b)).copied() else { continue };
            let style = out.entry(id.clone()).or_default();
            if style.heading.is_none() {
                style.heading = parent.heading;
            }
            style.list |= parent.list;
        }
    }
    out
}

struct Reading<'s> {
    styles: &'s HashMap<String, Style>,
    flow: Flow,
}

impl<'a, 'i> Reading<'_> {
    /// The paragraphs and tables inside `node`, in order.
    fn body(&mut self, node: Node<'a, 'i>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for child in children(node) {
            if self.flow.full() {
                return;
            }
            match child.tag_name().name() {
                "p" => self.paragraph(child, depth),
                "tbl" => self.table(child, depth),
                // Wrappers: a content control, tracked insertions, a smart tag.
                "sdt" | "sdtContent" | "customXml" | "ins" | "smartTag" | "moveTo" => {
                    self.body(child, depth + 1)
                }
                _ => {}
            }
        }
    }

    fn paragraph(&mut self, p: Node<'a, 'i>, depth: usize) {
        let props = p.children().find(|n| is_named(n, "pPr"));
        let style = props
            .and_then(|pr| pr.children().find(|n| is_named(n, "pStyle")))
            .and_then(|n| attr(&n, "val"))
            .and_then(|id| self.styles.get(id))
            .copied()
            .unwrap_or_default();
        let outline = props
            .and_then(|pr| pr.children().find(|n| is_named(n, "outlineLvl")))
            .and_then(|n| attr(&n, "val"))
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|n| *n < 9)
            .map(|n| n + 1);
        let numbered = props
            .and_then(|pr| pr.children().find(|n| is_named(n, "numPr")))
            .and_then(|num| num.children().find(|n| is_named(n, "numId")))
            .and_then(|n| attr(&n, "val"))
            .is_some_and(|id| id != "0");

        let heading = outline.or(style.heading).map(|level| level.min(6));
        let mut run = if heading.is_some() { Run::flat() } else { Run::default() };
        let mut boxes = Vec::new();
        inline(p, &mut run, &mut boxes, 0);
        match heading {
            Some(level) => self.flow.run(&mut run, DocBlockKind::Heading, level),
            None if numbered || style.list => self.flow.run(&mut run, DocBlockKind::ListItem, 0),
            None => self.flow.run(&mut run, DocBlockKind::Paragraph, 0),
        }
        for text_box in boxes {
            self.body(text_box, depth + 1);
        }
    }

    fn table(&mut self, table: Node<'a, 'i>, depth: usize) {
        for row in children(table).into_iter().filter(|n| is_named(n, "tr")) {
            let cells: Vec<(String, String)> = children(row)
                .into_iter()
                .filter(|n| is_named(n, "tc"))
                .map(|cell| cell_words(cell))
                .filter(|(text, _)| !text.is_empty())
                .collect();
            if let Some(block) = row_block(&cells) {
                self.flow.push(block);
            }
            if self.flow.full() || depth > MAX_DEPTH {
                return;
            }
        }
    }
}

/// A table cell's words as one line, a nested table's among them.
fn cell_words(cell: Node<'_, '_>) -> (String, String) {
    let mut paragraphs = Vec::new();
    paragraphs_in(cell, &mut paragraphs, 0);
    let mut run = Run::flat();
    let mut ignored = Vec::new();
    for p in paragraphs {
        inline(p, &mut run, &mut ignored, 0);
        run.line_break();
    }
    match run.take_blocks(DocBlockKind::Paragraph, 0).into_iter().next() {
        Some(block) => (block.text, block.html),
        None => (String::new(), String::new()),
    }
}

fn paragraphs_in<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for child in children(node) {
        match child.tag_name().name() {
            "p" => out.push(child),
            "tbl" | "tr" | "tc" | "sdt" | "sdtContent" | "customXml" | "ins" | "smartTag" => {
                paragraphs_in(child, out, depth + 1)
            }
            _ => {}
        }
    }
}

/// The words of a paragraph, or of anything inside one, added to `run`. A
/// text box met on the way is set aside in `boxes` to be read as paragraphs
/// of its own.
fn inline<'a, 'i>(node: Node<'a, 'i>, run: &mut Run, boxes: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for child in children(node) {
        match child.tag_name().name() {
            "r" => text_run(child, run, boxes, depth),
            "hyperlink" | "fldSimple" | "ins" | "smartTag" | "sdt" | "sdtContent" | "customXml"
            | "moveTo" | "bdo" | "dir" => inline(child, run, boxes, depth + 1),
            // Deleted by a tracked change: not there any more.
            _ => {}
        }
    }
}

fn text_run<'a, 'i>(r: Node<'a, 'i>, run: &mut Run, boxes: &mut Vec<Node<'a, 'i>>, depth: usize) {
    let on = |name: &str| {
        r.children()
            .find(|n| is_named(n, "rPr"))
            .and_then(|pr| pr.children().find(|n| is_named(n, name)))
            .is_some_and(|n| !matches!(attr(&n, "val"), Some("0" | "false" | "off")))
    };
    let (bold, italic) = (on("b"), on("i"));
    for part in children(r) {
        match part.tag_name().name() {
            "t" => words(run, part.text().unwrap_or_default(), bold, italic),
            "tab" => run.text(" "),
            "noBreakHyphen" => run.text("-"),
            "cr" => run.line_break(),
            "br" => {
                // A page or a column break is no line break in the words.
                if !matches!(attr(&part, "type"), Some("page" | "column")) {
                    run.line_break();
                }
            }
            "drawing" | "pict" | "object" => text_boxes(part, boxes, depth + 1),
            _ => {}
        }
    }
}

/// The text boxes inside a drawing, not looking inside one.
fn text_boxes<'a, 'i>(node: Node<'a, 'i>, out: &mut Vec<Node<'a, 'i>>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for child in children(node) {
        if is_named(&child, "txbxContent") {
            out.push(child);
        } else {
            text_boxes(child, out, depth + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::zipped::fixtures::zipped;
    use super::*;

    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:v="urn:schemas-microsoft-com:vml""#;

    fn docx(body: &str, extra: &[(&str, &str)]) -> Vec<u8> {
        let document = format!(r#"<w:document {NS}><w:body>{body}</w:body></w:document>"#);
        let mut parts = vec![("word/document.xml", document.as_str())];
        parts.extend_from_slice(extra);
        zipped(&parts)
    }

    const STYLES: &str = r#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
        <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>
        <w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/></w:style>
        <w:style w:type="paragraph" w:styleId="Mine"><w:name w:val="Mine"/><w:basedOn w:val="Heading2"/></w:style>
        <w:style w:type="paragraph" w:styleId="TitleStyle"><w:name w:val="Title"/></w:style>
        </w:styles>"#;

    #[test]
    fn headings_lists_tables_and_emphasis_come_out_as_blocks() {
        let body = r#"
          <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Plans</w:t></w:r></w:p>
          <w:p><w:r><w:t xml:space="preserve">Some </w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>bold</w:t></w:r>
               <w:r><w:rPr><w:b w:val="0"/><w:i/></w:rPr><w:t xml:space="preserve"> and slanted</w:t></w:r><w:r><w:br/><w:t>next line</w:t></w:r></w:p>
          <w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>one</w:t></w:r></w:p>
          <w:p><w:pPr><w:pStyle w:val="Mine"/></w:pPr><w:r><w:t>Sub</w:t></w:r></w:p>
          <w:p><w:pPr><w:outlineLvl w:val="2"/></w:pPr><w:r><w:t>Deep</w:t></w:r></w:p>
          <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Qty</w:t></w:r></w:p>
                 <w:tbl><w:tr><w:tc><w:p><w:r><w:t>nested</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:tc></w:tr>
                 <w:tr><w:tc><w:p><w:r><w:t>Tea</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>4</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
        let bytes = docx(body, &[("word/styles.xml", STYLES)]);
        let doc = parse(&bytes).unwrap();
        let shown: Vec<(DocBlockKind, u8, &str)> =
            doc.blocks.iter().map(|b| (b.kind, b.level, b.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DocBlockKind::Heading, 1, "Plans"),
                (DocBlockKind::Paragraph, 0, "Some bold and slanted\nnext line"),
                (DocBlockKind::ListItem, 0, "one"),
                (DocBlockKind::Heading, 2, "Sub"),
                (DocBlockKind::Heading, 3, "Deep"),
                (DocBlockKind::Paragraph, 0, "Name | Qty nested"),
                (DocBlockKind::Paragraph, 0, "Tea | 4"),
            ]
        );
        assert_eq!(
            doc.blocks[1].html,
            "Some <strong>bold</strong> <em>and slanted</em><br>next line"
        );
        assert_eq!(doc.format, DocFormat::Docx);
        assert!(doc.pages >= 1);
        assert_eq!(doc.sections.len(), 3);
        assert_eq!(doc.chapters.len(), 1);
    }

    #[test]
    fn words_in_text_boxes_and_content_controls_are_read_once() {
        let body = r#"
          <w:p><w:r><w:t>Before</w:t></w:r>
            <w:r><mc:AlternateContent>
              <mc:Choice Requires="wps"><w:drawing><wps:wsp><wps:txbx><w:txbxContent><w:p><w:r><w:t>In the box</w:t></w:r></w:p></w:txbxContent></wps:txbx></wps:wsp></w:drawing></mc:Choice>
              <mc:Fallback><w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>In the box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback>
            </mc:AlternateContent></w:r></w:p>
          <w:sdt><w:sdtContent><w:p><w:hyperlink><w:r><w:t>linked</w:t></w:r></w:hyperlink><w:del><w:r><w:delText>gone</w:delText></w:r></w:del></w:p></w:sdtContent></w:sdt>"#;
        let doc = parse(&docx(body, &[])).unwrap();
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["Before", "In the box", "linked"]);
    }

    #[test]
    fn notes_and_properties_are_read() {
        let notes = format!(
            r#"<w:footnotes {NS}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:t>----</w:t></w:r></w:p></w:footnote>
               <w:footnote w:id="1"><w:p><w:r><w:t>See page nine.</w:t></w:r></w:p></w:footnote></w:footnotes>"#
        );
        let core = r#"<cp:coreProperties xmlns:cp="a" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="b">
            <dc:title>The Report</dc:title><dc:creator>Ada Lovelace; Charles Babbage</dc:creator>
            <cp:keywords>engines, notes</cp:keywords><dc:description>About engines</dc:description>
            <dcterms:created>2024-05-01T10:00:00Z</dcterms:created><dc:language>en-GB</dc:language></cp:coreProperties>"#;
        let bytes = docx(
            r#"<w:p><w:r><w:t>Body</w:t></w:r></w:p>"#,
            &[("word/footnotes.xml", &notes), ("docProps/core.xml", core)],
        );
        let doc = parse(&bytes).unwrap();
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(texts, ["Body", "Notes", "See page nine."]);
        assert_eq!(doc.blocks[1].kind, DocBlockKind::Heading);
        assert_eq!(doc.meta.title, "The Report");
        assert_eq!(doc.meta.authors, ["Ada Lovelace", "Charles Babbage"]);
        assert_eq!(doc.meta.subjects, ["engines", "notes"]);
        assert_eq!(doc.meta.published, "2024-05-01T10:00:00Z");
        assert_eq!(doc.meta.language, "en-GB");
    }

    #[test]
    fn markup_in_the_words_stays_words() {
        let doc = parse(&docx(
            r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>&lt;img src=x onerror=1&gt; &amp; more</w:t></w:r></w:p>"#,
            &[],
        ))
        .unwrap();
        assert_eq!(doc.blocks[0].text, "<img src=x onerror=1> & more");
        assert_eq!(doc.blocks[0].html, "<strong>&lt;img src=x onerror=1&gt; &amp; more</strong>");
    }

    #[test]
    fn an_empty_document_says_so_and_a_wrong_one_is_refused() {
        let doc = parse(&docx("", &[])).unwrap();
        assert!(doc.blocks.is_empty());
        assert_eq!(doc.warnings, [EMPTY]);
        assert!(parse(&zipped(&[("hello.txt", "hi")])).is_err());
        assert!(parse(b"plain text").is_err());
    }
}
