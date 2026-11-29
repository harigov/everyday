//! The steps the other parts share: cataloguing a new file and the disk work under it.

use super::Vault;
use super::helpers::{
    from_micros, hash_file, is_in_folder, new_entry, read_head, recorded_after_move, reprefix,
    set_plain_path, unique, validate_file_name,
};
use super::{CHUNK, HEAD_LEN, Source, new_token, placing};
use crate::error::{Error, Result};
use crate::files::disk::{self, Folder, Written};
use crate::files::{FileEntry, FileFilter, FileStatus, FileStorage, ImportOptions, StatusFilter};
use crate::id::{BlobId, FileId};
use crate::record::RecordKind;
use jiff::Timestamp;
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

impl Vault {
    /// Catalog a new file: sealed into the blob store or placed in the
    /// folder, whichever the options and the settings say. The one path
    /// every way of adding a file shares.
    pub(super) fn add(
        &self,
        source: Source<'_>,
        name: &str,
        opts: &ImportOptions,
    ) -> Result<FileEntry> {
        self.writable()?;
        let name = validate_file_name(opts.name.as_deref().unwrap_or(name))?;
        let sealed = self.is_sealed(opts)?;
        let now = Timestamp::now();
        let today = now.to_zoned(self.zone()).date();
        // A sealed file never touches the folder, not even as an upload: that
        // was staged in a private place of its own (see `UploadArea`).
        let folder = if sealed { None } else { Some(self.usable_folder()?) };
        let staging = self.upload_staging();
        let staged = |token: &str| match &folder {
            Some(folder) => folder.upload_path(token),
            None => staging.upload_path(token),
        };
        let head = match &source {
            Source::Path(path) => read_head(path)?,
            Source::Bytes(bytes) => bytes[..bytes.len().min(HEAD_LEN as usize)].to_vec(),
            Source::Upload(token) => read_head(&staged(token)?)?,
        };
        let mime = disk::guess_mime(&name, &head);
        let mut entry = new_entry(FileId::new(), opts.origin, &name, mime, now);

        // On a server holding several people's vaults a sealed file keeps the
        // place it would have had in a folder, inside its sealed record, so
        // the person's mirror can show it as a tree. A personal
        // installation's sealed files have none, as before. Settled before
        // any bytes are sealed, so a bad folder leaves no blob behind.
        if sealed && crate::host::is_multi_user() {
            entry.folder = Some(match &opts.dir {
                Some(dir) => disk::validate_rel(dir)?,
                None => opts.origin.default_dir(today),
            });
        }

        if sealed {
            let (blob, size, hash) = match &source {
                Source::Path(path) => {
                    let blob = self.read(|u| u.store.put_blob_file(path))?;
                    let (size, hash) = hash_file(path)?;
                    (blob, size, hash)
                }
                Source::Bytes(bytes) => {
                    let blob = self.read(|u| u.store.put_blob(bytes))?;
                    let (size, hash) = disk::hash_reader(*bytes)?;
                    (blob, size, hash)
                }
                Source::Upload(token) => {
                    let path = staged(token)?;
                    let blob = self.read(|u| u.store.put_blob_file(&path))?;
                    let (size, hash) = hash_file(&path)?;
                    (blob, size, hash)
                }
            };
            entry.storage = FileStorage::Sealed { blob };
            entry.size = size;
            entry.hash = hash;
            self.with_files(|s| s.put_file(&entry))?;
            if let Source::Upload(token) = &source {
                let _ = staging.cancel_upload(token);
            }
        } else {
            let folder = folder.ok_or_else(|| Error::Invalid("no files folder".into()))?;
            let dir = match &opts.dir {
                Some(dir) => disk::validate_rel(dir)?,
                None => opts.origin.default_dir(today),
            };
            folder.ensure_dir(&dir)?;
            let _place = placing();
            let path = self.free_path(&folder, &dir, &name)?;
            let written = match &source {
                Source::Path(src) => folder.copy_in(src, &path)?,
                Source::Bytes(bytes) => folder.write_bytes(&path, bytes)?,
                Source::Upload(token) => folder.finish_upload(token, &path)?,
            };
            set_plain_path(&mut entry, written.path.clone());
            entry.size = written.size;
            entry.hash = written.hash;
            entry.modified_at = from_micros(written.modified_us);
            if let Err(e) = self.with_files(|s| s.put_file(&entry)) {
                let _ = folder.remove(&written.path);
                return Err(e);
            }
        }
        self.wrote(RecordKind::File, entry.id);
        Ok(entry)
    }

