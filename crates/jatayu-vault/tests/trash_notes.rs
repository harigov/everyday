//! Recently deleted for notes, templates, writing help, journal entries and
//! journals, over a real SQLite vault: each delete is kept, and putting it
//! back reads exactly as it was before the delete.

mod support;
use support::{a_tracked, vault};

use jatayu_core::meeting::{Recording, Segment, Transcript};
use jatayu_core::store::meetings::RecordingQuery;
use jatayu_core::trash::TrashKind;
use jatayu_core::{
    Entry, Journal, Note, Reading, RichDoc, Template, TemplateId, Tracker, TrackerKind, Vault,
    WritingAction, WritingAssist,
};

/// The one entry in Recently deleted, of the kind asked for.
fn only_trashed(vault: &Vault, kind: TrashKind) -> jatayu_core::trash::TrashSummary {
    let list = vault.trashed().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].kind, kind);
    list[0].clone()
}

#[test]
fn a_deleted_note_comes_back_with_its_transcript_and_recording() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let mut note = Note::new("Weekly sync");
    note.body = RichDoc::from_markdown("Agreed to ship on Friday.");
    note.tags = vec!["meeting".into()];
    vault.save_note(&note, None).unwrap();

    let now = jiff::Timestamp::now();
    let transcript = Transcript {
        id: jatayu_core::id::TranscriptId::new(),
        note_id: note.id,
        recording_id: None,
        language: None,
        backend: "local:test".into(),
        speakers: Vec::new(),
        segments: vec![Segment {
            start_ms: 0,
            end_ms: 1000,
            speaker: 0,
            text: "hello there".into(),
        }],
        room: false,
        created_at: now,
        updated_at: now,
    };
    vault.save_transcript(&transcript).unwrap();
    let mut recording = Recording::new("Weekly sync", None, TemplateId::new());
    recording.note_id = Some(note.id);
    vault.save_recording(&recording).unwrap();

    let before_note = vault.note(note.id).unwrap();
    let before_recording = vault.recording(recording.id).unwrap();

    vault.delete_note(note.id).unwrap();
    assert!(vault.note(note.id).is_err());
    assert!(vault.transcript_for_note(note.id).unwrap().is_none());
    assert_eq!(vault.recording(recording.id).unwrap().note_id, None);

    let kept = only_trashed(&vault, TrashKind::Note);
    assert_eq!(kept.title, "Weekly sync");
    assert_eq!(kept.record_id, note.id.to_string());
    vault.restore_trashed(kept.id).unwrap();

    assert_eq!(vault.note(note.id).unwrap(), before_note);
    assert_eq!(vault.transcript_for_note(note.id).unwrap().unwrap(), transcript);
    assert_eq!(vault.recording(recording.id).unwrap(), before_recording);
    assert_eq!(vault.recordings(&RecordingQuery::default()).unwrap().len(), 1);
    assert!(vault.trashed().unwrap().is_empty(), "putting back forgets the entry");
}

#[test]
fn a_discarded_note_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let note = Note::new("Draft");
    vault.save_note(&note, None).unwrap();
    vault.discard_note(note.id).unwrap();
    assert!(vault.note(note.id).is_err());
    assert!(vault.trashed().unwrap().is_empty());
}

#[test]
fn a_deleted_template_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut template = Template::new("Weekly review");
    template.body = "## Wins\n\n## Next".into();
    vault.save_template(&template).unwrap();
    let before = vault.template(template.id).unwrap();

    vault.delete_template(template.id).unwrap();
    assert!(vault.template(template.id).is_err());

    let kept = only_trashed(&vault, TrashKind::Template);
    assert_eq!(kept.title, "Weekly review");
    vault.restore_trashed(kept.id).unwrap();
    assert_eq!(vault.template(template.id).unwrap(), before);
}

#[test]
fn a_deleted_writing_assist_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut assist = WritingAssist::new(WritingAction::Improve, "me and him goes", None);
    assist.answer("test-model", "He and I go");
    vault.save_writing_assist(&assist).unwrap();
    let before = vault.writing_assist(assist.id).unwrap();

    vault.delete_writing_assist(assist.id).unwrap();
    assert!(vault.writing_assist(assist.id).is_err());

    let kept = only_trashed(&vault, TrashKind::WritingAssist);
    vault.restore_trashed(kept.id).unwrap();
    assert_eq!(vault.writing_assist(assist.id).unwrap(), before);
}

