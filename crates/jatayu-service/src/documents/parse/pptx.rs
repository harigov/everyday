//! Reading a PowerPoint presentation (`.pptx`). See
//! `docs/plans/extraction.md`.
//!
//! The slides are in the order `ppt/presentation.xml` lists them, each found
//! through the presentation's relationships. A slide is a page and a level-1
//! section "Slide N: Title" (the title placeholder's words, else just "Slide
//! N"), then its shapes in order: bullets are list items, a table row is a
//! paragraph of its cells joined by ` | `, a group is read through. The
//! speaker notes follow under a level-3 heading, from the notes page's body
//! placeholder only (the slide's own thumbnail, number and date are not
//! words).

use jatayu_core::documents::{DocBlockKind, DocFormat, DocText};
use roxmltree::Node;

use super::ParseError;
use super::html::Run;
use super::zipped::{
    Archive, MAX_DEPTH, Slides, attr, children, core_meta, dom, is_named, main_part, rel_id,
    rel_of_kind, rels, row_block, words,
};

const NOT_PPTX: &str = "a PowerPoint presentation";

/// Read a file's bytes as a document.
pub fn parse(bytes: &[u8]) -> Result<DocText, ParseError> {
    let mut zip = Archive::open(bytes, NOT_PPTX)?;
    let main = main_part(&mut zip, "ppt/presentation.xml");
    let text = zip.required(&main, NOT_PPTX)?;
    let doc = dom(&text)?;
    if doc.root_element().tag_name().name() != "presentation" {
        return Err(ParseError(format!("This is not {NOT_PPTX}.")));
    }
    let package = rels(&mut zip, &main);

    let mut slides = Slides::default();
    let mut missing = 0usize;
    let listed = doc.descendants().filter(|n| is_named(n, "sldId"));
    for entry in listed {
        let target = rel_id(&entry)
            .and_then(|id| package.iter().find(|rel| rel.id == id))
            .map(|rel| rel.target.clone());
        let Some(path) = target else {
            missing += 1;
            continue;
        };
        let Ok(Some(slide_text)) = zip.xml(&path) else {
            missing += 1;
            continue;
        };
        let Ok(slide) = dom(&slide_text) else {
            missing += 1;
            continue;
        };
        let Some(start) = slides.begin() else { break };

        let mut title = String::new();
        shapes(&mut slides, spine(slide.root_element()), &mut title, false, 0);

        // The notes page the slide's own relationships name.
        let own = rels(&mut zip, &path);
        let notes_text =
            rel_of_kind(&own, "/notesSlide").and_then(|rel| zip.xml(&rel.target).ok().flatten());
        if let Some(notes_text) = &notes_text
            && let Ok(notes) = dom(notes_text)
        {
            let heading = slides.flow.blocks.len();
            slides.flow.heading(3, "Speaker notes");
            let mut ignored = String::new();
            // The body placeholder is the notes; a page with none (some
            // programs write plain text boxes) is read whole, but for its
            // slide picture and number.
            let placed = notes.descendants().any(|n| {
                is_named(&n, "ph") && matches!(attr(&n, "type").unwrap_or("body"), "body" | "obj")
            });
            shapes(&mut slides, spine(notes.root_element()), &mut ignored, placed, 0);
            if slides.flow.blocks.len() == heading + 1 {
                slides.flow.blocks.truncate(heading);
            }
        }
        slides.end(start, &title);
    }

    let meta = core_meta(&mut zip);
    let mut doc = slides.finish(DocFormat::Pptx, meta);
    if missing > 0 {
        doc.warnings.push(format!("{missing} slide(s) could not be read."));
    }
    Ok(doc)
}

/// The shape tree of a slide or a notes page: `p:cSld/p:spTree`.
fn spine<'a, 'i>(root: Node<'a, 'i>) -> Option<Node<'a, 'i>> {
    root.children()
        .find(|n| is_named(n, "cSld"))
        .and_then(|c| c.children().find(|n| is_named(n, "spTree")))
}

