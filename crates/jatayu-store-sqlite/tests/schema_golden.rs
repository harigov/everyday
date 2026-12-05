//! The exact structure the schema baseline produces, recorded as a golden file.
//!
//! The schema is one baseline (`jatayu_store_sql::schema`); this test is what
//! proves nothing in the resulting structure moves. It dumps every table
//! (columns in order, indexes, foreign keys, CHECK clauses), view and trigger
//! of a freshly created database to canonical JSON and compares it with
//! `tests/fixtures/schema-golden.json`.
//!
//! `UPDATE_SCHEMA_GOLDEN=1` writes the file instead of comparing.
//!
//! Deliberately not compared: `PRAGMA user_version` (recorded under
//! `user_version` only so a reader can see it) and the text of `CREATE TABLE`.
//! Only the CHECK clauses are lifted out of it, normalised.

use jatayu_core::crypto::NullCipher;
use jatayu_core::store::StoreContext;
use jatayu_store_sqlite::SqliteStore;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/schema-golden.json");

/// Create a database exactly as the app does -- through the store's own open,
/// which runs every step -- then close the store so the WAL is folded in.
fn fresh_database(root: &Path) -> PathBuf {
    let ctx = StoreContext::new(root, Arc::new(NullCipher));
    drop(SqliteStore::open(ctx).expect("open a fresh store"));
    // The file's name is the driver's business (and has changed before), so
    // find it rather than spell it.
    let mut dbs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    assert_eq!(dbs.len(), 1, "expected exactly one database file, found {dbs:?}");
    dbs.pop().unwrap()
}

/// Collapse whitespace, drop identifier quoting and the padding inside
/// parentheses, so a rewrite of the text does not read as a change.
fn normalise(sql: &str) -> String {
    let unquoted: String = sql.chars().filter(|c| !matches!(c, '"' | '`' | '[' | ']')).collect();
    let spaced = unquoted.split_whitespace().collect::<Vec<_>>().join(" ");
    spaced.replace("( ", "(").replace(" )", ")")
}

/// Every `CHECK (...)` clause in a CREATE text, balanced-paren extracted,
/// normalised and sorted (a rebuild may reorder columns, hence clauses).
fn checks(create_sql: &str) -> Vec<String> {
    let upper = create_sql.to_ascii_uppercase();
    let bytes = create_sql.as_bytes();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = upper[from..].find("CHECK") {
        let start = from + at;
        let mut i = start + "CHECK".len();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        assert!(i < bytes.len() && bytes[i] == b'(', "CHECK without a parenthesis: {create_sql}");
        let (mut depth, mut in_str) = (0, false);
        let mut end = i;
        for (j, &b) in bytes.iter().enumerate().skip(i) {
            match b {
                b'\'' => in_str = !in_str,
                b'(' if !in_str => depth += 1,
                b')' if !in_str => {
                    depth -= 1;
                    if depth == 0 {
                        end = j + 1;
                        break;
                    }
                }
                _ => {}
            }
        }
        assert_eq!(depth, 0, "unbalanced CHECK in: {create_sql}");
        found.push(normalise(&create_sql[start..end]));
        from = end;
    }
    found.sort();
    found
}

