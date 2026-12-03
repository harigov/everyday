//! Reading comma-, semicolon- and tab-separated values. See
//! `docs/plans/extraction.md`.
//!
//! A row is one paragraph of its cells joined by ` | `. The separator is
//! whichever of tab, semicolon and comma the first line has most of outside
//! quotes; quoting is RFC 4180's (a doubled quote is a quote, a quoted cell
//! may hold line breaks, which become spaces).

use jatayu_core::documents::{DocFormat, DocMeta, DocText};

use super::xlsx::MAX_COLS;
use super::zipped::{Flow, flowing, row_block, tidy};
use super::{ParseError, decode, escape};

/// The most rows read from one file: a data export can run to millions, and
/// what is useful to ask about is near the top.
const MAX_CSV_ROWS: usize = 20_000;

/// The most of one cell held while reading: 2000 characters are kept, the
/// rest is room for spaces that tidying folds away.
const CELL_CAP: usize = 16_000;

/// Read a file's bytes as a document.
pub fn parse(bytes: &[u8]) -> Result<DocText, ParseError> {
    let text = decode(bytes, false);
    let text = text.trim_start_matches('\u{feff}');
    let delimiter = sniff(text);
    let mut flow = Flow::default();
    let mut capped = false;
    let mut columns_cut = false;
    for mut cells in rows(text, delimiter) {
        if cells.len() > MAX_COLS {
            cells.truncate(MAX_COLS);
            columns_cut = true;
        }
        let used = cells.iter().rposition(|c| !c.is_empty()).map_or(0, |at| at + 1);
        if used == 0 {
            continue;
        }
        if flow.blocks.len() >= MAX_CSV_ROWS {
            capped = true;
            break;
        }
        let pairs: Vec<(String, String)> =
            cells[..used].iter().map(|c| (c.clone(), escape(c))).collect();
        if let Some(block) = row_block(&pairs) {
            flow.push(block);
        }
    }
    let mut doc = flowing(DocFormat::Csv, DocMeta::default(), flow, "This file has no text in it.");
    if capped {
        doc.warnings.push(format!(
            "This file has more than {MAX_CSV_ROWS} rows; only the first {MAX_CSV_ROWS} were read."
        ));
    }
    if columns_cut {
        doc.warnings
            .push(format!("Some rows have more than {MAX_COLS} columns; the rest were left out."));
    }
    Ok(doc)
}

/// The separator the file uses. Tab wins when the first lines are tab
/// separated (a header of two or more fields, and every other line among the
/// first few has a tab too), since a real CSV rarely has a tab outside its
/// quotes and a TSV's cells often hold commas. Otherwise the most common of
/// semicolon and comma in the first line outside quotes, comma if neither.
fn sniff(text: &str) -> char {
    let lines: Vec<_> = first_lines(text, 5).collect();
    if !lines.is_empty() && lines.iter().all(|(tabs, _, _)| *tabs > 0) {
        return '\t';
    }
    let (_, semicolons, commas) = lines.first().copied().unwrap_or_default();
    // A tie goes to comma.
    if semicolons > commas { ';' } else { ',' }
}

/// For each of the first `n` non-empty lines outside quotes: how many tabs,
/// semicolons and commas it holds.
fn first_lines(text: &str, n: usize) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    std::iter::from_fn(move || {
        let mut counts = (0, 0, 0);
        let mut seen = false;
        for ch in chars.by_ref() {
            match ch {
                '"' => {
                    quoted = !quoted;
                    seen = true;
                }
                '\n' | '\r' if !quoted => {
                    if seen {
                        return Some(counts);
                    }
                }
                _ if quoted => seen = true,
                '\t' => counts.0 += 1,
                ';' => counts.1 += 1,
                ',' => counts.2 += 1,
                other => seen |= !other.is_whitespace(),
            }
        }
        seen.then_some(counts)
    })
    .take(n)
}

