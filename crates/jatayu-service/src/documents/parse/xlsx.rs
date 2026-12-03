//! Reading an Excel workbook (`.xlsx`). See `docs/plans/extraction.md`.
//!
//! Each visible sheet is a level-1 heading and section and one chapter, its
//! rows paragraphs of cells joined by ` | `. A sheet's XML can run to
//! hundreds of megabytes, so it is streamed with `quick-xml` and never held
//! as a tree; the workbook, the shared strings and the styles are small
//! enough for `roxmltree`. Cells are what the file stores, tidied: numbers
//! without the noise of binary fractions, a date (one whose number format has
//! date or time in it) as an ISO date, a boolean as TRUE or FALSE. A
//! number's own format -- a percentage, a currency -- is not applied.
//!
//! [`Book`] and [`Sheet`] are shared with the OpenDocument spreadsheet, which
//! has the same limits: 10,000 rows a sheet, 200 columns, and 500,000 cells
//! in all, each cut with a warning that names the sheet.

use std::collections::HashMap;

use jatayu_core::documents::{
    DocBlock, DocBlockKind, DocChapter, DocFormat, DocMeta, DocSection, DocText,
};
use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::zipped::{
    Archive, MAX_DEPTH, children, core_meta, dom, is_named, main_part, rel_id, rel_of_kind, rels,
    row_block, tidy,
};
use super::{ParseError, escape};

const NOT_XLSX: &str = "an Excel workbook";

pub(super) const MAX_ROWS: usize = 10_000;
pub(super) const MAX_COLS: usize = 200;
pub(super) const MAX_CELLS: usize = 500_000;

// ---- what a workbook is made of, shared with .ods ---------------------------

/// The sheets read so far, as blocks, sections and chapters.
pub(super) struct Book {
    format: DocFormat,
    blocks: Vec<DocBlock>,
    sections: Vec<DocSection>,
    chapters: Vec<DocChapter>,
    warnings: Vec<String>,
    /// Cells with something in them, over all the sheets.
    cells: usize,
    /// Hidden sheets left out.
    hidden: usize,
}

impl Book {
    pub fn new(format: DocFormat) -> Self {
        Self {
            format,
            blocks: Vec::new(),
            sections: Vec::new(),
            chapters: Vec::new(),
            warnings: Vec::new(),
            cells: 0,
            hidden: 0,
        }
    }

    pub fn hidden_sheet(&mut self) {
        self.hidden += 1;
    }

    /// Whether the cell budget is spent: no more sheets are worth opening.
    pub fn full(&self) -> bool {
        self.cells >= MAX_CELLS
    }

    pub fn warn(&mut self, words: String) {
        self.warnings.push(words);
    }

    pub fn finish(mut self, meta: DocMeta) -> DocText {
        if self.cells >= MAX_CELLS {
            self.warnings.push(format!(
                "The workbook has more than {MAX_CELLS} cells; the rest were left unread."
            ));
        }
        if self.hidden > 0 {
            self.warnings.push(format!("{} hidden sheet(s) were left out.", self.hidden));
        }
        let mut doc = DocText::new(self.format);
        doc.meta = meta;
        doc.blocks = self.blocks;
        doc.sections = self.sections;
        doc.chapters = self.chapters;
        doc.warnings = self.warnings;
        if doc.blocks.is_empty() {
            doc.warnings.push("This workbook has nothing in its cells.".into());
        }
        super::finish_flow(&mut doc);
        doc
    }
}

/// One sheet being read: its heading is in place and its rows follow.
pub(super) struct Sheet<'b> {
    book: &'b mut Book,
    name: String,
    start: usize,
    rows: usize,
    columns_cut: bool,
    rows_cut: bool,
}

impl<'b> Sheet<'b> {
    pub fn begin(book: &'b mut Book, name: &str) -> Self {
        let name = tidy(name, 120);
        let start = book.blocks.len();
        book.blocks.push(DocBlock {
            kind: DocBlockKind::Heading,
            level: 1,
            text: name.clone(),
            html: escape(&name),
            ..DocBlock::default()
        });
        Self { book, name, start, rows: 0, columns_cut: false, rows_cut: false }
    }

