//! Recently deleted, for the assistant's own records (memories, skills,
//! routines, conversations) and the library (shelves, items, logs, albums):
//! each delete keeps what it removes, and putting it back reads the vault
//! back as it was before the delete.

mod support;
use support::vault;

use jatayu_core::agent::{Conversation, Memory, Message, Skill};
use jatayu_core::files::{FileOrigin, ImportOptions};
use jatayu_core::trash::TrashKind;
use jatayu_core::{
    Album, AlbumId, FileId, Item, ItemQuery, Kind, LogEntry, LogEvent, LogQuery, Routine, Trigger,
    Vault,
};

/// The id of the one entry of `kind` in Recently deleted.
fn trashed_id(vault: &Vault, kind: TrashKind) -> jatayu_core::TrashId {
    let mut found: Vec<_> =
        vault.trashed().unwrap().into_iter().filter(|s| s.kind == kind).collect();
    assert_eq!(found.len(), 1, "one {kind:?} in Recently deleted");
    found.remove(0).id
}

fn sealed(vault: &Vault, name: &str) -> FileId {
    let opts = ImportOptions { encrypted: Some(true), ..ImportOptions::new(FileOrigin::Files) };
    vault.import_bytes(name.as_bytes(), name, &opts).unwrap().id
}

#[test]
fn a_memory_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let memory = Memory::new("Prefers tea to coffee");
    vault.save_memory(&memory).unwrap();
    let before = vault.memories().unwrap();

    vault.delete_memory(memory.id).unwrap();
    assert!(vault.memories().unwrap().is_empty());
    let id = trashed_id(&vault, TrashKind::Memory);
    assert_eq!(vault.trashed().unwrap()[0].title, "Prefers tea to coffee");

    vault.restore_trashed(id).unwrap();
    assert_eq!(vault.memories().unwrap(), before);
    assert!(vault.trashed().unwrap().is_empty());
}

#[test]
fn a_skill_comes_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut skill = Skill::new("Plan a trip");
    skill.description = "Use when asked to plan a trip.".into();
    skill.instructions = "Check the calendar first.".into();
    vault.save_skill(&skill).unwrap();
    let before = vault.skills().unwrap();

    vault.delete_skill(skill.id).unwrap();
    assert!(vault.skills().unwrap().is_empty());
    vault.restore_trashed(trashed_id(&vault, TrashKind::Skill)).unwrap();
    assert_eq!(vault.skills().unwrap(), before);
}

#[test]
fn a_routine_comes_back_without_its_runs() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let routine = Routine::new("Water the plants", "Remind me.", Trigger::Manual);
    vault.save_routine(&routine).unwrap();
    let before = vault.routine(routine.id).unwrap();

    vault.delete_routine(routine.id).unwrap();
    assert!(vault.routine(routine.id).is_err());
    vault.restore_trashed(trashed_id(&vault, TrashKind::Routine)).unwrap();
    assert_eq!(vault.routine(routine.id).unwrap(), before);
}

#[test]
fn a_conversation_comes_back_with_its_messages() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let conversation = Conversation::new();
    vault.save_conversation(&conversation).unwrap();
    let hello = Message::user(conversation.id, "Hello there");
    let reply = Message::assistant(conversation.id, "Hello.");
    vault.save_messages(&[hello, reply]).unwrap();
    let thread = vault.conversation(conversation.id).unwrap();
    let messages = vault.messages(conversation.id).unwrap();
    assert_eq!(messages.len(), 2);

    vault.delete_conversation(conversation.id).unwrap();
    assert!(vault.conversation(conversation.id).is_err());
    let entry =
        vault.trashed().unwrap().into_iter().find(|s| s.kind == TrashKind::Conversation).unwrap();
    assert_eq!(entry.title, "Hello there");
    assert_eq!(entry.detail.as_deref(), Some("with 2 messages"));

    vault.restore_trashed(entry.id).unwrap();
    assert_eq!(vault.conversation(conversation.id).unwrap(), thread);
    assert_eq!(vault.messages(conversation.id).unwrap(), messages);
}

