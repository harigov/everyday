//! Prove an upgraded tree holds exactly what the original held.
//!
//! Five independent passes, each reporting every problem it finds (never the
//! first only, never silently skipping a row or a file):
//!
//! 1. the database, table by table: equal row counts, and the multiset of
//!    rows equal when every sealed value is compared by the BLAKE3 of its
//!    plaintext (the old value opened under its format-1 AAD and passed
//!    through [`transform::apply`], the new one opened under its 1.0 AAD);
//! 2. the blobs, chunk by chunk;
//! 3. the mail packs, frame by frame, and their bookkeeping byte for byte;
//! 4. the header, with the new tree's key check and pins;
//! 5. the new tree opened with the SHIPPED code and read through its typed
//!    API, then `PRAGMA integrity_check`.

use crate::tables::{self, KeyRef, Row, Table};
#[cfg(test)]
use crate::tables::{Aad, Plain};
use crate::{Result, fail, key, old, transform};

/// The 1.0 label the mail service derives the pack key under (pinned in an
/// upgraded vault to format 1's key).
const NEW_PACKSTORE_LABEL: &str = "jatayu.mail.packstore.v1";
use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

/// How the new tree is to be unlocked by the shipped code for the typed read pass.
pub enum NewKey<'a> {
    Password(&'a str),
    /// The data key itself (a dry run without the password).
    Key(&'a SecretKey),
    /// An unencrypted vault.
    None,
}

/// What verify found; `problems` empty means verified.
#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    pub tables: u64,
    pub rows: u64,
    pub sealed_values: u64,
    pub blobs: u64,
    pub pack_frames: u64,
    pub problems: Vec<String>,
}

/// Samples listed per kind of problem before the rest are only counted.
const MAX_LISTED: usize = 20;

/// A bounded list of problems of one kind: the first [`MAX_LISTED`] are kept
/// in full, the rest counted.
#[derive(Default)]
struct Capped {
    items: Vec<String>,
    more: u64,
}

impl Capped {
    fn push(&mut self, msg: String) {
        if self.items.len() < MAX_LISTED {
            self.items.push(msg);
        } else {
            self.more += 1;
        }
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn drain_into(self, out: &mut Vec<String>) {
        out.extend(self.items);
        if self.more > 0 {
            out.push(format!("... and {} more problems of the same kind", self.more));
        }
    }
}

/// Compare the old tree (`old_root`, database `old_db`) with the new tree at
/// `new_root`, value by value, then open the new tree with the shipped code.
pub fn run(
    old_root: &Path,
    old_db: &Path,
    new_root: &Path,
    dek: &Option<SecretKey>,
    new_key: NewKey<'_>,
) -> Result<Report> {
    let mut report = Report::default();

    eprintln!("verify: header");
    header(new_root, dek, &new_key, &mut report.problems);

    eprintln!("verify: database");
    database(old_db, &new_root.join("store").join("jatayu.db"), dek, &mut report)?;

    eprintln!("verify: blobs");
    blobs(&old_root.join("store"), &new_root.join("store"), dek, &mut report)?;

    eprintln!("verify: mail packs");
    packs(&old_root.join("store"), &new_root.join("store"), dek, &mut report)?;

    eprintln!("verify: opening the new tree with the shipped code");
    typed_read(new_root, &new_key, &mut report.problems);

    eprintln!("verify: integrity check");
    integrity(&new_root.join("store").join("jatayu.db"), &mut report.problems);

    Ok(report)
}

// ---- 4. the header ------------------------------------------------------------

/// The AAD the shipped code seals the pins under (`vault/header.rs`).
const PINS_AAD: &[u8] = b"jatayu.pins.v1";
const NEW_WRAP_AAD: &[u8] = b"jatayu.vault.dek.v1";
const NEW_KEY_CHECK: &[u8] = b"jatayu.key-check.v1";
const NEW_BACKEND_SETTINGS_AAD: &[u8] = b"jatayu.backend-settings.v1";
const NEW_GMAIL_LABEL: &str = "jatayu.mail.gmailthread.v1";

fn header(
    new_root: &Path,
    dek: &Option<SecretKey>,
    new_key: &NewKey<'_>,
    problems: &mut Vec<String>,
) {
    if let Err(e) = header_checks(new_root, dek, new_key, problems) {
        problems.push(format!("header: {e}"));
    }
}

fn header_checks(
    new_root: &Path,
    dek: &Option<SecretKey>,
    new_key: &NewKey<'_>,
    problems: &mut Vec<String>,
) -> Result<()> {
    let path = new_root.join(key::HEADER_FILE);
    let text =
        std::fs::read_to_string(&path).map_err(|e| fail!("cannot read {}: {e}", path.display()))?;
    let header: jatayu_core::vault::VaultHeader = serde_json::from_str(&text)
        .map_err(|e| fail!("{} is not a 1.0 vault header: {e}", path.display()))?;
    if header.format != jatayu_core::vault::FORMAT_VERSION || header.format != 2 {
        problems.push(format!("header: format is {}, expected 2", header.format));
    }
    let encrypted = header.cipher != jatayu_core::crypto::SUITE_NONE;
    if encrypted != dek.is_some() {
        problems.push(format!(
            "header: cipher is {:?} but the old vault {} a data key",
            header.cipher,
            if dek.is_some() { "had" } else { "had no" }
        ));
    }
    let cipher: Option<AeadCipher> = key::cipher(dek);

    if encrypted {
        let Some(dek_key) = dek else { return Ok(()) };
        // The key check opens under the 1.0 label with the data key.
        match header.key_check.as_deref().map(key::from_hex) {
            Some(Ok(sealed)) => {
                let opens = AeadCipher::new(dek_key)
                    .open(NEW_KEY_CHECK, &sealed)
                    .is_ok_and(|p| p == NEW_KEY_CHECK);
                if !opens {
                    problems.push(
                        "header: the key check does not open under jatayu.key-check.v1".into(),
                    );
                }
            }
            Some(Err(e)) => problems.push(format!("header: keyCheck: {e}")),
            None => problems.push("header: no keyCheck".into()),
        }
        // The password (when given) unwraps the same data key under the 1.0 wrap label.
        if let NewKey::Password(password) = new_key {
            let wrapped = header.wrapped_key.as_deref().map(key::from_hex).transpose()?;
            let salt = header.salt.as_deref().map(key::from_hex).transpose()?;
            match (wrapped, salt, header.kdf) {
                (Some(wrapped), Some(salt), Some(kdf)) => {
                    let kek = jatayu_core::crypto::derive_key(password, &salt, kdf)
                        .map_err(|e| fail!("key derivation failed: {e}"))?;
                    match AeadCipher::new(&kek).open(NEW_WRAP_AAD, &wrapped) {
                        Ok(bytes) if bytes == dek_key.expose() => {}
                        Ok(_) => problems
                            .push("header: the password unwraps a different data key".into()),
                        Err(_) => problems
                            .push("header: the password does not open the wrapped key".into()),
                    }
                }
                _ => {
                    problems.push("header: encrypted but salt, kdf or wrappedKey is missing".into())
                }
            }
        }
    }

    // Backend settings, when there are any, open under the 1.0 label.
    if let Some(sealed) = header.backend_settings.as_deref() {
        match key::from_hex(sealed).and_then(|s| key::open(&cipher, NEW_BACKEND_SETTINGS_AAD, &s)) {
            Ok(_) => {}
            Err(e) => problems.push(format!(
                "header: backendSettings does not open under jatayu.backend-settings.v1: {e}"
            )),
        }
    }

    // The pins open, and every pinned subkey is the bytes format 1 derived.
    let Some(sealed) = header.pins.as_deref() else {
        problems
            .push("header: no pins (an upgraded vault must pin its format-1 derivations)".into());
        return Ok(());
    };
    let plain = key::from_hex(sealed).and_then(|s| key::open(&cipher, PINS_AAD, &s));
    let plain = match plain {
        Ok(p) => p,
        Err(e) => {
            problems.push(format!("header: pins do not open under jatayu.pins.v1: {e}"));
            return Ok(());
        }
    };
    let pins: BTreeMap<String, String> = serde_json::from_slice(&plain)
        .map_err(|e| fail!("pins are not a label -> hex map: {e}"))?;
    for (label, hex) in &pins {
        let bytes = match key::from_hex(hex) {
            Ok(b) => b,
            Err(e) => {
                problems.push(format!("header: pin {label}: {e}"));
                continue;
            }
        };
        if label == NEW_GMAIL_LABEL {
            if bytes != old::GMAIL_THREAD_PREFIX.as_bytes() {
                problems
                    .push(format!("header: pin {label} is not the format-1 thread-id namespace"));
            }
            continue;
        }
        match old::KDF_LABELS.iter().find(|(_, new)| new == label) {
            Some((old_label, _)) => {
                if bytes != key::subkey(dek, old_label).expose() {
                    problems.push(format!(
                        "header: pin {label} is not the subkey format 1 derived under {old_label}"
                    ));
                }
            }
            None => problems.push(format!("header: pin {label} names no format-1 derivation")),
        }
    }
    for needed in ["jatayu.mail.packstore.v1", "jatayu 2026-10 blob address v1", NEW_GMAIL_LABEL] {
        if !pins.contains_key(needed) {
            problems.push(format!("header: {needed} is not pinned"));
        }
    }
    Ok(())
}

// ---- 1. the database ----------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Old,
    New,
}