    /// Add a row of cells, trailing empty ones dropped, an interior empty one
    /// kept so the columns line up. Returns whether to go on: `false` once a
    /// limit is reached. A row with nothing in it is no row.
    pub fn row(&mut self, mut cells: Vec<String>) -> bool {
        if cells.len() > MAX_COLS {
            cells.truncate(MAX_COLS);
            self.columns_cut = true;
        }
        let cells: Vec<String> = cells.iter().map(|cell| tidy(cell, 2000)).collect();
        let used = cells.iter().rposition(|cell| !cell.is_empty()).map_or(0, |at| at + 1);
        if used == 0 {
            return true;
        }
        if self.rows >= MAX_ROWS {
            self.rows_cut = true;
            return false;
        }
        let held = cells[..used].iter().filter(|cell| !cell.is_empty()).count();
        if self.book.cells + held > MAX_CELLS {
            self.book.cells = MAX_CELLS;
            return false;
        }
        let pairs: Vec<(String, String)> =
            cells[..used].iter().map(|cell| (cell.clone(), escape(cell))).collect();
        if let Some(block) = row_block(&pairs) {
            self.book.blocks.push(block);
            self.rows += 1;
            self.book.cells += held;
        }
        true
    }

    /// The sheet is done. One with no rows leaves nothing behind.
    pub fn finish(self) {
        let Sheet { book, name, start, rows, columns_cut, rows_cut } = self;
        if rows == 0 {
            book.blocks.truncate(start);
            return;
        }
        if rows_cut {
            book.warnings
                .push(format!("Sheet \"{name}\" has more than {MAX_ROWS} rows; only the first {MAX_ROWS} were read."));
        }
        if columns_cut {
            book.warnings.push(format!(
                "Sheet \"{name}\" has more than {MAX_COLS} columns; the rest were left out."
            ));
        }
        book.sections.push(DocSection {
            title: name,
            level: 1,
            page: 0,
            block: start as u32,
            parent: None,
            at_ms: None,
        });
        book.chapters.push(DocChapter {
            first_block: start as u32,
            blocks: (book.blocks.len() - start) as u32,
            href: String::new(),
        });
    }
}

// ---- the workbook ------------------------------------------------------------

/// Read a file's bytes as a document.
pub fn parse(bytes: &[u8]) -> Result<DocText, ParseError> {
    let mut zip = Archive::open(bytes, NOT_XLSX)?;
    let main = main_part(&mut zip, "xl/workbook.xml");
    let text = zip.required(&main, NOT_XLSX)?;
    let doc = dom(&text)?;
    if doc.root_element().tag_name().name() != "workbook" {
        return Err(ParseError(format!("This is not {NOT_XLSX}.")));
    }
    let package = rels(&mut zip, &main);
    let date1904 = doc
        .descendants()
        .find(|n| is_named(n, "workbookPr"))
        .and_then(|n| n.attribute("date1904"))
        .is_some_and(|v| matches!(v, "1" | "true"));

    let part = |suffix: &str, default: &str| {
        rel_of_kind(&package, suffix).map(|r| r.target.clone()).unwrap_or_else(|| default.into())
    };
    let strings = zip
        .xml(&part("/sharedStrings", "xl/sharedStrings.xml"))
        .ok()
        .flatten()
        .map(|text| shared_strings(&text))
        .unwrap_or_default();
    let styles = zip
        .xml(&part("/styles", "xl/styles.xml"))
        .ok()
        .flatten()
        .map(|text| date_styles(&text))
        .unwrap_or_default();
    let know = Know { strings, styles, date1904 };

    let mut book = Book::new(DocFormat::Xlsx);
    for sheet in doc.descendants().filter(|n| is_named(n, "sheet")) {
        let name = sheet.attribute("name").unwrap_or("Sheet");
        if matches!(sheet.attribute("state"), Some("hidden" | "veryHidden")) {
            book.hidden_sheet();
            continue;
        }
        // A chart sheet is no worksheet: it has no cells.
        let Some(rel) = rel_id(&sheet)
            .and_then(|id| package.iter().find(|rel| rel.id == id))
            .filter(|rel| rel.kind.ends_with("/worksheet"))
        else {
            continue;
        };
        if book.full() {
            break;
        }
        let data = match zip.read(&rel.target) {
            Ok(Some(data)) => data,
            Ok(None) => continue,
            Err(error) => {
                book.warn(format!("Sheet \"{}\" was left unread: {error}", tidy(name, 120)));
                continue;
            }
        };
        let mut out = Sheet::begin(&mut book, name);
        read_sheet(&data, &know, &mut out);
        out.finish();
    }
    let meta = core_meta(&mut zip);
    Ok(book.finish(meta))
}