fn rows(conn: &Connection, sql: &str) -> Vec<Vec<Value>> {
    let mut stmt = conn.prepare(sql).unwrap_or_else(|e| panic!("{sql}: {e}"));
    let n = stmt.column_count();
    stmt.query_map([], |r| {
        (0..n)
            .map(|i| {
                Ok(match r.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => Value::Null,
                    rusqlite::types::ValueRef::Integer(v) => json!(v),
                    rusqlite::types::ValueRef::Real(v) => json!(v),
                    rusqlite::types::ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                    rusqlite::types::ValueRef::Blob(_) => json!("<blob>"),
                })
            })
            .collect()
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}

/// Quote a name for use inside a pragma argument.
fn q(name: &str) -> String {
    format!("'{}'", name.replace('\'', "''"))
}

fn dump(db: &Path) -> Value {
    let conn = Connection::open(db).unwrap();
    let user_version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();

    let masters = rows(
        &conn,
        "SELECT type, name, tbl_name, sql FROM sqlite_master \
         WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
    );
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();

    let mut tables = serde_json::Map::new();
    let (mut views, mut triggers) = (serde_json::Map::new(), serde_json::Map::new());
    for m in &masters {
        let (kind, name, sql) = (text(&m[0]), text(&m[1]), text(&m[3]));
        match kind.as_str() {
            "table" => {
                let columns: Vec<Value> = rows(
                    &conn,
                    &format!("SELECT name, type, \"notnull\", dflt_value, pk, hidden FROM pragma_table_xinfo({})", q(&name)),
                )
                .into_iter()
                .map(|r| {
                    json!({"name": r[0], "type": r[1], "notnull": r[2],
                           "default": r[3], "pk": r[4], "hidden": r[5]})
                })
                .collect();

                let mut indexes = serde_json::Map::new();
                for ix in rows(
                    &conn,
                    &format!(
                        "SELECT name, \"unique\", origin, partial FROM pragma_index_list({})",
                        q(&name)
                    ),
                ) {
                    let ixname = text(&ix[0]);
                    // key = 1 excludes the trailing rowid/auxiliary columns.
                    let cols: Vec<Value> = rows(
                        &conn,
                        &format!(
                            "SELECT name, desc, coll FROM pragma_index_xinfo({}) WHERE key = 1 ORDER BY seqno",
                            q(&ixname)
                        ),
                    )
                    .into_iter()
                    .map(|c| json!({"column": c[0], "desc": c[1], "coll": c[2]}))
                    .collect();
                    // Auto indexes (UNIQUE / PRIMARY KEY) are named after the
                    // table and a counter; key them by their columns instead.
                    let origin = text(&ix[2]);
                    let key = if origin == "c" {
                        ixname.clone()
                    } else {
                        let c: Vec<String> = cols.iter().map(|c| text(&c["column"])).collect();
                        format!("<{origin}:{}>", c.join(","))
                    };
                    indexes.insert(
                        key,
                        json!({"unique": ix[1], "origin": ix[2], "partial": ix[3], "columns": cols}),
                    );
                }

                let mut fks: Vec<Value> = rows(
                    &conn,
                    &format!(
                        "SELECT id, seq, \"table\", \"from\", \"to\", on_update, on_delete, \"match\" \
                         FROM pragma_foreign_key_list({}) ORDER BY id, seq",
                        q(&name)
                    ),
                )
                .into_iter()
                .map(|r| {
                    json!({"id": r[0], "seq": r[1], "table": r[2], "from": r[3], "to": r[4],
                           "on_update": r[5], "on_delete": r[6], "match": r[7]})
                })
                .collect();
                // The id is an ordinal of declaration; the squash may change it.
                for fk in &mut fks {
                    fk.as_object_mut().unwrap().remove("id");
                }
                fks.sort_by_key(|f| f.to_string());

                tables.insert(
                    name,
                    json!({"columns": columns, "indexes": indexes, "foreign_keys": fks,
                           "checks": checks(&sql)}),
                );
            }
            "view" => {
                views.insert(name, json!(normalise(&sql)));
            }
            "trigger" => {
                triggers.insert(name, json!({"table": m[2], "sql": normalise(&sql)}));
            }
            // Explicit indexes are reached through their table above.
            "index" => {}
            other => panic!("unexpected sqlite_master type {other}"),
        }
    }
    json!({"user_version": user_version, "tables": tables, "views": views, "triggers": triggers})
}

#[test]
fn schema_matches_the_golden_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = fresh_database(dir.path());
    let mut actual = dump(&db);
    // Recorded for the reader, never compared.
    let version = actual.as_object_mut().unwrap().remove("user_version").unwrap();

    let mut out = serde_json::to_string_pretty(&json!({
        "_note": "Generated by tests/schema_golden.rs; UPDATE_SCHEMA_GOLDEN=1 rewrites it. user_version is informational and not compared.",
        "user_version": version,
        "schema": actual,
    }))
    .unwrap();
    out.push('\n');

    if std::env::var_os("UPDATE_SCHEMA_GOLDEN").is_some_and(|v| v == "1") {
        std::fs::write(GOLDEN, &out).unwrap();
        eprintln!("wrote {GOLDEN}");
        return;
    }
    let want: Value = serde_json::from_str(&std::fs::read_to_string(GOLDEN).unwrap_or_else(|e| {
        panic!("{GOLDEN}: {e} (run with UPDATE_SCHEMA_GOLDEN=1 to create it)")
    }))
    .unwrap();
    let have: Value = serde_json::from_str(&out).unwrap();
    // Compare per table so a failure names what moved.
    let (w, h) = (&want["schema"], &have["schema"]);
    for section in ["tables", "views", "triggers"] {
        let (ws, hs) = (w[section].as_object().unwrap(), h[section].as_object().unwrap());
        let names: std::collections::BTreeSet<_> = ws.keys().chain(hs.keys()).collect();
        for n in names {
            assert_eq!(ws.get(n), hs.get(n), "{section} `{n}` differs from the golden file");
        }
    }
}
