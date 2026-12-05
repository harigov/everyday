//! The vault's file stores, read the format-1 way: `store/media` (sealed
//! blobs), `store/mail-packs` (sealed mail bodies), `store/extracts` (kept
//! transcripts and picture descriptions), and an inventory of everything
//! else under `store/`.
//!
//! Every reader walks its store and reports per file; a file that does not
//! open is reported, never skipped silently. Readers hold one chunk/frame in
//! memory at a time where the format allows it.

#![allow(dead_code)] // filled in by the files agent; the census and upgrade call it

use crate::{Result, fail, key, old};
use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

/// What a walk found in one file.
#[derive(Debug, Clone, Default)]
pub struct FileReport {
    pub path: PathBuf,
    /// Chunks (blobs), frames (packs) or entries (extracts) that opened.
    pub units_ok: u64,
    /// Units that did not open, with where (chunk index / frame offset) and why.
    pub errors: Vec<(u64, String)>,
    /// Plaintext bytes recovered.
    pub plain_len: u64,
}

/// What sits directly under `store/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirKind {
    Media,
    MailPacks,
    Extracts,
    /// The Matrix SDK's own store (never opened by this tool).
    Chat,
    /// The SQLite database and its `-wal`/`-shm`, and links to it under older names.
    Database,
    Unknown,
}

/// Everything directly under `store/`, classified.
pub fn store_entries(store: &Path) -> Result<Vec<(String, DirKind)>> {
    let mut out = Vec::new();
    for entry in list(store)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = match name.as_str() {
            "media" => DirKind::Media,
            "mail-packs" => DirKind::MailPacks,
            "extracts" => DirKind::Extracts,
            "chat" => DirKind::Chat,
            n if is_database_name(n) => DirKind::Database,
            _ => DirKind::Unknown,
        };
        out.push((name, kind));
    }
    Ok(out)
}

/// The database under any name format 1 or its predecessors used, with the
/// sidecars SQLite keeps beside it.
fn is_database_name(name: &str) -> bool {
    ["jatayu.db", "everyday.db", "karmayoga.db"].iter().any(|db| {
        name.strip_prefix(db).is_some_and(|rest| matches!(rest, "" | "-wal" | "-shm" | "-journal"))
    })
}

/// A directory's entries sorted by name, so a walk reports in a stable order.
/// A directory that cannot be read is an error, never an empty store.
fn list(dir: &Path) -> Result<Vec<std::fs::DirEntry>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| fail!("cannot read {}: {e}", dir.display()))? {
        entries.push(entry.map_err(|e| fail!("cannot read {}: {e}", dir.display()))?);
    }
    entries.sort_by_key(|e| e.file_name());
    Ok(entries)
}

fn is_dir(entry: &std::fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|t| t.is_dir())
}

/// A report for something in a store that is not what the store holds: never
/// skipped, never opened.
fn unexpected(path: &Path, what: &str) -> FileReport {
    FileReport {
        path: path.to_path_buf(),
        errors: vec![(0, format!("unexpected {what}"))],
        ..Default::default()
    }
}

/// Is `name` a scratch file a writer left (`<name>.<tag>.tmp`, or a dotfile
/// ending `.tmp` in the extracts store)?
fn is_temp(name: &str) -> bool {
    name.ends_with(".tmp")
}

/// Scratch files a crashed writer left in the file stores. The walks ignore
/// them (a scratch file is never a record); the upgrade reports them and does
/// not carry them over.
pub fn leftover_temp_files(store: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let media = store.join("media");
    if media.is_dir() {
        for fan in list(&media)?.into_iter().filter(is_dir) {
            for e in list(&fan.path())? {
                if is_temp(&e.file_name().to_string_lossy()) {
                    out.push(e.path());
                }
            }
        }
    }
    let text = store.join("extracts").join("text");
    if text.is_dir() {
        for e in list(&text)? {
            if is_temp(&e.file_name().to_string_lossy()) {
                out.push(e.path());
            }
        }
    }
    Ok(out)
}

/// `store/extracts/index`, the extracts' rebuildable search index, when there
/// is one. Never read; the upgrade drops it.
pub fn extracts_index_dir(store: &Path) -> Option<PathBuf> {
    let dir = store.join("extracts").join("index");
    dir.is_dir().then_some(dir)
}