/// What the workbook says about how to read its cells.
struct Know {
    strings: Vec<String>,
    /// Whether the cell format with this index is a date or a time.
    styles: Vec<bool>,
    date1904: bool,
}

/// The shared strings: each `si`'s text, rich runs joined, phonetic guides
/// left out.
fn shared_strings(text: &str) -> Vec<String> {
    let Ok(doc) = dom(text) else { return Vec::new() };
    doc.root_element()
        .children()
        .filter(|n| is_named(n, "si"))
        .map(|si| {
            let mut out = String::new();
            gather_text(si, &mut out, 0);
            // Many cells may point at one string: keep what a cell shows, once.
            tidy(&out, 2000)
        })
        .collect()
}

/// The most text taken from one shared string: a cell shows 2000 characters,
/// and the rest is room for spaces that tidying folds away.
const GATHER_CAP: usize = 16_000;

fn gather_text(node: roxmltree::Node<'_, '_>, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    for child in children(node) {
        if out.len() >= GATHER_CAP {
            return;
        }
        match child.tag_name().name() {
            "t" => {
                let text = child.text().unwrap_or_default();
                let mut end = text.len().min(GATHER_CAP - out.len());
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&text[..end]);
            }
            "r" => gather_text(child, out, depth + 1),
            _ => {}
        }
    }
}

/// For each cell format (`cellXfs/xf`), whether it shows a date or a time.
fn date_styles(text: &str) -> Vec<bool> {
    let Ok(doc) = dom(text) else { return Vec::new() };
    let mut custom: HashMap<u32, String> = HashMap::new();
    for fmt in doc.descendants().filter(|n| is_named(n, "numFmt")) {
        if let (Some(id), Some(code)) = (
            fmt.attribute("numFmtId").and_then(|v| v.parse::<u32>().ok()),
            fmt.attribute("formatCode"),
        ) {
            custom.insert(id, code.to_string());
        }
    }
    let Some(xfs) = doc.descendants().find(|n| is_named(n, "cellXfs")) else {
        return Vec::new();
    };
    xfs.children()
        .filter(|n| is_named(n, "xf"))
        .map(|xf| {
            let id = xf.attribute("numFmtId").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
            match custom.get(&id) {
                Some(code) => is_date_format(code),
                None => matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58),
            }
        })
        .collect()
}

/// Whether a custom number format shows a date or a time: one of its
/// letters for a day, month, year, hour or second stands outside quotes,
/// brackets (colours, conditions) and escapes.
pub(super) fn is_date_format(code: &str) -> bool {
    let mut chars = code.chars();
    let mut quoted = false;
    let mut bracket = String::new();
    let mut in_bracket = false;
    while let Some(ch) = chars.next() {
        if quoted {
            quoted = ch != '"';
        } else if in_bracket {
            if ch == ']' {
                in_bracket = false;
                // [h], [mm], [ss]: elapsed time.
                let word = bracket.to_ascii_lowercase();
                if !word.is_empty() && word.chars().all(|c| matches!(c, 'h' | 'm' | 's')) {
                    return true;
                }
                bracket.clear();
            } else {
                bracket.push(ch);
            }
        } else {
            match ch {
                '"' => quoted = true,
                '[' => in_bracket = true,
                '\\' | '_' | '*' => {
                    chars.next();
                }
                'd' | 'D' | 'y' | 'Y' | 'h' | 'H' | 's' | 'S' | 'm' | 'M' => return true,
                _ => {}
            }
        }
    }
    false
}