#[test]
fn a_routines_transcript_is_not_kept_when_the_routine_goes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let routine = Routine::new("Brief", "Say what is due.", Trigger::Manual);
    vault.save_routine(&routine).unwrap();
    vault.delete_routine(routine.id).unwrap();
    let kinds: Vec<_> = vault.trashed().unwrap().into_iter().map(|s| s.kind).collect();
    assert_eq!(kinds, vec![TrashKind::Routine]);
}

#[test]
fn a_shelf_comes_back_with_its_items_and_logs() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let shelf = Kind::new("zine", "Zines", "Zine");
    vault.save_kind(&shelf).unwrap();
    let mut items = Vec::new();
    for title in ["First", "Second"] {
        let item = Item::new(shelf.id, title);
        vault.save_item(&item).unwrap();
        items.push(item);
    }
    let log = LogEntry::new(items[0].id, LogEvent::Finished, jiff::civil::date(2026, 9, 8), "UTC");
    vault.save_log(&log).unwrap();
    let shelf_before = vault.kind(shelf.id).unwrap();
    let items_before = vault.items(&ItemQuery::on_shelf(shelf.id)).unwrap();
    let logs_before = vault.logs(&LogQuery::for_item(items[0].id)).unwrap();
    assert_eq!((items_before.len(), logs_before.len()), (2, 1));

    vault.delete_kind(shelf.id).unwrap();
    assert!(vault.kind(shelf.id).is_err());
    assert!(vault.logs(&LogQuery::for_item(items[0].id)).unwrap().is_empty());

    vault.restore_trashed(trashed_id(&vault, TrashKind::Shelf)).unwrap();
    assert_eq!(vault.kind(shelf.id).unwrap(), shelf_before);
    assert_eq!(vault.items(&ItemQuery::on_shelf(shelf.id)).unwrap(), items_before);
    assert_eq!(vault.logs(&LogQuery::for_item(items[0].id)).unwrap(), logs_before);
}

#[test]
fn an_item_and_a_log_come_back() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let shelf = Kind::new("zine", "Zines", "Zine");
    vault.save_kind(&shelf).unwrap();
    let item = Item::new(shelf.id, "Dune");
    vault.save_item(&item).unwrap();
    let log = LogEntry::new(item.id, LogEvent::Started, jiff::civil::date(2026, 9, 1), "UTC");
    vault.save_log(&log).unwrap();
    let item_before = vault.item(item.id).unwrap();
    let log_before = vault.log(log.id).unwrap();

    // The log alone first, then the item with whatever log it has left.
    vault.delete_log(log.id).unwrap();
    assert!(vault.log(log.id).is_err());
    vault.restore_trashed(trashed_id(&vault, TrashKind::Log)).unwrap();
    assert_eq!(vault.log(log.id).unwrap(), log_before);

    vault.delete_item(item.id).unwrap();
    assert!(vault.item(item.id).is_err());
    assert!(vault.log(log.id).is_err());
    vault.restore_trashed(trashed_id(&vault, TrashKind::Item)).unwrap();
    assert_eq!(vault.item(item.id).unwrap(), item_before);
    assert_eq!(vault.log(log.id).unwrap(), log_before);
}

#[test]
fn an_album_comes_back_with_its_files_and_the_files_were_never_touched() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let a = sealed(&vault, "a.txt");
    let b = sealed(&vault, "b.txt");
    let now = jiff::Timestamp::now();
    let album = Album {
        id: AlbumId::new(),
        name: "Holiday".into(),
        description: String::new(),
        cover: None,
        created_at: now,
        updated_at: now,
    };
    let album = vault.save_album(&album).unwrap();
    vault.add_to_album(album.id, &[a, b]).unwrap();
    let before = vault.albums().unwrap();
    assert_eq!(before[0].count, 2);

    vault.delete_album(album.id).unwrap();
    assert!(vault.albums().unwrap().is_empty());
    assert!(vault.file(a).is_ok() && vault.file(b).is_ok());

    vault.restore_trashed(trashed_id(&vault, TrashKind::Album)).unwrap();
    let after = vault.albums().unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].album, before[0].album);
    assert_eq!(after[0].count, 2);
}