/// Walk `store/media`: open every chunk of every blob under format 1's chunk
/// AAD. `visit` receives each blob's report once the blob is read.
pub fn blobs(
    store: &Path,
    dek: &Option<SecretKey>,
    visit: &mut dyn FnMut(&FileReport),
) -> Result<()> {
    let media = store.join("media");
    if !media.is_dir() {
        return Ok(());
    }
    let cipher = key::cipher(dek);
    for fan in list(&media)? {
        if !is_dir(&fan) {
            visit(&unexpected(&fan.path(), "file beside the blob folders"));
            continue;
        }
        let fan_name = fan.file_name().to_string_lossy().into_owned();
        for file in list(&fan.path())? {
            let name = file.file_name().to_string_lossy().into_owned();
            let path = file.path();
            if is_temp(&name) {
                continue; // reported by `leftover_temp_files`
            }
            let Some(id) = name.strip_suffix(".blob").filter(|id| is_blob_id(id)) else {
                visit(&unexpected(&path, "file in a blob folder"));
                continue;
            };
            let mut report = FileReport { path: path.clone(), ..Default::default() };
            if !id.starts_with(&fan_name) {
                report.errors.push((0, format!("blob {id} is filed under {fan_name}/")));
            }
            if let Err((at, why)) = read_blob(&path, id, &cipher, &mut report) {
                report.errors.push((at, why));
            }
            visit(&report);
        }
    }
    Ok(())
}

fn is_blob_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Largest chunk this reader will allocate for. Format 1 wrote 256 KiB; a
/// header claiming more is damage, not a blob.
const MAX_CHUNK: u64 = 64 * 1024 * 1024;

/// Read one container, one chunk in memory at a time. Chunks that do not open
/// are recorded in `report` and the walk goes on to the next (the geometry is
/// known, so one bad chunk does not hide the rest); a problem that stops the
/// walk (a short file, a bad header) comes back as `Err((chunk, why))`.
fn read_blob(
    path: &Path,
    id: &str,
    cipher: &Option<AeadCipher>,
    report: &mut FileReport,
) -> std::result::Result<(), (u64, String)> {
    let io = |what: &str, e: std::io::Error| (0, format!("{what}: {e}"));
    let file = File::open(path).map_err(|e| io("cannot open", e))?;
    let file_len = file.metadata().map_err(|e| io("cannot stat", e))?.len();
    let mut reader = BufReader::new(file);
    let mut header = [0u8; old::BLOB_HEADER_LEN];
    reader
        .read_exact(&mut header)
        .map_err(|_| (0, "truncated: shorter than a blob header".into()))?;
    if &header[..4] != old::BLOB_MAGIC {
        return Err((0, "not a format-1 blob (bad magic)".into()));
    }
    if header[4] != old::BLOB_VERSION {
        return Err((0, format!("blob container version {}", header[4])));
    }
    let chunk = u32::from_le_bytes(header[6..10].try_into().unwrap()) as u64;
    let overhead = u32::from_le_bytes(header[10..14].try_into().unwrap()) as u64;
    let plain_len = u64::from_le_bytes(header[14..22].try_into().unwrap());
    if chunk == 0 || chunk > MAX_CHUNK {
        return Err((0, format!("implausible chunk size {chunk}")));
    }
    // An empty blob is still one (empty) sealed chunk.
    let count = plain_len.div_ceil(chunk).max(1);
    let expected =
        old::BLOB_HEADER_LEN as u128 + plain_len as u128 + count as u128 * overhead as u128;
    if expected != file_len as u128 {
        return Err((
            0,
            format!(
                "header declares {plain_len} bytes in {count} chunks (a {expected}-byte file) but the file is {file_len} bytes"
            ),
        ));
    }
    let mut buf = Vec::new();
    for i in 0..count {
        let plain_size = chunk.min(plain_len - i * chunk);
        buf.resize((plain_size + overhead) as usize, 0);
        reader.read_exact(&mut buf).map_err(|e| (i, format!("cannot read chunk: {e}")))?;
        let aad = format!("{}{id}:{i}/{count}", old::BLOB_CHUNK_AAD_PREFIX);
        match key::open(cipher, aad.as_bytes(), &buf) {
            Ok(plain) if plain.len() as u64 == plain_size => {
                report.units_ok += 1;
                report.plain_len += plain_size;
            }
            Ok(plain) => report
                .errors
                .push((i, format!("opened to {} bytes, expected {plain_size}", plain.len()))),
            Err(e) => report.errors.push((i, e.to_string())),
        }
    }
    Ok(())
}