/// The rows of `text`, each a list of cells tidied into one line.
fn rows(text: &str, delimiter: char) -> impl Iterator<Item = Vec<String>> + '_ {
    let mut chars = text.chars().peekable();
    std::iter::from_fn(move || {
        chars.peek()?;
        let mut cells: Vec<String> = Vec::new();
        let mut cell = String::new();
        let mut quoted = false;
        let mut was_quoted = false;
        while let Some(ch) = chars.next() {
            if quoted {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        chars.next();
                        cell.push('"');
                    } else {
                        quoted = false;
                    }
                } else if cell.len() < CELL_CAP {
                    cell.push(ch);
                }
            } else if ch == '"' && cell.trim().is_empty() && !was_quoted {
                quoted = true;
                was_quoted = true;
                cell.clear();
            } else if ch == delimiter {
                // Past the column cap `parse` only needs to see there are more.
                if cells.len() <= MAX_COLS {
                    cells.push(tidy(&cell, 2000));
                }
                cell.clear();
                was_quoted = false;
            } else if ch == '\n' || ch == '\r' {
                if ch == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                break;
            } else if cell.len() < CELL_CAP {
                cell.push(ch);
            }
        }
        if cells.len() <= MAX_COLS {
            cells.push(tidy(&cell, 2000));
        }
        Some(cells)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(doc: &DocText) -> Vec<&str> {
        doc.blocks.iter().map(|b| b.text.as_str()).collect()
    }

    #[test]
    fn rows_are_paragraphs_of_cells_whatever_the_separator() {
        let doc = parse(b"name,qty\nTea,4\r\n\"Salt, fine\",\"say \"\"hi\"\"\"\n\n,\n").unwrap();
        assert_eq!(lines(&doc), ["name | qty", "Tea | 4", "Salt, fine | say \"hi\""]);
        assert_eq!(doc.format, DocFormat::Csv);
        assert_eq!(doc.chapters.len(), 1);
        let doc = parse(b"a;b;c\n1;2,5;3\n").unwrap();
        assert_eq!(lines(&doc), ["a | b | c", "1 | 2,5 | 3"]);
        let doc = parse("\u{feff}a\tb\tc, d\n1\t2\t3\n".as_bytes()).unwrap();
        assert_eq!(lines(&doc), ["a | b | c, d", "1 | 2 | 3"]);
    }

    #[test]
    fn a_tsv_with_commas_in_its_cells_is_split_on_tabs() {
        let doc = parse(b"name\tnote, long\tqty, units\nTea\tblack, loose\t4\n").unwrap();
        assert_eq!(lines(&doc), ["name | note, long | qty, units", "Tea | black, loose | 4"]);
        // A comma file whose later line happens to hold a tab stays comma.
        let doc = parse(b"a,b\nc\td,e\n").unwrap();
        assert_eq!(lines(&doc), ["a | b", "c d | e"]);
    }

    #[test]
    fn a_quoted_cell_may_hold_line_breaks_and_markup_is_text() {
        let doc = parse(b"note,x\n\"line one\nline two\",<b>&</b>\n").unwrap();
        assert_eq!(lines(&doc), ["note | x", "line one line two | <b>&</b>"]);
        assert_eq!(doc.blocks[1].html, "line one line two | &lt;b&gt;&amp;&lt;/b&gt;");
    }

    #[test]
    fn interior_empty_cells_keep_the_columns_and_long_files_are_cut() {
        let doc = parse(b"a,,c,\n").unwrap();
        assert_eq!(lines(&doc), ["a |  | c"]);
        let mut long = String::new();
        for n in 0..MAX_CSV_ROWS + 3 {
            long.push_str(&format!("{n},x\n"));
        }
        let doc = parse(long.as_bytes()).unwrap();
        assert_eq!(doc.blocks.len(), MAX_CSV_ROWS);
        assert!(doc.warnings.iter().any(|w| w.contains("20000 rows")));
    }

    #[test]
    fn a_row_of_only_delimiters_is_cut_at_the_column_cap_without_holding_them_all() {
        let line = ",".repeat(MAX_COLS * 50);
        let cells = rows(&format!("{line}\nx\n"), ',').next().unwrap();
        assert_eq!(cells.len(), MAX_COLS + 1);
        let doc = parse(format!("a{line}b\n").as_bytes()).unwrap();
        assert!(doc.warnings.iter().any(|w| w.contains("200 columns")), "{:?}", doc.warnings);
        let long = format!("{}\n", "y".repeat(1_000_000));
        let doc = parse(long.as_bytes()).unwrap();
        assert!(doc.blocks[0].text.len() <= 2010);
    }

    #[test]
    fn nothing_in_it_says_so() {
        let doc = parse(b"").unwrap();
        assert!(doc.blocks.is_empty());
        assert_eq!(doc.warnings, ["This file has no text in it."]);
    }
}
