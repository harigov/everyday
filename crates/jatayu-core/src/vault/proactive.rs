//! What the assistant keeps -- see [`crate::agent::proactive`].
//!
//! One sealed row, [`AssistantBook`], written by the assistant's loop in the service
//! and by the person's own commands (priorities, pauses). Every write goes
//! through [`Vault::update_assistant_book`], read-change-write under one lock, so
//! neither writes a stale copy over the other.

use super::Vault;
use crate::agent::proactive::{AssistantBook, MAX_PICTURE_CHARS, PICTURE_TAG, PICTURE_TITLE};
use crate::error::{Error, Result};
use crate::model::{Entry, Journal};
use crate::note::{Note, NoteOrigin};
use crate::richtext::RichDoc;
use crate::store::{EntryQuery, SortOrder};
use crate::timestamped::Timestamped;

/// What [`Vault::append_to_assistant_journal`] did.
#[derive(Debug, Clone)]
pub struct JournalAppend {
    pub entry: Entry,
    pub journal: Journal,
    /// `true` when the day had no page and one was made.
    pub created: bool,
}

impl Vault {
    /// What the assistant keeps; the empty book before it has kept anything.
    pub fn assistant_book(&self) -> Result<AssistantBook> {
        Ok(self.read(|u| u.store.assistant_book())?.unwrap_or_default())
    }

    /// Read the book, change it with `change`, and save it, with no other
    /// such change in between -- and answer with what was stored. Saves only
    /// when `change` changed something.
    pub fn update_assistant_book<T>(
        &self,
        change: impl FnOnce(&mut AssistantBook) -> Result<T>,
    ) -> Result<(AssistantBook, T)> {
        let _writing = self
            .edit_locks
            .assistant_book
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.writable()?;
        let mut book = self.assistant_book()?;
        let before = book.clone();
        let out = change(&mut book)?;
        if book != before {
            self.read(|u| u.store.put_assistant_book(&book))?;
        }
        Ok((book, out))
    }

    /// Add `text` to the assistant's own journal on `date` -- the assistant's
    /// dated record of what it did and why -- making the journal (named
    /// `journal_name`) the first time. Appends to the day's page, as the
    /// `write_own_journal` tool does (the tool calls the same code).
    pub fn append_assistant_journal(
        &self,
        journal_name: &str,
        date: jiff::civil::Date,
        text: &str,
    ) -> Result<()> {
        self.append_to_assistant_journal(journal_name, date, text, &self.person_tz())?;
        Ok(())
    }

    /// Add `text` to the day's page in the assistant's own journal -- the one
    /// page for that day, made if there is none, in zone `tz`. A page
    /// somebody has put a photograph on is left as it is and a second page
    /// started beside it, because adding to it means rewriting it, and its
    /// Markdown cannot carry the photograph back.
    ///
    /// Added to the page as it is now, and saved only if it is still that: a
    /// dream and a routine writing to the same day at once must not have one
    /// note overwrite the other. Read again and added again when it moved, a
    /// few times; a page that keeps moving is somebody typing in it.
    pub fn append_to_assistant_journal(
        &self,
        journal_name: &str,
        date: jiff::civil::Date,
        text: &str,
        tz: &str,
    ) -> Result<JournalAppend> {
        let journal = self.assistant_journal_or_new(journal_name)?;
        let mut tries = 0;
        loop {
            tries += 1;
            let page = self
                .entries(&EntryQuery {
                    from: Some(date),
                    to: Some(date),
                    sort: SortOrder::DateAsc,
                    ..EntryQuery::in_journal(journal.id)
                })?
                .into_iter()
                .map(|summary| self.entry(summary.id))
                .collect::<Result<Vec<_>>>()?
                .into_iter()
                .find(|entry| entry.body.blob_refs().is_empty());
            match page {
                Some(mut entry) => {
                    let loaded = entry.updated_at;
                    let was = entry.body.to_markdown();
                    entry.body = RichDoc::from_markdown(&format!("{}\n\n{text}", was.trim_end()));
                    entry.touch();
                    match self.save_entry(&entry, Some(loaded)) {
                        Ok(()) => return Ok(JournalAppend { entry, journal, created: false }),
                        Err(Error::Conflict { .. }) if tries < 3 => continue,
                        Err(e) => return Err(e),
                    }
                }
                None => {
                    let mut entry = Entry::new(journal.id, tz);
                    entry.local_date = date;
                    entry.body = RichDoc::from_markdown(text);
                    self.save_entry(&entry, None)?;
                    return Ok(JournalAppend { entry, journal, created: true });
                }
            }
        }
    }

    /// The picture note the assistant keeps, when it has written one and it
    /// still exists.
    pub fn picture_note(&self) -> Result<Option<Note>> {
        let Some(id) = self.assistant_book()?.picture else {
            return Ok(None);
        };
        match self.note(id) {
            Ok(note) => Ok(Some(note)),
            Err(Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Write the picture: rewrite the note the assistant keeps, or make it (an
    /// assistant's note, tagged [`PICTURE_TAG`]) the first time or when the
    /// old one was deleted, and keep its id in the book. Refuses a picture
    /// over [`MAX_PICTURE_CHARS`].
    pub fn write_picture(&self, markdown: &str) -> Result<Note> {
        let chars = markdown.chars().count();
        if chars > MAX_PICTURE_CHARS {
            return Err(Error::Invalid(format!(
                "the picture is {chars} characters; the limit is {MAX_PICTURE_CHARS}. \
                 Cut it down -- keep what matters most -- and write it again."
            )));
        }
        if let Some(mut note) = self.picture_note()? {
            let loaded = note.updated_at;
            note.body = RichDoc::from_markdown(markdown);
            if !note.tags.iter().any(|t| t == PICTURE_TAG) {
                note.tags.push(PICTURE_TAG.to_string());
            }
            note.origin = Some(NoteOrigin::Assistant);
            note.touch();
            self.save_note(&note, Some(loaded))?;
            return Ok(note);
        }
        let mut note = Note::written_by(NoteOrigin::Assistant, PICTURE_TITLE, markdown);
        note.tags.push(PICTURE_TAG.to_string());
        self.save_note(&note, None)?;
        let id = note.id;
        self.update_assistant_book(|book| {
            book.picture = Some(id);
            Ok(())
        })?;
        Ok(note)
    }
}
