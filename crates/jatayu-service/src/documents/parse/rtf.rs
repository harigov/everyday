//! Reading Rich Text Format. See `docs/plans/extraction.md`.
//!
//! RTF is groups (`{...}`) of control words (`\par`, `\b`) and text, in 7-bit
//! ASCII with the rest as escapes: `\'hh` is a byte in the declared code page
//! and `\uN` a Unicode character followed by `\ucN` stand-ins for readers
//! that cannot show it. This reads the words: paragraphs, line and tab
//! breaks, bold and italic, table rows (cells joined by ` | `), the title and
//! author out of `\info`. It leaves out what is not the words -- the font,
//! colour and style tables, pictures, headers and footers, footnotes, field
//! codes, and any group marked `\*` (a destination this reader may not
//! know), which the format says to skip.

use jatayu_core::documents::{DocBlockKind, DocFormat, DocMeta, DocText};

use super::html::Run;
use super::zipped::{Flow, flowing, words};
use super::{ParseError, collapse, split_keywords, split_names};

/// Groups whose words are not the document's.
const SKIPPED: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "pict",
    "header",
    "headerl",
    "headerr",
    "headerf",
    "footer",
    "footerl",
    "footerr",
    "footerf",
    "footnote",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "themedata",
    "colorschememapping",
    "latentstyles",
    "datastore",
    "xmlnstbl",
    "private",
    "object",
    "objdata",
    "listtext",
    "pntext",
    "fldinst",
    "bkmkstart",
    "bkmkend",
    "shpinst",
    "generator",
    "revtbl",
    "mmathPr",
    "docvar",
    "fchars",
    "lchars",
    "operator",
    "userprops",
    "pgptbl",
];

/// What `\info` holds that is kept.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Title,
    Author,
    Subject,
    Keywords,
    Comment,
}

/// Where a field's words are kept in the reader's `meta`.
fn slot(field: Field) -> usize {
    match field {
        Field::Title => 0,
        Field::Author => 1,
        Field::Subject => 2,
        Field::Keywords => 3,
        Field::Comment => 4,
    }
}

/// The state of one group, copied into each group inside it.
#[derive(Clone)]
struct State {
    skip: bool,
    bold: bool,
    italic: bool,
    /// How many characters follow a `\uN` as stand-ins.
    uc: usize,
    /// Stand-ins still to be passed over.
    drop: usize,
    in_info: bool,
    field: Option<Field>,
    /// This group has had no control word yet, so the first one says what it
    /// is.
    first: bool,
}

pub fn parse(bytes: &[u8]) -> Result<DocText, ParseError> {
    let start = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(bytes.len());
    if !bytes[start..].starts_with(b"{\\rtf") {
        return Err(ParseError("This is not a Rich Text Format document.".into()));
    }
    let mut read = Reading::new();
    read.go(&bytes[start..]);
    read.end_paragraph();
    let meta = DocMeta {
        title: collapse(&read.meta[0]),
        authors: split_names(&read.meta[1]),
        subjects: split_keywords(&format!("{}, {}", read.meta[2], read.meta[3])),
        description: collapse(&read.meta[4]),
        ..DocMeta::default()
    };
    Ok(flowing(DocFormat::Rtf, meta, read.flow, "This document has no text in it."))
}

struct Reading {
    flow: Flow,
    run: Run,
    /// Words not yet written to `run`, and the emphasis they are in: they
    /// are written a stretch at a time so a bold word is one `<strong>`.
    buf: String,
    buf_style: (bool, bool),
    stack: Vec<State>,
    state: State,
    encoding: &'static encoding_rs::Encoding,
    /// `\'hh` bytes waiting to be decoded together, for a code page where a
    /// character is two of them.
    pending: Vec<u8>,
    /// A high surrogate from `\uN`, waiting for its low one.
    surrogate: Option<u16>,
    // The paragraph being written.
    heading: Option<u8>,
    list: bool,
    cells: bool,
    /// Title, author, subject, keywords and comment.
    meta: [String; 5],
}

impl Reading {
    fn new() -> Self {
        Self {
            flow: Flow::default(),
            run: Run::default(),
            buf: String::new(),
            buf_style: (false, false),
            stack: Vec::new(),
            state: State {
                skip: false,
                bold: false,
                italic: false,
                uc: 1,
                drop: 0,
                in_info: false,
                field: None,
                first: true,
            },
            encoding: encoding_rs::WINDOWS_1252,
            pending: Vec::new(),
            surrogate: None,
            heading: None,
            list: false,
            cells: false,
            meta: Default::default(),
        }
    }