/// The shapes under `tree`, in order. With `notes`, only the body
/// placeholder is read; otherwise the title's words go to `title` (the
/// first one only) and everything else is a block.
fn shapes(
    slides: &mut Slides,
    tree: Option<Node<'_, '_>>,
    title: &mut String,
    notes: bool,
    depth: usize,
) {
    let Some(tree) = tree else { return };
    if depth > MAX_DEPTH {
        return;
    }
    for shape in children(tree) {
        if slides.flow.full() {
            return;
        }
        match shape.tag_name().name() {
            "sp" => one_shape(slides, shape, title, notes),
            "grpSp" if !notes => shapes(slides, Some(shape), title, notes, depth + 1),
            "graphicFrame" if !notes => table_of(slides, shape),
            _ => {}
        }
    }
}

/// What a placeholder is for.
#[derive(PartialEq, Eq)]
enum Role {
    Title,
    Body,
    Plain,
    NotWords,
}

fn role_of(shape: Node<'_, '_>) -> (Role, bool) {
    let placeholder = shape
        .children()
        .find(|n| is_named(n, "nvSpPr"))
        .and_then(|nv| nv.descendants().find(|n| is_named(n, "ph")));
    let Some(ph) = placeholder else { return (Role::Plain, false) };
    match attr(&ph, "type").unwrap_or("body") {
        "title" | "ctrTitle" => (Role::Title, true),
        "body" | "obj" => (Role::Body, true),
        "subTitle" => (Role::Plain, true),
        "sldNum" | "dt" | "ftr" | "hdr" | "sldImg" => (Role::NotWords, true),
        _ => (Role::Plain, true),
    }
}

fn one_shape(slides: &mut Slides, shape: Node<'_, '_>, title: &mut String, notes: bool) {
    let (role, _) = role_of(shape);
    let Some(body) = shape.children().find(|n| is_named(n, "txBody")) else { return };
    if role == Role::NotWords {
        return;
    }
    // Notes: the body placeholder, and nothing else on the page.
    if notes && role != Role::Body {
        return;
    }
    if role == Role::Title && title.is_empty() && !notes {
        let mut run = Run::flat();
        for p in body.children().filter(|n| is_named(n, "p")) {
            paragraph_words(p, &mut run);
            run.line_break();
        }
        *title = run.plain().to_string();
        return;
    }
    // Bullets in a body placeholder unless a paragraph turns them off; in a
    // plain text box only where the paragraph asks for one.
    let listy = role == Role::Body && !notes;
    for p in body.children().filter(|n| is_named(n, "p")) {
        let mut run = Run::default();
        paragraph_words(p, &mut run);
        let props = p.children().find(|n| is_named(n, "pPr"));
        let has = |names: &[&str]| {
            props.is_some_and(|pr| {
                pr.children().any(|n| names.iter().any(|name| is_named(&n, name)))
            })
        };
        let bulleted = !has(&["buNone"]) && (listy || has(&["buChar", "buAutoNum", "buBlip"]));
        let kind = if bulleted { DocBlockKind::ListItem } else { DocBlockKind::Paragraph };
        slides.flow.run(&mut run, kind, 0);
    }
}

/// The words of one `a:p`: runs, line breaks and fields (but not the slide
/// number's).
fn paragraph_words(p: Node<'_, '_>, run: &mut Run) {
    for part in children(p) {
        match part.tag_name().name() {
            "r" | "fld" => {
                if is_named(&part, "fld")
                    && attr(&part, "type")
                        .is_some_and(|t| t.to_ascii_lowercase().starts_with("slidenum"))
                {
                    continue;
                }
                let on = |name: &str| {
                    part.children()
                        .find(|n| is_named(n, "rPr"))
                        .and_then(|pr| attr(&pr, name))
                        .is_some_and(|v| matches!(v, "1" | "true"))
                };
                let (bold, italic) = (on("b"), on("i"));
                for t in part.children().filter(|n| is_named(n, "t")) {
                    words(run, t.text().unwrap_or_default(), bold, italic);
                }
            }
            "br" => run.line_break(),
            _ => {}
        }
    }
}

