//! `jatayu-upgrade scan`: open everything the format-1 way and report.
//!
//! The census changes nothing. It opens the database read-only, streams every
//! table row by row (a vault's mail tables hold hundreds of thousands of
//! rows; none is ever held in memory), opens each sealed column under the AAD
//! format 1 sealed it with *and* checks the 1.0 AAD can be built for the same
//! row, walks the file stores, and searches the opened plaintext for the
//! [`markers`](crate::markers). A value that does not open is a failure that
//! stops the upgrade, never a row skipped.

use crate::files::{self, DirKind, FileReport};
use crate::key::{self, Source};
use crate::markers::{self, Marker};
use crate::tables::{self, Aad, KeyRef, Plain, Row, Table};
use crate::{Result, fail, old};
use jatayu_core::crypto::{AeadCipher, SecretKey};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Instant;

/// The database schema version this tool reads.
const SCHEMA_VERSION: i64 = 40;
/// Sample failures kept per column, and sample rows kept per marker hit.
const MAX_FAILURES: usize = 20;
const MAX_SAMPLES: usize = 5;
/// A progress line every this many rows.
const PROGRESS_EVERY: u64 = 50_000;

#[derive(Debug, Clone, Serialize)]
struct Failure {
    rowid: i64,
    key: String,
    error: String,
}

#[derive(Debug, Clone, Serialize)]
struct ColumnReport {
    column: &'static str,
    ok: u64,
    failed: u64,
    null: u64,
    failures: Vec<Failure>,
}

#[derive(Debug, Clone, Serialize)]
struct TableReport {
    table: &'static str,
    rows: u64,
    columns: Vec<ColumnReport>,
    /// Things wrong with the table as a whole (a declared sealed column the
    /// database does not have).
    problems: Vec<String>,
}