    /// A path in `dir` for a file called `name` that nothing occupies: free
    /// on the disk ([`Folder::unique_path`]) *and* in the catalog. A file
    /// the catalog holds as missing is not on the disk, but its path is
    /// taken: a second record there would be refused.
    pub(super) fn free_path(&self, folder: &Folder, dir: &str, name: &str) -> Result<String> {
        let (stem, ext) = match name.rfind('.') {
            Some(i) if i > 0 => name.split_at(i),
            _ => (name, ""),
        };
        let mut candidate = name.to_string();
        for n in 2..=1000u32 {
            let path = folder.unique_path(dir, &candidate)?;
            if self.with_files(|s| s.file_by_path(&path))?.is_none() {
                return Ok(path);
            }
            candidate = format!("{stem} ({n}){ext}");
        }
        Err(Error::Invalid(format!("could not find a free name for {name:?}")))
    }

    /// The records for `ids`, in that order, each once. An id the catalog
    /// does not hold is [`Error::NotFound`].
    pub(super) fn entries_of(&self, ids: &[FileId]) -> Result<Vec<FileEntry>> {
        let ids = unique(ids);
        let found = self.with_files(|s| s.get_files(&ids))?;
        let mut by_id: HashMap<FileId, FileEntry> = found.into_iter().map(|f| (f.id, f)).collect();
        ids.iter().map(|id| by_id.remove(id).ok_or_else(|| Error::not_found("file", id))).collect()
    }

    /// Every file that is under one of `tops` in a stack.
    ///
    /// The store cannot filter on the stack, so this opens every record. It
    /// is for the deliberate acts -- stacking, unstacking, deleting for
    /// good -- and never for the timeline.
    pub(super) fn stack_members(&self, tops: &[FileId]) -> Result<Vec<FileEntry>> {
        let filter =
            FileFilter { status: StatusFilter::All, include_hidden: true, ..Default::default() };
        let all = self.with_files(|s| s.query_files(&filter))?;
        Ok(all.into_iter().filter(|f| f.stack.is_some_and(|t| tops.contains(&t))).collect())
    }

    /// Move present files into the trash, the disk first and the catalog
    /// after, undoing the disk if the catalog refuses: either every file is
    /// in the trash or none is.
    pub(super) fn trash_entries(&self, mut entries: Vec<FileEntry>) -> Result<Vec<FileEntry>> {
        if entries.is_empty() {
            return Ok(entries);
        }
        let folder =
            if entries.iter().any(|e| !e.is_sealed()) { Some(self.usable_folder()?) } else { None };
        let now = Timestamp::now();
        // (where it was, where it is now), for putting back.
        let mut moved: Vec<(String, String)> = Vec::new();
        let undo = |folder: Option<&Folder>, moved: &[(String, String)]| {
            if let Some(folder) = folder {
                for (from, trashed) in moved.iter().rev() {
                    let _ = folder.restore(trashed, from);
                }
            }
        };
        for entry in &mut entries {
            if let (FileStorage::Plain { path }, Some(folder)) = (&entry.storage, &folder) {
                let from = path.clone();
                match folder.trash(&from, entry.id) {
                    Ok(trashed) => {
                        moved.push((from.clone(), trashed.clone()));
                        entry.storage = FileStorage::Plain { path: trashed };
                        entry.status = FileStatus::Trashed { at: now, from };
                    }
                    Err(e) => {
                        undo(Some(folder), &moved);
                        return Err(e);
                    }
                }
            } else {
                entry.status = FileStatus::Trashed { at: now, from: String::new() };
            }
            entry.updated_at = now;
        }
        if let Err(e) = self.with_files(|s| s.put_files(&entries)) {
            undo(folder.as_ref(), &moved);
            return Err(e);
        }
        for entry in &entries {
            self.wrote(RecordKind::File, entry.id);
        }
        Ok(entries)
    }

