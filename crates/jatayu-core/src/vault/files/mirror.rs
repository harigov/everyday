//! What a desktop's mirror folder needs of the vault: the index of every file
//! it should hold, and a way to replace one file's contents without losing
//! somebody else's edit.
//!
//! The mirror keeps a plain copy of the person's files on their own computer
//! and syncs it both ways. Two things make that possible here. The index
//! ([`Vault::mirror_index`]) names every file by a path it can lay out as a
//! tree -- a plain file's real path, or a sealed file's `folder/name` (see
//! [`FileEntry::mirror_path`]). And [`Vault::replace_file`] puts new bytes
//! under an existing file only if it still has the contents the mirror last
//! saw, so two devices editing at once cannot silently overwrite each other.

use super::Vault;
use super::helpers::{from_micros, hash_file};
use super::{CHUNK, placing};
use crate::error::{Error, Result};
use crate::files::disk;
use crate::files::{
    FileEntry, FileOrigin, FileStatus, FileStorage, MediaInfo, MirrorPage, MirrorRow,
};
use crate::id::{BlobId, FileId};
use crate::record::RecordKind;
use jiff::Timestamp;
use std::io::Read;

/// The most rows one page of the index holds.
const MAX_PAGE: u32 = 5000;

/// Origins the mirror never sees, whoever asks: what Health keeps is sealed
/// on purpose and has gates of its own.
const NEVER_MIRRORED: [FileOrigin; 1] = [FileOrigin::Health];

/// A page size the index will serve: at least one row, at most [`MAX_PAGE`].
fn clamp_limit(limit: u32) -> u32 {
    limit.clamp(1, MAX_PAGE)
}

/// Cut `rows` (read with one more than `limit` asked for) down to a page,
/// and say where the next one starts when there was more.
fn page_of(mut rows: Vec<MirrorRow>, limit: u32, include_sealed: bool) -> MirrorPage {
    let next = if rows.len() > limit as usize {
        rows.truncate(limit as usize);
        rows.last().map(|r| r.id)
    } else {
        None
    };
    MirrorPage { rows, next, include_sealed }
}

/// A sealed file's contents as a reader, a chunk at a time, so that hashing a
/// film never holds it in memory.
struct BlobReader<'a> {
    vault: &'a Vault,
    blob: BlobId,
    len: u64,
    offset: u64,
}

impl Read for BlobReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let want = CHUNK.min(self.len - self.offset).min(buf.len() as u64);
        let chunk = self
            .vault
            .read(|u| u.store.get_blob_range(self.blob, self.offset, want))
            .map_err(std::io::Error::other)?;
        if chunk.is_empty() {
            return Err(std::io::Error::other("a stored file is shorter than it says"));
        }
        let n = chunk.len().min(buf.len());
        buf[..n].copy_from_slice(&chunk[..n]);
        self.offset += n as u64;
        Ok(n)
    }
}

impl Vault {
    /// One page of the files a mirror syncs, in id order, after `after`.
    ///
    /// `include_sealed` says whether sealed files are in it: only on a server
    /// holding several people's vaults, where every file is sealed. A
    /// personal installation's sealed files are a deliberate choice and stay
    /// out of a mirror. Health's files are never in it, even for a caller
    /// that may otherwise see them; the exclusion is made here, not left to
    /// the client.
    pub fn mirror_index(&self, after: Option<FileId>, limit: u32) -> Result<MirrorPage> {
        let limit = clamp_limit(limit);
        let include_sealed = crate::host::is_multi_user();
        let rows =
            self.with_files(|s| s.mirror_index(&NEVER_MIRRORED, after, limit.saturating_add(1)))?;
        let mut page = page_of(rows, limit, include_sealed);
        // After the page is cut, so that `next` still follows the last row
        // the store gave. A personal installation's sealed files have no
        // index to be listed from, so this takes nothing out in practice.
        if !include_sealed {
            page.rows.retain(|r| !r.sealed);
        }
        Ok(page)
    }

