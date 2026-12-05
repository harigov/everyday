//! Re-seal the file stores into the new tree: every blob chunk and every mail
//! pack frame opened under its format-1 AAD and sealed under its 1.0 AAD,
//! same geometry, same file names and offsets.
//!
//! Nothing here reads more than one chunk or frame at a time, and every file
//! is written beside its final name and renamed into place, so a crash leaves
//! whole files and scratch files, never a half-written container.

use crate::progress::{Progress, Totals};
use crate::{Result, fail, key, old};
use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

/// The 1.0 blob container magic (`jatayu_core::blobstore`).
const NEW_BLOB_MAGIC: &[u8; 4] = b"JTYB";
/// A chunk's AAD in 1.0 is `{prefix}{blob id hex}:{index}/{count}`.
const NEW_BLOB_CHUNK_AAD_PREFIX: &str = "jatayu.blob.v1:";
/// A pack frame's AAD in 1.0 is `{prefix}{pack id}:{offset}`.
const NEW_PACK_FRAME_AAD_PREFIX: &str = "jatayu.mailpack.v1:";
/// Largest chunk this tool will allocate for (format 1 wrote 256 KiB).
const MAX_CHUNK: u64 = 64 * 1024 * 1024;

/// A directory's entries by name; a directory that cannot be read is an error.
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

fn is_file(entry: &std::fs::DirEntry) -> bool {
    entry.file_type().is_ok_and(|t| t.is_file())
}

fn is_blob_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn sync_dir(dir: &Path) {
    if let Ok(d) = File::open(dir) {
        let _ = d.sync_all();
    }
}