    /// Rename or move a folder, and every catalogued path under it in one
    /// transaction; the disk goes back if the catalog refuses.
    ///
    /// A plain file's folder is a directory, renamed on the disk. A sealed
    /// file's is a field of its record, rewritten here, and it has no
    /// directory: on a server, where every file is sealed, the disk is not
    /// touched at all unless a plain file or a real directory is there, and a
    /// missing directory is no error. The folders recorded as empty
    /// ([`crate::files::FilesSettings::empty_folders`]) follow their folder.
    pub(super) fn relocate_folder(&self, from: &str, to: &str) -> Result<()> {
        let served = crate::host::is_multi_user();
        let under = |dir: &str| FileFilter {
            under: Some(dir.to_string()),
            status: StatusFilter::Live,
            include_hidden: true,
            ..Default::default()
        };
        let rows = self.with_files(|s| s.query_files(&under(from)))?;
        let prefix = format!("{from}/");
        let has_plain = rows.iter().any(|f| f.path().is_some_and(|p| p.starts_with(&prefix)));
        let recorded = self.empty_folders()?;
        if served {
            // Folders that are only records do not clash on a disk, so the
            // clash is looked for among the records.
            let taken = !self.with_files(|s| s.query_files(&under(to)))?.is_empty()
                || recorded.iter().any(|r| is_in_folder(r, to));
            if taken {
                return Err(Error::Invalid(format!("{to:?} is already there")));
            }
        }
        let _place = placing();
        let folder = if !served || has_plain {
            Some(self.usable_folder()?)
        } else {
            self.files_folder()?.filter(|f| f.resolve(from).is_ok_and(|p| p.exists()))
        };
        if let Some(folder) = &folder {
            folder.rename(from, to)?;
        }
        let back = |folder: &Option<Folder>| {
            if let Some(folder) = folder {
                let _ = folder.rename(to, from);
            }
        };
        let now = Timestamp::now();
        let mut moved = Vec::with_capacity(rows.len());
        for mut f in rows {
            if f.is_sealed() {
                let Some(dir) = f.folder.as_deref().and_then(|d| reprefix(d, from, to)) else {
                    continue;
                };
                f.folder = Some(dir);
            } else {
                let Some(rest) = f.path().and_then(|p| p.strip_prefix(&prefix)).map(str::to_string)
                else {
                    continue;
                };
                set_plain_path(&mut f, format!("{to}/{rest}"));
            }
            f.updated_at = now;
            moved.push(f);
        }
        let after = recorded_after_move(&recorded, from, to);
        let recorded_moved = after != recorded;
        if served && folder.is_none() && moved.is_empty() && !recorded_moved {
            return Err(Error::not_found("folder", from));
        }
        if recorded_moved && let Err(e) = self.set_empty_folders(after) {
            back(&folder);
            return Err(e);
        }
        if !moved.is_empty()
            && let Err(e) = self.with_files(|s| s.put_files(&moved))
        {
            if recorded_moved {
                let _ = self.set_empty_folders(recorded);
            }
            back(&folder);
            return Err(e);
        }
        for f in &moved {
            self.wrote(RecordKind::File, f.id);
        }
        Ok(())
    }

    /// The folders recorded as empty: those a server's person made that hold
    /// nothing yet, kept in their sealed settings because a folder name may
    /// not become a directory on the server's disk. Empty on a personal
    /// installation.
    pub(super) fn empty_folders(&self) -> Result<Vec<String>> {
        Ok(self.with_files(|s| s.files_settings())?.empty_folders)
    }

    /// Replace the recorded empty folders. Nothing is written when they are
    /// as they were.
    pub(super) fn set_empty_folders(&self, folders: Vec<String>) -> Result<()> {
        self.with_files(|s| {
            let mut settings = s.files_settings()?;
            if settings.empty_folders == folders {
                return Ok(());
            }
            settings.empty_folders = folders;
            s.put_files_settings(&settings)
        })
    }

