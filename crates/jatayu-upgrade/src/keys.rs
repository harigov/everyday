//! `jatayu-upgrade keys`: the shape of the JSON stored in some tables --
//! every key path, how many rows carry it and what type its value has --
//! without printing anybody's content. Booleans, the values of keys named
//! `type` or `kind` (enum tags) and of `...Minutes` intervals are shown;
//! nothing else is.
//!
//! It exists to decide, from a real vault, whether a reader of an older
//! shape still has anything to read.

use crate::tables::{self, KeyRef, Plain, Row};
use crate::{Result, fail, key};
use jatayu_core::crypto::AeadCipher;
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use std::collections::BTreeMap;
use std::path::Path;

pub fn run(vault: &Path, db: Option<&Path>, source: key::Source, wanted: &[String]) -> Result<()> {
    let header = key::read_header(vault)?;
    let dek = key::unlock(vault, &header, &source)?;
    let db_path =
        db.map(Path::to_path_buf).unwrap_or_else(|| vault.join("store").join("jatayu.db"));
    let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| fail!("cannot open {}: {e}", db_path.display()))?;
    for name in wanted {
        let table = tables::all()
            .into_iter()
            .find(|t| t.name == name)
            .ok_or_else(|| fail!("no rule for table {name}"))?;
        let mut stmt = conn.prepare(&format!("SELECT * FROM \"{}\"", table.name))?;
        let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let mut rows = stmt.query([])?;
        let mut shapes: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
        let mut count = 0u64;
        while let Some(r) = rows.next()? {
            count += 1;
            let mut cols = Vec::new();
            for (i, n) in names.iter().enumerate() {
                cols.push((n.clone(), r.get::<_, Value>(i)?));
            }
            let row = Row { cols };
            for sealed in table.sealed.iter().filter(|s| s.plain == Plain::Json) {
                let Some(blob) = row.blob(sealed.column) else { continue };
                let cipher = match sealed.key {
                    KeyRef::Dek => key::cipher(&dek),
                    KeyRef::Subkey(label) => {
                        dek.as_ref().map(|_| AeadCipher::new(&key::subkey(&dek, label)))
                    }
                };
                let plain = key::open(&cipher, &sealed.aad.old(&row)?, blob)?;
                let json: serde_json::Value = serde_json::from_slice(&plain)
                    .map_err(|e| fail!("{}.{} is not JSON: {e}", table.name, sealed.column))?;
                let mut seen = BTreeMap::new();
                walk(&format!("{}:", sealed.column), "", &json, &mut seen);
                for (path, kind) in seen {
                    *shapes.entry(path).or_default().entry(kind).or_default() += 1;
                }
            }
        }
        println!("== {} ({count} rows)", table.name);
        for (path, kinds) in shapes {
            let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{k}×{n}")).collect();
            println!("  {path}  {}", kinds.join(" "));
        }
    }
    Ok(())
}

/// Record every key path under `v` once per row, with the kind of its value.
fn walk(prefix: &str, key: &str, v: &serde_json::Value, seen: &mut BTreeMap<String, String>) {
    let path = format!("{prefix}{key}");
    let kind = match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => format!("bool={b}"),
        // Intervals are settings, not content: shown, so a reader of an old
        // default can be judged.
        serde_json::Value::Number(n) if key.ends_with("Minutes") => format!("number={n}"),
        serde_json::Value::Number(_) => "number".into(),
        serde_json::Value::String(s) => {
            let last = key.rsplit('.').next().unwrap_or(key);
            if (last == "type" || last == "kind") && s.len() <= 40 {
                format!("str={s}")
            } else {
                "str".into()
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                walk(prefix, &format!("{key}[]"), item, seen);
            }
            "array".into()
        }
        serde_json::Value::Object(map) => {
            for (k, item) in map {
                let sub = if key.is_empty() { k.clone() } else { format!("{key}.{k}") };
                walk(prefix, &sub, item, seen);
            }
            "object".into()
        }
    };
    seen.insert(path, kind);
}
