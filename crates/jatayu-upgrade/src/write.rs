//! Copy the database: a new `store/jatayu.db` with the 1.0 baseline schema,
//! every row carried with its clear columns unchanged and every sealed column
//! opened under its format-1 label, transformed, and sealed under its 1.0 label.
//!
//! The new file is made by the shipped store itself (so its schema is exactly
//! what 1.0 creates), emptied of anything the store seeded, and filled
//! through a second connection. The old file is opened read-only and never
//! written.

use crate::progress::{Progress, Totals};
use crate::tables::{self, Row, Table};
use crate::{Result, fail, key, transform};
use jatayu_core::crypto::{AeadCipher, Cipher, NullCipher, SecretKey};
use jatayu_core::store::StoreContext;
use jatayu_store_sqlite::SqliteStore;
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

/// The schema version of the database being read.
const OLD_SCHEMA_VERSION: i64 = 40;
/// The schema version the 1.0 store creates (the squashed baseline).
const BASELINE_SCHEMA_VERSION: i64 = 1;
/// Rows per transaction on the new database.
const BATCH_ROWS: u64 = 5_000;
/// A progress line every this many rows.
const PROGRESS_EVERY: u64 = 50_000;

/// Build `<new_store>/jatayu.db` from the format-1 database at `old_db`.
/// `new_store` exists and holds no database yet.
pub fn database(old_db: &Path, new_store: &Path, dek: &Option<SecretKey>) -> Result<Totals> {
    let new_db = new_store.join("jatayu.db");
    if new_db.exists() {
        return Err(fail!("{} already exists; the new tree must start empty", new_db.display()));
    }
    if !old_db.is_file() {
        return Err(fail!("no database at {}", old_db.display()));
    }
    create_empty(new_store, dek)?;

    let old = Connection::open_with_flags(
        old_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| fail!("cannot open {} read-only: {e}", old_db.display()))?;
    let new =
        Connection::open(&new_db).map_err(|e| fail!("cannot open {}: {e}", new_db.display()))?;

    let version: i64 = old.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version != OLD_SCHEMA_VERSION {
        return Err(fail!(
            "{} is at schema version {version}; this tool reads version {OLD_SCHEMA_VERSION}",
            old_db.display()
        ));
    }
    let version: i64 = new.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version != BASELINE_SCHEMA_VERSION {
        return Err(fail!(
            "the 1.0 store created schema version {version}, not the baseline {BASELINE_SCHEMA_VERSION}"
        ));
    }

    let old_names = table_names(&old)?;
    tables::check_coverage(&old_names)?;
    let new_names = table_names(&new)?;
    let plan = plan(&old, &new, &old_names, &new_names)?;

    // Anything the store put in at creation would collide with, or be mixed
    // into, the vault's own rows.
    for table in &plan {
        let seeded: i64 =
            new.query_row(&format!("SELECT count(*) FROM \"{}\"", table.table.name), [], |r| {
                r.get(0)
            })?;
        if seeded > 0 {
            eprintln!("  the new store seeded {seeded} row(s) in {}; removed", table.table.name);
            new.execute(&format!("DELETE FROM \"{}\"", table.table.name), [])?;
        }
    }

    // Not the vault's last word on durability: the new file is built from
    // scratch and discarded if anything fails. Foreign keys are checked once
    // at the end, when every table is whole.
    new.execute_batch(
        "PRAGMA foreign_keys = OFF; PRAGMA synchronous = OFF; PRAGMA journal_mode = OFF; \
         PRAGMA cache_size = -262144; PRAGMA temp_store = MEMORY;",
    )?;

    let mut totals = Totals::default();
    let mut progress = Progress::new("rows carried", PROGRESS_EVERY);
    for table in &plan {
        copy_table(&old, &new, table, dek, &mut totals, &mut progress)?;
    }
    carry_sequences(&old, &new, &old_names, &new_names)?;

    // Whole-database checks, cheap ones: every table holds what the old one
    // held, and nothing points at a row that is not there.
    for table in &plan {
        let name = table.table.name;
        let (was, is): (i64, i64) = (
            old.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| r.get(0))?,
            new.query_row(&format!("SELECT count(*) FROM \"{name}\""), [], |r| r.get(0))?,
        );
        if was != is {
            return Err(fail!("{name}: {was} rows in the old database, {is} in the new one"));
        }
    }
    let dangling: i64 =
        new.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
    if dangling > 0 {
        return Err(fail!(
            "the new database has {dangling} row(s) pointing at a row that is not there"
        ));
    }

    // Back to what the store expects, and fold the log into the file.
    let mode: String = new.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(fail!("could not return the new database to WAL mode (it says {mode})"));
    }
    new.execute_batch("PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON;")?;
    new.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
    new.close().map_err(|(_, e)| fail!("closing the new database: {e}"))?;
    old.close().map_err(|(_, e)| fail!("closing the old database: {e}"))?;
    // Written with synchronous off: put it on disk before anything trusts it.
    let file = new_store.join("jatayu.db");
    std::fs::File::open(&file)
        .and_then(|f| f.sync_all())
        .map_err(|e| fail!("cannot sync {}: {e}", file.display()))?;
    std::fs::File::open(new_store)
        .and_then(|d| d.sync_all())
        .map_err(|e| fail!("cannot sync {}: {e}", new_store.display()))?;
    Ok(totals)
}