    /// Replace the contents of file `id` with the finished upload `upload`,
    /// if the file still has the contents `base_hash` names: a compare and
    /// swap. Answers the file as it now is.
    ///
    /// A different hash is [`Error::Conflict`], and the upload stays staged
    /// so the caller can cancel it or send it somewhere else. The record
    /// keeps its id, caption, tags, albums, folder and origin; its size, hash
    /// and times follow the new contents, and its thumbnail and what was read
    /// out of it are dropped for the service to read again. A trashed or
    /// missing file cannot be replaced, and neither can one whose kind of
    /// storage differs from the upload's (a plain upload is staged in the
    /// folder, a sealed one outside it, and one cannot stand in for the
    /// other).
    ///
    /// The whole swap runs under the same lock that placing a file takes, so
    /// two replaces, or a replace and an add, cannot interleave. A plain file
    /// another program edits in the folder at that moment can still slip in
    /// between; the reconciler records that on its next pass, and the mirror
    /// then sees both sides changed and keeps both.
    pub fn replace_file(&self, id: FileId, upload: &str, base_hash: &str) -> Result<FileEntry> {
        self.writable()?;
        let mut entry = self.file(id)?;
        match entry.status {
            FileStatus::Present => {}
            FileStatus::Missing { .. } => {
                return Err(Error::Invalid(format!("{} is not in the folder", entry.name)));
            }
            FileStatus::Trashed { .. } => {
                return Err(Error::Invalid(format!("{} is in the trash", entry.name)));
            }
        }
        let pending = self.uploads.get(upload).ok_or_else(|| Error::not_found("upload", upload))?;
        if pending.sealed() != entry.is_sealed() {
            return Err(Error::Invalid(
                "that upload is staged for a different kind of file than this one".into(),
            ));
        }
        let area = self.upload_area(pending.sealed())?;
        let received = area.begin(upload)?;
        if received != pending.size {
            return Err(Error::Invalid(format!(
                "received {received} of the {} bytes this upload was begun with",
                pending.size
            )));
        }

        let _place = placing();
        let current = if entry.hash.is_empty() {
            // Written before hashes were kept, or never read: read it now,
            // so the comparison is against what is really there.
            match &entry.storage {
                FileStorage::Plain { path } => self.usable_folder()?.hash(path)?,
                FileStorage::Sealed { blob } => {
                    let len = self.read(|u| u.store.blob_len(*blob))?;
                    disk::hash_reader(BlobReader { vault: self, blob: *blob, len, offset: 0 })?.1
                }
            }
        } else {
            entry.hash.clone()
        };
        if !current.eq_ignore_ascii_case(base_hash.trim()) {
            return Err(Error::Conflict { kind: "file" });
        }

        let now = Timestamp::now();
        match entry.storage.clone() {
            FileStorage::Plain { path } => {
                let folder = self.usable_folder()?;
                let written = folder.replace_upload(upload, &path)?;
                entry.size = written.size;
                entry.hash = written.hash;
                entry.modified_at = from_micros(written.modified_us);
            }
            FileStorage::Sealed { .. } => {
                let staging = self.upload_staging();
                let staged = staging.upload_path(upload)?;
                let blob = self.read(|u| u.store.put_blob_file(&staged))?;
                let (size, hash) = hash_file(&staged)?;
                // The old blob is let go of here and swept with the other
                // blobs nothing refers to.
                entry.storage = FileStorage::Sealed { blob };
                entry.size = size;
                entry.hash = hash;
                entry.modified_at = now;
                let _ = staging.cancel_upload(upload);
            }
        }
        entry.updated_at = now;
        entry.thumbnail = None;
        entry.media = MediaInfo::default();
        self.with_files(|s| s.put_file(&entry))?;
        self.wrote(RecordKind::File, entry.id);
        self.uploads.remove(upload);
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: FileId) -> MirrorRow {
        MirrorRow {
            id,
            path: "a.txt".into(),
            size: 1,
            hash: String::new(),
            sealed: true,
            missing: false,
        }
    }

    #[test]
    fn a_page_size_is_kept_between_one_and_the_most() {
        assert_eq!(clamp_limit(0), 1);
        assert_eq!(clamp_limit(1), 1);
        assert_eq!(clamp_limit(300), 300);
        assert_eq!(clamp_limit(u32::MAX), MAX_PAGE);
    }

    #[test]
    fn a_full_page_names_where_the_next_one_starts_and_a_short_one_does_not() {
        let ids: Vec<FileId> = (0..3).map(|_| FileId::new()).collect();
        let rows: Vec<MirrorRow> = ids.iter().map(|id| row(*id)).collect();

        // Read with one more than the page: there is more.
        let page = page_of(rows.clone(), 2, true);
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.next, Some(ids[1]));
        assert!(page.include_sealed);

        // Exactly a page and nothing after it: the last.
        let page = page_of(rows[..2].to_vec(), 2, false);
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.next, None);
        assert!(!page.include_sealed);

        assert_eq!(page_of(Vec::new(), 5, false).next, None);
    }

    #[test]
    fn health_is_never_among_what_a_mirror_reads() {
        assert!(NEVER_MIRRORED.contains(&FileOrigin::Health));
    }
}