    fn go(&mut self, bytes: &[u8]) {
        let mut at = 0;
        while at < bytes.len() && !self.flow.full() {
            let byte = bytes[at];
            at += 1;
            match byte {
                b'{' => {
                    self.settle();
                    self.stack.push(self.state.clone());
                    self.state.first = true;
                    // `{\*`: a destination to be skipped unless it is known.
                    if bytes[at..].starts_with(b"\\*") {
                        self.state.skip = true;
                    }
                }
                b'}' => {
                    self.settle();
                    if let Some(outer) = self.stack.pop() {
                        self.state = outer;
                    }
                }
                b'\\' => at = self.control(bytes, at),
                b'\r' | b'\n' => {}
                other => self.character(other),
            }
        }
        self.settle();
    }

    /// A control word or symbol, whose backslash is just behind `at`. The
    /// position after it.
    fn control(&mut self, bytes: &[u8], mut at: usize) -> usize {
        let Some(&next) = bytes.get(at) else { return at };
        if !next.is_ascii_alphabetic() {
            at += 1;
            match next {
                b'\'' => {
                    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
                    if let (Some(high), Some(low)) = (hex(bytes.get(at)), hex(bytes.get(at + 1))) {
                        at += 2;
                        self.hex_byte((high * 16 + low) as u8);
                    }
                }
                b'\\' | b'{' | b'}' => self.character(next),
                b'~' => self.text("\u{a0}"),
                b'_' => self.text("-"),
                b'\n' | b'\r' => self.paragraph_break(),
                // `\*` is dealt with at the group's start; `\-`, `\:`, `\|`
                // and the like add nothing to the words.
                _ => {}
            }
            return at;
        }
        let word_start = at;
        while bytes.get(at).is_some_and(u8::is_ascii_alphabetic) {
            at += 1;
        }
        let word = std::str::from_utf8(&bytes[word_start..at]).unwrap_or_default();
        let digits = at;
        if bytes.get(at) == Some(&b'-') {
            at += 1;
        }
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        let number: Option<i64> =
            std::str::from_utf8(&bytes[digits..at]).ok().and_then(|n| n.parse().ok());
        // One space ends a control word and is not text.
        if bytes.get(at) == Some(&b' ') {
            at += 1;
        }
        self.word(word, number);
        // Binary data follows `\binN` and is not RTF.
        if word == "bin" {
            at = at.saturating_add(number.unwrap_or(0).max(0) as usize).min(bytes.len());
        }
        at
    }

    fn word(&mut self, word: &str, number: Option<i64>) {
        if self.state.first {
            self.state.first = false;
            if SKIPPED.contains(&word) {
                self.state.skip = true;
            }
            if word == "info" {
                self.state.in_info = true;
            }
            if self.state.in_info {
                self.state.field = match word {
                    "title" => Some(Field::Title),
                    "author" => Some(Field::Author),
                    "subject" => Some(Field::Subject),
                    "keywords" => Some(Field::Keywords),
                    "doccomm" => Some(Field::Comment),
                    // `\upr` holds a field twice, as ANSI and as Unicode
                    // (`\*\ud`); the first one read is kept (see below).
                    "info" | "upr" => None,
                    // Anything else in `\info` -- dates, the operator -- is
                    // not kept.
                    _ => {
                        self.state.skip = true;
                        None
                    }
                };
                // A field already read (the second copy `\upr` holds) is not
                // read again into the same words.
                if let Some(field) = self.state.field
                    && !self.meta[slot(field)].is_empty()
                {
                    self.state.field = None;
                    self.state.skip = true;
                }
            }
        }
        if self.state.skip && self.state.field.is_none() {
            return;
        }
        match word {
            "ansicpg" => {
                if let Some(page) = number {
                    self.encoding = code_page(page);
                }
            }
            "uc" => self.state.uc = number.unwrap_or(1).clamp(0, 8) as usize,
            "u" => {
                let code = number.unwrap_or(0);
                let unit = if code < 0 { code + 65536 } else { code } as u16;
                self.unicode(unit);
                self.state.drop = self.state.uc;
            }
            "par" | "sect" | "page" => self.paragraph_break(),
            "line" => {
                self.settle();
                self.flush();
                self.run.line_break();
            }
            "tab" => self.text("\t"),
            "cell" | "nestcell" => {
                self.cells = true;
                self.text(" | ");
            }
            "row" | "nestrow" => self.paragraph_break(),
            "pard" => {
                self.heading = None;
                self.list = false;
            }
            "outlinelevel" => {
                self.heading = number.filter(|n| (0..9).contains(n)).map(|n| (n + 1).min(6) as u8)
            }
            "ls" => self.list = number.is_some_and(|n| n != 0),
            "b" => self.state.bold = number != Some(0),
            "i" => self.state.italic = number != Some(0),
            "plain" => {
                self.state.bold = false;
                self.state.italic = false;
            }
            "emdash" => self.text("\u{2014}"),
            "endash" => self.text("\u{2013}"),
            "emspace" | "enspace" | "qmspace" => self.text(" "),
            "bullet" => self.text("\u{2022}"),
            "lquote" => self.text("\u{2018}"),
            "rquote" => self.text("\u{2019}"),
            "ldblquote" => self.text("\u{201c}"),
            "rdblquote" => self.text("\u{201d}"),
            _ => {}
        }
    }

