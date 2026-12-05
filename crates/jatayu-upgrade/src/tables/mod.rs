//! Every table of a format-1 vault database (schema 40), and what is sealed
//! in each one.
//!
//! A table is listed once, in one of the group files, with every column that
//! holds a sealed value and how that value's associated data (AAD) is built.
//! A table with nothing sealed is still listed (with `sealed: &[]`), so that
//! [`check_coverage`] can refuse a database holding a table this tool has no
//! rule for -- a forgotten table must stop the upgrade, never vanish from it.
//!
//! # How a label is spelled
//!
//! Format 1 sealed every value under a label of the shape
//! `<prefix>.<word>[:<key>]`: `everyday.entry.v1:<entry id>`,
//! `karmayoga.karma-book.v1`. The 1.0 format keeps the shape and replaces the
//! prefix with `jatayu`. A [`Label`] therefore names the prefix family the
//! value was sealed under, the `<word>` (everything between the prefix's dot
//! and the key's colon, version included), and the columns whose text forms,
//! joined by `:`, make up the key. Anything that does not fit that shape is an
//! [`Aad::Custom`] pair of functions.

pub mod g1;
pub mod g2;
pub mod g3;
pub mod g4;

use crate::{Result, fail};
use rusqlite::types::Value;

/// The name a label was spelled with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// `everyday.` -- the first name; most labels.
    Everyday,
    /// `karmayoga.` -- labels added between November 14 and 26 2026.
    KarmaYoga,
    /// `jatayu.` -- already current; such a value is re-sealed unchanged.
    Jatayu,
}

impl Family {
    pub fn prefix(self) -> &'static str {
        match self {
            Family::Everyday => "everyday",
            Family::KarmaYoga => "karmayoga",
            Family::Jatayu => "jatayu",
        }
    }
}

/// Which key a column is sealed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyRef {
    /// The vault's data key itself (almost everything).
    Dek,
    /// A subkey of the data key derived with this OLD label (no format-1
    /// table needed it; kept so a table that did would say so here) (BLAKE3
    /// `derive_key(label, dek)`); give the label exactly as format 1 spelled it.
    #[allow(dead_code)]
    Subkey(&'static str),
}

/// A label of the standard shape: see the module docs.
#[derive(Debug, Clone, Copy)]
pub struct Label {
    pub family: Family,
    /// Between `<prefix>.` and the `:` -- e.g. `"entry.v1"`, `"agent-settings.v1"`.
    pub word: &'static str,
    /// Columns whose text forms, joined by `:`, follow `<prefix>.<word>:`.
    /// Empty: the label has no `:` part at all.
    pub key: &'static [&'static str],
}