/// Let the shipped store create `jatayu.db` -- its schema is the 1.0
/// baseline by construction -- and close it again.
fn create_empty(new_store: &Path, dek: &Option<SecretKey>) -> Result<()> {
    let cipher: Arc<dyn Cipher> = match dek {
        Some(key) => Arc::new(AeadCipher::new(key)),
        None => Arc::new(NullCipher),
    };
    let store = SqliteStore::open(StoreContext::new(new_store, cipher))
        .map_err(|e| fail!("cannot create the new database in {}: {e}", new_store.display()))?;
    drop(store);
    Ok(())
}

fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
    )?;
    let names =
        stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(names)
}

/// The columns of a table that a row carries (generated ones are computed,
/// not stored), in table order.
fn columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt =
        conn.prepare(&format!("SELECT name FROM pragma_table_xinfo('{table}') WHERE hidden = 0"))?;
    let names =
        stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<_, _>>()?;
    Ok(names)
}

/// One table to carry: what it is and which of its columns are sealed.
struct Planned {
    table: &'static Table,
    columns: Vec<String>,
    /// For each sealed column of `table.sealed`: its position in `columns`.
    sealed: Vec<usize>,
    has_rowid: bool,
}

/// Decide, before anything is written, that every table of the old database
/// has a place in the new one with the same columns -- refusing otherwise.
fn plan(
    old: &Connection,
    new: &Connection,
    old_names: &[String],
    new_names: &[String],
) -> Result<Vec<Planned>> {
    let mut plan = Vec::new();
    for name in old_names {
        if !new_names.contains(name) {
            return Err(fail!("the old database has a table {name} the 1.0 schema does not"));
        }
    }
    for table in tables::all() {
        if !old_names.iter().any(|n| n == table.name) {
            // A table the old database never created is empty in the new one
            // too, whatever the new schema says about it.
            continue;
        }
        if !new_names.iter().any(|n| n == table.name) {
            return Err(fail!("the 1.0 schema has no table {}", table.name));
        }
        let (old_cols, new_cols) = (columns(old, table.name)?, columns(new, table.name)?);
        let (a, b): (BTreeSet<&String>, BTreeSet<&String>) =
            (old_cols.iter().collect(), new_cols.iter().collect());
        if a != b {
            return Err(fail!(
                "{}: columns differ -- only in the old database: {:?}; only in the new one: {:?}",
                table.name,
                a.difference(&b).collect::<Vec<_>>(),
                b.difference(&a).collect::<Vec<_>>()
            ));
        }
        let mut sealed = Vec::new();
        for s in table.sealed {
            let at = old_cols
                .iter()
                .position(|c| c == s.column)
                .ok_or_else(|| fail!("the database has no column {}.{}", table.name, s.column))?;
            sealed.push(at);
        }
        let has_rowid =
            old.prepare(&format!("SELECT rowid FROM \"{}\" LIMIT 0", table.name)).is_ok();
        plan.push(Planned { table, columns: old_cols, sealed, has_rowid });
    }
    Ok(plan)
}

/// The cipher a sealed column opens with and is sealed with: the data key's,
/// or a subkey's -- the same on both sides, because the 1.0 store pins the
/// old label's bytes under the new label. `None` for an unencrypted vault,
/// whose "sealed" values are plaintext.
fn column_cipher(dek: &Option<SecretKey>, key: tables::KeyRef) -> Option<AeadCipher> {
    match key {
        tables::KeyRef::Dek => key::cipher(dek),
        tables::KeyRef::Subkey(label) => {
            dek.as_ref().map(|_| AeadCipher::new(&key::subkey(dek, label)))
        }
    }
}