    /// An ordinary character of the text.
    fn character(&mut self, byte: u8) {
        if self.state.drop > 0 {
            self.state.drop -= 1;
            return;
        }
        if byte < 0x80 {
            self.settle();
            self.text(std::str::from_utf8(&[byte]).unwrap_or_default());
        } else {
            self.pending.push(byte);
        }
    }

    fn hex_byte(&mut self, byte: u8) {
        if self.state.drop > 0 {
            self.state.drop -= 1;
            return;
        }
        self.pending.push(byte);
    }

    /// Decode what waits to be decoded and write it.
    fn settle(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.pending);
        let (decoded, _) = self.encoding.decode_without_bom_handling(&bytes);
        let decoded = decoded.into_owned();
        self.text(&decoded);
    }

    fn unicode(&mut self, unit: u16) {
        self.settle();
        match (self.surrogate.take(), unit) {
            (Some(high), low) if (0xDC00..0xE000).contains(&low) => {
                let ch = char::decode_utf16([high, low]).next().and_then(Result::ok);
                if let Some(ch) = ch {
                    self.text(&ch.to_string());
                }
            }
            (_, high) if (0xD800..0xDC00).contains(&high) => self.surrogate = Some(high),
            (_, other) => {
                if let Some(ch) = char::from_u32(u32::from(other)) {
                    self.text(&ch.to_string());
                }
            }
        }
    }

    /// Words to the paragraph, or to the `\info` field being read.
    fn text(&mut self, text: &str) {
        if let Some(field) = self.state.field {
            let at = slot(field);
            let kept: String = text.chars().filter(|c| !c.is_control()).collect();
            if self.meta[at].len() < 2000 {
                self.meta[at].push_str(&kept);
            }
            return;
        }
        if self.state.skip {
            return;
        }
        let style = (self.state.bold, self.state.italic);
        if style != self.buf_style {
            self.flush();
            self.buf_style = style;
        }
        self.buf.push_str(text);
    }

    /// Write the words held back.
    fn flush(&mut self) {
        if !self.buf.is_empty() {
            let text = std::mem::take(&mut self.buf);
            words(&mut self.run, &text, self.buf_style.0, self.buf_style.1);
        }
    }

    fn paragraph_break(&mut self) {
        self.settle();
        self.end_paragraph();
    }

    fn end_paragraph(&mut self) {
        self.settle();
        self.flush();
        let mut run = std::mem::take(&mut self.run);
        let row = std::mem::take(&mut self.cells);
        let (kind, level) = match self.heading {
            Some(level) => (DocBlockKind::Heading, level),
            None if self.list => (DocBlockKind::ListItem, 0),
            None => (DocBlockKind::Paragraph, 0),
        };
        for mut block in run.take_blocks(kind, level) {
            if row {
                // The last cell has its separator after it, and a row's end
                // is no cell.
                while block.text.ends_with(['|', ' ']) {
                    block.text.pop();
                }
                while block.html.ends_with(['|', ' ']) {
                    block.html.pop();
                }
            }
            if !block.text.is_empty() {
                self.flow.push(block);
            }
        }
        if self.heading.is_some() {
            // A heading's paragraph is one line.
            self.heading = None;
        }
    }
}