impl TableReport {
    fn failed(&self) -> u64 {
        self.columns.iter().map(|c| c.failed).sum::<u64>() + self.problems.len() as u64
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Totals {
    rows: u64,
    ok: u64,
    failed: u64,
    null: u64,
}

fn totals(tables: &[TableReport]) -> Totals {
    let mut t = Totals::default();
    for table in tables {
        t.rows += table.rows;
        t.failed += table.problems.len() as u64;
        for c in &table.columns {
            t.ok += c.ok;
            t.failed += c.failed;
            t.null += c.null;
        }
    }
    t
}

/// Marker hits: rows (or files) per (marker, table), with a few samples.
#[derive(Debug, Default)]
struct Hits {
    map: BTreeMap<(&'static str, String), HitCount>,
}

#[derive(Debug, Default, Clone)]
struct HitCount {
    rows: u64,
    samples: Vec<String>,
}

impl Hits {
    fn record(&mut self, marker: &'static Marker, table: &str, sample: String) {
        let hit = self.map.entry((marker.name, table.to_string())).or_default();
        hit.rows += 1;
        if hit.samples.len() < MAX_SAMPLES {
            hit.samples.push(sample);
        }
    }
}

#[derive(Debug, Serialize)]
struct HitReport {
    marker: &'static str,
    needle: &'static str,
    why: &'static str,
    table: String,
    rows: u64,
    samples: Vec<String>,
}

fn hit_reports(hits: &Hits) -> Vec<HitReport> {
    let mut out = Vec::new();
    for m in markers::MARKERS {
        for ((name, table), h) in &hits.map {
            if *name == m.name {
                out.push(HitReport {
                    marker: m.name,
                    needle: m.needle,
                    why: m.why,
                    table: table.clone(),
                    rows: h.rows,
                    samples: h.samples.clone(),
                });
            }
        }
    }
    out
}

struct Progress {
    rows: u64,
    started: Instant,
}

impl Progress {
    fn tick(&mut self, table: &str) {
        self.rows += 1;
        if self.rows.is_multiple_of(PROGRESS_EVERY) {
            eprintln!(
                "  {} rows opened ({:.0} s, in {table})",
                self.rows,
                self.started.elapsed().as_secs_f64()
            );
        }
    }
}

/// The cipher a sealed column opens with: the data key's, or a subkey's.
/// `None` for an unencrypted vault, whose "sealed" values are plaintext.
fn column_cipher(dek: &Option<SecretKey>, key: KeyRef) -> Option<AeadCipher> {
    match key {
        KeyRef::Dek => key::cipher(dek),
        KeyRef::Subkey(label) => dek.as_ref().map(|_| AeadCipher::new(&key::subkey(dek, label))),
    }
}

/// The first key column's value of a row, for naming a failure.
fn first_key(table: &Table, sealed_at: usize, row: &Row) -> String {
    let named = match &table.sealed[sealed_at].aad {
        Aad::Label(l) => l.key.first().and_then(|c| row.text(c).ok()),
        Aad::Custom { .. } => None,
    };
    named
        .or_else(|| row.cols.iter().find_map(|(n, _)| row.text(n).ok()))
        .unwrap_or_else(|| "?".into())
}

/// Stream one table: open every sealed value, search the plaintext.
fn census_table(
    conn: &Connection,
    table: &'static Table,
    dek: &Option<SecretKey>,
    hits: &mut Hits,
    progress: &mut Progress,
) -> Result<TableReport> {
    let ciphers: Vec<Option<AeadCipher>> =
        table.sealed.iter().map(|s| column_cipher(dek, s.key)).collect();
    let mut columns: Vec<ColumnReport> = table
        .sealed
        .iter()
        .map(|s| ColumnReport { column: s.column, ok: 0, failed: 0, null: 0, failures: Vec::new() })
        .collect();
    let mut report =
        TableReport { table: table.name, rows: 0, columns: Vec::new(), problems: Vec::new() };

    // `rowid` names the row in a failure; a WITHOUT ROWID table counts instead.
    let (mut stmt, has_rowid) =
        match conn.prepare(&format!("SELECT rowid, * FROM \"{}\"", table.name)) {
            Ok(s) => (s, true),
            Err(_) => (conn.prepare(&format!("SELECT * FROM \"{}\"", table.name))?, false),
        };
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let first = usize::from(has_rowid);
    let present: Vec<bool> =
        table.sealed.iter().map(|s| names[first..].iter().any(|n| n == s.column)).collect();
    for (s, here) in table.sealed.iter().zip(&present) {
        if !here {
            report.problems.push(format!("the database has no column {}.{}", table.name, s.column));
        }
    }

    let mut rows = stmt.query([])?;
    let mut counter: i64 = 0;
    while let Some(r) = rows.next()? {
        counter += 1;
        let rowid = if has_rowid { r.get::<_, i64>(0)? } else { counter };
        let mut cols = Vec::with_capacity(names.len() - first);
        for (i, name) in names.iter().enumerate().skip(first) {
            cols.push((name.clone(), r.get::<_, Value>(i)?));
        }
        let row = Row { cols };
        report.rows += 1;
        progress.tick(table.name);

        let mut row_markers: BTreeMap<&'static str, &'static Marker> = BTreeMap::new();
        for (i, sealed) in table.sealed.iter().enumerate() {
            if !present[i] {
                continue;
            }
            let col = &mut columns[i];
            let blob = match row.get(sealed.column) {
                Some(Value::Null) | None => {
                    col.null += 1;
                    continue;
                }
                Some(Value::Blob(b)) => b.as_slice(),
                Some(other) => {
                    let e = fail!("not a blob: {other:?}");
                    note_failure(col, rowid, first_key(table, i, &row), e.to_string());
                    continue;
                }
            };
            let opened = sealed
                .aad
                .new(&row)
                .map_err(|e| fail!("cannot build the 1.0 AAD: {e}"))
                .and_then(|_| {
                    sealed.aad.old(&row).map_err(|e| fail!("cannot build the format-1 AAD: {e}"))
                })
                .and_then(|old| key::open(&ciphers[i], &old, blob));
            match opened {
                Ok(plain) => {
                    col.ok += 1;
                    if matches!(sealed.plain, Plain::Json | Plain::Text) {
                        for m in markers::matching(table.name, &plain) {
                            row_markers.insert(m.name, m);
                        }
                    }
                }
                Err(e) => note_failure(col, rowid, first_key(table, i, &row), e.to_string()),
            }
        }
        for m in row_markers.values() {
            hits.record(m, table.name, rowid.to_string());
        }
    }
    report.columns = columns;
    Ok(report)
}

fn note_failure(col: &mut ColumnReport, rowid: i64, key: String, error: String) {
    col.failed += 1;
    if col.failures.len() < MAX_FAILURES {
        col.failures.push(Failure { rowid, key, error });
    }
}

// ---- file stores -----------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize)]
struct FileGroup {
    store: &'static str,
    files: u64,
    units_ok: u64,
    units_failed: u64,
    plain_bytes: u64,
    failures: Vec<String>,
}

impl FileGroup {
    fn new(store: &'static str) -> Self {
        Self { store, ..Self::default() }
    }

    fn add(&mut self, r: &FileReport) {
        self.files += 1;
        self.units_ok += r.units_ok;
        self.units_failed += r.errors.len() as u64;
        self.plain_bytes += r.plain_len;
        for (unit, why) in &r.errors {
            if self.failures.len() < MAX_FAILURES {
                self.failures.push(format!("{} unit {unit}: {why}", r.path.display()));
            }
        }
    }
}

#[derive(Debug, Serialize)]
struct StoreEntry {
    name: String,
    kind: String,
}

// ---- the whole census ------------------------------------------------------

#[derive(Debug, Serialize)]
struct Census {
    vault: String,
    database: String,
    format: u64,
    encrypted: bool,
    key_slots: usize,
    /// `None`: the header has no sealed backend settings.
    backend_settings_opens: Option<bool>,
    user_version: i64,
    tables_in_database: usize,
    tables_not_in_database: Vec<&'static str>,
    tables: Vec<TableReport>,
    store_entries: Vec<StoreEntry>,
    unknown_store_entries: Vec<String>,
    files: Vec<FileGroup>,
    markers: Vec<HitReport>,
    failures: u64,
}

pub fn run(vault: &Path, db: Option<&Path>, source: Source, report: Option<&Path>) -> Result<()> {
    let started = Instant::now();
    let header = key::read_header(vault)?;
    if header.format != 1 {
        return Err(fail!(
            "{} is not a format-1 vault (its header says format {}); this tool reads only format 1",
            vault.display(),
            header.format
        ));
    }
    let dek = key::unlock(vault, &header, &source)?;
    let mut failures: u64 = 0;

    let backend_settings_opens = match &header.backend_settings {
        Some(sealed) => {
            let ok = key::open(&key::cipher(&dek), old::BACKEND_SETTINGS_AAD, sealed).is_ok();
            if !ok {
                failures += 1;
            }
            Some(ok)
        }
        None => None,
    };
    println!(
        "vault {}: format 1, backend {}, {}, {} key slot(s), backend settings {}",
        vault.display(),
        header.backend,
        if header.is_encrypted() { "encrypted" } else { "not encrypted" },
        header.slots.len(),
        match backend_settings_opens {
            Some(true) => "open",
            Some(false) => "DO NOT OPEN",
            None => "absent",
        }
    );

    let db_path =
        db.map(Path::to_path_buf).unwrap_or_else(|| vault.join("store").join("jatayu.db"));
    if !db_path.exists() {
        return Err(fail!("no database at {}", db_path.display()));
    }
    let conn = Connection::open_with_flags(
        &db_path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| fail!("cannot open {} read-only: {e}", db_path.display()))?;
    let user_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if user_version != SCHEMA_VERSION {
        return Err(fail!(
            "{} is at schema version {user_version}; this tool reads version {SCHEMA_VERSION}",
            db_path.display()
        ));
    }
    let in_db: Vec<String> = {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
        stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?
    };
    tables::check_coverage(&in_db)?;

    let mut hits = Hits::default();
    let mut progress = Progress { rows: 0, started };
    let mut table_reports = Vec::new();
    let mut absent = Vec::new();
    for table in tables::all() {
        if !in_db.iter().any(|n| n == table.name) {
            absent.push(table.name);
            continue;
        }
        let t = census_table(&conn, table, &dek, &mut hits, &mut progress)?;
        failures += t.failed();
        table_reports.push(t);
    }

    // File stores.
    let store = vault.join("store");
    let entries = files::store_entries(&store)?;
    let mut unknown = Vec::new();
    for (name, kind) in &entries {
        if *kind == DirKind::Unknown {
            unknown.push(name.clone());
        }
    }
    failures += unknown.len() as u64;
    let mut media = FileGroup::new("media");
    files::blobs(&store, &dek, &mut |r| media.add(r))?;
    let mut packs = FileGroup::new("mail-packs");
    files::packs(&store, &dek, &mut |r| packs.add(r))?;
    let mut extracts = FileGroup::new("extracts");
    files::extracts(&store, &dek, &mut |r, plain| {
        extracts.add(r);
        if let Some(plain) = plain {
            for m in markers::matching("extracts", plain) {
                hits.record(m, "extracts", r.path.display().to_string());
            }
        }
    })?;
    let file_groups = vec![media, packs, extracts];
    failures += file_groups.iter().map(|g| g.units_failed).sum::<u64>();

    let census = Census {
        vault: vault.display().to_string(),
        database: db_path.display().to_string(),
        format: header.format,
        encrypted: header.is_encrypted(),
        key_slots: header.slots.len(),
        backend_settings_opens,
        user_version,
        tables_in_database: in_db.len(),
        tables_not_in_database: absent,
        tables: table_reports,
        store_entries: entries
            .iter()
            .map(|(name, kind)| StoreEntry { name: name.clone(), kind: format!("{kind:?}") })
            .collect(),
        unknown_store_entries: unknown,
        files: file_groups,
        markers: hit_reports(&hits),
        failures,
    };
    print_summary(&census, progress.started.elapsed().as_secs_f64());
    if let Some(path) = report {
        let json = serde_json::to_string_pretty(&census)?;
        std::fs::write(path, json).map_err(|e| fail!("cannot write {}: {e}", path.display()))?;
        println!("full census written to {}", path.display());
    }
    if failures > 0 {
        return Err(fail!("{failures} FAILURES"));
    }
    Ok(())
}

fn print_summary(c: &Census, seconds: f64) {
    println!();
    println!("{:<34} {:>10} {:>10} {:>8} {:>6}", "table", "rows", "sealed ok", "failed", "null");
    for t in &c.tables {
        let one = totals(std::slice::from_ref(t));
        println!(
            "{:<34} {:>10} {:>10} {:>8} {:>6}",
            t.table, one.rows, one.ok, one.failed, one.null
        );
        for p in &t.problems {
            println!("    PROBLEM: {p}");
        }
        for col in &t.columns {
            for f in &col.failures {
                println!(
                    "    FAILED {}.{} rowid {} key {}: {}{}",
                    t.table,
                    col.column,
                    f.rowid,
                    f.key,
                    f.error,
                    if col.failed > col.failures.len() as u64
                        && std::ptr::eq(f, col.failures.last().unwrap())
                    {
                        format!(" (and {} more)", col.failed - col.failures.len() as u64)
                    } else {
                        String::new()
                    }
                );
            }
        }
    }
    let all = totals(&c.tables);
    println!(
        "{:<34} {:>10} {:>10} {:>8} {:>6}",
        format!("TOTAL ({} tables)", c.tables.len()),
        all.rows,
        all.ok,
        all.failed,
        all.null
    );
    if !c.tables_not_in_database.is_empty() {
        println!(
            "tables with a rule but not in this database: {}",
            c.tables_not_in_database.join(", ")
        );
    }

    println!("\nstore/:");
    for e in &c.store_entries {
        println!(
            "  {:<30} {}{}",
            e.name,
            e.kind,
            if e.kind == "Unknown" { "   <-- NO RULE FOR THIS" } else { "" }
        );
    }
    for g in &c.files {
        println!(
            "  {:<12} {} file(s), {} unit(s) ok, {} failed, {} plaintext bytes",
            g.store, g.files, g.units_ok, g.units_failed, g.plain_bytes
        );
        for f in &g.failures {
            println!("    FAILED {f}");
        }
    }

    println!("\nmarkers (rows or files holding old names or old shapes):");
    if c.markers.is_empty() {
        println!("  none");
    }
    let mut last = "";
    for h in &c.markers {
        if h.marker != last {
            println!("  {}   [{}]\n    why: {}", h.marker, h.needle, h.why);
            last = h.marker;
        }
        println!("    {:<28} {:>8} row(s)   e.g. {}", h.table, h.rows, h.samples.join(", "));
    }

    println!("\n{:.0} s", seconds);
    if c.failures == 0 {
        println!("ALL OPENED");
    } else {
        println!("{} FAILURES", c.failures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::Label;

    const FAKE: Table = Table {
        name: "fake",
        sealed: &[
            crate::tables::Sealed::dek("data", Label::everyday("fake.v1", &["id"]), Plain::Json),
            crate::tables::Sealed::dek(
                "secret",
                Label::karmayoga("fake-secret.v1", &[]),
                Plain::Bytes,
            ),
        ],
        note: "test table",
    };

    fn key() -> Option<SecretKey> {
        Some(SecretKey::from_bytes([7u8; jatayu_core::crypto::KEY_LEN]))
    }

    /// Three rows: a good one holding an old name, a good one without, and one
    /// sealed under the wrong id. `secret` is NULL in the second.
    fn database() -> Connection {
        let dek = key();
        let c = key::cipher(&dek);
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE fake (id TEXT PRIMARY KEY, data BLOB, secret BLOB)", [])
            .unwrap();
        let put = |id: &str, sealed_as: &str, plain: &str, secret: Option<Vec<u8>>| {
            let data =
                key::seal(&c, format!("everyday.fake.v1:{sealed_as}").as_bytes(), plain.as_bytes())
                    .unwrap();
            conn.execute(
                "INSERT INTO fake VALUES (?1, ?2, ?3)",
                rusqlite::params![id, data, secret],
            )
            .unwrap();
        };
        let secret = key::seal(&c, b"karmayoga.fake-secret.v1", b"s").unwrap();
        put("a", "a", r#"{"x":"everyday://media/1","quickJobs":1}"#, Some(secret.clone()));
        put("b", "b", r#"{"x":1}"#, None);
        put("c", "WRONG", r#"{"x":2}"#, Some(secret));
        conn
    }

    #[test]
    fn counts_ok_failed_and_null_per_column() {
        let conn = database();
        let mut hits = Hits::default();
        let mut progress = Progress { rows: 0, started: Instant::now() };
        let t = census_table(&conn, &FAKE, &key(), &mut hits, &mut progress).unwrap();
        assert_eq!(t.rows, 3);
        let (data, secret) = (&t.columns[0], &t.columns[1]);
        assert_eq!((data.ok, data.failed, data.null), (2, 1, 0));
        assert_eq!((secret.ok, secret.failed, secret.null), (2, 0, 1));
        assert_eq!(data.failures.len(), 1);
        assert_eq!(data.failures[0].key, "c");
        assert_eq!(t.failed(), 1);
        assert_eq!(totals(&[t]), Totals { rows: 3, ok: 4, failed: 1, null: 1 });
    }

    #[test]
    fn marker_hits_are_counted_per_row_in_the_right_table() {
        let conn = database();
        let mut hits = Hits::default();
        let mut progress = Progress { rows: 0, started: Instant::now() };
        census_table(&conn, &FAKE, &key(), &mut hits, &mut progress).unwrap();
        let names: Vec<_> = hits.map.keys().map(|(m, t)| (*m, t.as_str())).collect();
        // quickJobs belongs to agent_settings only, so it is not a hit in `fake`.
        assert_eq!(names, vec![("name: everyday://", "fake")]);
        let h = &hits.map[&("name: everyday://", "fake".to_string())];
        assert_eq!((h.rows, h.samples.len()), (1, 1));
    }

    #[test]
    fn a_missing_sealed_column_is_a_problem_not_a_skip() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE fake (id TEXT, data BLOB)", []).unwrap();
        let mut hits = Hits::default();
        let mut progress = Progress { rows: 0, started: Instant::now() };
        let t = census_table(&conn, &FAKE, &key(), &mut hits, &mut progress).unwrap();
        assert_eq!(t.problems.len(), 1);
        assert_eq!(t.failed(), 1);
    }

    #[test]
    fn an_unencrypted_vault_passes_values_through() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE fake (id TEXT, data BLOB, secret BLOB)", []).unwrap();
        conn.execute(
            "INSERT INTO fake VALUES ('a', ?1, NULL)",
            [b"{\"y\":\"karmayoga://z\"}".to_vec()],
        )
        .unwrap();
        let mut hits = Hits::default();
        let mut progress = Progress { rows: 0, started: Instant::now() };
        let t = census_table(&conn, &FAKE, &None, &mut hits, &mut progress).unwrap();
        assert_eq!((t.columns[0].ok, t.failed()), (1, 0));
        assert!(hits.map.contains_key(&("name: karmayoga://", "fake".to_string())));
    }
}
