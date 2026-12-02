//! Recently deleted for calendar events: what the vault itself puts back.
//!
//! The vault never deletes a single event -- a feed replaces its whole set,
//! an account's sync is the server's word -- so the delete here is a feed
//! sync that no longer lists it, and the capture is what the service does
//! before a server delete. What matters is that the kept copy puts the event
//! back exactly, and that the vault refuses to write back one that belongs to
//! an account's server.

mod support;

use jatayu_core::calendar::{Calendar, CalendarOrigin};
use jatayu_core::store::calendars::EventQuery;
use jatayu_core::trash::events::TrashedEvent;
use jatayu_core::trash::{TrashKind, Trashed};

const FEED: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n\
     BEGIN:VEVENT\r\nUID:lunch@example.com\r\nSUMMARY:Lunch\r\nLOCATION:Cafe\r\n\
     DTSTART:20260907T120000Z\r\nDTEND:20260907T130000Z\r\nEND:VEVENT\r\n\
     END:VCALENDAR\r\n";
const EMPTY: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n";

fn window() -> (jiff::civil::Date, jiff::civil::Date) {
    (jiff::civil::date(2026, 1, 1), jiff::civil::date(2026, 12, 31))
}

#[test]
fn a_kept_event_reads_back_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let vault = support::vault(dir.path());
    let calendar = Calendar::subscribed("Feed", "https://example.com/a.ics");
    vault.save_calendar(&calendar).unwrap();
    vault.sync_calendar_from_ics(calendar.id, FEED, window(), "UTC").unwrap();
    let before = vault.events(&EventQuery::default()).unwrap();
    assert_eq!(before.len(), 1);
    let event = before[0].clone();

    let payload = TrashedEvent { event: event.clone() };
    let (title, detail) = (payload.title(), payload.detail());
    assert_eq!(title, "Lunch");
    let id = vault
        .keep_deleted(event.id.to_string(), title, Some(detail), Trashed::Event(payload))
        .unwrap()
        .expect("the SQLite backend keeps trash");
    vault.sync_calendar_from_ics(calendar.id, EMPTY, window(), "UTC").unwrap();
    assert!(vault.events(&EventQuery::default()).unwrap().is_empty());

    let listed = vault.trashed().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, TrashKind::Event);

    vault.restore_trashed(id).unwrap();
    assert_eq!(vault.events(&EventQuery::default()).unwrap(), before);
    assert!(vault.trashed().unwrap().is_empty(), "putting back forgets the entry");
}

#[test]
fn an_event_whose_calendar_is_gone_is_not_dropped_quietly() {
    let dir = tempfile::tempdir().unwrap();
    let vault = support::vault(dir.path());
    let calendar = Calendar::subscribed("Feed", "https://example.com/a.ics");
    vault.save_calendar(&calendar).unwrap();
    vault.sync_calendar_from_ics(calendar.id, FEED, window(), "UTC").unwrap();
    let event = vault.events(&EventQuery::default()).unwrap().remove(0);
    let id = vault
        .keep_deleted(
            event.id.to_string(),
            "Lunch".into(),
            None,
            Trashed::Event(TrashedEvent { event }),
        )
        .unwrap()
        .unwrap();
    vault.delete_calendar(calendar.id).unwrap();

    assert!(vault.restore_trashed(id).is_err());
    assert_eq!(vault.trashed().unwrap().len(), 1, "the entry stays for another try");
}

#[test]
fn a_feed_calendar_is_not_an_account_calendar() {
    // The refusal in the payload's restore keys on the origin; a feed's own is
    // what the vault will write back to.
    let calendar = Calendar::subscribed("Feed", "https://example.com/a.ics");
    assert!(!matches!(calendar.origin, CalendarOrigin::Account { .. }));
}