#[test]
fn a_deleted_entry_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let journal = Journal::new("Diary");
    vault.save_journal(&journal).unwrap();
    let mut entry = Entry::new(journal.id, "UTC");
    entry.title = "A good day".into();
    entry.body = RichDoc::from_markdown("Walked by the river.");
    entry.starred = true;
    vault.save_entry(&entry, None).unwrap();
    let before = vault.entry(entry.id).unwrap();

    vault.delete_entry(entry.id).unwrap();
    assert!(vault.entry(entry.id).is_err());

    let kept = only_trashed(&vault, TrashKind::Entry);
    assert_eq!(kept.title, "A good day");
    vault.restore_trashed(kept.id).unwrap();
    assert_eq!(vault.entry(entry.id).unwrap(), before);
}

#[test]
fn a_deleted_journal_comes_back_with_its_entries_and_readings() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let tracker = a_tracked(&vault, Tracker::new("Headache", TrackerKind::Scale));
    let journal = Journal::new("Diary");
    vault.save_journal(&journal).unwrap();
    let mut entry = Entry::new(journal.id, "UTC");
    entry.body = RichDoc::from_markdown("Slept badly.");
    vault.save_entry(&entry, None).unwrap();
    let mut reading = Reading::on(tracker.id, jiff::civil::Date::constant(2026, 3, 14), 3.0);
    reading.journal_id = Some(journal.id);
    vault.save_reading(&reading).unwrap();

    let before_journal = vault.journal(journal.id).unwrap();
    let before_entry = vault.entry(entry.id).unwrap();
    let before_reading = vault.reading(reading.id).unwrap();

    vault.delete_journal(journal.id).unwrap();
    assert!(vault.journal(journal.id).is_err());
    assert!(vault.entry(entry.id).is_err());
    assert_eq!(vault.reading(reading.id).unwrap().journal_id, None, "detached, not deleted");

    let kept = only_trashed(&vault, TrashKind::Journal);
    assert_eq!(kept.title, "Diary");
    assert_eq!(kept.detail.as_deref(), Some("with 1 entry"));
    vault.restore_trashed(kept.id).unwrap();

    assert_eq!(vault.journal(journal.id).unwrap(), before_journal);
    assert_eq!(vault.entry(entry.id).unwrap(), before_entry);
    assert_eq!(vault.reading(reading.id).unwrap(), before_reading);
}

#[test]
fn an_entry_is_not_put_back_into_a_journal_that_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let journal = Journal::new("Diary");
    vault.save_journal(&journal).unwrap();
    let entry = Entry::new(journal.id, "UTC");
    vault.save_entry(&entry, None).unwrap();

    vault.delete_entry(entry.id).unwrap();
    let kept = only_trashed(&vault, TrashKind::Entry);
    vault.delete_journal(journal.id).unwrap();
    assert!(vault.restore_trashed(kept.id).is_err(), "it would be in no list");
    assert!(vault.entry(entry.id).is_err());

    let journal_entry =
        vault.trashed().unwrap().into_iter().find(|s| s.kind == TrashKind::Journal).unwrap();
    vault.restore_trashed(journal_entry.id).unwrap();
    vault.restore_trashed(kept.id).unwrap();
    assert!(vault.entry(entry.id).is_ok());
}

#[test]
fn a_restored_note_does_not_pull_back_a_recording_linked_to_another_note() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let note = Note::new("Weekly sync");
    vault.save_note(&note, None).unwrap();
    let mut recording = Recording::new("Weekly sync", None, TemplateId::new());
    recording.note_id = Some(note.id);
    vault.save_recording(&recording).unwrap();

    vault.delete_note(note.id).unwrap();
    // The meeting is written up again, as a fresh note.
    let fresh = Note::new("Weekly sync, again");
    vault.save_note(&fresh, None).unwrap();
    let mut relinked = vault.recording(recording.id).unwrap();
    relinked.note_id = Some(fresh.id);
    vault.save_recording(&relinked).unwrap();

    vault.restore_trashed(only_trashed(&vault, TrashKind::Note).id).unwrap();
    assert!(vault.note(note.id).is_ok());
    assert_eq!(vault.recording(recording.id).unwrap().note_id, Some(fresh.id));
}