/// Write to `<path>.upgrade.tmp` with `write`, fsync, rename over `path`.
fn atomic(path: &Path, write: impl FnOnce(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
    let tmp = PathBuf::from(format!("{}.upgrade.tmp", path.display()));
    let result = (|| {
        let file = File::create(&tmp).map_err(|e| fail!("cannot create {}: {e}", tmp.display()))?;
        let mut out = BufWriter::new(file);
        write(&mut out)?;
        out.flush().map_err(|e| fail!("cannot write {}: {e}", tmp.display()))?;
        out.get_ref().sync_all().map_err(|e| fail!("cannot sync {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| fail!("cannot move {} into place: {e}", tmp.display()))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn blobs(old_store: &Path, new_store: &Path, dek: &Option<SecretKey>) -> Result<Totals> {
    let mut totals = Totals::default();
    let old_media = old_store.join("media");
    if !old_media.is_dir() {
        return Ok(totals);
    }
    let new_media = new_store.join("media");
    std::fs::create_dir_all(&new_media)
        .map_err(|e| fail!("cannot create {}: {e}", new_media.display()))?;
    let cipher = key::cipher(dek);
    let mut progress = Progress::new("blobs", 5000);
    let mut leftovers = 0u64;
    for fan in list(&old_media)? {
        let fan_name = fan.file_name().to_string_lossy().into_owned();
        if !is_dir(&fan) {
            return Err(fail!("{} is not a blob folder", fan.path().display()));
        }
        let new_fan = new_media.join(&fan_name);
        std::fs::create_dir_all(&new_fan)
            .map_err(|e| fail!("cannot create {}: {e}", new_fan.display()))?;
        for file in list(&fan.path())? {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.ends_with(".tmp") {
                leftovers += 1;
                continue;
            }
            let id = name
                .strip_suffix(".blob")
                .filter(|id| is_blob_id(id))
                .ok_or_else(|| fail!("{} is not a blob", file.path().display()))?;
            if !id.starts_with(&fan_name) {
                return Err(fail!("blob {id} is filed under {fan_name}/"));
            }
            let chunks = reseal_blob(&file.path(), &new_fan.join(&name), id, &cipher, &mut totals)
                .map_err(|e| fail!("{}: {e}", file.path().display()))?;
            totals.items += 1;
            totals.sealed += chunks;
            progress.tick(id);
        }
        sync_dir(&new_fan);
    }
    sync_dir(&new_media);
    if leftovers > 0 {
        eprintln!(
            "  {leftovers} leftover scratch file(s) in the blob folders were not carried over"
        );
    }
    Ok(totals)
}

/// Re-seal one container; returns its chunk count.
fn reseal_blob(
    from: &Path,
    to: &Path,
    id: &str,
    cipher: &Option<AeadCipher>,
    totals: &mut Totals,
) -> Result<u64> {
    let file = File::open(from).map_err(|e| fail!("cannot open: {e}"))?;
    let file_len = file.metadata().map_err(|e| fail!("cannot stat: {e}"))?.len();
    let mut reader = BufReader::new(file);
    let mut header = [0u8; old::BLOB_HEADER_LEN];
    reader.read_exact(&mut header).map_err(|_| fail!("truncated: shorter than a blob header"))?;
    if &header[..4] != old::BLOB_MAGIC {
        return Err(fail!("not a format-1 blob (bad magic)"));
    }
    if header[4] != old::BLOB_VERSION {
        return Err(fail!("blob container version {}", header[4]));
    }
    let chunk = u32::from_le_bytes(header[6..10].try_into().unwrap()) as u64;
    let overhead = u32::from_le_bytes(header[10..14].try_into().unwrap()) as u64;
    let plain_len = u64::from_le_bytes(header[14..22].try_into().unwrap());
    if chunk == 0 || chunk > MAX_CHUNK {
        return Err(fail!("implausible chunk size {chunk}"));
    }
    let count = plain_len.div_ceil(chunk).max(1);
    let expected =
        old::BLOB_HEADER_LEN as u128 + plain_len as u128 + count as u128 * overhead as u128;
    if expected != file_len as u128 {
        return Err(fail!(
            "header declares {plain_len} bytes in {count} chunks (a {expected}-byte file) but the file is {file_len} bytes"
        ));
    }
    let mut new_header = header;
    new_header[..4].copy_from_slice(NEW_BLOB_MAGIC);
    atomic(to, |out| {
        out.write_all(&new_header).map_err(|e| fail!("cannot write: {e}"))?;
        let mut buf = Vec::new();
        for i in 0..count {
            let plain_size = chunk.min(plain_len - i * chunk);
            buf.resize((plain_size + overhead) as usize, 0);
            reader.read_exact(&mut buf).map_err(|e| fail!("cannot read chunk {i}: {e}"))?;
            let plain = key::open(
                cipher,
                format!("{}{id}:{i}/{count}", old::BLOB_CHUNK_AAD_PREFIX).as_bytes(),
                &buf,
            )
            .map_err(|_| fail!("chunk {i} does not open"))?;
            if plain.len() as u64 != plain_size {
                return Err(fail!(
                    "chunk {i} opened to {} bytes, expected {plain_size}",
                    plain.len()
                ));
            }
            let sealed = key::seal(
                cipher,
                format!("{NEW_BLOB_CHUNK_AAD_PREFIX}{id}:{i}/{count}").as_bytes(),
                &plain,
            )?;
            if sealed.len() != buf.len() {
                return Err(fail!(
                    "chunk {i} resealed to {} bytes, was {}",
                    sealed.len(),
                    buf.len()
                ));
            }
            out.write_all(&sealed).map_err(|e| fail!("cannot write: {e}"))?;
            totals.bytes += plain_size;
        }
        Ok(())
    })?;
    Ok(count)
}

pub fn packs(old_store: &Path, new_store: &Path, dek: &Option<SecretKey>) -> Result<Totals> {
    let mut totals = Totals::default();
    let old_root = old_store.join("mail-packs");
    if !old_root.is_dir() {
        return Ok(totals);
    }
    let new_root = new_store.join("mail-packs");
    std::fs::create_dir_all(&new_root)
        .map_err(|e| fail!("cannot create {}: {e}", new_root.display()))?;
    // Always sealed, even in an unencrypted vault; the key is the pinned one,
    // so the same bytes on both sides.
    let cipher = AeadCipher::new(&key::subkey(dek, old::PACK_KEY_LABEL));
    let mut progress = Progress::new("packs", 50);
    for account in list(&old_root)? {
        let account_name = account.file_name();
        if !is_dir(&account) {
            return Err(fail!("{} is not an account's pack folder", account.path().display()));
        }
        let new_account = new_root.join(&account_name);
        std::fs::create_dir_all(&new_account)
            .map_err(|e| fail!("cannot create {}: {e}", new_account.display()))?;
        for file in list(&account.path())? {
            let name = file.file_name().to_string_lossy().into_owned();
            let from = file.path();
            let to = new_account.join(&name);
            if !is_file(&file) {
                return Err(fail!("{} is not a pack file", from.display()));
            }
            match name.strip_suffix(".pack") {
                Some(pack) => {
                    let frames = reseal_pack(&from, &to, pack, &cipher, &mut totals)
                        .map_err(|e| fail!("{}: {e}", from.display()))?;
                    totals.items += 1;
                    totals.sealed += frames;
                    progress.tick(pack);
                }
                // `.dead` lists offsets, which do not move; anything else
                // here is bookkeeping this tool has no reason to touch.
                None => {
                    std::fs::copy(&from, &to)
                        .map_err(|e| fail!("cannot copy {}: {e}", from.display()))?;
                }
            }
        }
        sync_dir(&new_account);
    }
    sync_dir(&new_root);
    Ok(totals)
}

/// Re-seal one pack; returns its frame count.
fn reseal_pack(
    from: &Path,
    to: &Path,
    pack: &str,
    cipher: &AeadCipher,
    totals: &mut Totals,
) -> Result<u64> {
    let file = File::open(from).map_err(|e| fail!("cannot open: {e}"))?;
    let total = file.metadata().map_err(|e| fail!("cannot stat: {e}"))?.len();
    let mut reader = BufReader::new(file);
    let mut frames = 0u64;
    atomic(to, |out| {
        let mut pos = 0u64;
        let mut buf = Vec::new();
        while pos < total {
            if pos + 4 > total {
                return Err(fail!("{} stray bytes after the last frame", total - pos));
            }
            let mut prefix = [0u8; 4];
            reader.read_exact(&mut prefix).map_err(|e| fail!("cannot read at {pos}: {e}"))?;
            let len = u32::from_le_bytes(prefix) as u64;
            let offset = pos + 4;
            if offset + len > total {
                return Err(fail!(
                    "frame at {offset} declares {len} bytes but {} remain (torn tail or damaged length)",
                    total - offset
                ));
            }
            buf.resize(len as usize, 0);
            reader
                .read_exact(&mut buf)
                .map_err(|e| fail!("cannot read the frame at {offset}: {e}"))?;
            let plain = cipher
                .open(format!("{}{pack}:{offset}", old::PACK_FRAME_AAD_PREFIX).as_bytes(), &buf)
                .map_err(|_| fail!("the frame at {offset} does not open"))?;
            let sealed = cipher
                .seal(format!("{NEW_PACK_FRAME_AAD_PREFIX}{pack}:{offset}").as_bytes(), &plain)
                .map_err(|e| fail!("cannot seal the frame at {offset}: {e}"))?;
            if sealed.len() as u64 != len {
                return Err(fail!(
                    "the frame at {offset} resealed to {} bytes, was {len}",
                    sealed.len()
                ));
            }
            out.write_all(&prefix)
                .and_then(|()| out.write_all(&sealed))
                .map_err(|e| fail!("cannot write: {e}"))?;
            totals.bytes += plain.len() as u64;
            frames += 1;
            pos = offset + len;
        }
        Ok(())
    })?;
    Ok(frames)
}

/// Kept extracts: refused unless `drop` (they are remade from the files);
/// an empty store is nothing to do. `extracts/index` is never carried.
pub fn extracts(
    old_store: &Path,
    new_store: &Path,
    dek: &Option<SecretKey>,
    drop: bool,
) -> Result<Totals> {
    let _ = (new_store, dek);
    let mut totals = Totals::default();
    let root = old_store.join("extracts");
    if !root.is_dir() {
        return Ok(totals);
    }
    let text = root.join("text");
    if text.is_dir() {
        for entry in list(&text)? {
            if entry.file_name().to_string_lossy().ends_with(".tmp") {
                continue;
            }
            totals.items += 1;
            totals.bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    for entry in list(&root)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !matches!(name.as_str(), "text" | "index") {
            return Err(fail!("{} is not part of the extracts store", entry.path().display()));
        }
    }
    if totals.items == 0 {
        return Ok(totals);
    }
    if !drop {
        return Err(fail!(
            "{} kept extract(s) (transcripts and picture descriptions) are not carried over -- they are remade from the \
             files; run again with --drop-extracts to leave them behind",
            totals.items
        ));
    }
    eprintln!("  dropping {} kept extract(s); they are remade from the files", totals.items);
    Ok(totals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::blobstore::FileBlobStore;
    use jatayu_core::id::{BlobId, PackId};
    use jatayu_core::packstore::{FilePackStore, PackRef, PackStore};
    use std::sync::Arc;

    const ID: &str = "ab0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcd";

    fn dek() -> Option<SecretKey> {
        Some(SecretKey::from_bytes([7u8; 32]))
    }

    /// A format-1 container made by hand, with 8-byte chunks.
    fn container(cipher: &Option<AeadCipher>, id: &str, plain: &[u8]) -> Vec<u8> {
        let chunk = 8usize;
        let count = plain.len().div_ceil(chunk).max(1);
        let overhead = if cipher.is_some() { 40u32 } else { 0 };
        let mut out = Vec::new();
        out.extend_from_slice(b"EVDB");
        out.extend_from_slice(&[1, 0]);
        out.extend_from_slice(&(chunk as u32).to_le_bytes());
        out.extend_from_slice(&overhead.to_le_bytes());
        out.extend_from_slice(&(plain.len() as u64).to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        let mut parts: Vec<&[u8]> = plain.chunks(chunk).collect();
        if parts.is_empty() {
            parts.push(&[]);
        }
        for (i, part) in parts.into_iter().enumerate() {
            let aad = format!("everyday.blob.v1:{id}:{i}/{count}");
            out.extend_from_slice(&key::seal(cipher, aad.as_bytes(), part).unwrap());
        }
        out
    }

    fn put(store: &Path, id: &str, bytes: &[u8]) {
        let dir = store.join("media").join(&id[..2]);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{id}.blob")), bytes).unwrap();
    }

    fn blobs_round_trip(dek: Option<SecretKey>) {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let cipher = key::cipher(&dek);
        let payloads: Vec<(String, Vec<u8>)> = vec![
            (ID.into(), (0..20u8).collect()),
            (format!("cd{}", &ID[2..]), vec![]),
            (format!("ef{}", &ID[2..]), b"exactly 16 bytes".to_vec()),
        ];
        for (id, plain) in &payloads {
            put(old.path(), id, &container(&cipher, id, plain));
        }
        std::fs::write(old.path().join("media/ab/ab01.123.tmp"), b"partial").unwrap();

        let totals = blobs(old.path(), new.path(), &dek).unwrap();
        assert_eq!((totals.items, totals.sealed, totals.bytes), (3, 3 + 1 + 2, 36));
        assert!(!new.path().join("media/ab/ab01.123.tmp").exists());

        // The shipped reader opens each one.
        let shipped: Arc<dyn jatayu_core::crypto::Cipher> = match &dek {
            Some(k) => Arc::new(AeadCipher::new(k)),
            None => Arc::new(jatayu_core::crypto::NullCipher),
        };
        let store = FileBlobStore::open(new.path().join("media"), shipped).unwrap();
        for (id, plain) in &payloads {
            assert_eq!(&store.get(BlobId::parse(id).unwrap()).unwrap(), plain);
        }
    }

    #[test]
    fn blobs_are_resealed_and_open_with_the_shipped_reader() {
        blobs_round_trip(dek());
    }

    #[test]
    fn unencrypted_blobs_change_only_their_magic() {
        blobs_round_trip(None);
    }

    #[test]
    fn a_tampered_blob_stops_the_run() {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let cipher = key::cipher(&dek());
        let mut bytes = container(&cipher, ID, &(0..20u8).collect::<Vec<_>>());
        bytes[old::BLOB_HEADER_LEN + 50] ^= 1;
        put(old.path(), ID, &bytes);
        let err = blobs(old.path(), new.path(), &dek()).unwrap_err().to_string();
        assert!(err.contains("does not open"), "{err}");
        assert!(!new.path().join("media/ab").join(format!("{ID}.blob")).exists());
    }

    fn make_pack(
        dek: &Option<SecretKey>,
        pack: &str,
        bodies: &[&[u8]],
    ) -> (Vec<u8>, Vec<(u64, u32)>) {
        let cipher = AeadCipher::new(&key::subkey(dek, old::PACK_KEY_LABEL));
        let mut bytes = Vec::new();
        let mut refs = Vec::new();
        for body in bodies {
            let offset = bytes.len() as u64 + 4;
            let sealed = cipher
                .seal(format!("everyday.mailpack.v1:{pack}:{offset}").as_bytes(), body)
                .unwrap();
            bytes.extend_from_slice(&(sealed.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&sealed);
            refs.push((offset, sealed.len() as u32));
        }
        (bytes, refs)
    }

    #[test]
    fn packs_are_resealed_and_open_with_the_shipped_reader() {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let key = dek();
        let pack = "0190c0de-0000-7000-8000-000000000001";
        let account = "me@example.com";
        let dir_name = blake3::hash(account.as_bytes()).to_hex().to_string();
        let bodies: [&[u8]; 3] = [b"first message", b"second", b""];
        let (bytes, refs) = make_pack(&key, pack, &bodies);
        let dir = old.path().join("mail-packs").join(&dir_name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{pack}.pack")), &bytes).unwrap();
        std::fs::write(dir.join(format!("{pack}.dead")), b"\x01\x02").unwrap();

        let totals = packs(old.path(), new.path(), &key).unwrap();
        assert_eq!((totals.items, totals.sealed), (1, 3));
        let out = new.path().join("mail-packs").join(&dir_name);
        assert_eq!(std::fs::read(out.join(format!("{pack}.dead"))).unwrap(), b"\x01\x02");
        assert_eq!(
            std::fs::metadata(out.join(format!("{pack}.pack"))).unwrap().len(),
            bytes.len() as u64
        );

        let cipher: Arc<dyn jatayu_core::crypto::Cipher> =
            Arc::new(AeadCipher::new(&key::subkey(&key, old::PACK_KEY_LABEL)));
        let store = FilePackStore::open(new.path().join("mail-packs"), cipher).unwrap();
        for ((offset, len), body) in refs.iter().zip(bodies) {
            let r = PackRef {
                account: account.into(),
                pack: PackId::parse(pack).unwrap(),
                offset: *offset,
                len: *len,
            };
            assert_eq!(store.read(&r).unwrap(), body);
        }
    }

    #[test]
    fn a_torn_pack_stops_the_run() {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let pack = "0190c0de-0000-7000-8000-000000000001";
        let (mut bytes, _) = make_pack(&dek(), pack, &[b"one", b"two"]);
        bytes.truncate(bytes.len() - 3);
        let dir = old.path().join("mail-packs/aa");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{pack}.pack")), &bytes).unwrap();
        let err = packs(old.path(), new.path(), &dek()).unwrap_err().to_string();
        assert!(err.contains("torn tail"), "{err}");
        assert!(!new.path().join("mail-packs/aa").join(format!("{pack}.pack")).exists());
    }

    #[test]
    fn extracts_are_refused_unless_dropped() {
        let (old, new) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert_eq!(extracts(old.path(), new.path(), &dek(), false).unwrap().items, 0);
        std::fs::create_dir_all(old.path().join("extracts/text")).unwrap();
        std::fs::create_dir_all(old.path().join("extracts/index")).unwrap();
        assert_eq!(extracts(old.path(), new.path(), &dek(), false).unwrap().items, 0);
        std::fs::write(old.path().join("extracts/text/abcd"), b"sealed").unwrap();
        assert!(extracts(old.path(), new.path(), &dek(), false).is_err());
        assert_eq!(extracts(old.path(), new.path(), &dek(), true).unwrap().items, 1);
        assert!(!new.path().join("extracts").exists());
    }
}
