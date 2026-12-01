//! Capture and restore for `crate::trash::notes`'s payloads. See the parent
//! module's contract.
//!
//! Each `keep_*` is called by the delete it belongs to, before that delete
//! runs, and answers `Some(id)` when the entry was kept. A delete that kept
//! its record leaves the file references alone (the entry may be put back,
//! and a clean-up that found the pictures unreferenced would take them);
//! `release` lets go of them when the entry is deleted for good. A delete
//! whose backend keeps no trash drops them straight away, as it always did.

use super::TrashPayload;
use crate::error::{Error, Result};
use crate::files::{RefKind, RefOwner};
use crate::id::{EntryId, JournalId, NoteId, TemplateId, TrashId, WritingId};
use crate::record::RecordKind;
use crate::store::EntryQuery;
use crate::store::meetings::RecordingQuery;
use crate::trash::Trashed;
use crate::trash::notes::{
    TrashedEntry, TrashedJournal, TrashedNote, TrashedTemplate, TrashedWritingAssist,
};
use crate::vault::Vault;

/// A record that is already gone is not an error here: the delete that asked
/// will report it the way it always did.
fn present<T>(found: Result<T>) -> Result<Option<T>> {
    match found {
        Ok(v) => Ok(Some(v)),
        Err(Error::NotFound { .. }) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Vault {
    /// Keep a note, its transcript and the recordings that point at it.
    pub(in crate::vault) fn keep_note(&self, id: NoteId) -> Result<Option<TrashId>> {
        let Some(note) = present(self.note(id))? else { return Ok(None) };
        // A backend with no meetings has no transcript and no recordings.
        let transcript = match self.transcript_for_note(id) {
            Ok(t) => t,
            Err(Error::Unsupported(_)) => None,
            Err(e) => return Err(e),
        };
        let recordings = match self.recordings(&RecordingQuery::default()) {
            Ok(all) => all.into_iter().filter(|r| r.note_id == Some(id)).collect(),
            Err(Error::Unsupported(_)) => Vec::new(),
            Err(e) => return Err(e),
        };
        let detail = match (&transcript, recordings.len()) {
            (Some(_), 0) => Some("and its transcript".to_string()),
            (Some(_), _) => Some("with its transcript and recording".to_string()),
            (None, 0) => None,
            (None, _) => Some("and the recording it was written from".to_string()),
        };
        self.keep_deleted(
            id.to_string(),
            note.display_title(),
            detail,
            Trashed::Note(TrashedNote { note, transcript, recordings }),
        )
    }

    pub(in crate::vault) fn keep_template(&self, id: TemplateId) -> Result<Option<TrashId>> {
        let Some(template) = present(self.template(id))? else { return Ok(None) };
        let title = if template.name.trim().is_empty() {
            super::untitled(crate::trash::TrashKind::Template)
        } else {
            template.name.trim().to_string()
        };
        self.keep_deleted(
            id.to_string(),
            title,
            None,
            Trashed::Template(TrashedTemplate { template }),
        )
    }

    pub(in crate::vault) fn keep_writing_assist(&self, id: WritingId) -> Result<Option<TrashId>> {
        let Some(assist) = present(self.writing_assist(id))? else { return Ok(None) };
        let first = assist.original.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
        let title = if first.is_empty() {
            assist.action.label().to_string()
        } else {
            format!(
                "{}: {}",
                assist.action.label(),
                crate::model::truncate_on_char_boundary(first, 80)
            )
        };
        self.keep_deleted(
            id.to_string(),
            title,
            None,
            Trashed::WritingAssist(TrashedWritingAssist { assist }),
        )
    }

    pub(in crate::vault) fn keep_entry(&self, id: EntryId) -> Result<Option<TrashId>> {
        let Some(entry) = present(self.entry(id))? else { return Ok(None) };
        let title = entry.display_title();
        let detail = Some(entry.local_date.to_string());
        let readings = self.read(|u| match u.store.trackers() {
            Some(t) => Ok(t
                .list_readings(&crate::store::trackers::ReadingQuery {
                    entry_id: Some(id),
                    ..Default::default()
                })?
                .into_iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()),
            None => Ok(Vec::new()),
        })?;
        self.keep_deleted(
            id.to_string(),
            title,
            detail,
            Trashed::Entry(TrashedEntry { entry, readings }),
        )
    }

    /// Keep a journal with every entry in it and the readings its delete will
    /// detach.
    pub(in crate::vault) fn keep_journal(&self, id: JournalId) -> Result<Option<TrashId>> {
        let Some(journal) = present(self.journal(id))? else { return Ok(None) };
        let mut entries = Vec::new();
        for summary in self.entries(&EntryQuery::in_journal(id))? {
            if let Some(entry) = present(self.entry(summary.id))? {
                entries.push(entry);
            }
        }
        let readings = self.read(|u| match u.store.trackers() {
            Some(t) => Ok(t
                .list_readings(&crate::store::trackers::ReadingQuery {
                    journal_id: Some(id),
                    ..Default::default()
                })?
                .into_iter()
                .map(|r| r.id)
                .collect::<Vec<_>>()),
            None => Ok(Vec::new()),
        })?;
        let detail = match entries.len() {
            0 => None,
            1 => Some("with 1 entry".to_string()),
            n => Some(format!("with {n} entries")),
        };
        let title = if journal.name.trim().is_empty() {
            super::untitled(crate::trash::TrashKind::Journal)
        } else {
            journal.name.trim().to_string()
        };
        self.keep_deleted(
            id.to_string(),
            title,
            detail,
            Trashed::Journal(TrashedJournal { journal, entries, readings }),
        )
    }
}

impl TrashPayload for TrashedNote {
    fn restore(self, vault: &Vault) -> Result<()> {
        // The note first, so its transcript's words can be indexed with it.
        vault.overwrite_note(&self.note)?;
        if let Some(transcript) = &self.transcript {
            vault.save_transcript(transcript)?;
        }
        for recording in &self.recordings {
            // The snapshot is the recording as it stood at the delete. One
            // that has since been linked to another note (a rejoined meeting
            // writes a fresh one) keeps that link; writing the old copy over
            // it would point the recording back here and orphan the new note.
            let moved_on = match vault.recording(recording.id) {
                Ok(now) => now.note_id.is_some_and(|n| n != self.note.id),
                Err(Error::NotFound { .. }) => false,
                Err(e) => return Err(e),
            };
            if !moved_on {
                vault.save_recording(recording)?;
            }
        }
        Ok(())
    }

    fn release(&self, vault: &Vault) -> Result<()> {
        vault.drop_file_refs(RefOwner::new(RefKind::Note, self.note.id));
        Ok(())
    }
}

impl TrashPayload for TrashedTemplate {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_template(&self.template)
    }
}

impl TrashPayload for TrashedWritingAssist {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_writing_assist(&self.assist)
    }
}