/// The cipher a sealed column opens with: the data key's, or a subkey's.
fn column_cipher(dek: &Option<SecretKey>, key: KeyRef) -> Option<AeadCipher> {
    match key {
        KeyRef::Dek => key::cipher(dek),
        KeyRef::Subkey(label) => dek.as_ref().map(|_| AeadCipher::new(&key::subkey(dek, label))),
    }
}

/// One table's rows reduced to digests.
struct TableDigest {
    rows: u64,
    sealed: u64,
    /// digest -> (how many rows, a key naming the first of them)
    map: HashMap<[u8; 32], (u64, String)>,
}

fn table_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt =
        conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?;
    let names = stmt
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(names)
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let stmt = conn.prepare(&format!("SELECT * FROM \"{table}\" LIMIT 0"))?;
    Ok(stmt.column_names().iter().map(|s| s.to_string()).collect())
}

fn count_rows(conn: &Connection, table: &str) -> Result<u64> {
    Ok(conn.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| r.get::<_, i64>(0))?
        as u64)
}

fn hash_value(h: &mut blake3::Hasher, v: &Value) {
    match v {
        Value::Null => {
            h.update(&[0]);
        }
        Value::Integer(i) => {
            h.update(&[1]);
            h.update(&i.to_le_bytes());
        }
        Value::Real(f) => {
            h.update(&[2]);
            h.update(&f.to_bits().to_le_bytes());
        }
        Value::Text(s) => {
            h.update(&[3]);
            h.update(&(s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        }
        Value::Blob(b) => {
            h.update(&[4]);
            h.update(&(b.len() as u64).to_le_bytes());
            h.update(b);
        }
    }
}

/// A name for a row in a report: its first two columns that are text or integers.
fn row_key(row: &Row) -> String {
    let parts: Vec<String> = row
        .cols
        .iter()
        .filter_map(|(n, _)| row.text(n).ok().map(|t| format!("{n}={t}")))
        .take(2)
        .collect();
    if parts.is_empty() { "?".into() } else { parts.join(", ") }
}

/// Stream one table of one side, one digest per row.
fn digest_table(
    conn: &Connection,
    table: &'static Table,
    cols: &[String],
    side: Side,
    dek: &Option<SecretKey>,
    problems: &mut Capped,
) -> Result<TableDigest> {
    let ciphers: Vec<Option<AeadCipher>> =
        table.sealed.iter().map(|s| column_cipher(dek, s.key)).collect();
    let mut stmt = conn.prepare(&format!("SELECT * FROM \"{}\"", table.name))?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let at = |name: &str| names.iter().position(|n| n == name);
    let order: Vec<usize> =
        cols.iter().map(|c| at(c).expect("column present on both sides")).collect();
    let sealed_at: Vec<Option<usize>> =
        table.sealed.iter().map(|s| cols.iter().position(|c| c == s.column)).collect();
    let side_name = if side == Side::Old { "old" } else { "new" };

    let mut out = TableDigest { rows: 0, sealed: 0, map: HashMap::new() };
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let mut values = Vec::with_capacity(cols.len());
        for &i in &order {
            values.push(r.get::<_, Value>(i)?);
        }
        // The key columns only: a label is built from text and integers, and a
        // row's blobs (bodies, raw messages) are not worth copying again.
        let row = Row {
            cols: cols
                .iter()
                .zip(&values)
                .filter(|(_, v)| !matches!(v, Value::Blob(_)))
                .map(|(n, v)| (n.clone(), v.clone()))
                .collect(),
        };
        out.rows += 1;
        let mut h = blake3::Hasher::new();
        for (ci, (name, v)) in cols.iter().zip(&values).enumerate() {
            h.update(&(name.len() as u64).to_le_bytes());
            h.update(name.as_bytes());
            let sealed = sealed_at.iter().position(|s| *s == Some(ci));
            let Some(si) = sealed else {
                hash_value(&mut h, v);
                continue;
            };
            let spec = &table.sealed[si];
            match v {
                Value::Null => hash_value(&mut h, v),
                Value::Blob(b) => {
                    let opened = match side {
                        Side::Old => spec
                            .aad
                            .old(&row)
                            .and_then(|aad| key::open(&ciphers[si], &aad, b))
                            .and_then(|p| transform::apply(table.name, spec.column, p))
                            .map(|(p, _)| p),
                        Side::New => {
                            spec.aad.new(&row).and_then(|aad| key::open(&ciphers[si], &aad, b))
                        }
                    };
                    match opened {
                        Ok(plain) => {
                            out.sealed += 1;
                            h.update(&[5]);
                            h.update(blake3::hash(&plain).as_bytes());
                        }
                        Err(e) => {
                            problems.push(format!(
                                "{}.{} ({side_name}, {}): cannot open: {e}",
                                table.name,
                                spec.column,
                                row_key(&row)
                            ));
                            h.update(&[6]);
                        }
                    }
                }
                other => {
                    problems.push(format!(
                        "{}.{} ({side_name}, {}): sealed column holds {other:?}, not a blob",
                        table.name,
                        spec.column,
                        row_key(&row)
                    ));
                    h.update(&[7]);
                }
            }
        }
        let digest: [u8; 32] = *h.finalize().as_bytes();
        let entry = out.map.entry(digest).or_insert_with(|| (0, row_key(&row)));
        entry.0 += 1;
    }
    Ok(out)
}

fn database(
    old_db: &Path,
    new_db: &Path,
    dek: &Option<SecretKey>,
    report: &mut Report,
) -> Result<()> {
    let old_conn = Connection::open_with_flags(old_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| fail!("cannot open {} read-only: {e}", old_db.display()))?;
    let new_conn = Connection::open_with_flags(new_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| fail!("cannot open the new database {} read-only: {e}", new_db.display()))?;
    let old_names = table_names(&old_conn)?;
    let new_names = table_names(&new_conn)?;
    if let Err(e) = tables::check_coverage(&old_names) {
        report.problems.push(format!("database: {e}"));
    }
    let known: BTreeSet<&str> = tables::all().iter().map(|t| t.name).collect();
    for name in &new_names {
        if name.starts_with("sqlite_") || known.contains(name.as_str()) || old_names.contains(name)
        {
            continue;
        }
        match count_rows(&new_conn, name) {
            Ok(0) => {}
            Ok(n) => report.problems.push(format!(
                "database: the new database has a table {name} ({n} rows) the old one lacks"
            )),
            Err(e) => report
                .problems
                .push(format!("database: cannot count {name} in the new database: {e}")),
        }
    }

    for table in tables::all() {
        if !old_names.iter().any(|n| n == table.name) {
            if new_names.iter().any(|n| n == table.name) && count_rows(&new_conn, table.name)? > 0 {
                report.problems.push(format!(
                    "{}: the old database has no such table but the new one has rows in it",
                    table.name
                ));
            }
            continue;
        }
        report.tables += 1;
        let mut found = Capped::default();
        if !new_names.iter().any(|n| n == table.name) {
            found.push(format!("{}: the new database has no such table", table.name));
            found.drain_into(&mut report.problems);
            continue;
        }
        let old_cols = column_names(&old_conn, table.name)?;
        let new_cols = column_names(&new_conn, table.name)?;
        let only_old: Vec<&String> = old_cols.iter().filter(|c| !new_cols.contains(c)).collect();
        let only_new: Vec<&String> = new_cols.iter().filter(|c| !old_cols.contains(c)).collect();
        if !only_old.is_empty() || !only_new.is_empty() {
            found.push(format!(
                "{}: columns differ (only in old: {only_old:?}, only in new: {only_new:?})",
                table.name
            ));
        }
        for s in table.sealed {
            if !old_cols.iter().any(|c| c == s.column) {
                found.push(format!(
                    "{}: the old database has no sealed column {}",
                    table.name, s.column
                ));
            }
        }
        let mut cols: Vec<String> =
            old_cols.iter().filter(|c| new_cols.contains(c)).cloned().collect();
        cols.sort();

        let old_count = count_rows(&old_conn, table.name)?;
        let new_count = count_rows(&new_conn, table.name)?;
        if old_count != new_count {
            found.push(format!(
                "{}: {old_count} rows in the old database, {new_count} in the new",
                table.name
            ));
        }
        if old_count > 100_000 {
            eprintln!("  {} ({old_count} rows)", table.name);
        }

        let old_d = digest_table(&old_conn, table, &cols, Side::Old, dek, &mut found)?;
        let new_d = digest_table(&new_conn, table, &cols, Side::New, dek, &mut found)?;
        report.rows += old_d.rows;
        report.sealed_values += old_d.sealed;
        if old_d.sealed != new_d.sealed {
            found.push(format!(
                "{}: {} sealed values opened in the old database, {} in the new",
                table.name, old_d.sealed, new_d.sealed
            ));
        }

        for (digest, (n, key)) in &old_d.map {
            let have = new_d.map.get(digest).map_or(0, |e| e.0);
            if have < *n {
                found.push(format!(
                    "{}: {} row(s) like [{key}] in the old database have no match in the new",
                    table.name,
                    n - have
                ));
            }
        }
        for (digest, (n, key)) in &new_d.map {
            let have = old_d.map.get(digest).map_or(0, |e| e.0);
            if have < *n {
                found.push(format!(
                    "{}: {} row(s) like [{key}] in the new database were not in the old",
                    table.name,
                    n - have
                ));
            }
        }
        found.drain_into(&mut report.problems);
    }
    Ok(())
}

// ---- 2. blobs -------------------------------------------------------------------------

/// Every file under `dir/<sub>/<file>`, as `sub/file`; temp files are listed
/// apart. A missing `dir` is an empty store.
fn two_level(dir: &Path) -> Result<(BTreeSet<String>, Vec<String>)> {
    let mut files = BTreeSet::new();
    let mut temps = Vec::new();
    if !dir.is_dir() {
        return Ok((files, temps));
    }
    let list = |d: &Path| -> Result<Vec<std::fs::DirEntry>> {
        let mut v = Vec::new();
        for e in std::fs::read_dir(d).map_err(|e| fail!("cannot read {}: {e}", d.display()))? {
            v.push(e.map_err(|e| fail!("cannot read {}: {e}", d.display()))?);
        }
        Ok(v)
    };
    for top in list(dir)? {
        let top_name = top.file_name().to_string_lossy().into_owned();
        if !top.file_type().is_ok_and(|t| t.is_dir()) {
            files.insert(top_name);
            continue;
        }
        for f in list(&top.path())? {
            let name = format!("{top_name}/{}", f.file_name().to_string_lossy());
            if name.ends_with(".tmp") {
                temps.push(name);
            } else {
                files.insert(name);
            }
        }
    }
    Ok((files, temps))
}

/// Say what differs between two sets of file names.
fn compare_sets(what: &str, old: &BTreeSet<String>, new: &BTreeSet<String>, found: &mut Capped) {
    for n in old.difference(new) {
        found.push(format!("{what}: {n} is in the old tree but not the new"));
    }
    for n in new.difference(old) {
        found.push(format!("{what}: {n} is in the new tree but not the old"));
    }
}

fn blobs(
    old_store: &Path,
    new_store: &Path,
    dek: &Option<SecretKey>,
    report: &mut Report,
) -> Result<()> {
    let (old_files, _old_temps) = two_level(&old_store.join("media"))?;
    let (new_files, new_temps) = two_level(&new_store.join("media"))?;
    let mut found = Capped::default();
    for t in new_temps {
        found.push(format!("blobs: scratch file {t} left in the new tree"));
    }
    compare_sets("blobs", &old_files, &new_files, &mut found);
    let cipher = key::cipher(dek);
    for name in old_files.intersection(&new_files) {
        let id = name.rsplit('/').next().unwrap_or(name).strip_suffix(".blob").unwrap_or(name);
        match compare_blob(
            &old_store.join("media").join(name),
            &new_store.join("media").join(name),
            id,
            &cipher,
        ) {
            Ok(()) => report.blobs += 1,
            Err(e) => found.push(format!("blobs: {name}: {e}")),
        }
    }
    found.drain_into(&mut report.problems);
    Ok(())
}

fn read_header(file: &mut impl Read, which: &str) -> Result<[u8; old::BLOB_HEADER_LEN]> {
    let mut h = [0u8; old::BLOB_HEADER_LEN];
    file.read_exact(&mut h).map_err(|_| fail!("the {which} file is shorter than a blob header"))?;
    Ok(h)
}

/// One blob: same geometry, magic EVDB -> JTYB, and every chunk's plaintext equal.
fn compare_blob(
    old_path: &Path,
    new_path: &Path,
    id: &str,
    cipher: &Option<AeadCipher>,
) -> Result<()> {
    let open = |p: &Path| -> Result<(BufReader<File>, u64)> {
        let f = File::open(p).map_err(|e| fail!("cannot open {}: {e}", p.display()))?;
        let len = f.metadata().map_err(|e| fail!("cannot stat {}: {e}", p.display()))?.len();
        Ok((BufReader::new(f), len))
    };
    let (mut old_f, old_len) = open(old_path)?;
    let (mut new_f, new_len) = open(new_path)?;
    let old_h = read_header(&mut old_f, "old")?;
    let new_h = read_header(&mut new_f, "new")?;
    if &old_h[..4] != old::BLOB_MAGIC {
        return Err(fail!("the old file's magic is not EVDB"));
    }
    if &new_h[..4] != b"JTYB" {
        return Err(fail!("the new file's magic is not JTYB"));
    }
    if old_h[4..] != new_h[4..] {
        return Err(fail!("header geometry differs (version, chunk size, overhead, length)"));
    }
    if old_len != new_len {
        return Err(fail!("file sizes differ: {old_len} vs {new_len}"));
    }
    let chunk = u32::from_le_bytes(old_h[6..10].try_into().unwrap()) as u64;
    let overhead = u32::from_le_bytes(old_h[10..14].try_into().unwrap()) as u64;
    let plain_len = u64::from_le_bytes(old_h[14..22].try_into().unwrap());
    if chunk == 0 {
        return Err(fail!("chunk size 0"));
    }
    let count = plain_len.div_ceil(chunk).max(1);
    let (mut old_buf, mut new_buf) = (Vec::new(), Vec::new());
    let (mut old_hash, mut new_hash) = (blake3::Hasher::new(), blake3::Hasher::new());
    for i in 0..count {
        let size = (chunk.min(plain_len - i * chunk) + overhead) as usize;
        old_buf.resize(size, 0);
        new_buf.resize(size, 0);
        old_f.read_exact(&mut old_buf).map_err(|e| fail!("cannot read old chunk {i}: {e}"))?;
        new_f.read_exact(&mut new_buf).map_err(|e| fail!("cannot read new chunk {i}: {e}"))?;
        let old_aad = format!("{}{id}:{i}/{count}", old::BLOB_CHUNK_AAD_PREFIX);
        let new_aad = format!("jatayu.blob.v1:{id}:{i}/{count}");
        let a = key::open(cipher, old_aad.as_bytes(), &old_buf)
            .map_err(|e| fail!("old chunk {i}: {e}"))?;
        let b = key::open(cipher, new_aad.as_bytes(), &new_buf)
            .map_err(|e| fail!("new chunk {i}: {e}"))?;
        old_hash.update(&a);
        new_hash.update(&b);
        if a != b {
            return Err(fail!("chunk {i} plaintext differs"));
        }
    }
    if old_hash.finalize() != new_hash.finalize() {
        return Err(fail!("plaintext hashes differ"));
    }
    Ok(())
}

// ---- 3. mail packs ---------------------------------------------------------------------

fn packs(
    old_store: &Path,
    new_store: &Path,
    dek: &Option<SecretKey>,
    report: &mut Report,
) -> Result<()> {
    let (old_files, _) = two_level(&old_store.join("mail-packs"))?;
    let (new_files, new_temps) = two_level(&new_store.join("mail-packs"))?;
    let mut found = Capped::default();
    for t in new_temps {
        found.push(format!("packs: scratch file {t} left in the new tree"));
    }
    compare_sets("packs", &old_files, &new_files, &mut found);
    // The pack key is pinned, so it is the same key under either name.
    let cipher = AeadCipher::new(&key::subkey(dek, old::PACK_KEY_LABEL));
    for name in old_files.intersection(&new_files) {
        let (o, n) =
            (old_store.join("mail-packs").join(name), new_store.join("mail-packs").join(name));
        if let Some(pack) = name.rsplit('/').next().and_then(|f| f.strip_suffix(".pack")) {
            match compare_pack(&o, &n, pack, &cipher) {
                Ok(frames) => report.pack_frames += frames,
                Err(e) => found.push(format!("packs: {name}: {e}")),
            }
        } else {
            // Bookkeeping (`.dead` lists...): carried as it was.
            match (std::fs::read(&o), std::fs::read(&n)) {
                (Ok(a), Ok(b)) if a == b => {}
                (Ok(_), Ok(_)) => found.push(format!("packs: {name} differs between the trees")),
                (a, b) => {
                    found.push(format!("packs: cannot read {name}: {:?} / {:?}", a.err(), b.err()))
                }
            }
        }
    }
    found.drain_into(&mut report.problems);
    Ok(())
}

/// Walk two packs in step: same frame lengths at the same offsets, equal plaintext.
fn compare_pack(old_path: &Path, new_path: &Path, pack: &str, cipher: &AeadCipher) -> Result<u64> {
    let open = |p: &Path| -> Result<(BufReader<File>, u64)> {
        let f = File::open(p).map_err(|e| fail!("cannot open {}: {e}", p.display()))?;
        let len = f.metadata().map_err(|e| fail!("cannot stat {}: {e}", p.display()))?.len();
        Ok((BufReader::new(f), len))
    };
    let (mut old_f, total) = open(old_path)?;
    let (mut new_f, new_total) = open(new_path)?;
    if total != new_total {
        return Err(fail!("sizes differ: {total} vs {new_total}"));
    }
    let (mut pos, mut frames) = (0u64, 0u64);
    let (mut old_buf, mut new_buf) = (Vec::new(), Vec::new());
    while pos < total {
        if pos + 4 > total {
            return Err(fail!("{} stray bytes after the last frame at {pos}", total - pos));
        }
        let (mut a, mut b) = ([0u8; 4], [0u8; 4]);
        old_f
            .read_exact(&mut a)
            .map_err(|e| fail!("cannot read old frame prefix at {pos}: {e}"))?;
        new_f
            .read_exact(&mut b)
            .map_err(|e| fail!("cannot read new frame prefix at {pos}: {e}"))?;
        if a != b {
            return Err(fail!(
                "frame length at {pos} differs: {} vs {}",
                u32::from_le_bytes(a),
                u32::from_le_bytes(b)
            ));
        }
        let len = u32::from_le_bytes(a) as u64;
        let offset = pos + 4;
        if offset + len > total {
            return Err(fail!("frame at {offset} declares {len} bytes past the end"));
        }
        old_buf.resize(len as usize, 0);
        new_buf.resize(len as usize, 0);
        old_f
            .read_exact(&mut old_buf)
            .map_err(|e| fail!("cannot read old frame at {offset}: {e}"))?;
        new_f
            .read_exact(&mut new_buf)
            .map_err(|e| fail!("cannot read new frame at {offset}: {e}"))?;
        let old_aad = format!("{}{pack}:{offset}", old::PACK_FRAME_AAD_PREFIX);
        let new_aad = format!("jatayu.mailpack.v1:{pack}:{offset}");
        let x = cipher
            .open(old_aad.as_bytes(), &old_buf)
            .map_err(|_| fail!("old frame at {offset} does not open"))?;
        let y = cipher
            .open(new_aad.as_bytes(), &new_buf)
            .map_err(|_| fail!("new frame at {offset} does not open"))?;
        if blake3::hash(&x) != blake3::hash(&y) {
            return Err(fail!("frame at {offset}: plaintext differs"));
        }
        frames += 1;
        pos = offset + len;
    }
    Ok(frames)
}

// ---- 5. the shipped code reads the new tree -------------------------------------------------

/// Deserialize `T` from a JSON string: how this module builds a value of a
/// type it does not name (a date, a timestamp) from a literal.
fn lit<T: serde::de::DeserializeOwned>(s: impl Into<String>) -> T {
    serde_json::from_value(serde_json::Value::String(s.into())).expect("a valid literal")
}

/// Notes each failed read; counts the reads.
struct Probe<'a> {
    problems: &'a mut Vec<String>,
    reads: u64,
}