/// Walk `store/mail-packs`: open every frame of every pack under format 1's
/// pack key and frame AAD. `visit` receives each pack file's report.
///
/// Layout: `mail-packs/<blake3(account) hex>/<pack uuid>.pack`, with a
/// `<pack uuid>.dead` beside it (bookkeeping, not frames; not walked). A
/// pack is `len u32 LE | sealed` repeated.
pub fn packs(
    store: &Path,
    dek: &Option<SecretKey>,
    visit: &mut dyn FnMut(&FileReport),
) -> Result<()> {
    let root = store.join("mail-packs");
    if !root.is_dir() {
        return Ok(());
    }
    // Always sealed, even in an unencrypted vault: its subkey derives from zeros.
    let cipher = AeadCipher::new(&key::subkey(dek, old::PACK_KEY_LABEL));
    for account in list(&root)? {
        if !is_dir(&account) {
            visit(&unexpected(&account.path(), "file beside the account folders"));
            continue;
        }
        for file in list(&account.path())? {
            let name = file.file_name().to_string_lossy().into_owned();
            let path = file.path();
            if name.ends_with(".dead") {
                continue;
            }
            let Some(pack) = name.strip_suffix(".pack") else {
                visit(&unexpected(&path, "file in an account's pack folder"));
                continue;
            };
            let mut report = FileReport { path: path.clone(), ..Default::default() };
            if let Err((at, why)) = read_pack(&path, pack, &cipher, &mut report) {
                report.errors.push((at, why));
            }
            visit(&report);
        }
    }
    Ok(())
}

/// Walk one pack. Errors are keyed by the frame's offset (past its prefix),
/// which is also what its AAD binds.
fn read_pack(
    path: &Path,
    pack: &str,
    cipher: &AeadCipher,
    report: &mut FileReport,
) -> std::result::Result<(), (u64, String)> {
    let file = File::open(path).map_err(|e| (0, format!("cannot open: {e}")))?;
    let total = file.metadata().map_err(|e| (0, format!("cannot stat: {e}")))?.len();
    let mut reader = BufReader::new(file);
    let mut pos = 0u64;
    let mut buf = Vec::new();
    while pos < total {
        if pos + 4 > total {
            return Err((pos, format!("{} stray bytes after the last frame", total - pos)));
        }
        let mut prefix = [0u8; 4];
        reader.read_exact(&mut prefix).map_err(|e| (pos, format!("cannot read: {e}")))?;
        let len = u32::from_le_bytes(prefix) as u64;
        let offset = pos + 4;
        if offset + len > total {
            return Err((
                offset,
                format!(
                    "frame declares {len} bytes but {} remain (torn tail or damaged length)",
                    total - offset
                ),
            ));
        }
        buf.resize(len as usize, 0);
        reader.read_exact(&mut buf).map_err(|e| (offset, format!("cannot read frame: {e}")))?;
        let aad = format!("{}{pack}:{offset}", old::PACK_FRAME_AAD_PREFIX);
        match cipher.open(aad.as_bytes(), &buf) {
            Ok(plain) => {
                report.units_ok += 1;
                report.plain_len += plain.len() as u64;
            }
            Err(_) => report.errors.push((offset, "does not open".into())),
        }
        pos = offset + len;
    }
    Ok(())
}