    /// Make a folder on a server: nothing is made on the disk, the folder is
    /// recorded in the person's sealed settings until files give it a place
    /// of its own. Answers its path.
    pub(super) fn record_empty_folder(&self, path: String) -> Result<String> {
        /// More than a person would ever make by hand; the list is read on
        /// every listing.
        const MAX_EMPTY_FOLDERS: usize = 5000;
        let mut recorded = self.empty_folders()?;
        let filter = FileFilter {
            under: Some(path.clone()),
            status: StatusFilter::Live,
            include_hidden: true,
            ..Default::default()
        };
        if recorded.iter().any(|r| is_in_folder(r, &path))
            || !self.with_files(|s| s.query_files(&filter))?.is_empty()
        {
            let name = disk::split(&path).1;
            return Err(Error::Invalid(format!("{name:?} is already there")));
        }
        if recorded.len() >= MAX_EMPTY_FOLDERS {
            return Err(Error::Invalid("there are too many empty folders; use some first".into()));
        }
        recorded.push(path.clone());
        self.set_empty_folders(recorded)?;
        Ok(path)
    }

    /// A sealed file's contents into the folder at a free name in `dir`,
    /// through the same staging an upload uses, so a film is never held in
    /// memory and the file appears whole or not at all.
    pub(super) fn blob_to_folder(
        &self,
        folder: &Folder,
        blob: BlobId,
        dir: &str,
        name: &str,
    ) -> Result<Written> {
        let token = new_token();
        let staged = self.blob_to_staging(folder, blob, &token);
        let placed = staged.and_then(|()| {
            let _place = placing();
            let path = self.free_path(folder, dir, name)?;
            folder.finish_upload(&token, &path)
        });
        if placed.is_err() {
            let _ = folder.cancel_upload(&token);
        }
        placed
    }

    fn blob_to_staging(&self, folder: &Folder, blob: BlobId, token: &str) -> Result<()> {
        let len = self.read(|u| u.store.blob_len(blob))?;
        folder.begin_upload(token)?;
        let mut offset = 0;
        while offset < len {
            let step = CHUNK.min(len - offset);
            let chunk = self.read(|u| u.store.get_blob_range(blob, offset, step))?;
            if chunk.is_empty() {
                return Err(Error::Invalid("a stored file is shorter than it says".into()));
            }
            offset = folder.append_upload(token, offset, &chunk)?;
        }
        Ok(())
    }

    /// A sealed file's contents to a new file at `dest`, piece by piece. An
    /// existing file is never overwritten, and a failed copy leaves nothing.
    ///
    /// `private` makes the file readable by its owner alone, from the moment
    /// it exists (never made wide and narrowed after): for a copy that is
    /// only there for another program to open. An export is somebody's own
    /// file in a place they chose, and gets the mode any file of theirs would.
    pub(super) fn blob_to_path(&self, blob: BlobId, dest: &Path, private: bool) -> Result<()> {
        let len = self.read(|u| u.store.blob_len(blob))?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            if private {
                options.mode(0o600);
            }
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut out = match options.open(dest) {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(Error::Invalid(format!("{} already exists", dest.display())));
            }
            Err(e) => return Err(Error::io(dest, e)),
        };
        let copied = (|| -> Result<()> {
            let mut offset = 0;
            while offset < len {
                let chunk =
                    self.read(|u| u.store.get_blob_range(blob, offset, CHUNK.min(len - offset)))?;
                if chunk.is_empty() {
                    return Err(Error::Invalid("a stored file is shorter than it says".into()));
                }
                out.write_all(&chunk).map_err(|e| Error::io(dest, e))?;
                offset += chunk.len() as u64;
            }
            out.flush().map_err(|e| Error::io(dest, e))
        })();
        if copied.is_err() {
            drop(out);
            let _ = std::fs::remove_file(dest);
        }
        copied
    }
}
