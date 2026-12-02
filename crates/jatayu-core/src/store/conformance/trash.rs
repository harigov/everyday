//! The Recently deleted half of the conformance suite: keeping an entry,
//! reading it back, listing newest first, forgetting it, and finding what is
//! older than a cutoff for the hourly sweep.

use super::*;
use crate::error::Error;
use crate::id::TrashId;
use crate::trash::{TrashEntry, TrashKind, TrashSummary, Trashed};

/// Everything a backend that keeps Recently deleted must do with it.
///
/// A backend that keeps none (`keeps_trash` false) answers `Unsupported` to a
/// put, which is what the vault reads as "delete as before"; that is all that
/// is asked of it.
pub fn run_trash_suite(store: &dyn JournalStore) {
    eprintln!("--- trash conformance suite ---");

    if !store.keeps_trash() {
        assert!(
            matches!(store.put_trashed(&entry(1_000, "Plan")), Err(Error::Unsupported(_))),
            "a backend that keeps no trash says so when asked to keep some"
        );
        assert!(store.list_trashed().unwrap().is_empty());
        eprintln!("--- trash suite passed (backend keeps none) ---");
        return;
    }

    trash_starts_empty(store);
    an_entry_round_trips(store);
    keeping_an_entry_twice_leaves_one(store);
    a_missing_entry_is_not_found_and_forgetting_it_is_fine(store);
    entries_list_newest_first_without_their_payloads(store);
    the_sweep_finds_what_is_at_or_before_the_cutoff(store);

    trash_cleanup(store);
    eprintln!("--- trash suite passed ---");
}

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

/// A memory's entry, deleted at `second`. A memory is the smallest payload;
/// what a store does with a payload does not depend on its kind.
fn entry(second: i64, title: &str) -> TrashEntry {
    let memory = Memory::new(format!("{title}, as it was"));
    TrashEntry {
        summary: TrashSummary {
            id: TrashId::new(),
            kind: TrashKind::Memory,
            record_id: memory.id.to_string(),
            title: title.to_string(),
            detail: Some("with a note".to_string()),
            deleted_at: at(second),
            purge_at: None,
        },
        payload: Trashed::Memory(crate::trash::agent::TrashedMemory { memory }),
    }
}

fn trash_cleanup(store: &dyn JournalStore) {
    for s in store.list_trashed().expect("list") {
        store.delete_trashed(s.id).expect("delete_trashed");
    }
    assert!(store.list_trashed().unwrap().is_empty(), "cleanup left entries behind");
}

fn trash_starts_empty(store: &dyn JournalStore) {
    assert!(store.list_trashed().unwrap().is_empty());
    assert!(store.trashed_before(at(i64::from(i32::MAX))).unwrap().is_empty());
}

fn an_entry_round_trips(store: &dyn JournalStore) {
    let e = entry(1_000, "Plan");
    store.put_trashed(&e).expect("put_trashed");
    let back = store.get_trashed(e.summary.id).expect("get_trashed");
    assert_eq!(back.summary, e.summary);
    assert_eq!(back.payload.kind(), TrashKind::Memory);
    match (&back.payload, &e.payload) {
        (Trashed::Memory(a), Trashed::Memory(b)) => assert_eq!(a.memory.id, b.memory.id),
        _ => panic!("the payload came back as another kind"),
    }
    store.delete_trashed(e.summary.id).unwrap();
}

fn keeping_an_entry_twice_leaves_one(store: &dyn JournalStore) {
    let mut e = entry(2_000, "Twice");
    store.put_trashed(&e).unwrap();
    e.summary.title = "Twice, renamed".into();
    store.put_trashed(&e).unwrap();
    let list = store.list_trashed().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].title, "Twice, renamed");
    store.delete_trashed(e.summary.id).unwrap();
}

fn a_missing_entry_is_not_found_and_forgetting_it_is_fine(store: &dyn JournalStore) {
    let id = TrashId::new();
    assert!(matches!(store.get_trashed(id), Err(Error::NotFound { .. })));
    store.delete_trashed(id).expect("forgetting what is not there is not an error");
}

fn entries_list_newest_first_without_their_payloads(store: &dyn JournalStore) {
    let old = entry(3_000, "Old");
    let mid = entry(4_000, "Middle");
    let new = entry(5_000, "New");
    // Kept out of order, so the order is the store's and not insertion's.
    for e in [&mid, &new, &old] {
        store.put_trashed(e).unwrap();
    }
    let list = store.list_trashed().unwrap();
    let titles: Vec<&str> = list.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["New", "Middle", "Old"]);
    assert_eq!(list[0], new.summary, "a listed summary is the one that was kept");

    store.delete_trashed(mid.summary.id).unwrap();
    let titles: Vec<String> = store.list_trashed().unwrap().into_iter().map(|s| s.title).collect();
    assert_eq!(titles, ["New", "Old"]);
    for e in [&new, &old] {
        store.delete_trashed(e.summary.id).unwrap();
    }
}

fn the_sweep_finds_what_is_at_or_before_the_cutoff(store: &dyn JournalStore) {
    let first = entry(6_000, "First");
    let second = entry(7_000, "Second");
    let third = entry(8_000, "Third");
    for e in [&third, &first, &second] {
        store.put_trashed(e).unwrap();
    }
    assert!(store.trashed_before(at(5_999)).unwrap().is_empty());
    assert_eq!(store.trashed_before(at(6_000)).unwrap(), [first.summary.id], "the cutoff counts");
    assert_eq!(
        store.trashed_before(at(7_500)).unwrap(),
        [first.summary.id, second.summary.id],
        "oldest first"
    );
    assert_eq!(store.trashed_before(at(9_000)).unwrap().len(), 3);
    for e in [&first, &second, &third] {
        store.delete_trashed(e.summary.id).unwrap();
    }
}