// ---- a sheet's cells ----------------------------------------------------------

/// The column a cell reference ("BC12") is in, from 0.
fn column_of(reference: &str) -> Option<usize> {
    let mut column = 0usize;
    let mut any = false;
    for ch in reference.chars().take_while(char::is_ascii_alphabetic) {
        column = column
            .saturating_mul(26)
            .saturating_add(ch.to_ascii_uppercase() as usize - 'A' as usize + 1);
        any = true;
    }
    any.then(|| column - 1)
}

/// An attribute's value as text, whatever the file's escapes.
fn attribute(e: &BytesStart<'_>, name: &[u8]) -> Option<String> {
    e.attributes()
        .with_checks(false)
        .flatten()
        .find(|a| a.key.local_name().as_ref() == name)
        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
}

fn read_sheet(data: &[u8], know: &Know, out: &mut Sheet<'_>) {
    let mut reader = Reader::from_reader(data);
    let mut row: Vec<String> = Vec::new();
    let mut next_col = 0usize;
    // The cell being read.
    let mut cell: Option<(usize, String, Option<usize>)> = None;
    let mut text = String::new();
    // Which element's text is being gathered, and how deep a phonetic guide.
    let mut in_value = false;
    let mut in_inline = false;
    let mut in_t = false;
    let mut phonetic = 0usize;
    let mut broken = false;

    loop {
        let event = match reader.read_event() {
            Ok(event) => event,
            Err(_) => {
                broken = true;
                break;
            }
        };
        match event {
            Event::Start(e) => match e.local_name().as_ref() {
                b"row" => {
                    row.clear();
                    next_col = 0;
                }
                b"c" => {
                    let col = attribute(&e, b"r").and_then(|r| column_of(&r)).unwrap_or(next_col);
                    let kind = attribute(&e, b"t").unwrap_or_default();
                    let style = attribute(&e, b"s").and_then(|s| s.parse::<usize>().ok());
                    cell = Some((col, kind, style));
                    text.clear();
                }
                b"v" if cell.is_some() => in_value = true,
                b"is" if cell.is_some() => in_inline = true,
                b"t" if in_inline && phonetic == 0 => in_t = true,
                b"rPh" if in_inline => phonetic += 1,
                _ => {}
            },
            Event::Empty(e) => {
                if e.local_name().as_ref() == b"c" {
                    let col = attribute(&e, b"r").and_then(|r| column_of(&r)).unwrap_or(next_col);
                    next_col = col + 1;
                }
            }
            Event::Text(t) => {
                if (in_value || in_t)
                    && let Ok(words) = t.decode()
                {
                    text.push_str(&words);
                }
            }
            Event::CData(t) => {
                if (in_value || in_t)
                    && let Ok(words) = t.decode()
                {
                    text.push_str(&words);
                }
            }
            Event::GeneralRef(r) => {
                if in_value || in_t {
                    if let Ok(Some(ch)) = r.resolve_char_ref() {
                        text.push(ch);
                    } else if let Ok(name) = r.decode() {
                        match name.as_ref() {
                            "amp" => text.push('&'),
                            "lt" => text.push('<'),
                            "gt" => text.push('>'),
                            "quot" => text.push('"'),
                            "apos" => text.push('\''),
                            _ => {}
                        }
                    }
                }
            }
            Event::End(e) => match e.local_name().as_ref() {
                b"v" => in_value = false,
                b"t" => in_t = false,
                b"rPh" if phonetic > 0 => phonetic -= 1,
                b"is" => in_inline = false,
                b"c" => {
                    if let Some((col, kind, style)) = cell.take() {
                        let value = cell_value(&kind, style, &text, know);
                        if col < MAX_COLS + 1 {
                            if row.len() <= col {
                                row.resize(col + 1, String::new());
                            }
                            row[col] = value;
                        } else if !value.is_empty() {
                            // Past the last column kept: the row has more.
                            row.resize(MAX_COLS + 1, String::new());
                        }
                        next_col = col + 1;
                    }
                    text.clear();
                }
                b"row" if !out.row(std::mem::take(&mut row)) => return,
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if broken {
        // Rows read before the damage are kept.
        out.row(std::mem::take(&mut row));
    }
}

/// What a cell shows.
fn cell_value(kind: &str, style: Option<usize>, text: &str, know: &Know) -> String {
    match kind {
        "s" => text
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|at| know.strings.get(at))
            .cloned()
            .unwrap_or_default(),
        "b" => match text.trim() {
            "1" => "TRUE".into(),
            "0" => "FALSE".into(),
            other => other.to_string(),
        },
        "str" | "inlineStr" | "e" | "d" => text.to_string(),
        _ => {
            let trimmed = text.trim();
            let Ok(number) = trimmed.parse::<f64>() else { return trimmed.to_string() };
            if !number.is_finite() {
                return trimmed.to_string();
            }
            let dated = style.and_then(|s| know.styles.get(s)).copied().unwrap_or(false);
            if dated && let Some(shown) = serial_date(number, know.date1904) {
                return shown;
            }
            show_number(number)
        }
    }
}

/// A number without the noise a binary fraction leaves: 0.1+0.2 is 0.3.
fn show_number(number: f64) -> String {
    if number == number.trunc() && number.abs() < 1e15 {
        return format!("{}", number as i64);
    }
    let rounded: f64 = format!("{number:.14e}").parse().unwrap_or(number);
    format!("{rounded}")
}

/// Days since 1970-01-01 of a civil date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date `days` after 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A spreadsheet's date serial as an ISO date, with the time if it has one:
/// "2024-03-05", "2024-03-05 13:30", or "13:30" for a time alone. `None` for
/// a number that is no date (negative, or past year 9999).
///
/// The 1900 system counts from 1899-12-31 and, for compatibility with a
/// program that came before it, has a 29 February 1900 that never was: serial
/// 60. The 1904 system counts from 1904-01-01 with no such day.
fn serial_date(serial: f64, date1904: bool) -> Option<String> {
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let mut whole = serial.floor() as i64;
    // Minutes, rounded: a second of noise in the fraction should not roll the
    // clock back.
    let mut minutes = ((serial - serial.floor()) * 1440.0).round() as i64;
    if minutes >= 1440 {
        minutes -= 1440;
        whole += 1;
    }
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    // Only the 1900 system has no day 0 to show; in 1904 serial 0 is 1 January.
    if whole == 0 && !date1904 {
        return Some(time);
    }
    let day = if date1904 {
        days_from_civil(1904, 1, 1) + whole
    } else if whole == 60 {
        let date = "1900-02-29".to_string();
        return Some(if minutes == 0 { date } else { format!("{date} {time}") });
    } else if whole < 60 {
        days_from_civil(1899, 12, 31) + whole
    } else {
        days_from_civil(1899, 12, 30) + whole
    };
    let (year, month, date) = civil_from_days(day);
    let date = format!("{year:04}-{month:02}-{date:02}");
    Some(if minutes == 0 { date } else { format!("{date} {time}") })
}

#[cfg(test)]
mod tests {
    use super::super::zipped::fixtures::zipped;
    use super::*;

    const NS: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

    fn workbook(sheets: &str, extra: &[(&str, &str)], date1904: bool) -> Vec<u8> {
        let book = format!(
            r#"<workbook {NS}><workbookPr{}/><sheets>{sheets}</sheets></workbook>"#,
            if date1904 { r#" date1904="1""# } else { "" }
        );
        let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
            <Relationship Id="rId1" Type="http://x/worksheet" Target="worksheets/sheet1.xml"/>
            <Relationship Id="rId2" Type="http://x/worksheet" Target="worksheets/sheet2.xml"/>
            <Relationship Id="rId3" Type="http://x/worksheet" Target="worksheets/sheet3.xml"/>
            <Relationship Id="rId4" Type="http://x/chartsheet" Target="chartsheets/sheet4.xml"/></Relationships>"#;
        let mut parts =
            vec![("xl/workbook.xml", book.as_str()), ("xl/_rels/workbook.xml.rels", rels)];
        parts.extend_from_slice(extra);
        zipped(&parts)
    }

    fn sheet(rows: &str) -> String {
        format!(r#"<worksheet {NS}><sheetData>{rows}</sheetData></worksheet>"#)
    }

    #[test]
    fn sheets_are_sections_and_rows_are_paragraphs_of_cells() {
        let strings = r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
            <si><t>Name</t></si><si><r><t>Rich </t></r><r><rPr><b/></rPr><t>text</t></r><rPh><t>PHONETIC</t></rPh></si>
            <si><t>&lt;b&gt;tom &amp; jerry</t></si></sst>"#;
        let styles = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
            <numFmts><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/><numFmt numFmtId="165" formatCode="0.00&quot;d&quot;"/></numFmts>
            <cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/></cellXfs></styleSheet>"#;
        let one = sheet(
            r#"<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="D1" t="s"><v>2</v></c></row>
               <row r="2"><c r="A2"><v>0.30000000000000004</v></c><c r="B2" s="1"><v>45356</v></c><c r="C2" s="2"><v>45356.5625</v></c><c r="D2" s="3"><v>3</v></c><c r="E2" t="b"><v>1</v></c></row>
               <row r="3"><c r="A3" t="inlineStr"><is><t>inline</t></is></c><c r="B3" t="e"><v>#DIV/0!</v></c></row>
               <row r="4"><c r="A4"/></row>"#,
        );
        let two = sheet(r#"<row r="1"><c r="A1" t="str"><v>second</v></c></row>"#);
        let three = sheet(r#"<row r="1"><c r="A1"><v>hidden</v></c></row>"#);
        let bytes = workbook(
            r#"<sheet name="Budget" sheetId="1" r:id="rId1"/><sheet name="Notes &amp; more" sheetId="2" r:id="rId2"/><sheet name="Secret" sheetId="3" state="hidden" r:id="rId3"/><sheet name="Chart" sheetId="4" r:id="rId4"/>"#,
            &[
                ("xl/sharedStrings.xml", strings),
                ("xl/styles.xml", styles),
                ("xl/worksheets/sheet1.xml", &one),
                ("xl/worksheets/sheet2.xml", &two),
                ("xl/worksheets/sheet3.xml", &three),
            ],
            false,
        );
        let doc = parse(&bytes).unwrap();
        let shown: Vec<&str> = doc.blocks.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(
            shown,
            [
                "Budget",
                "Name | Rich text |  | <b>tom & jerry",
                "0.3 | 2024-03-05 | 2024-03-05 13:30 | 3 | TRUE",
                "inline | #DIV/0!",
                "Notes & more",
                "second",
            ]
        );
        assert_eq!(doc.blocks[1].html, "Name | Rich text |  | &lt;b&gt;tom &amp; jerry");
        assert_eq!(doc.format, DocFormat::Xlsx);
        assert_eq!(doc.sections.len(), 2);
        assert_eq!(doc.chapters.len(), 2);
        assert_eq!((doc.chapters[0].first_block, doc.chapters[0].blocks), (0, 4));
        assert_eq!(doc.warnings, ["1 hidden sheet(s) were left out."]);
        assert!(doc.pages >= 2);
    }

    #[test]
    fn one_huge_shared_string_is_cut_once_for_every_cell_that_uses_it() {
        let strings = format!(
            r#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><si><t>{}</t></si></sst>"#,
            "word ".repeat(200_000)
        );
        let cells = r#"<c t="s"><v>0</v></c>"#.repeat(50);
        let rows: String = (1..=20).map(|r| format!(r#"<row r="{r}">{cells}</row>"#)).collect();
        let data = sheet(&rows);
        let bytes = workbook(
            r#"<sheet name="Big" r:id="rId1"/>"#,
            &[("xl/worksheets/sheet1.xml", &data), ("xl/sharedStrings.xml", &strings)],
            false,
        );
        let doc = parse(&bytes).unwrap();
        assert_eq!(doc.blocks.iter().filter(|b| b.text.len() > 1000).count(), 20);
        assert!(doc.blocks.iter().all(|b| b.text.len() < 50 * 2010 + 200));
    }

    #[test]
    fn rows_columns_and_cells_are_capped_with_a_warning_naming_the_sheet() {
        let mut rows = String::new();
        for r in 1..=MAX_ROWS + 5 {
            rows.push_str(&format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c></row>"#));
        }
        let wide = sheet(&format!(
            r#"<row r="1">{}</row>"#,
            (0..MAX_COLS + 20)
                .map(|c| format!(r#"<c t="str"><v>x{c}</v></c>"#))
                .collect::<String>()
        ));
        let long = sheet(&rows);
        let bytes = workbook(
            r#"<sheet name="Long" r:id="rId1"/><sheet name="Wide" r:id="rId2"/>"#,
            &[("xl/worksheets/sheet1.xml", &long), ("xl/worksheets/sheet2.xml", &wide)],
            false,
        );
        let doc = parse(&bytes).unwrap();
        assert!(
            doc.warnings.iter().any(|w| w.contains("\"Long\"") && w.contains("10000 rows")),
            "{:?}",
            doc.warnings
        );
        assert!(
            doc.warnings.iter().any(|w| w.contains("\"Wide\"") && w.contains("200 columns")),
            "{:?}",
            doc.warnings
        );
        let long_rows = doc.blocks.iter().filter(|b| b.text.parse::<usize>().is_ok()).count();
        assert_eq!(long_rows, MAX_ROWS);
        let wide_row = doc.blocks.last().unwrap();
        assert_eq!(wide_row.text.split(" | ").count(), MAX_COLS);
    }

    #[test]
    fn dates_follow_the_number_format_and_the_calendar() {
        assert_eq!(serial_date(1.0, false).as_deref(), Some("1900-01-01"));
        assert_eq!(serial_date(59.0, false).as_deref(), Some("1900-02-28"));
        assert_eq!(serial_date(60.0, false).as_deref(), Some("1900-02-29"));
        assert_eq!(serial_date(61.0, false).as_deref(), Some("1900-03-01"));
        assert_eq!(serial_date(45356.0, false).as_deref(), Some("2024-03-05"));
        assert_eq!(serial_date(0.75, false).as_deref(), Some("18:00"));
        assert_eq!(serial_date(0.0, true).as_deref(), Some("1904-01-01"));
        assert_eq!(serial_date(0.5, true).as_deref(), Some("1904-01-01 12:00"));
        assert_eq!(serial_date(0.0, false).as_deref(), Some("00:00"));
        assert_eq!(serial_date(1.0, true).as_deref(), Some("1904-01-02"));
        assert_eq!(serial_date(43894.0, true).as_deref(), Some("2024-03-05"));
        assert_eq!(serial_date(-1.0, false), None);
        assert!(is_date_format("dd/mm/yyyy"));
        assert!(is_date_format("[$-409]h:mm AM/PM"));
        assert!(is_date_format("[h]:mm:ss"));
        assert!(!is_date_format("0.00\"days\""));
        assert!(!is_date_format("[Red]#,##0.00"));
        assert!(!is_date_format("General"));
        assert!(!is_date_format("0.00E+00"));
        assert_eq!(column_of("A1"), Some(0));
        assert_eq!(column_of("AA10"), Some(26));
        assert_eq!(column_of("12"), None);
        assert_eq!(show_number(1e20), "100000000000000000000");
        assert_eq!(show_number(-2.5), "-2.5");
    }

    #[test]
    fn a_workbook_that_is_not_one_is_refused() {
        assert!(parse(&zipped(&[("hello.txt", "hi")])).is_err());
        assert!(parse(b"not a zip").is_err());
        let bytes = workbook("", &[], false);
        let doc = parse(&bytes).unwrap();
        assert!(doc.blocks.is_empty());
        assert!(!doc.warnings.is_empty());
    }
}