impl Probe<'_> {
    fn ok<T>(&mut self, what: &str, r: jatayu_core::Result<T>) -> Option<T> {
        self.reads += 1;
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                if self.problems.len() < 200 {
                    self.problems.push(format!("read {what}: {e}"));
                }
                None
            }
        }
    }
}

fn typed_read(new_root: &Path, new_key: &NewKey<'_>, problems: &mut Vec<String>) {
    let vault = match jatayu_vault::open(new_root) {
        Ok(v) => v,
        Err(e) => {
            problems.push(format!("the shipped code cannot open the new tree: {e}"));
            return;
        }
    };
    let unlocked = match new_key {
        NewKey::Password(p) => vault.unlock(Some(p)),
        NewKey::Key(k) => vault.unlock_with_key(&key::to_hex(k.expose())),
        NewKey::None => Ok(()),
    };
    if let Err(e) = unlocked {
        problems.push(format!("the shipped code cannot unlock the new tree: {e}"));
        return;
    }
    let mut probe = Probe { problems, reads: 0 };
    read_everything(&vault, &mut probe);
    eprintln!("  {} typed reads", probe.reads);
    vault.lock();
}

fn read_everything(vault: &jatayu_core::Vault, p: &mut Probe<'_>) {
    use jatayu_core::files::{FileFilter, FileQuery, StatusFilter};
    use jatayu_core::money::TxnQuery;
    use jatayu_core::news::{ConsumedQuery, ContentRef};
    use jatayu_core::store::writing::WritingQuery;
    use jatayu_core::{
        BlockQuery, ConversationQuery, EventQuery, GoalQuery, ItemQuery, LogQuery, ProposalQuery,
        ReadingQuery, RecordingQuery, RunQuery, StoryQuery, TaskQuery, ThreadFilter,
    };
    const PLENTY: u32 = 1_000_000;
    let none = |what: &'static str| {
        jatayu_core::Error::Invalid(format!("no {what} store in this backend"))
    };

    // ---- journal, notes, templates
    p.ok("journals", vault.journals());
    if let Some(entries) = p.ok("entries", vault.all_entries()) {
        for e in &entries {
            for a in &e.attachments {
                p.ok("an entry attachment", vault.blob(a.blob));
            }
        }
    }
    if let Some(notes) = p.ok("notes", vault.all_notes()) {
        for n in &notes {
            for a in &n.attachments {
                p.ok("a note attachment", vault.blob(a.blob));
            }
            p.ok("a note transcript", vault.transcript_for_note(n.id));
        }
    }
    p.ok("templates", vault.templates());

    // ---- tasks, calendars, trackers, library, purposes
    p.ok("projects", vault.projects());
    p.ok("tasks", vault.tasks(&TaskQuery::default()));
    p.ok("blocks", vault.blocks(&BlockQuery::default()));
    p.ok("calendars", vault.calendars());
    p.ok("events", vault.events(&EventQuery::default()));
    p.ok("trackers", vault.trackers());
    p.ok("readings", vault.readings(&ReadingQuery::default()));
    p.ok("library kinds", vault.kinds());
    p.ok("library items", vault.items(&ItemQuery::default()));
    p.ok("library logs", vault.logs(&LogQuery::default()));
    p.ok("areas", vault.areas());
    p.ok("goals", vault.goals(&GoalQuery::default()));
    p.ok("routines", vault.routines());
    p.ok("routine runs", vault.runs(&RunQuery::default()));
    p.ok("jobs", vault.jobs(&jatayu_core::JobQuery::default()));
    p.ok("proposals", vault.proposals(&ProposalQuery::default()));
    p.ok("proposal traces", vault.proposal_traces());
    p.ok("profile", vault.profile());
    p.ok("karma book", vault.karma_book());
    p.ok("assistant book", vault.assistant_book());
    p.ok("keep in touch", vault.keep_in_touch());
    p.ok("notice settings", vault.notice_settings());
    p.ok("notice log", vault.notice_log());
    p.ok("setup progress", vault.setup_progress());
    p.ok("writing assists", vault.writing_assists(&WritingQuery::default()));

    // ---- the assistant
    if let Some(convs) = p.ok("conversations", vault.conversations(&ConversationQuery::default())) {
        for c in &convs {
            p.ok("a conversation's messages", vault.messages(c.id));
        }
    }
    p.ok("memories", vault.memories());
    p.ok("skills", vault.skills());
    p.ok("agent settings", vault.agent_settings());
    p.ok("model settings", vault.model_settings());
    // A tier with no key set answers "no model is configured": an answer, not
    // a failure to read, so only the read itself is exercised.
    for tier in [
        jatayu_core::llm::ModelTier::Large,
        jatayu_core::llm::ModelTier::Medium,
        jatayu_core::llm::ModelTier::Small,
    ] {
        let _ = vault.model_access(tier);
    }
    if let Some(chat) = p.ok("chat settings", vault.chat_settings()) {
        for link in &chat.links {
            p.ok("a chat link's secret", vault.chat_secret(link.id));
        }
    }
    if let Some(c) = p.ok("connection settings", vault.connection_settings()) {
        for conn in &c.connections {
            p.ok("a connection's secret", vault.connection_secret(conn.id));
        }
    }
    p.ok("connection states", vault.connection_states());

    // ---- mail
    p.ok("mail sorting", vault.mail_sorting());
    p.ok("mail writing", vault.mail_writing());
    p.ok("mail voice learning", vault.voice_learning());
    p.ok("mail contacts", vault.mail_contacts());
    p.ok("remote image settings", vault.remote_image_settings());
    // Raw messages are where the mail service keeps them on a local vault: a
    // file pack store under store/mail-packs, keyed with the (pinned) pack key
    // -- what the app reads, so this is the pins' end-to-end test. A vault
    // whose packs are rows (Postgres, and the frozen test fixtures) is read
    // there instead.
    let file_packs: Option<jatayu_core::packstore::FilePackStore> = match vault
        .derive_subkey(NEW_PACKSTORE_LABEL)
    {
        Ok(key)
            if vault.backend() != "postgres" && vault.store_root().join("mail-packs").is_dir() =>
        {
            let cipher: std::sync::Arc<dyn Cipher> = std::sync::Arc::new(AeadCipher::new(&key));
            p.ok(
                "the mail pack store",
                jatayu_core::packstore::FilePackStore::open(
                    vault.store_root().join("mail-packs"),
                    cipher,
                ),
            )
        }
        _ => None,
    };
    let read_raw = |r: &jatayu_core::packstore::PackRef| {
        use jatayu_core::packstore::PackStore;
        match &file_packs {
            Some(files) => files.read(r).or_else(|_| vault.with_mail_packs(|packs| packs.read(r))),
            None => vault.with_mail_packs(|packs| packs.read(r)),
        }
    };
    if let Some(accounts) = p.ok("accounts", vault.accounts()) {
        for acc in &accounts {
            p.ok("an account's secret", vault.account_secret(acc.id));
            p.ok("an account's category rules", vault.category_rules(acc.id));
            p.ok("drafts", vault.drafts(acc.id));
            p.ok("due ops", vault.due_ops(acc.id, lit("2200-01-01T00:00:00Z"), PLENTY));
            p.ok("in-flight ops", vault.in_flight_ops(acc.id));
            let mut threads = BTreeSet::new();
            if let Some(boxes) = p.ok("mailboxes", vault.mailboxes(acc.id)) {
                for mb in &boxes {
                    if let Some(page) = p.ok(
                        "a mailbox listing",
                        vault.list_threads(mb.id, &ThreadFilter::default(), None, PLENTY),
                    ) {
                        threads.extend(page.threads.into_iter().map(|t| t.id));
                    }
                }
            }
            for t in threads {
                let Some((_, messages)) = p.ok("a thread", vault.thread(t)) else { continue };
                for m in messages {
                    if m.pack.len > 0 {
                        p.ok("a raw message from the packs", read_raw(&m.pack));
                    }
                    if let Some(body) = p.ok("a message body", vault.body(m.id)) {
                        for part in body.parts.iter().filter_map(|x| x.blob) {
                            p.ok("a body part", vault.blob(part));
                        }
                        for blob in body.remote_images.iter().filter_map(|i| i.cached_blob) {
                            p.ok("a cached picture", vault.blob(blob));
                        }
                    }
                }
            }
        }
    }

    // ---- meetings
    p.ok("recordings", vault.recordings(&RecordingQuery::default()));
    p.ok("voiceprints", vault.voiceprints());
    p.ok("meeting settings", vault.meeting_settings());

    // ---- the Feed
    p.ok("feed settings", vault.feed_settings());
    if let Some(sources) = p.ok("news sources", vault.news_source_summaries()) {
        for s in &sources {
            p.ok("a source's fetch state", vault.news_fetch_state(s.source.id));
        }
    }
    let all = StoryQuery { limit: StoryQuery::MAX_LIMIT, ..StoryQuery::default() };
    let mut refs: BTreeSet<ContentRef> = BTreeSet::new();
    if let Some(page) = p.ok("stories", vault.stories(&all)) {
        for s in &page.stories {
            p.ok("a story body", vault.story_body(s.id));
            refs.insert(ContentRef::Story(s.id));
        }
    }
    if let Some(queue) = p.ok("the queue", vault.queue()) {
        refs.extend(queue.into_iter().map(|q| q.what));
    }
    let consumed = ConsumedQuery { limit: PLENTY, ..ConsumedQuery::default() };
    if let Some(done) = p.ok("consumptions", vault.consumptions(&consumed)) {
        refs.extend(done.into_iter().map(|c| c.what));
    }
    let refs: Vec<ContentRef> = refs.into_iter().collect();
    p.ok("ranks", vault.ranks(&refs));

    // ---- files
    p.ok("files settings", vault.files_settings());
    let everything = FileQuery {
        filter: FileFilter {
            status: StatusFilter::All,
            include_hidden: true,
            limit: Some(PLENTY),
            ..FileFilter::default()
        },
        ..FileQuery::default()
    };
    if let Some(page) = p.ok("files", vault.files(&everything)) {
        for f in &page.files {
            if matches!(f.storage, jatayu_core::files::FileStorage::Sealed { .. }) {
                p.ok("a file's bytes", vault.read_file_text(f.id, 1 << 20));
            }
            p.ok("a file's thumbnail", vault.file_thumbnail(f.id));
        }
    }
    p.ok("albums", vault.albums());

    // ---- backups, trash
    p.ok("backup settings", vault.backup_settings());
    p.ok("backup status", vault.backup_status());
    p.ok("backup S3 keys", vault.backup_s3_keys());
    if let Some(trashed) = p.ok("trash", vault.trashed()) {
        for t in &trashed {
            p.ok("a trashed record", vault.trash_entry(t.id));
        }
    }

    // ---- health
    let (from, to) = (lit("1970-01-01T00:00:00Z"), lit("2100-01-01T00:00:00Z"));
    p.ok("health settings", vault.health_settings());
    p.ok("health keys", vault.health_keys_access());
    p.ok("health sources", vault.health_sources());
    if let Some(extents) = p.ok("health extents", vault.health_extents()) {
        for (metric, first, _, _) in extents {
            let day = format!("{first}");
            p.ok(
                "health samples",
                vault.health_samples(
                    metric,
                    lit(format!("{day}T00:00:00Z")),
                    lit(format!("{day}T23:59:59Z")),
                ),
            );
        }
    }
    p.ok(
        "workouts",
        vault.with_store(|s| s.health().ok_or_else(|| none("health"))?.workouts(from, to)),
    );
    p.ok("medications", vault.list_medications());
    p.ok(
        "doses",
        vault.with_store(|s| s.health().ok_or_else(|| none("health"))?.doses(from, to, None)),
    );
    p.ok("allergies", vault.list_allergies());
    p.ok("conditions", vault.list_conditions());
    p.ok("labs", vault.list_labs(None));
    p.ok("health documents", vault.list_health_documents());
    p.ok("foods", vault.list_foods(""));
    p.ok("meals", vault.list_meals(from, to));

    // ---- money
    // "No Plaid keys are set" is a vault that never set Money up, not damage.
    match vault.plaid_access() {
        Err(jatayu_core::Error::Invalid(_)) => {}
        read => {
            p.ok("Plaid access", read);
        }
    }
    if let Some(links) = p.ok("bank links", vault.bank_links()) {
        for l in &links {
            p.ok("a link's state", vault.bank_link_state(l.id));
            p.ok("a link's token", vault.bank_link_access(l.id));
        }
    }
    p.ok("bank accounts", vault.bank_accounts());
    p.ok("money categories", vault.money_categories());
    p.ok("money rules", vault.money_rules());
    let _ = TxnQuery::default();
    p.ok(
        "transactions",
        vault.with_store(|s| {
            let money = s.money().ok_or_else(|| none("money"))?;
            let mut all = Vec::new();
            for account in money.list_accounts()? {
                all.extend(money.txns(&[account.id], None, None)?);
            }
            Ok(all)
        }),
    );
    p.ok("balances", vault.balance_history(lit("2000-01-01"), lit("2100-01-01")));

    // ---- screen time
    p.ok("screen settings", vault.screen_settings());
    p.ok("screen categories", vault.screen_categories());
    p.ok(
        "screen apps and spans",
        vault.with_store(|s| {
            let screen = s.screentime().ok_or_else(|| none("screen time"))?;
            Ok((screen.list_apps()?, screen.spans(from, to)?))
        }),
    );
}