/// The encoding of a Windows code page number; Windows-1252 for any not
/// known.
fn code_page(page: i64) -> &'static encoding_rs::Encoding {
    let label = match page {
        874 => "windows-874",
        932 => "shift_jis",
        936 => "gbk",
        949 => "euc-kr",
        950 => "big5",
        1250..=1258 => {
            return encoding_rs::Encoding::for_label(format!("windows-{page}").as_bytes())
                .unwrap_or(encoding_rs::WINDOWS_1252);
        }
        10000 => "macintosh",
        65001 => "utf-8",
        _ => "windows-1252",
    };
    encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::WINDOWS_1252)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(doc: &DocText) -> Vec<&str> {
        doc.blocks.iter().map(|b| b.text.as_str()).collect()
    }

    #[test]
    fn paragraphs_breaks_emphasis_and_escapes_are_read() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\deff0
{\fonttbl{\f0 Times;}}{\colortbl;\red0\green0\blue0;}
{\stylesheet{\s1 heading 1;}}
{\info{\title A Plan}{\author Ada Lovelace; Charles Babbage}{\keywords engines, notes}{\creatim\yr2024\mo5}}
{\*\generator Word 16;}
\pard First \b bold\b0  and \i slanted\i0 .\line Next line\tab tabbed\par
Caf\'e9 \u8212? done \u233\'3f. \emdash\par
{\pict\wmetafile8 deadbeef}
{\header Header words}
\pard\outlinelevel0 A Heading\par
\pard\ls1 a bullet\par
Plain \{braces\} \\ end}";
        let doc = parse(rtf).unwrap();
        assert_eq!(
            texts(&doc),
            [
                "First bold and slanted.\nNext line tabbed",
                "Café \u{2014} done é. \u{2014}",
                "A Heading",
                "a bullet",
                "Plain {braces} \\ end",
            ]
        );
        assert_eq!(
            doc.blocks[0].html,
            "First <strong>bold</strong> and <em>slanted</em>.<br>Next line tabbed"
        );
        assert_eq!(doc.blocks[2].kind, DocBlockKind::Heading);
        assert_eq!(doc.blocks[2].level, 1);
        assert_eq!(doc.blocks[3].kind, DocBlockKind::ListItem);
        assert_eq!(doc.meta.title, "A Plan");
        assert_eq!(doc.meta.authors, ["Ada Lovelace", "Charles Babbage"]);
        assert_eq!(doc.meta.subjects, ["engines", "notes"]);
        assert_eq!(doc.format, DocFormat::Rtf);
        assert_eq!(doc.sections.len(), 1);
    }

    #[test]
    fn table_rows_and_other_code_pages_are_read() {
        let rtf = br"{\rtf1\ansicpg1251 \trowd \intbl Name\cell Qty\cell\row \intbl Tea\cell 4\cell\row \'cf\'f0\'e8\'e2\'e5\'f2\par}";
        let doc = parse(rtf).unwrap();
        assert_eq!(texts(&doc), ["Name | Qty", "Tea | 4", "Привет"]);
    }

    #[test]
    fn what_is_not_rtf_is_refused_and_markup_is_text() {
        assert!(parse(b"plain text").is_err());
        assert!(parse(b"").is_err());
        assert!(parse(b"<html>{\\rtf1}</html>").is_err());
        let doc = parse(br"{\rtf1 <b>not bold</b> \u60?script\u62? &amp;}").unwrap();
        assert_eq!(doc.blocks[0].text, "<b>not bold</b> <script> &amp;");
        assert_eq!(doc.blocks[0].html, "&lt;b&gt;not bold&lt;/b&gt; &lt;script&gt; &amp;amp;");
        let empty = parse(br"{\rtf1}").unwrap();
        assert!(empty.blocks.is_empty());
        assert!(!empty.warnings.is_empty());
    }

    #[test]
    fn binary_data_and_deep_nesting_do_not_hurt() {
        let mut rtf = br"{\rtf1 before \bin4 {{}}\par after}".to_vec();
        let doc = parse(&rtf).unwrap();
        assert_eq!(texts(&doc), ["before", "after"]);
        rtf = b"{\\rtf1 ".to_vec();
        rtf.extend(std::iter::repeat_n(b'{', 100_000));
        rtf.extend(b"deep");
        assert!(parse(&rtf).is_ok());
    }

    #[test]
    fn a_title_held_twice_by_upr_is_read_once() {
        // As LibreOffice writes `\info`: the ANSI copy, then the Unicode one.
        let rtf = br"{\rtf1\ansi{\info{\upr{\title Garden Report}{\*\ud{\title Garden Report}}}{\upr{\author Ann}{\*\ud{\author Ann}}}}\pard Hello\par}";
        let doc = parse(rtf).unwrap();
        assert_eq!(doc.meta.title, "Garden Report");
        assert_eq!(doc.meta.authors, ["Ann"]);
        assert_eq!(texts(&doc), ["Hello"]);
    }
}