fn copy_table(
    old: &Connection,
    new: &Connection,
    planned: &Planned,
    dek: &Option<SecretKey>,
    totals: &mut Totals,
    progress: &mut Progress,
) -> Result<()> {
    let table = planned.table;
    let ciphers: Vec<Option<AeadCipher>> =
        table.sealed.iter().map(|s| column_cipher(dek, s.key)).collect();
    let list = |prefix: &str| {
        let cols =
            planned.columns.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", ");
        if planned.has_rowid { format!("{prefix}rowid, {cols}") } else { cols }
    };
    let width = planned.columns.len() + usize::from(planned.has_rowid);
    let select = format!(
        "SELECT {} FROM \"{}\"{}",
        list(""),
        table.name,
        if planned.has_rowid { " ORDER BY rowid" } else { "" }
    );
    let marks = (1..=width).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
    let insert = format!("INSERT INTO \"{}\" ({}) VALUES ({marks})", table.name, list(""));

    let mut read = old.prepare(&select)?;
    let mut write = new.prepare(&insert)?;
    let skip = usize::from(planned.has_rowid);
    let mut rows = read.query([])?;
    let mut in_batch: u64 = 0;
    new.execute_batch("BEGIN")?;
    let outcome = (|| -> Result<()> {
        while let Some(r) = rows.next()? {
            let mut values: Vec<Value> = Vec::with_capacity(width);
            for i in 0..width {
                values.push(r.get::<_, Value>(i)?);
            }
            let mut row =
                Row { cols: planned.columns.iter().cloned().zip(values.drain(skip..)).collect() };
            let rowid = values.pop();
            for (i, s) in table.sealed.iter().enumerate() {
                let (at, cipher) = (planned.sealed[i], &ciphers[i]);
                let blob = match &row.cols[at].1 {
                    Value::Null => continue,
                    Value::Blob(b) => b,
                    other => {
                        return Err(fail!(
                            "{}.{} of {}: not a blob: {other:?}",
                            table.name,
                            s.column,
                            describe(&row)
                        ));
                    }
                };
                let sealed_for = |what: &str, e: crate::Error| {
                    fail!("{}.{} of {}: {what}: {e}", table.name, s.column, describe(&row))
                };
                let old_aad =
                    s.aad.old(&row).map_err(|e| sealed_for("cannot build the format-1 AAD", e))?;
                let new_aad =
                    s.aad.new(&row).map_err(|e| sealed_for("cannot build the 1.0 AAD", e))?;
                let plain = key::open(cipher, &old_aad, blob)
                    .map_err(|e| sealed_for("does not open", e))?;
                totals.sealed += 1;
                totals.bytes += plain.len() as u64;
                let (plain, changed) = transform::apply(table.name, s.column, plain)
                    .map_err(|e| sealed_for("transform failed", e))?;
                if let Some(name) = changed {
                    *totals.transformed.entry(name.to_string()).or_default() += 1;
                }
                let resealed = key::seal(cipher, &new_aad, &plain)
                    .map_err(|e| sealed_for("seal failed", e))?;
                row.cols[at].1 = Value::Blob(resealed);
            }
            let params = rowid.into_iter().chain(row.cols.into_iter().map(|(_, v)| v));
            write.execute(params_from_iter(params))?;
            totals.items += 1;
            progress.tick(table.name);
            in_batch += 1;
            if in_batch == BATCH_ROWS {
                new.execute_batch("COMMIT; BEGIN")?;
                in_batch = 0;
            }
        }
        Ok(())
    })();
    match outcome {
        Ok(()) => new.execute_batch("COMMIT")?,
        Err(e) => {
            let _ = new.execute_batch("ROLLBACK");
            return Err(e);
        }
    }
    Ok(())
}

/// A row named for an error message: its first key-like column.
fn describe(row: &Row) -> String {
    row.cols
        .iter()
        .find_map(|(n, _)| row.text(n).ok().map(|t| format!("{n}={t}")))
        .unwrap_or_else(|| "a row".into())
}