fn integrity(db: &Path, problems: &mut Vec<String>) {
    let check = || -> Result<Vec<String>> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = conn.prepare("PRAGMA integrity_check")?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(rows)
    };
    match check() {
        Ok(rows) if rows == ["ok"] => {}
        Ok(rows) => {
            problems.push(format!("integrity_check on the new database: {}", rows.join("; ")))
        }
        Err(e) => problems.push(format!("integrity_check on the new database failed: {e}")),
    }
}

/// Where a tree's database is.
#[allow(dead_code)]
pub fn db_path(root: &Path) -> PathBuf {
    root.join("store").join("jatayu.db")
}

#[cfg(test)]
mod tests {
    //! Every table that has a public AAD function in the shipped code: the
    //! tool's 1.0 spelling of the label must equal what the shipped code
    //! seals and opens with. This is the proof that the tool writes what the
    //! shipped code reads.

    use super::*;
    use jatayu_core::id::*;
    use jatayu_core::store as s;

    /// A key column's value in a test row: stable per column name, distinct
    /// across columns so a swapped order shows.
    fn sample(col: &str) -> String {
        match col {
            "day" => "2026-03-04".into(),
            "series" => "heart-rate".into(),
            "owner_kind" => "account".into(),
            "owner_id" => "the-owner".into(),
            "target" => "story:00000000-0000-0000-0000-0000000000a1".into(),
            other => {
                let n: u128 = other.bytes().fold(7u128, |a, b| a * 131 + b as u128);
                uuid_text(n)
            }
        }
    }