impl TrashPayload for TrashedEntry {
    fn restore(self, vault: &Vault) -> Result<()> {
        // An entry under a journal that is gone would be in no list; say
        // which step is missing, as a goal does for its area.
        if vault.journal(self.entry.journal_id).is_err() {
            return Err(Error::Invalid(
                "this entry's journal has been deleted; put the journal back first".into(),
            ));
        }
        vault.overwrite_entry(&self.entry)?;
        // File the detached readings under it again -- those still there and
        // not filed under something else since.
        let id = self.entry.id;
        for reading_id in &self.readings {
            let filed = vault.write(|u| {
                let Some(t) = u.store.trackers() else { return Ok(false) };
                match t.get_reading(*reading_id) {
                    Ok(mut r) if r.entry_id.is_none() => {
                        r.entry_id = Some(id);
                        t.put_reading(&r)?;
                        Ok(true)
                    }
                    Ok(_) | Err(Error::NotFound { .. }) => Ok(false),
                    Err(e) => Err(e),
                }
            })?;
            if filed {
                vault.wrote(RecordKind::Reading, reading_id);
            }
        }
        Ok(())
    }

    fn release(&self, vault: &Vault) -> Result<()> {
        vault.drop_file_refs(RefOwner::new(RefKind::Entry, self.entry.id));
        Ok(())
    }
}

impl TrashPayload for TrashedJournal {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.writable()?;
        // Straight to the store, not `save_journal`: that one decides whose
        // journal it is, and a restored assistant's journal is still the
        // assistant's.
        let id = self.journal.id;
        vault.write(|u| u.store.put_journal(&self.journal))?;
        vault.wrote(RecordKind::Journal, id);
        for entry in &self.entries {
            vault.overwrite_entry(entry)?;
        }
        // File the detached readings under it again, as they were.
        for reading_id in &self.readings {
            vault.write(|u| {
                let Some(t) = u.store.trackers() else { return Ok(()) };
                match t.get_reading(*reading_id) {
                    Ok(mut r) => {
                        r.journal_id = Some(id);
                        t.put_reading(&r)
                    }
                    // Deleted since: nothing to file.
                    Err(Error::NotFound { .. }) => Ok(()),
                    Err(e) => Err(e),
                }
            })?;
            vault.wrote(RecordKind::Reading, reading_id);
        }
        Ok(())
    }

    fn release(&self, vault: &Vault) -> Result<()> {
        for entry in &self.entries {
            vault.drop_file_refs(RefOwner::new(RefKind::Entry, entry.id));
        }
        Ok(())
    }
}