/// `AUTOINCREMENT` counters: a deleted row's id is never reused, so the
/// counter can be ahead of the largest id. Carry the larger of the two.
fn carry_sequences(
    old: &Connection,
    new: &Connection,
    old_names: &[String],
    new_names: &[String],
) -> Result<()> {
    let has = |c: &Connection| -> Result<bool> {
        Ok(c.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'sqlite_sequence'",
            [],
            |r| r.get::<_, i64>(0),
        )? > 0)
    };
    if !has(old)? || !has(new)? {
        return Ok(());
    }
    let mut stmt = old.prepare("SELECT name, seq FROM sqlite_sequence")?;
    let seqs: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (name, seq) in seqs {
        if !old_names.contains(&name) || !new_names.contains(&name) {
            continue;
        }
        let updated = new.execute(
            "UPDATE sqlite_sequence SET seq = max(seq, ?2) WHERE name = ?1",
            rusqlite::params![name, seq],
        )?;
        if updated == 0 {
            new.execute(
                "INSERT INTO sqlite_sequence (name, seq) VALUES (?1, ?2)",
                rusqlite::params![name, seq],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::Source;
    use rusqlite::types::Value;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format1").join(name)
    }

    /// Carry a fixture vault's database and check every row against the old one.
    fn carry(name: &str) {
        let vault = fixture(name);
        let header = key::read_header(&vault).unwrap();
        let dek = key::unlock(&vault, &header, &Source::Password("fixture-vault-password".into()))
            .unwrap();
        let out = tempfile::tempdir().unwrap();
        let old_db = vault.join("store/jatayu.db");
        let totals = database(&old_db, out.path(), &dek).unwrap();
        assert!(totals.items > 0 && totals.sealed > 0, "{totals:?}");

        assert!(!out.path().join("jatayu.db-wal").exists(), "the log was folded in and closed");
        let old = Connection::open_with_flags(&old_db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let new = Connection::open(out.path().join("jatayu.db")).unwrap();
        let version: i64 = new.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, BASELINE_SCHEMA_VERSION);
        let new_cipher = key::cipher(&dek);
        let mut seen = 0u64;
        let mut sealed_seen = 0u64;
        let old_names = table_names(&old).unwrap();
        for table in tables::all() {
            if !old_names.iter().any(|n| n == table.name) {
                continue;
            }
            let cols = columns(&old, table.name).unwrap();
            let select = format!(
                "SELECT {} FROM \"{}\" ORDER BY rowid",
                cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
                table.name
            );
            let mut a = old.prepare(&select).unwrap();
            let mut b = new.prepare(&select).unwrap();
            let mut ra = a.query([]).unwrap();
            let mut rb = b.query([]).unwrap();
            while let Some(x) = ra.next().unwrap() {
                let y = rb.next().unwrap().unwrap_or_else(|| panic!("{}: fewer rows", table.name));
                let get = |r: &rusqlite::Row<'_>| -> Vec<(String, Value)> {
                    cols.iter()
                        .enumerate()
                        .map(|(i, c)| (c.clone(), r.get::<_, Value>(i).unwrap()))
                        .collect()
                };
                let (old_row, new_row) = (Row { cols: get(x) }, Row { cols: get(y) });
                seen += 1;
                for (c, (n, ov)) in old_row.cols.iter().enumerate() {
                    let nv = &new_row.cols[c].1;
                    match table.sealed.iter().find(|s| s.column == n) {
                        None => assert_eq!(ov, nv, "{}.{n}: a clear column changed", table.name),
                        Some(s) => match (ov, nv) {
                            (Value::Null, Value::Null) => {}
                            (Value::Blob(o), Value::Blob(w)) => {
                                let ci = column_cipher(&dek, s.key);
                                let plain =
                                    key::open(&ci, &s.aad.old(&old_row).unwrap(), o).unwrap();
                                let (want, _) = transform::apply(table.name, n, plain).unwrap();
                                let got = key::open(&new_cipher, &s.aad.new(&new_row).unwrap(), w)
                                    .unwrap();
                                assert_eq!(got, want, "{}.{n}", table.name);
                                sealed_seen += 1;
                            }
                            other => panic!("{}.{n}: {other:?}", table.name),
                        },
                    }
                }
            }
            assert!(rb.next().unwrap().is_none(), "{}: more rows", table.name);
        }
        assert_eq!((seen, sealed_seen), (totals.items, totals.sealed));
    }

    #[test]
    fn the_encrypted_fixture_is_carried_row_for_row() {
        carry("encrypted");
    }

    #[test]
    fn the_plaintext_fixture_is_carried_row_for_row() {
        carry("plaintext");
    }

    #[test]
    fn an_existing_database_is_refused() {
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("jatayu.db"), b"").unwrap();
        let e =
            database(&fixture("plaintext").join("store/jatayu.db"), out.path(), &None).unwrap_err();
        assert!(e.to_string().contains("already exists"), "{e}");
    }
}