    fn uuid_text(n: u128) -> String {
        let h = format!("{:032x}", n | 0x0100_0000_0000_0000_0000_0000_0000_0000);
        format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }

    fn id<T: serde::de::DeserializeOwned>(col: &str) -> T {
        lit(sample(col))
    }

    type Shipped = Box<dyn Fn() -> Vec<u8>>;

    fn cases() -> Vec<(&'static str, &'static str, Shipped)> {
        let mut v: Vec<(&'static str, &'static str, Shipped)> = Vec::new();
        macro_rules! by_id {
            ($table:literal, $column:literal, $col:literal, $f:expr, $t:ty) => {
                v.push(($table, $column, Box::new(|| $f(id::<$t>($col)))));
            };
        }
        macro_rules! fixed {
            ($table:literal, $column:literal, $f:expr) => {
                v.push(($table, $column, Box::new(|| $f)));
            };
        }
        by_id!("entries", "data", "id", s::entry_aad, EntryId);
        by_id!("entries", "summary", "id", s::entry_aad, EntryId);
        by_id!("journals", "data", "id", s::journal_aad, JournalId);
        by_id!("notes", "data", "id", s::notes::note_aad, NoteId);
        by_id!("notes", "summary", "id", s::notes::note_aad, NoteId);
        by_id!("templates", "data", "id", s::notes::template_aad, TemplateId);
        by_id!("tasks", "data", "id", s::tasks::task_aad, TaskId);
        by_id!("projects", "data", "id", s::tasks::project_aad, ProjectId);
        by_id!("time_blocks", "data", "id", s::tasks::block_aad, BlockId);
        by_id!("trackers", "data", "id", s::trackers::tracker_aad, TrackerId);
        by_id!("readings", "data", "id", s::trackers::reading_aad, ReadingId);
        by_id!("items", "data", "id", s::library::item_aad, ItemId);
        by_id!("kinds", "data", "id", s::library::kind_aad, KindId);
        by_id!("logs", "data", "id", s::library::log_aad, LogId);
        fixed!("keep_in_touch", "data", s::library::keep_in_touch_aad());
        by_id!("roles", "data", "id", s::purpose::area_aad, AreaId);
        by_id!("goals", "data", "id", s::purpose::goal_aad, GoalId);
        by_id!("routines", "data", "id", s::routines::routine_aad, RoutineId);
        by_id!("routine_runs", "data", "id", s::routines::run_aad, RoutineRunId);
        fixed!("profile", "data", jatayu_core::profile::profile_aad());
        fixed!("karma_book", "data", jatayu_core::karma::book_aad());
        fixed!("assistant_book", "data", jatayu_core::agent::proactive::book_aad());
        fixed!("setup_progress", "data", jatayu_core::setup::setup_aad());
        by_id!("trash", "summary", "id", jatayu_core::trash::trash_summary_aad, TrashId);
        by_id!("trash", "data", "id", jatayu_core::trash::trash_aad, TrashId);
        by_id!("proposals", "data", "id", s::proposals::proposal_aad, ProposalId);
        fixed!("proposal_traces", "data", s::proposals::proposal_traces_aad());
        fixed!("notices", "settings", jatayu_core::notice::settings_aad());
        fixed!("notices", "log", jatayu_core::notice::log_aad());
        by_id!("writing_assists", "data", "id", s::writing::writing_assist_aad, WritingId);

        by_id!("accounts", "data", "id", s::accounts::account_aad, AccountId);
        by_id!("calendars", "data", "id", s::calendars::calendar_aad, CalendarId);
        by_id!("events", "data", "id", s::calendars::event_aad, EventId);
        by_id!("mailboxes", "data", "id", s::mail::mailbox_aad, MailboxId);
        by_id!("threads", "data", "id", s::mail::thread_aad, ThreadId);
        by_id!("mail_messages", "data", "id", s::mail::message_aad, MailMessageId);
        by_id!("bodies", "data", "message_id", s::mail::body_aad, MailMessageId);
        by_id!("drafts", "data", "id", s::mail::draft_aad, DraftId);
        by_id!("ops", "data", "id", s::mail::op_aad, OpId);
        by_id!("mail_category_rules", "data", "account_id", s::mail::category_rules_aad, AccountId);
        fixed!("mail_contacts", "data", s::mail::contacts_aad());
        fixed!("mail_remote_image_settings", "data", s::mail::remote_image_settings_aad());
        fixed!("mail_sorting", "data", s::mail::mail_sorting_aad());
        fixed!("mail_voice_learning", "data", s::mail::voice_learning_aad());
        fixed!("mail_writing", "data", s::mail::mail_writing_aad());
        v.push((
            "record_secrets",
            "data",
            Box::new(|| s::secrets::record_secret_aad(&sample("owner_kind"), &sample("owner_id"))),
        ));

        by_id!("conversations", "data", "id", s::agent::conversation_aad, ConversationId);
        by_id!("messages", "data", "id", s::agent::message_aad, MessageId);
        by_id!("memories", "data", "id", s::agent::memory_aad, MemoryId);
        by_id!("skills", "data", "id", s::agent::skill_aad, SkillId);
        fixed!("agent_settings", "data", s::agent::settings_aad());
        fixed!("agent_secret", "data", s::agent::secret_aad());
        fixed!("chat_settings", "data", s::agent::chat_settings_aad());
        fixed!("model_settings", "data", jatayu_core::llm::model_settings_aad());
        by_id!("jobs", "data", "id", s::jobs::job_aad, JobId);
        fixed!("connections", "settings", jatayu_core::connection::settings_aad());
        fixed!("connections", "states", jatayu_core::connection::states_aad());
        by_id!("recordings", "data", "id", jatayu_core::meeting::recording_aad, RecordingId);
        by_id!("transcripts", "data", "id", jatayu_core::meeting::transcript_aad, TranscriptId);
        by_id!("voiceprints", "data", "id", jatayu_core::meeting::voiceprint_aad, VoiceprintId);
        fixed!("meeting_settings", "data", jatayu_core::meeting::SETTINGS_AAD.to_vec());
        by_id!("news_bodies", "data", "story_id", s::news::story_body_aad, StoryId);
        by_id!("news_fetch", "data", "source_id", s::news::fetch_state_aad, NewsSourceId);
        by_id!("news_sources", "data", "id", s::news::source_aad, NewsSourceId);
        by_id!("news_stories", "data", "id", s::news::story_aad, StoryId);
        by_id!("feed_consumed", "data", "id", s::news::consumption_aad, ConsumptionId);
        by_id!("feed_queue", "data", "id", s::news::queue_entry_aad, QueueEntryId);
        v.push((
            "feed_ranks",
            "data",
            Box::new(|| {
                let what = jatayu_core::news::ContentRef::parse_key(&sample("target"))
                    .expect("a content key");
                s::news::rank_aad(&what)
            }),
        ));
        fixed!("feed_settings", "data", s::news::feed_settings_aad());
        fixed!("backup_settings", "settings", jatayu_core::backup::settings_aad());
        fixed!("backup_settings", "status", jatayu_core::backup::status_aad());

        by_id!("albums", "data", "id", s::files::album_aad, AlbumId);
        by_id!("files", "data", "id", s::files::file_aad, FileId);
        fixed!("files_settings", "data", s::files::files_settings_aad());
        by_id!("health_allergies", "data", "id", s::health::allergy_aad, AllergyId);
        by_id!("health_conditions", "data", "id", s::health::condition_aad, ConditionId);
        by_id!("health_documents", "data", "id", s::health::health_document_aad, HealthDocumentId);
        by_id!("health_doses", "data", "id", s::health::dose_aad, DoseId);
        by_id!("health_foods", "data", "id", s::health::food_aad, FoodId);
        by_id!("health_labs", "data", "id", s::health::lab_result_aad, LabResultId);
        by_id!("health_meals", "data", "id", s::health::meal_aad, MealId);
        by_id!("health_medications", "data", "id", s::health::medication_aad, MedicationId);
        v.push((
            "health_series",
            "data",
            Box::new(|| s::health::health_series_aad(&sample("series"), lit(sample("day")))),
        ));
        v.push((
            "health_series",
            "summary",
            Box::new(|| s::health::health_summary_aad(&sample("series"), lit(sample("day")))),
        ));
        fixed!("health_settings", "data", s::health::health_settings_aad());
        by_id!("health_sources", "data", "id", s::health::health_source_aad, HealthSourceId);
        by_id!("health_workouts", "data", "id", s::health::workout_aad, WorkoutId);
        by_id!("money_accounts", "data", "id", s::money::bank_account_aad, BankAccountId);
        v.push((
            "money_balances",
            "data",
            Box::new(|| {
                s::money::balance_aad(id::<BankAccountId>("account_id"), lit(sample("day")))
            }),
        ));
        by_id!("money_categories", "data", "id", s::money::money_category_aad, MoneyCategoryId);
        by_id!("money_link_state", "data", "link_id", s::money::link_state_aad, BankLinkId);
        by_id!("money_links", "data", "id", s::money::bank_link_aad, BankLinkId);
        by_id!("money_rules", "data", "id", s::money::money_rule_aad, MoneyRuleId);
        by_id!("money_txns", "data", "id", s::money::txn_aad, TxnId);
        by_id!("screen_apps", "data", "id", s::screentime::screen_app_aad, ScreenAppId);
        by_id!(
            "screen_categories",
            "data",
            "id",
            s::screentime::screen_category_aad,
            ScreenCategoryId
        );
        fixed!("screen_settings", "data", s::screentime::screen_settings_aad());
        by_id!("screen_spans", "data", "id", s::screentime::screen_span_aad, ScreenSpanId);
        v
    }