/// A table in a graphic frame: a paragraph per row.
fn table_of(slides: &mut Slides, frame: Node<'_, '_>) {
    for table in frame.descendants().filter(|n| is_named(n, "tbl")) {
        for row in table.children().filter(|n| is_named(n, "tr")) {
            let cells: Vec<(String, String)> = row
                .children()
                .filter(|n| is_named(n, "tc"))
                .map(|cell| {
                    let mut run = Run::flat();
                    if let Some(body) = cell.children().find(|n| is_named(n, "txBody")) {
                        for p in body.children().filter(|n| is_named(n, "p")) {
                            paragraph_words(p, &mut run);
                            run.line_break();
                        }
                    }
                    match run.take_blocks(DocBlockKind::Paragraph, 0).into_iter().next() {
                        Some(block) => (block.text, block.html),
                        None => (String::new(), String::new()),
                    }
                })
                .filter(|(text, _)| !text.is_empty())
                .collect();
            if let Some(block) = row_block(&cells) {
                slides.flow.push(block);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::zipped::fixtures::zipped;
    use super::*;

    const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn slide(shapes: &str) -> String {
        format!(r#"<p:sld {NS}><p:cSld><p:spTree>{shapes}</p:spTree></p:cSld></p:sld>"#)
    }

    fn shape(ph: &str, paragraphs: &str) -> String {
        format!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="1" name="x"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:txBody>{paragraphs}</p:txBody></p:sp>"#
        )
    }

    fn para(text: &str) -> String {
        format!(r#"<a:p><a:r><a:t>{text}</a:t></a:r></a:p>"#)
    }

    fn deck() -> Vec<u8> {
        let presentation = format!(
            r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId1"/></p:sldIdLst></p:presentation>"#
        );
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://x/slide" Target="slides/slide1.xml"/>
            <Relationship Id="rId2" Type="http://x/slide" Target="slides/slide2.xml"/></Relationships>"#;
        // slide2 is first in the list, slide1 second.
        let slide2 = slide(&format!(
            "{}{}{}{}",
            shape(r#"<p:ph type="ctrTitle"/>"#, &para("Welcome")),
            shape(r#"<p:ph type="subTitle"/>"#, &para("A talk")),
            shape(r#"<p:ph type="sldNum"/>"#, &para("1")),
            shape(r#"<p:ph type="dt"/>"#, &para("today")),
        ));
        let slide1 = slide(&format!(
            r#"{}{}<p:grpSp><p:nvGrpSpPr/>{}</p:grpSp><p:graphicFrame><a:graphic><a:graphicData><a:tbl>
                <a:tr><a:tc><a:txBody>{}</a:txBody></a:tc><a:tc><a:txBody>{}</a:txBody></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#,
            shape("", &para("Untitled text box")),
            shape(
                r#"<p:ph idx="1"/>"#,
                &format!(
                    "{}{}",
                    para("First point"),
                    r#"<a:p><a:pPr lvl="1"><a:buNone/></a:pPr><a:r><a:rPr b="1"/><a:t>plain bold</a:t></a:r></a:p>"#
                )
            ),
            shape("", &para("In a group")),
            para("Q1"),
            para("100"),
        ));
        let slide2_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://x/notesSlide" Target="../notesSlides/notesSlide2.xml"/></Relationships>"#;
        let notes = format!(
            r#"<p:notes {NS}><p:cSld><p:spTree>{}{}</p:spTree></p:cSld></p:notes>"#,
            shape(r#"<p:ph type="sldImg"/>"#, &para("thumbnail")),
            shape(r#"<p:ph type="body" idx="1"/>"#, &para("Say hello warmly")),
        );
        zipped(&[
            ("ppt/presentation.xml", &presentation),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", &slide1),
            ("ppt/slides/slide2.xml", &slide2),
            ("ppt/slides/_rels/slide2.xml.rels", slide2_rels),
            ("ppt/notesSlides/notesSlide2.xml", &notes),
            (
                "docProps/core.xml",
                r#"<cp:coreProperties xmlns:cp="a" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Kickoff</dc:title></cp:coreProperties>"#,
            ),
        ])
    }

    #[test]
    fn slides_come_in_the_listed_order_with_titles_bullets_and_notes() {
        let doc = parse(&deck()).unwrap();
        let shown: Vec<(DocBlockKind, u8, u32, &str)> =
            doc.blocks.iter().map(|b| (b.kind, b.level, b.page, b.text.as_str())).collect();
        assert_eq!(
            shown,
            [
                (DocBlockKind::Heading, 1, 1, "Slide 1: Welcome"),
                (DocBlockKind::Paragraph, 0, 1, "A talk"),
                (DocBlockKind::Heading, 3, 1, "Speaker notes"),
                (DocBlockKind::Paragraph, 0, 1, "Say hello warmly"),
                // No title placeholder: its first short line names it.
                (DocBlockKind::Heading, 1, 2, "Slide 2: Untitled text box"),
                (DocBlockKind::ListItem, 0, 2, "First point"),
                (DocBlockKind::Paragraph, 0, 2, "plain bold"),
                (DocBlockKind::Paragraph, 0, 2, "In a group"),
                (DocBlockKind::Paragraph, 0, 2, "Q1 | 100"),
            ]
        );
        assert_eq!(doc.pages, 2);
        assert_eq!(doc.sections.len(), 2);
        assert_eq!(doc.sections[1].title, "Slide 2: Untitled text box");
        assert_eq!(doc.sections[1].page, 2);
        assert_eq!(doc.chapters.len(), 2);
        assert_eq!((doc.chapters[0].first_block, doc.chapters[0].blocks), (0, 4));
        assert_eq!((doc.chapters[1].first_block, doc.chapters[1].blocks), (4, 5));
        assert_eq!(doc.meta.title, "Kickoff");
        assert_eq!(doc.blocks[6].html, "<strong>plain bold</strong>");
    }

    #[test]
    fn a_wrong_file_is_refused_and_a_title_with_markup_is_text() {
        assert!(parse(&zipped(&[("hello.txt", "hi")])).is_err());
        let presentation = format!(
            r#"<p:presentation {NS}><p:sldIdLst><p:sldId r:id="rId1"/></p:sldIdLst></p:presentation>"#
        );
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="x/slide" Target="s.xml"/></Relationships>"#;
        let s = slide(&shape(r#"<p:ph type="title"/>"#, &para("&lt;b&gt;Hi")));
        let bytes = zipped(&[
            ("ppt/presentation.xml", &presentation),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/s.xml", &s),
        ]);
        let doc = parse(&bytes).unwrap();
        assert_eq!(doc.blocks[0].text, "Slide 1: <b>Hi");
        assert_eq!(doc.blocks[0].html, "Slide 1: &lt;b&gt;Hi");
    }

    #[test]
    fn a_slide_and_notes_written_as_plain_text_boxes_are_still_read() {
        // As LibreOffice exports a deck drawn without placeholders.
        let presentation = format!(
            r#"<p:presentation {NS}><p:sldIdLst><p:sldId id="256" r:id="rId1"/></p:sldIdLst></p:presentation>"#
        );
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://x/slide" Target="slides/slide1.xml"/></Relationships>"#;
        let one = slide(&format!(
            "{}{}",
            shape("", &para("Launch Plan")),
            shape("", &para("Ship the beta."))
        ));
        let one_rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId2" Type="http://x/notesSlide" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#;
        let notes = format!(
            r#"<p:notes {NS}><p:cSld><p:spTree>{}{}</p:spTree></p:cSld></p:notes>"#,
            shape(r#"<p:ph type="sldImg"/>"#, &para("thumbnail")),
            shape("", &para("Mention the budget.")),
        );
        let bytes = zipped(&[
            ("ppt/presentation.xml", &presentation),
            ("ppt/_rels/presentation.xml.rels", rels),
            ("ppt/slides/slide1.xml", &one),
            ("ppt/slides/_rels/slide1.xml.rels", one_rels),
            ("ppt/notesSlides/notesSlide1.xml", &notes),
        ]);
        let doc = parse(&bytes).unwrap();
        let texts: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Slide 1: Launch Plan", "Ship the beta.", "Speaker notes", "Mention the budget."]
        );
    }
}