/// Walk `store/extracts`: open every kept entry under format 1's AAD.
/// `visit` receives each entry's report and its plaintext (for the census's
/// search) when it opened.
///
/// Layout: `extracts/text/<entry>` (one sealed `DocText` JSON per file, named
/// by a keyed hash) and `extracts/index/` (a rebuildable search index, skipped
/// -- see [`extracts_index_dir`]). The key is the vault's
/// `jatayu.extract.kept.v1` subkey; the AAD carries the entry's own file name.
pub fn extracts(
    store: &Path,
    dek: &Option<SecretKey>,
    visit: &mut dyn FnMut(&FileReport, Option<&[u8]>),
) -> Result<()> {
    let root = store.join("extracts");
    if !root.is_dir() {
        return Ok(());
    }
    let cipher = AeadCipher::new(&key::subkey(dek, old::EXTRACTS_KEY_LABEL));
    for top in list(&root)? {
        let name = top.file_name().to_string_lossy().into_owned();
        match (name.as_str(), is_dir(&top)) {
            ("index", true) => continue,
            ("text", true) => {}
            _ => {
                visit(&unexpected(&top.path(), "entry in the extracts folder"), None);
                continue;
            }
        }
        for entry in list(&top.path())? {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if is_temp(&name) {
                continue; // reported by `leftover_temp_files`
            }
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                visit(&unexpected(&path, "folder among the kept texts"), None);
                continue;
            }
            let mut report = FileReport { path: path.clone(), ..Default::default() };
            let sealed = match std::fs::read(&path) {
                Ok(s) => s,
                Err(e) => {
                    report.errors.push((0, format!("cannot read: {e}")));
                    visit(&report, None);
                    continue;
                }
            };
            let aad = format!("{}{name}", old::EXTRACTS_AAD_PREFIX);
            match cipher.open(aad.as_bytes(), &sealed) {
                Ok(plain) => {
                    report.units_ok = 1;
                    report.plain_len = plain.len() as u64;
                    visit(&report, Some(&plain));
                }
                Err(_) => {
                    report.errors.push((0, "does not open".into()));
                    visit(&report, None);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "ab0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcd";

    fn dek() -> Option<SecretKey> {
        Some(SecretKey::from_bytes([7u8; 32]))
    }

    /// A blob container made by hand, the format-1 way, with 8-byte chunks.
    fn container(dek: &Option<SecretKey>, id: &str, plain: &[u8]) -> Vec<u8> {
        let cipher = AeadCipher::new(dek.as_ref().unwrap());
        let chunk = 8usize;
        let count = plain.len().div_ceil(chunk).max(1);
        let mut out = Vec::new();
        out.extend_from_slice(b"EVDB");
        out.extend_from_slice(&[1, 0]);
        out.extend_from_slice(&(chunk as u32).to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(plain.len() as u64).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        let mut parts: Vec<&[u8]> = plain.chunks(chunk).collect();
        if parts.is_empty() {
            parts.push(&[]);
        }
        for (i, part) in parts.into_iter().enumerate() {
            let aad = format!("everyday.blob.v1:{id}:{i}/{count}");
            out.extend_from_slice(&cipher.seal(aad.as_bytes(), part).unwrap());
        }
        out
    }

    fn put_blob(store: &Path, id: &str, bytes: &[u8]) -> PathBuf {
        let dir = store.join("media").join(&id[..2]);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{id}.blob"));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn collect(f: impl FnOnce(&mut dyn FnMut(&FileReport))) -> Vec<FileReport> {
        let mut out = Vec::new();
        f(&mut |r| out.push(r.clone()));
        out
    }

    #[test]
    fn blobs_open_and_a_tampered_chunk_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let key = dek();
        let plain: Vec<u8> = (0..20u8).collect(); // 3 chunks
        put_blob(store, ID, &container(&key, ID, &plain));
        let empty_id = format!("cd{}", &ID[2..]);
        put_blob(store, &empty_id, &container(&key, &empty_id, b""));
        let bad_id = format!("ef{}", &ID[2..]);
        let mut bytes = container(&key, &bad_id, &plain);
        let second = old::BLOB_HEADER_LEN + 48; // inside chunk 1 (8 + 40 bytes each)
        bytes[second + 3] ^= 1;
        let bad = put_blob(store, &bad_id, &bytes);
        std::fs::write(store.join("media/ab/ab01.123.tmp"), b"partial").unwrap();

        let reports = collect(|v| blobs(store, &key, v).unwrap());
        assert_eq!(reports.len(), 3, "the temp file is not a blob");
        let by = |p: &Path| reports.iter().find(|r| r.path == p).unwrap().clone();
        let good = by(&store.join("media/ab").join(format!("{ID}.blob")));
        assert_eq!((good.units_ok, good.plain_len, good.errors.len()), (3, 20, 0));
        let empty = by(&store.join("media/cd").join(format!("{empty_id}.blob")));
        assert_eq!((empty.units_ok, empty.plain_len, empty.errors.len()), (1, 0, 0));
        let tampered = by(&bad);
        assert_eq!((tampered.units_ok, tampered.plain_len), (2, 12));
        assert_eq!(tampered.errors.len(), 1);
        assert_eq!(tampered.errors[0].0, 1);
        assert_eq!(leftover_temp_files(store).unwrap().len(), 1);
    }

    #[test]
    fn a_blob_under_another_id_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let key = dek();
        let other = format!("ab{}", ID[2..].replace('0', "1"));
        put_blob(dir.path(), &other, &container(&key, ID, b"hello"));
        let reports = collect(|v| blobs(dir.path(), &key, v).unwrap());
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].errors.len(), 1);
    }

    #[test]
    fn packs_open_and_a_tampered_frame_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let key = dek();
        let cipher = AeadCipher::new(&key::subkey(&key, old::PACK_KEY_LABEL));
        let pack = "0190c0de-0000-7000-8000-000000000001";
        let account = store.join("mail-packs").join("aa");
        std::fs::create_dir_all(&account).unwrap();
        let mut bytes = Vec::new();
        let mut offsets = Vec::new();
        for body in [&b"first message"[..], b"second", b""] {
            let offset = bytes.len() as u64 + 4;
            let sealed = cipher
                .seal(format!("everyday.mailpack.v1:{pack}:{offset}").as_bytes(), body)
                .unwrap();
            bytes.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&sealed);
            offsets.push(offset);
        }
        let path = account.join(format!("{pack}.pack"));
        std::fs::write(&path, &bytes).unwrap();
        std::fs::write(account.join(format!("{pack}.dead")), b"").unwrap();

        let reports = collect(|v| packs(store, &key, v).unwrap());
        assert_eq!(reports.len(), 1);
        assert_eq!(
            (reports[0].units_ok, reports[0].plain_len, reports[0].errors.len()),
            (3, 19, 0)
        );

        bytes[offsets[1] as usize + 30] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        let reports = collect(|v| packs(store, &key, v).unwrap());
        assert_eq!(reports[0].units_ok, 2);
        assert_eq!(reports[0].errors.len(), 1);
        assert_eq!(reports[0].errors[0].0, offsets[1]);

        // A torn tail is reported, not skipped.
        bytes.truncate(bytes.len() - 3);
        std::fs::write(&path, &bytes).unwrap();
        let reports = collect(|v| packs(store, &key, v).unwrap());
        assert!(reports[0].errors.len() >= 2);
    }

    #[test]
    fn extracts_open_skip_the_index_and_report_what_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        let key = dek();
        let cipher = AeadCipher::new(&key::subkey(&key, old::EXTRACTS_KEY_LABEL));
        let text = store.join("extracts/text");
        std::fs::create_dir_all(&text).unwrap();
        std::fs::create_dir_all(store.join("extracts/index")).unwrap();
        std::fs::write(store.join("extracts/index/meta.json"), b"x").unwrap();
        let name = "f00d".repeat(16);
        let sealed = cipher
            .seal(format!("karmayoga.documents.text.v1:{name}").as_bytes(), b"{\"words\":1}")
            .unwrap();
        std::fs::write(text.join(&name), &sealed).unwrap();
        let wrong = "beef".repeat(16);
        std::fs::write(text.join(&wrong), &sealed).unwrap(); // sealed under another name
        std::fs::write(text.join(format!(".{name}.1-2.tmp")), b"half").unwrap();

        let mut seen = Vec::new();
        extracts(store, &key, &mut |r, plain| seen.push((r.clone(), plain.map(<[u8]>::to_vec))))
            .unwrap();
        assert_eq!(seen.len(), 2);
        let ok = seen.iter().find(|(r, _)| r.path.ends_with(&name)).unwrap();
        assert_eq!(ok.1.as_deref(), Some(&b"{\"words\":1}"[..]));
        let bad = seen.iter().find(|(r, _)| r.path.ends_with(&wrong)).unwrap();
        assert!(bad.1.is_none() && bad.0.errors.len() == 1);
        assert!(extracts_index_dir(store).is_some());
        assert_eq!(leftover_temp_files(store).unwrap().len(), 1);
    }

    #[test]
    fn the_store_is_classified() {
        let dir = tempfile::tempdir().unwrap();
        for d in ["media", "mail-packs", "extracts", "chat"] {
            std::fs::create_dir(dir.path().join(d)).unwrap();
        }
        for f in [
            "jatayu.db",
            "jatayu.db-wal",
            "jatayu.db-shm",
            "everyday.db",
            "karmayoga.db",
            "notes.txt",
        ] {
            std::fs::write(dir.path().join(f), b"").unwrap();
        }
        let kinds: std::collections::BTreeMap<_, _> =
            store_entries(dir.path()).unwrap().into_iter().collect();
        assert_eq!(kinds["media"], DirKind::Media);
        assert_eq!(kinds["mail-packs"], DirKind::MailPacks);
        assert_eq!(kinds["extracts"], DirKind::Extracts);
        assert_eq!(kinds["chat"], DirKind::Chat);
        assert_eq!(kinds["jatayu.db-wal"], DirKind::Database);
        assert_eq!(kinds["everyday.db"], DirKind::Database);
        assert_eq!(kinds["notes.txt"], DirKind::Unknown);
    }
}