    /// The tool's row for a table: every key column of every sealed column.
    fn row_for(table: &Table) -> Row {
        let mut cols: Vec<(String, Value)> = Vec::new();
        for sealed in table.sealed {
            if let Aad::Label(l) = &sealed.aad {
                for c in l.key {
                    if !cols.iter().any(|(n, _)| n == c) {
                        cols.push((c.to_string(), Value::Text(sample(c))));
                    }
                }
            }
        }
        // The files index (a custom label) is built from `id`.
        if !cols.iter().any(|(n, _)| n == "id") {
            cols.push(("id".into(), Value::Text(sample("id"))));
        }
        Row { cols }
    }

    #[test]
    fn the_tools_new_labels_are_the_shipped_functions() {
        let all = tables::all();
        let mut checked = 0;
        for (table, column, shipped) in cases() {
            let t =
                all.iter().find(|t| t.name == table).unwrap_or_else(|| panic!("no table {table}"));
            let spec = t
                .sealed
                .iter()
                .find(|s| s.column == column)
                .unwrap_or_else(|| panic!("no column {table}.{column}"));
            let row = row_for(t);
            let new = spec.aad.new(&row).unwrap_or_else(|e| panic!("{table}.{column}: {e}"));
            assert_eq!(
                String::from_utf8_lossy(&new),
                String::from_utf8_lossy(&shipped()),
                "{table}.{column}: the tool seals under a label the shipped code does not open"
            );
            checked += 1;
        }
        assert!(checked >= 95, "only {checked} labels compared");
    }