// `old`/`new` name the two label spellings (format 1, 1.0), not constructors.
#[allow(clippy::new_ret_no_self, clippy::wrong_self_convention)]
impl Label {
    pub const fn everyday(word: &'static str, key: &'static [&'static str]) -> Self {
        Self { family: Family::Everyday, word, key }
    }
    pub const fn karmayoga(word: &'static str, key: &'static [&'static str]) -> Self {
        Self { family: Family::KarmaYoga, word, key }
    }
    pub const fn jatayu(word: &'static str, key: &'static [&'static str]) -> Self {
        Self { family: Family::Jatayu, word, key }
    }

    fn spell(&self, prefix: &str, row: &Row) -> Result<Vec<u8>> {
        let mut s = format!("{prefix}.{}", self.word);
        if !self.key.is_empty() {
            let parts = self.key.iter().map(|c| row.text(c)).collect::<Result<Vec<_>>>()?;
            s.push(':');
            s.push_str(&parts.join(":"));
        }
        Ok(s.into_bytes())
    }

    /// The AAD format 1 sealed this value under.
    pub fn old(&self, row: &Row) -> Result<Vec<u8>> {
        self.spell(self.family.prefix(), row)
    }

    /// The AAD the 1.0 format seals it under.
    pub fn new(&self, row: &Row) -> Result<Vec<u8>> {
        self.spell(Family::Jatayu.prefix(), row)
    }
}

/// How one sealed column's AAD is built.
#[derive(Debug, Clone, Copy)]
pub enum Aad {
    Label(Label),
    /// For a label that is not `<prefix>.<word>[:<cols>]`: build both forms by hand.
    Custom {
        old: fn(&Row) -> Result<Vec<u8>>,
        new: fn(&Row) -> Result<Vec<u8>>,
    },
}

#[allow(clippy::new_ret_no_self, clippy::wrong_self_convention)]
impl Aad {
    pub fn old(&self, row: &Row) -> Result<Vec<u8>> {
        match self {
            Aad::Label(l) => l.old(row),
            Aad::Custom { old, .. } => old(row),
        }
    }
    pub fn new(&self, row: &Row) -> Result<Vec<u8>> {
        match self {
            Aad::Label(l) => l.new(row),
            Aad::Custom { new, .. } => new(row),
        }
    }
}

/// What a column's plaintext is, once opened -- for the census's search and
/// for transforms. It does not change how the value is re-sealed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plain {
    /// A JSON document (serde_json of a record).
    Json,
    /// UTF-8 text that is not JSON (HTML, Markdown...).
    #[allow(dead_code)]
    Text,
    /// Anything else (compressed, binary, a key). Searched for nothing.
    Bytes,
}

/// One sealed column.
#[derive(Debug, Clone, Copy)]
pub struct Sealed {
    pub column: &'static str,
    pub aad: Aad,
    pub key: KeyRef,
    pub plain: Plain,
}

impl Sealed {
    /// The common case: sealed with the data key under a standard label.
    pub const fn dek(column: &'static str, label: Label, plain: Plain) -> Self {
        Self { column, aad: Aad::Label(label), key: KeyRef::Dek, plain }
    }
}

/// One table.
#[derive(Debug, Clone, Copy)]
pub struct Table {
    pub name: &'static str,
    /// Every column holding a sealed value. Empty for a table of clear values
    /// only (a join table, a lookup of keyed tokens).
    pub sealed: &'static [Sealed],
    /// One line: what the table holds and, where it matters, where in the
    /// shipped code its AAD comes from (`crates/.../file.rs:fn`).
    #[allow(dead_code)] // documentation for whoever reads the table list
    pub note: &'static str,
}

/// Every table this tool knows, from all groups.
pub fn all() -> Vec<&'static Table> {
    g1::TABLES.iter().chain(g2::TABLES).chain(g3::TABLES).chain(g4::TABLES).collect()
}

/// Refuse a database holding a table no group lists, or a table listed twice.
pub fn check_coverage(names_in_db: &[String]) -> Result<()> {
    let known = all();
    let mut seen = std::collections::BTreeSet::new();
    for t in &known {
        if !seen.insert(t.name) {
            return Err(fail!("table {} is listed twice", t.name));
        }
    }
    let unknown: Vec<&String> = names_in_db
        .iter()
        .filter(|n| !n.starts_with("sqlite_") && !seen.contains(n.as_str()))
        .collect();
    if !unknown.is_empty() {
        return Err(fail!("no rule for table(s): {unknown:?}"));
    }
    Ok(())
}

/// One row, every column by name, as SQLite returned it.
#[derive(Debug, Clone)]
pub struct Row {
    pub cols: Vec<(String, Value)>,
}

impl Row {
    pub fn get(&self, col: &str) -> Option<&Value> {
        self.cols.iter().find(|(n, _)| n == col).map(|(_, v)| v)
    }

    /// The text form of a key column: TEXT as stored, INTEGER in decimal.
    /// NULL, REAL and BLOB are errors -- no label is built from them.
    pub fn text(&self, col: &str) -> Result<String> {
        match self.get(col) {
            Some(Value::Text(s)) => Ok(s.clone()),
            Some(Value::Integer(i)) => Ok(i.to_string()),
            Some(other) => Err(fail!("column {col} is not text or an integer: {other:?}")),
            None => Err(fail!("no column {col}")),
        }
    }

    pub fn blob(&self, col: &str) -> Option<&[u8]> {
        match self.get(col) {
            Some(Value::Blob(b)) => Some(b),
            _ => None,
        }
    }
}