    #[test]
    fn every_sealed_column_with_a_shipped_function_is_covered() {
        // A column the table list seals that no case above compares is one
        // whose label nothing proves; the files index and the Postgres-only
        // pack rows have private shipped functions and are the only exceptions.
        let covered: BTreeSet<(String, String)> =
            cases().into_iter().map(|(t, c, _)| (t.to_string(), c.to_string())).collect();
        let private = [("files", "idx"), ("mail_packs", "data")];
        for t in tables::all() {
            for s in t.sealed {
                if private.contains(&(t.name, s.column)) {
                    continue;
                }
                assert!(
                    covered.contains(&(t.name.to_string(), s.column.to_string())),
                    "{}.{} has no comparison with the shipped AAD function",
                    t.name,
                    s.column
                );
            }
        }
    }

    #[test]
    fn the_files_index_label_is_the_records_label_with_a_suffix() {
        let all = tables::all();
        let t = all.iter().find(|t| t.name == "files").unwrap();
        let spec = t.sealed.iter().find(|s| s.column == "idx").unwrap();
        let row = row_for(t);
        let record: FileId = id("id");
        let mut expected = s::files::file_aad(record);
        expected.extend_from_slice(b"#index");
        assert_eq!(spec.aad.new(&row).unwrap(), expected);
        let _ = Plain::Json;
    }

    #[test]
    fn a_capped_list_keeps_twenty_and_counts_the_rest() {
        let mut c = Capped::default();
        for i in 0..25 {
            c.push(format!("p{i}"));
        }
        assert!(!c.is_empty());
        let mut out = Vec::new();
        c.drain_into(&mut out);
        assert_eq!(out.len(), 21);
        assert!(out[20].contains("5 more"));
    }
}
