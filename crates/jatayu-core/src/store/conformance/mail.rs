//! The mail half of the conformance suite.
//!
//! Handed the whole [`JournalStore`], the same as the purpose, tracking and
//! note suites, because the cascade worth checking -- an account delete
//! taking every mail row with it -- reaches into a store this domain does
//! not own.

use super::*;
use crate::id::{AccountId, DraftId, MailMessageId, MailboxId, PackId, ThreadId};
use crate::mail::{
    Address, AttendeeResponse, Body, CategorySource, Draft, Invite, InviteMethod, Mailbox,
    MailboxRole, Message, MessageFlags, Op, OpKind, OpState, OpTarget, Origin, PartRef,
};
use crate::packstore::PackRef as MailPackRef;
use crate::store::mail::{IngestMessage, MailStore, ThreadFilter};
use jiff::{SignedDuration, Timestamp};

/// Everything a backend must do with mail: ingest, the two thread lists,
/// flag and label changes, removal, the outbox, drafts, a `UIDVALIDITY`
/// reset, and the one cascade this suite does not own -- an account delete
/// taking every row above with it.
pub fn run_mail_suite(store: &dyn JournalStore) {
    eprintln!("--- mail conformance suite ---");

    mail_starts_empty(store);
    ingest_then_list(store);
    threads_span_two_mailboxes(store);
    keyset_paging_a_thousand_threads_has_no_duplicates_or_gaps(store);
    listing_across_mailboxes_merges_them_newest_first(store);
    flag_change_updates_unread_counts(store);
    category_counts_leave_out_snoozed_threads(store);
    removal_shrinks_a_thread_and_deletes_an_empty_one(store);
    op_queue_ordering_and_not_before(store);
    an_op_held_back_by_its_elder_waits_for_the_elders_time(store);
    due_unthreaded_ops_leave_out_every_thread_op(store);
    optimistic_writes_and_snooze_round_trip(store);
    an_unsubscribe_header_is_set_on_its_own(store);
    draft_round_trips(store);
    a_uidvalidity_reset_forgets_uids_but_keeps_messages(store);
    merge_threads_migrates_messages_and_deletes_the_others(store);
    a_message_key_finds_its_message_until_it_is_gone(store);
    merging_a_message_stored_twice_keeps_one_row_filed_in_both(store);
    pending_bodies_finds_only_unfetched_messages_newest_first(store);
    account_delete_cascades_every_mail_row(store);
    html_stored_before_the_rename_reads_in_the_current_scheme(store);
    category_rules_and_recategorize_round_trip(store);
    correction_reaches_only_the_named_sender(store);
    corrections_for_several_senders_are_one_sweep(store);
    a_model_set_category_survives_the_backfill(store);
    a_persons_own_mark_outranks_the_model_and_the_backfill(store);
    priority_asked_marker_round_trips(store);
    mail_sorting_round_trips(store);
    mail_writing_round_trips(store);
    voice_learning_round_trips(store);
    a_sorted_label_lasts_until_the_thread_moves_on(store);
    a_follow_up_lasts_until_somebody_answers(store);
    a_follow_up_is_not_written_over_a_thread_that_moved_on(store);
    a_follow_up_needs_the_same_newest_message_not_only_the_same_count(store);
    a_tie_on_date_still_labels_the_message_listed_last(store);
    removing_forty_thousand_uids_does_not_hit_the_parameter_limit(store);
    deleting_a_mailbox_with_forty_thousand_messages_does_not_hit_the_parameter_limit(store);
    archiving_survives_a_later_flag_change(store);
    a_reply_to_an_archived_thread_brings_it_back(store);
    a_reply_of_your_own_moves_a_thread_up_the_list(store);
    a_reply_does_not_move_a_thread_up_trash_spam_or_drafts(store);
    a_landed_archive_leaves_no_marker_behind(store);
    a_reverted_archive_restores_uid_membership(store);
    remove_uids_returns_pack_refs_only_for_genuinely_dead_messages(store);
    deleting_a_mailbox_returns_pack_refs_for_its_dead_messages(store);
    a_snippet_appears_once_the_body_lands(store);
    star_then_unstar_updates_the_thread(store);
    an_attachment_flags_the_thread(store);
    a_thread_list_can_keep_to_starred_threads_or_those_with_an_attachment(store);
    the_starred_and_attachment_filters_follow_every_change_to_a_thread(store);
    threads_can_be_asked_about_by_id(store);
    removing_the_only_starred_message_clears_starred(store);
    messages_between_keeps_to_its_window_and_leaves_out_spam(store);
    messages_filed_in_leaves_out_what_a_thread_holds_elsewhere(store);
    uids_filed_without_asks_of_the_message_not_of_the_uid(store);
    a_thread_list_can_keep_to_threads_with_nothing_newer_than_a_date(store);
    deleting_forever_names_what_is_listed_and_hides_it_in_one_go(store);
    unhiding_one_mailbox_leaves_another_hidden(store);
    unread_badges_add_up_what_the_lists_show(store);
    listing_across_mailboxes_pages_like_one_merged_list(store);
    flag_changes_in_bulk_land_as_one_at_a_time(store);
    a_batch_of_local_changes_lands_as_each_alone_would(store);
    the_reads_that_decrypt_nothing_agree_with_the_ones_that_do(store);
    a_correction_over_some_messages_reaches_only_those(store);
    blob_refs_reach_every_body_however_many_there_are(store);

    eprintln!("--- mail suite passed ---");
}

fn mail_store(store: &dyn JournalStore) -> &dyn MailStore {
    store.mail().expect("the mail suite needs a mail store")
}

/// Delete everything belonging to `account` -- what every test below uses to
/// leave the store as it found it, and what
/// [`account_delete_cascades_every_mail_row`] checks directly rather than
/// merely relying on for cleanup.
fn cleanup_account(store: &dyn JournalStore, account: AccountId) {
    store
        .accounts()
        .expect("the mail suite needs an account store, for the cascade it deletes by")
        .delete_account(account)
        .expect("cleanup delete_account");
}

fn message(
    account: AccountId,
    thread: ThreadId,
    subject: &str,
    from: &str,
    date: Timestamp,
) -> Message {
    let id = MailMessageId::new();
    Message {
        id,
        account_id: account,
        thread_id: thread,
        message_id_header: format!("<{id}@conformance.example>"),
        date,
        from: Address::bare(from),
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: subject.into(),
        snippet: String::new(),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 128,
        category: None,
        category_source: CategorySource::Rules,
        pack: MailPackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 0 },
        gmail: None,
        invite: None,
        unsubscribe: None,
    }
}

fn mail_starts_empty(store: &dyn JournalStore) {
    let account = AccountId::new();
    assert!(mail_store(store).list_mailboxes(account).unwrap().is_empty());
    assert!(mail_store(store).list_drafts(account).unwrap().is_empty());
}

fn ingest_then_list(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Hello", "sender@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    let page = m.list_threads(mailbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(page.threads.len(), 1);
    assert_eq!(page.threads[0].id, thread_id);
    assert_eq!(page.threads[0].subject, "Hello");
    assert_eq!(page.threads[0].message_count, 1);
    assert_eq!(page.threads[0].unread_count, 1, "a fresh message starts unread");
    assert!(page.threads[0].participants.iter().any(|a| a.email == "sender@example.com"));

    let (thread, messages) = m.thread(thread_id).unwrap();
    assert_eq!(thread.id, thread_id);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, msg.id);

    let found = m.message_by_uid(mailbox.id, 1).unwrap().expect("uid 1 was just ingested");
    assert_eq!(found.id, msg.id);
    assert_eq!(m.get_message(msg.id).unwrap().id, msg.id);

    cleanup_account(store, account);
}

/// A Gmail label: the same physical message, filed under two mailboxes at
/// once. One row in `messages`, two in `message_mailboxes`, and the thread
/// must be reachable -- and correctly counted -- from either mailbox's list.
fn threads_span_two_mailboxes(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let label = Mailbox::new(account, "Work", MailboxRole::Other);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&label).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Labelled", "a@example.com", Timestamp::now());
    m.ingest(
        account,
        vec![
            IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: msg.clone(), mailbox: label.id, uid: 1 },
        ],
    )
    .unwrap();

    let locations = m.message_locations(msg.id).unwrap();
    assert_eq!(locations.len(), 2, "one physical message, two mailbox locations");
    assert!(locations.contains(&(inbox.id, 1)));
    assert!(locations.contains(&(label.id, 1)));

    let in_inbox = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    let in_label = m.list_threads(label.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(in_inbox.threads.len(), 1);
    assert_eq!(in_label.threads.len(), 1);
    assert_eq!(in_inbox.threads[0].id, thread_id);
    assert_eq!(in_label.threads[0].id, thread_id);

    let (thread, messages) = m.thread(thread_id).unwrap();
    assert_eq!(messages.len(), 1, "one physical message, filed under two mailboxes");
    assert_eq!(thread.message_count, 1);

    cleanup_account(store, account);
}

fn keyset_paging_a_thousand_threads_has_no_duplicates_or_gaps(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let base = Timestamp::now();
    let mut ingest = Vec::with_capacity(1000);
    let mut ids = std::collections::HashSet::new();
    for i in 0..1000u32 {
        let thread_id = ThreadId::new();
        ids.insert(thread_id);
        let date = base + SignedDuration::from_secs(i64::from(i));
        let msg = message(account, thread_id, &format!("thread {i}"), "a@example.com", date);
        ingest.push(IngestMessage { message: msg, mailbox: mailbox.id, uid: i + 1 });
    }
    for chunk in ingest.chunks(137) {
        m.ingest(account, chunk.to_vec()).unwrap();
    }

    let mut seen = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let page =
            m.list_threads(mailbox.id, &ThreadFilter::default(), cursor.as_deref(), 47).unwrap();
        if page.threads.is_empty() {
            break;
        }
        for t in &page.threads {
            assert!(ids.contains(&t.id), "an unexpected thread id was returned");
            assert!(seen.insert(t.id), "thread {:?} was returned twice across pages", t.id);
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(seen.len(), 1000, "every thread must be seen exactly once, with no gap");

    cleanup_account(store, account);
}

/// The unified Inbox: two accounts' inboxes as one list. Interleaved dates
/// prove the merge is by date rather than one mailbox after the other;
/// paging by two proves the keyset still holds across the merge; each filter
/// applies to every listed mailbox; a mailbox nobody asked for stays out; a
/// thread filed in two listed mailboxes comes back once; and an empty
/// selection is an empty page, never every mailbox there is.
fn listing_across_mailboxes_merges_them_newest_first(store: &dyn JournalStore) {
    use crate::mail::Category;

    let m = mail_store(store);
    let (a, b) = (AccountId::new(), AccountId::new());
    let inbox_a = Mailbox::new(a, "INBOX", MailboxRole::Inbox);
    let label_a = Mailbox::new(a, "Work", MailboxRole::Other);
    let inbox_b = Mailbox::new(b, "INBOX", MailboxRole::Inbox);
    let archive_b = Mailbox::new(b, "Archive", MailboxRole::Archive);
    for mailbox in [&inbox_a, &label_a, &inbox_b, &archive_b] {
        m.put_mailbox(mailbox).unwrap();
    }

    // Six threads a second apart, alternating between the two accounts,
    // oldest first: thread `i` is account A's when `i` is even. Thread 3 is
    // a newsletter, and thread 4 is also filed under A's "Work" label.
    let base = Timestamp::now();
    let mut threads = Vec::new();
    for i in 0..6u32 {
        let (account, inbox) = if i % 2 == 0 { (a, &inbox_a) } else { (b, &inbox_b) };
        let thread_id = ThreadId::new();
        let date = base + SignedDuration::from_secs(i64::from(i));
        let mut msg = message(account, thread_id, &format!("thread {i}"), "a@example.com", date);
        if i == 3 {
            msg.category = Some(Category::Newsletter);
        }
        let mut ingest =
            vec![IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: i + 1 }];
        if i == 4 {
            ingest.push(IngestMessage { message: msg, mailbox: label_a.id, uid: 1 });
        }
        m.ingest(account, ingest).unwrap();
        threads.push(thread_id);
    }
    // Newer than every inbox thread, in a mailbox the list does not name.
    let later = base + SignedDuration::from_secs(60);
    let archived = message(b, ThreadId::new(), "archived", "a@example.com", later);
    m.ingest(b, vec![IngestMessage { message: archived, mailbox: archive_b.id, uid: 1 }]).unwrap();

    let newest_first: Vec<ThreadId> = threads.iter().rev().copied().collect();
    let both = [inbox_a.id, inbox_b.id];
    let all = ThreadFilter::default();
    // One page, big enough for everything, as bare ids.
    fn ids(m: &dyn MailStore, filter: &ThreadFilter, mailboxes: &[MailboxId]) -> Vec<ThreadId> {
        let page = m.list_threads_across(mailboxes, filter, None, 50).unwrap();
        page.threads.into_iter().map(|t| t.id).collect()
    }

    assert_eq!(ids(m, &all, &both), newest_first, "merged by date; Archive was never asked for");

    let mut paged = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = m.list_threads_across(&both, &all, cursor.as_deref(), 2).unwrap();
        paged.extend(page.threads.iter().map(|t| t.id));
        assert!(paged.len() <= newest_first.len(), "paging ran past the end: {paged:?}");
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(paged, newest_first, "every thread exactly once, in order, across pages of two");

    assert_eq!(
        ids(m, &all, &[inbox_a.id]),
        inbox_threads(m, inbox_a.id),
        "one mailbox across is the same list as that mailbox's own"
    );
    assert_eq!(
        ids(m, &all, &[inbox_a.id, label_a.id, inbox_b.id]),
        newest_first,
        "a thread in two of the listed mailboxes comes back once"
    );

    // Thread 4's message was uid 5 in A's inbox: read now, everywhere.
    m.update_flags(inbox_a.id, 5, MessageFlags { seen: true, ..Default::default() }).unwrap();
    let unread = ThreadFilter { unread: Some(true), ..Default::default() };
    let read = ThreadFilter { unread: Some(false), ..Default::default() };
    let still_unread: Vec<ThreadId> =
        newest_first.iter().copied().filter(|t| *t != threads[4]).collect();
    assert_eq!(ids(m, &unread, &both), still_unread);
    assert_eq!(ids(m, &read, &both), vec![threads[4]]);

    let newsletters = ThreadFilter { category: Some(Category::Newsletter), ..Default::default() };
    assert_eq!(ids(m, &newsletters, &both), vec![threads[3]]);

    m.set_thread_snoozed_until(threads[2], Some(base + SignedDuration::from_hours(1))).unwrap();
    let snoozed = ThreadFilter { snoozed: Some(true), ..Default::default() };
    let awake = ThreadFilter { snoozed: Some(false), ..Default::default() };
    let not_snoozed: Vec<ThreadId> =
        newest_first.iter().copied().filter(|t| *t != threads[2]).collect();
    assert_eq!(ids(m, &snoozed, &both), vec![threads[2]]);
    assert_eq!(ids(m, &awake, &both), not_snoozed);

    let empty = m.list_threads_across(&[], &all, None, 10).unwrap();
    assert!(empty.threads.is_empty(), "no mailboxes is no threads, not every thread");
    assert!(empty.next_cursor.is_none());

    cleanup_account(store, a);
    cleanup_account(store, b);
}

fn flag_change_updates_unread_counts(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Unread", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 5 }])
        .unwrap();

    let counts = m.unread_counts(account).unwrap();
    let unread = |counts: &[(MailboxId, u64)]| {
        counts.iter().find(|(id, _)| *id == mailbox.id).map(|(_, n)| *n).unwrap()
    };
    assert_eq!(unread(&counts), 1);

    let mut flags = msg.flags;
    flags.seen = true;
    m.update_flags(mailbox.id, 5, flags).unwrap();

    assert_eq!(unread(&m.unread_counts(account).unwrap()), 0);
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.unread_count, 0);

    // A uid this store never ingested is a no-op, not an error.
    m.update_flags(mailbox.id, 999, flags).unwrap();

    cleanup_account(store, account);
}

/// The inbox's tab counts: threads per category, how many of those are
/// unread, a `None` row for the uncategorised, and a snoozed thread counted
/// nowhere -- its list leaves it out too.
fn category_counts_leave_out_snoozed_threads(store: &dyn JournalStore) {
    use crate::mail::Category;
    use crate::store::mail::CategoryCount;

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let mut batch = Vec::new();
    let mut add = |uid: u32, category: Option<Category>, seen: bool| {
        let thread = ThreadId::new();
        let mut msg = message(account, thread, "Hi", "a@example.com", Timestamp::now());
        msg.category = category;
        msg.flags.seen = seen;
        batch.push(IngestMessage { message: msg, mailbox: mailbox.id, uid });
        thread
    };
    add(1, Some(Category::Important), false);
    add(2, Some(Category::Important), true);
    add(3, Some(Category::Newsletter), true);
    add(4, None, false);
    let snoozed = add(5, Some(Category::Important), false);
    m.ingest(account, batch).unwrap();
    m.set_thread_snoozed_until(snoozed, Some(Timestamp::now() + SignedDuration::from_hours(5)))
        .unwrap();

    let mut counts = m.category_counts(mailbox.id).unwrap();
    counts.sort_by_key(|c| c.category.map(Category::as_str));
    assert_eq!(
        counts,
        vec![
            CategoryCount { category: None, threads: 1, unread: 1 },
            CategoryCount { category: Some(Category::Important), threads: 2, unread: 1 },
            CategoryCount { category: Some(Category::Newsletter), threads: 1, unread: 0 },
        ]
    );

    cleanup_account(store, account);
}

fn removal_shrinks_a_thread_and_deletes_an_empty_one(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let first = message(account, thread_id, "one", "a@example.com", Timestamp::now());
    let second = message(account, thread_id, "two", "b@example.com", Timestamp::now());
    m.ingest(
        account,
        vec![
            IngestMessage { message: first.clone(), mailbox: mailbox.id, uid: 10 },
            IngestMessage { message: second.clone(), mailbox: mailbox.id, uid: 11 },
        ],
    )
    .unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.message_count, 2);

    m.remove_uids(mailbox.id, &[10]).unwrap();
    let (thread, messages) = m.thread(thread_id).unwrap();
    assert_eq!(thread.message_count, 1, "removal shrinks the thread");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].id, second.id);

    m.remove_uids(mailbox.id, &[11]).unwrap();
    assert!(m.thread(thread_id).is_err(), "a thread with nothing left in it is deleted");
    assert!(
        m.list_threads(mailbox.id, &ThreadFilter::default(), None, 10).unwrap().threads.is_empty()
    );

    // Removing again, and removing an empty set, are both no-ops.
    m.remove_uids(mailbox.id, &[10, 11]).unwrap();
    m.remove_uids(mailbox.id, &[]).unwrap();

    cleanup_account(store, account);
}

fn op_queue_ordering_and_not_before(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let now = Timestamp::now();

    assert_eq!(
        m.next_pending_op_at(account).unwrap(),
        None,
        "an account with no ops has nothing to wake for"
    );
    assert!(m.in_flight_ops(account).unwrap().is_empty());

    let due_first =
        Op::new(account, OpKind::Archive, OpTarget::Thread(ThreadId::new()), Origin::Person)
            .not_before(now - SignedDuration::from_secs(20));
    let due_second =
        Op::new(account, OpKind::Star, OpTarget::Thread(ThreadId::new()), Origin::Person)
            .not_before(now - SignedDuration::from_secs(5));
    let not_yet_due = Op::new(
        account,
        OpKind::Trash,
        OpTarget::Thread(ThreadId::new()),
        Origin::Assistant { conversation: "conv-1".into() },
    )
    .not_before(now + SignedDuration::from_secs(1_000));
    for op in [&due_first, &due_second, &not_yet_due] {
        m.enqueue_op(op).unwrap();
    }

    let due = m.due_ops(account, now, 10).unwrap();
    assert_eq!(due.len(), 2, "the far-future op must not be due yet");
    assert_eq!(due[0].id, due_first.id, "oldest not_before comes first");
    assert_eq!(due[1].id, due_second.id);
    assert_eq!(m.get_op(due_first.id).unwrap().id, due_first.id);

    let assistants = m.ops_by_origin("assistant", 10).unwrap();
    assert!(assistants.iter().any(|o| o.id == not_yet_due.id));
    assert!(
        assistants.iter().all(|o| o.id != due_first.id),
        "a person's op is not assistant-origin"
    );

    // The earliest `not_before` among ops still `Pending` -- what the
    // account task's `select!` sleeps until. The far-future op is included,
    // since it is the earliest when nothing nearer is due yet. Compared by
    // microsecond, the precision the clear column actually carries.
    assert_eq!(
        m.next_pending_op_at(account).unwrap().map(|t| t.as_microsecond()),
        Some(due_first.not_before.as_microsecond()),
        "the earliest not_before, due or not"
    );

    // Transitioning an op out of `Pending` takes it out of `due_ops` and out
    // of `next_pending_op_at`, and into `in_flight_ops`.
    let mut in_flight = due_first.clone();
    in_flight.transition_to(OpState::InFlight).unwrap();
    m.update_op(&in_flight).unwrap();
    let due = m.due_ops(account, now, 10).unwrap();
    assert_eq!(due.len(), 1, "an in-flight op is no longer pending-due");
    assert_eq!(due[0].id, due_second.id);
    assert_eq!(
        m.next_pending_op_at(account).unwrap().map(|t| t.as_microsecond()),
        Some(due_second.not_before.as_microsecond()),
        "the in-flight op no longer counts"
    );
    let stranded = m.in_flight_ops(account).unwrap();
    assert_eq!(stranded.len(), 1);
    assert_eq!(stranded[0].id, due_first.id);

    cleanup_account(store, account);
}

/// An op held back behind an older one of the same thread that is backing
/// off is not a moment to wake for: `due_ops` will not hand it out until the
/// elder is due, so `next_pending_op_at` answers the elder's time.
fn an_op_held_back_by_its_elder_waits_for_the_elders_time(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let now = Timestamp::now();
    let thread = ThreadId::new();

    let elder = Op::new(
        account,
        OpKind::Label { label: "x".into() },
        OpTarget::Thread(thread),
        Origin::Person,
    )
    .not_before(now + SignedDuration::from_secs(60));
    let younger = Op::new(
        account,
        OpKind::Unlabel { label: "x".into() },
        OpTarget::Thread(thread),
        Origin::Person,
    )
    .not_before(now - SignedDuration::from_secs(5));
    m.enqueue_op(&elder).unwrap();
    m.enqueue_op(&younger).unwrap();

    assert!(m.due_ops(account, now, 10).unwrap().is_empty(), "the younger waits for its elder");
    let wake = m.next_pending_op_at(account).unwrap().unwrap();
    assert_eq!(
        wake.as_microsecond(),
        elder.not_before.as_microsecond(),
        "nothing can drain before the elder is due"
    );
    // The two rules agree: at the moment named, something drains. Were they
    // to drift apart, the account task would wake over and over to drain
    // nothing.
    assert_eq!(m.due_ops(account, wake, 10).unwrap().len(), 2, "both, in creation order");

    // Another thread's op is nobody's younger sibling.
    let other = Op::new(account, OpKind::Star, OpTarget::Thread(ThreadId::new()), Origin::Person)
        .not_before(now + SignedDuration::from_secs(30));
    m.enqueue_op(&other).unwrap();
    assert_eq!(
        m.next_pending_op_at(account).unwrap().map(|t| t.as_microsecond()),
        Some(other.not_before.as_microsecond())
    );

    cleanup_account(store, account);
}

/// Due ops aimed at no thread -- a draft's -- found without reading past a
/// backlog of thread ops ahead of them.
fn due_unthreaded_ops_leave_out_every_thread_op(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let now = Timestamp::now();

    let archive =
        Op::new(account, OpKind::Archive, OpTarget::Thread(ThreadId::new()), Origin::Person)
            .not_before(now - SignedDuration::from_secs(10));
    let send = Op::new(account, OpKind::Send, OpTarget::Draft(DraftId::new()), Origin::Person)
        .not_before(now - SignedDuration::from_secs(1));
    let later = Op::new(account, OpKind::Send, OpTarget::Draft(DraftId::new()), Origin::Person)
        .not_before(now + SignedDuration::from_secs(60));
    for op in [&archive, &send, &later] {
        m.enqueue_op(op).unwrap();
    }

    let due: Vec<_> = m.due_unthreaded_ops(account, now, 1).unwrap().iter().map(|o| o.id).collect();
    assert_eq!(due, [send.id], "the archive ahead of it takes no place in the page");

    cleanup_account(store, account);
}

/// The optimistic-write half phase 3 adds: setting a message's flags or
/// labels directly by id (not by `(mailbox, uid)`, the sync engine's own
/// vocabulary), hiding and restoring a thread's place in one mailbox, and
/// the snooze clock the minute scheduler reads.
fn optimistic_writes_and_snooze_round_trip(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "optimistic", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: 1 }])
        .unwrap();

    // Flags and labels, set directly by message id.
    let mut flags = msg.flags;
    flags.seen = true;
    flags.flagged = true;
    m.set_message_flags(msg.id, flags).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert!(messages[0].flags.seen && messages[0].flags.flagged);

    m.set_message_labels(msg.id, vec!["Work".into()]).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert_eq!(messages[0].labels, vec!["Work".to_string()]);

    // An invitation, set and cleared directly by message id -- phase 6's
    // `respond_to_invite` writing back `my_response` without a resync.
    let invite = Invite {
        uid: "event@example.com".into(),
        method: InviteMethod::Request,
        summary: "Standup".into(),
        start: Timestamp::now(),
        end: Timestamp::now() + SignedDuration::from_mins(30),
        all_day: false,
        location: None,
        organizer: Address::bare("organiser@example.com"),
        attendees: Vec::new(),
        my_response: None,
        recurrence: None,
    };
    m.set_message_invite(msg.id, Some(invite.clone())).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert_eq!(messages[0].invite.as_ref().map(|i| &i.uid), Some(&invite.uid));

    let mut answered = invite;
    answered.my_response = Some(AttendeeResponse::Accepted);
    m.set_message_invite(msg.id, Some(answered)).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert_eq!(
        messages[0].invite.as_ref().and_then(|i| i.my_response),
        Some(AttendeeResponse::Accepted)
    );

    m.set_message_invite(msg.id, None).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert!(messages[0].invite.is_none());

    // A message id this store has never ingested is a no-op, not an error.
    m.set_message_flags(MailMessageId::new(), MessageFlags::default()).unwrap();
    m.set_message_labels(MailMessageId::new(), Vec::new()).unwrap();
    m.set_message_invite(MailMessageId::new(), None).unwrap();

    // Hiding a thread from a mailbox removes it from that mailbox's list
    // without touching the durable `message_mailboxes` mapping, so
    // restoring recomputes exactly what was hidden.
    let page = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(page.threads.len(), 1);
    m.hide_thread_from_mailbox(thread_id, inbox.id).unwrap();
    let page = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert!(page.threads.is_empty(), "archiving hides the thread from the inbox list");
    m.restore_thread_mailboxes(thread_id).unwrap();
    let page = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(page.threads.len(), 1, "restoring brings it back");

    // Snoozing sets `Thread::snoozed_until`, and the thread appears in
    // `due_snoozed_threads` once that moment has passed.
    let now = Timestamp::now();
    m.set_thread_snoozed_until(thread_id, Some(now + SignedDuration::from_secs(1))).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert!(thread.snoozed_until.is_some());
    assert!(
        m.due_snoozed_threads(now, 10).unwrap().is_empty(),
        "not due until its own moment has passed"
    );
    let due = m.due_snoozed_threads(now + SignedDuration::from_secs(2), 10).unwrap();
    assert!(due.contains(&thread_id));

    m.set_thread_snoozed_until(thread_id, None).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert!(thread.snoozed_until.is_none(), "clearing releases the snooze");

    cleanup_account(store, account);
}

/// [`MailStore::set_message_unsubscribe`]: what a message keeps of its
/// `List-Unsubscribe` header is set, replaced and cleared by message id, and
/// nothing else about the message -- its category and where it came from,
/// its flags, its labels -- moves with it, since an unsubscribe stamps
/// `asked_at` long after a person or a model may have refiled or read it.
fn an_unsubscribe_header_is_set_on_its_own(store: &dyn JournalStore) {
    use crate::mail::{Category, ListUnsubscribe};

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();

    let thread_id = ThreadId::new();
    let mut msg = message(account, thread_id, "Weekly", "news@example.com", Timestamp::now());
    msg.category = Some(Category::Newsletter);
    msg.labels = vec!["Reading".into()];
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: 1 }])
        .unwrap();
    m.set_message_category_with_source(msg.id, Category::Other, CategorySource::Person).unwrap();
    let mut flags = msg.flags;
    flags.seen = true;
    m.set_message_flags(msg.id, flags).unwrap();
    let before = m.get_message(msg.id).unwrap();
    assert_eq!(before.unsubscribe, None, "nothing kept until something is set");

    let header = ListUnsubscribe {
        links: vec![
            "mailto:leave@example.com?subject=unsubscribe".into(),
            "https://example.com/u/abc".into(),
        ],
        one_click: true,
        asked_at: None,
    };
    m.set_message_unsubscribe(msg.id, Some(header.clone())).unwrap();
    let after = m.get_message(msg.id).unwrap();
    assert_eq!(after.unsubscribe.as_ref(), Some(&header));
    let mut expected = before.clone();
    expected.unsubscribe = Some(header.clone());
    assert_eq!(after, expected, "only the header changed");
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Other), "the thread is filed where it was");
    assert_eq!(thread.unread_count, 0);

    // Asking the sender stamps `asked_at` over the header already kept.
    let asked = ListUnsubscribe { asked_at: Some(Timestamp::now()), ..header };
    m.set_message_unsubscribe(msg.id, Some(asked.clone())).unwrap();
    let (_, messages) = m.thread(thread_id).unwrap();
    assert_eq!(messages[0].unsubscribe.as_ref(), Some(&asked));
    assert_eq!(messages[0].category_source, CategorySource::Person);

    m.set_message_unsubscribe(msg.id, None).unwrap();
    assert_eq!(m.get_message(msg.id).unwrap(), before, "cleared, the message is as it was");

    // A message id this store has never ingested is a no-op, not an error.
    m.set_message_unsubscribe(MailMessageId::new(), Some(asked)).unwrap();

    cleanup_account(store, account);
}

fn draft_round_trips(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();

    let mut draft =
        Draft::new(account, "me@example.com", Origin::Assistant { conversation: "conv-9".into() });
    draft.to = vec![Address::new("Someone", "someone@example.com")];
    draft.subject = "A draft".into();
    draft.body_html = "<p>Hello</p>".into();
    m.put_draft(&draft).unwrap();

    let listed = m.list_drafts(account).unwrap();
    assert_eq!(listed, vec![draft.clone()]);
    assert_eq!(m.get_draft(draft.id).unwrap(), draft);

    m.delete_draft(draft.id).unwrap();
    assert!(m.list_drafts(account).unwrap().is_empty());
    m.delete_draft(draft.id).unwrap(); // deleting again is a no-op

    cleanup_account(store, account);
}

fn a_uidvalidity_reset_forgets_uids_but_keeps_messages(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "survives a reset", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    assert!(m.message_by_uid(mailbox.id, 1).unwrap().is_some());

    m.reset_mailbox(mailbox.id).unwrap();

    assert!(m.message_by_uid(mailbox.id, 1).unwrap().is_none(), "the uid mapping is forgotten");
    assert!(m.uid_set(mailbox.id).unwrap().is_empty());

    // The message itself, and its thread, survive: this is what lets a
    // rematch by `Message-ID` re-attach it under a fresh uid.
    let rematched = m
        .message_by_message_id_header(account, &msg.message_id_header)
        .unwrap()
        .expect("a reset must not delete the message it is rematching");
    assert_eq!(rematched.id, msg.id);

    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 2 }])
        .unwrap();
    assert_eq!(m.message_by_uid(mailbox.id, 2).unwrap().unwrap().id, msg.id);

    cleanup_account(store, account);
}

/// [`MailStore::merge_threads`]: every message in the threads being merged
/// away lands in the kept thread, `thread_mailboxes` follows them, and the
/// merged-away threads themselves are gone.
fn merge_threads_migrates_messages_and_deletes_the_others(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let keep = ThreadId::new();
    let other_a = ThreadId::new();
    let other_b = ThreadId::new();
    let msg_keep = message(account, keep, "Kept", "a@example.com", Timestamp::now());
    let msg_a =
        message(account, other_a, "Also this conversation", "b@example.com", Timestamp::now());
    let msg_b = message(account, other_b, "Also this too", "c@example.com", Timestamp::now());
    m.ingest(
        account,
        vec![
            IngestMessage { message: msg_keep.clone(), mailbox: mailbox.id, uid: 1 },
            IngestMessage { message: msg_a.clone(), mailbox: mailbox.id, uid: 2 },
            IngestMessage { message: msg_b.clone(), mailbox: mailbox.id, uid: 3 },
        ],
    )
    .unwrap();
    assert_eq!(
        m.list_threads(mailbox.id, &ThreadFilter::default(), None, 10).unwrap().threads.len(),
        3
    );

    m.merge_threads(keep, &[other_a, other_b]).unwrap();

    let (thread, messages) = m.thread(keep).unwrap();
    assert_eq!(thread.message_count, 3, "every message now lives under the kept thread");
    let ids: Vec<_> = messages.iter().map(|msg| msg.id).collect();
    assert!(ids.contains(&msg_keep.id) && ids.contains(&msg_a.id) && ids.contains(&msg_b.id));

    assert!(m.thread(other_a).is_err(), "the merged-away thread must be gone");
    assert!(m.thread(other_b).is_err());

    let page = m.list_threads(mailbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(page.threads.len(), 1, "thread_mailboxes must follow the merge, not just messages");
    assert_eq!(page.threads[0].id, keep);

    cleanup_account(store, account);
}

/// [`MailStore::message_by_key`]: a key names the first message stored under
/// it, nothing once that message is gone, and is taken over by the next.
fn a_message_key_finds_its_message_until_it_is_gone(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();
    let first = message(account, ThreadId::new(), "First", "a@example.com", Timestamp::now());
    let second = message(account, ThreadId::new(), "Second", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: first.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    m.put_message_keys(account, &[("k".into(), first.id)]).unwrap();
    assert_eq!(m.message_by_key(account, "k").unwrap(), Some(first.id));
    assert_eq!(m.message_by_key(AccountId::new(), "k").unwrap(), None, "per account");

    m.put_message_keys(account, &[("k".into(), second.id)]).unwrap();
    assert_eq!(m.message_by_key(account, "k").unwrap(), Some(first.id), "the first stays");

    m.remove_uids(mailbox.id, &[1]).unwrap();
    assert_eq!(m.message_by_key(account, "k").unwrap(), None, "gone with its message");
    // The key still names it, so threading can tell "since deleted" (a
    // namesake stored unkeyed may be here) from "never stored".
    assert_eq!(m.keyed_thread(account, "k").unwrap(), Some((first.id, None)));
    m.ingest(account, vec![IngestMessage { message: second.clone(), mailbox: mailbox.id, uid: 2 }])
        .unwrap();
    m.put_message_keys(account, &[("k".into(), second.id)]).unwrap();
    assert_eq!(m.message_by_key(account, "k").unwrap(), Some(second.id));

    assert!(!m.account_keyed(account).unwrap());
    m.mark_account_keyed(account).unwrap();
    m.mark_account_keyed(account).unwrap();
    assert!(m.account_keyed(account).unwrap());
    let mut seen = 0;
    m.each_message(account, &mut |_| seen += 1).unwrap();
    assert_eq!(seen, 1);

    // Forgetting keeps a key whose message is still there...
    m.forget_dead_message_key(account, "k").unwrap();
    assert_eq!(m.keyed_thread(account, "k").unwrap(), Some((second.id, Some(second.thread_id))));
    // ...and drops one whose message is gone.
    m.remove_uids(mailbox.id, &[2]).unwrap();
    assert_eq!(m.keyed_thread(account, "k").unwrap(), Some((second.id, None)));
    m.forget_dead_message_key(account, "k").unwrap();
    assert_eq!(m.keyed_thread(account, "k").unwrap(), None);
    m.forget_dead_message_key(account, "never").unwrap();

    // Dead keys are pruned only past the bound, and live ones never.
    let third = message(account, ThreadId::new(), "Third", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: third.clone(), mailbox: mailbox.id, uid: 3 }])
        .unwrap();
    m.put_message_keys(account, &[("dead".into(), second.id), ("live".into(), third.id)]).unwrap();
    let live_before = m.keyed_thread(account, "live").unwrap();
    assert_eq!(live_before, Some((third.id, Some(third.thread_id))));
    assert_eq!(m.prune_dead_message_keys(account, 1).unwrap(), 0, "one dead key is within it");
    assert_eq!(m.keyed_thread(account, "dead").unwrap(), Some((second.id, None)));
    assert_eq!(m.prune_dead_message_keys(account, 0).unwrap(), 1);
    assert_eq!(m.keyed_thread(account, "dead").unwrap(), None);
    assert_eq!(m.keyed_thread(account, "live").unwrap(), live_before);

    cleanup_account(store, account);
    assert!(!m.account_keyed(account).unwrap(), "forgotten with the account");
}

/// [`MailStore::merge_messages`]: the same message stored once per mailbox
/// becomes one row filed in both, in the kept row's thread, and the other
/// row's pack address comes back to be marked dead.
fn merging_a_message_stored_twice_keeps_one_row_filed_in_both(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let all = Mailbox::new(account, "All Mail", MailboxRole::All);
    let sent = Mailbox::new(account, "Sent", MailboxRole::Sent);
    m.put_mailbox(&all).unwrap();
    m.put_mailbox(&sent).unwrap();
    let thread = ThreadId::new();
    let keep = message(account, thread, "Re: plans", "me@example.com", Timestamp::now());
    let mut twin = keep.clone();
    twin.id = MailMessageId::new();
    // Filed in All Mail as well as Sent: that filing goes, not moves.
    m.ingest(
        account,
        vec![
            IngestMessage { message: keep.clone(), mailbox: all.id, uid: 10 },
            IngestMessage { message: twin.clone(), mailbox: sent.id, uid: 3 },
            IngestMessage { message: twin.clone(), mailbox: all.id, uid: 11 },
        ],
    )
    .unwrap();
    m.put_message_keys(account, &[("dup".into(), twin.id)]).unwrap();
    assert_eq!(m.thread(thread).unwrap().0.message_count, 2);

    let removed = m.merge_messages(keep.id, &[twin.id, keep.id]).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].0, twin.id);

    let (t, messages) = m.thread(thread).unwrap();
    assert_eq!(t.message_count, 1);
    assert_eq!(messages[0].id, keep.id);
    let mut filed = m.message_locations(keep.id).unwrap();
    filed.sort();
    let mut want = vec![(all.id, 10), (sent.id, 3)];
    want.sort();
    assert_eq!(filed, want, "Sent moved over; All Mail kept its own uid");
    assert!(m.get_message(twin.id).is_err(), "the other row is gone");
    assert_eq!(m.message_by_key(account, "dup").unwrap(), Some(keep.id), "its key follows");
    assert_eq!(
        m.list_threads(sent.id, &ThreadFilter::default(), None, 10).unwrap().threads.len(),
        1,
        "still listed in Sent"
    );
    assert!(m.merge_messages(keep.id, &[twin.id]).unwrap().is_empty(), "nothing left to merge");

    cleanup_account(store, account);
}

/// [`MailStore::pending_bodies`]: only the messages still carrying the
/// pending sentinel come back, newest first, and a body already fetched --
/// `pack.len != 0` -- is excluded even though it is in the same mailbox.
fn pending_bodies_finds_only_unfetched_messages_newest_first(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let base = Timestamp::now();
    let older_pending =
        message(account, ThreadId::new(), "older, still pending", "a@example.com", base);
    let newer_pending = message(
        account,
        ThreadId::new(),
        "newer, still pending",
        "a@example.com",
        base + SignedDuration::from_secs(60),
    );
    let mut already_fetched =
        message(account, ThreadId::new(), "already fetched", "a@example.com", base);
    already_fetched.pack =
        MailPackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 128 };

    m.ingest(
        account,
        vec![
            IngestMessage { message: older_pending.clone(), mailbox: mailbox.id, uid: 1 },
            IngestMessage { message: newer_pending.clone(), mailbox: mailbox.id, uid: 2 },
            IngestMessage { message: already_fetched.clone(), mailbox: mailbox.id, uid: 3 },
        ],
    )
    .unwrap();

    let pending = m.pending_bodies(mailbox.id, 10).unwrap();
    assert_eq!(pending.len(), 2, "the already-fetched message must be excluded");
    assert_eq!(pending[0].0.id, newer_pending.id, "newest pending first");
    assert_eq!(pending[0].1, 2, "with its own uid in this mailbox");
    assert_eq!(pending[1].0.id, older_pending.id);
    assert_eq!(pending[1].1, 1);
    assert!(
        pending.iter().all(|(msg, _)| msg.id != already_fetched.id),
        "a body that already landed must never be reported pending"
    );

    let capped = m.pending_bodies(mailbox.id, 1).unwrap();
    assert_eq!(capped.len(), 1);
    assert_eq!(capped[0].0.id, newer_pending.id, "limit keeps the newest, not an arbitrary one");

    cleanup_account(store, account);
}

fn messages_between_keeps_to_its_window_and_leaves_out_spam(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let other_account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let trash = Mailbox::new(account, "Trash", MailboxRole::Trash);
    let spam = Mailbox::new(account, "Junk", MailboxRole::Spam);
    let elsewhere = Mailbox::new(other_account, "INBOX", MailboxRole::Inbox);
    for mailbox in [&inbox, &trash, &spam, &elsewhere] {
        m.put_mailbox(mailbox).unwrap();
    }

    let from = Timestamp::from_second(1_790_000_000).unwrap();
    let to = from + SignedDuration::from_hours(24);
    let at = |hours: i64| from + SignedDuration::from_hours(hours);

    let first = message(account, ThreadId::new(), "first", "a@example.com", from);
    let later = message(account, ThreadId::new(), "later", "b@example.com", at(20));
    let binned = message(account, ThreadId::new(), "binned", "c@example.com", at(2));
    let junk = message(account, ThreadId::new(), "junk", "d@example.com", at(3));
    let before = message(account, ThreadId::new(), "before", "a@example.com", at(-1));
    let on_the_end = message(account, ThreadId::new(), "on the end", "a@example.com", to);
    let not_mine = message(other_account, ThreadId::new(), "not mine", "a@example.com", at(4));

    m.ingest(
        account,
        vec![
            IngestMessage { message: later.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: first.clone(), mailbox: inbox.id, uid: 2 },
            IngestMessage { message: binned.clone(), mailbox: trash.id, uid: 1 },
            IngestMessage { message: junk.clone(), mailbox: spam.id, uid: 1 },
            IngestMessage { message: before, mailbox: inbox.id, uid: 3 },
            IngestMessage { message: on_the_end, mailbox: inbox.id, uid: 4 },
        ],
    )
    .unwrap();
    m.ingest(
        other_account,
        vec![IngestMessage { message: not_mine, mailbox: elsewhere.id, uid: 1 }],
    )
    .unwrap();

    let found: Vec<_> =
        m.messages_between(account, from, to).unwrap().into_iter().map(|msg| msg.id).collect();
    assert_eq!(
        found,
        vec![first.id, binned.id, later.id],
        "oldest first, `from` included and `to` not, trash kept, spam and the other account's \
         mail left out"
    );

    cleanup_account(store, account);
    cleanup_account(store, other_account);
}

fn account_delete_cascades_every_mail_row(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "cascade", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    let body = Body {
        message_id: msg.id,
        html_sanitised: "<p>hi</p>".into(),
        text: "hi".into(),
        quoted_ranges: Vec::new(),
        signature_range: None,
        parts: Vec::new(),
        remote_images: Vec::new(),
    };
    m.put_body(&body).unwrap();
    let draft = Draft::new(account, "me@example.com", Origin::Person);
    m.put_draft(&draft).unwrap();
    let op = Op::new(account, OpKind::Archive, OpTarget::Thread(thread_id), Origin::Person);
    m.enqueue_op(&op).unwrap();

    store.accounts().unwrap().delete_account(account).unwrap();

    assert!(m.list_mailboxes(account).unwrap().is_empty(), "the mailbox must not survive");
    assert!(m.thread(thread_id).is_err(), "the thread must not survive");
    assert!(m.get_body(msg.id).is_err(), "the body must not survive");
    assert!(m.list_drafts(account).unwrap().is_empty(), "the draft must not survive");
    assert!(
        m.due_ops(account, Timestamp::now() + SignedDuration::from_secs(3_600), 10)
            .unwrap()
            .is_empty(),
        "the op must not survive"
    );
    assert!(m.attachment_blob_refs().unwrap().is_empty());
}

/// A body and a draft stored before either rename -- from Every Day, from
/// Karma Yoga -- point their pictures at that name's scheme. Every way of reading them back -- one, a
/// list, the open ones -- gets the current scheme, so nothing that reads a
/// draft to hand back (undo, restore, move) shows a broken picture.
fn html_stored_before_the_rename_reads_in_the_current_scheme(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();
    let msg = message(account, ThreadId::new(), "old", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    let old = r#"<p>Look <img src="everyday://mail/img/m%2D1/tok"></p>"#;
    let current = r#"<p>Look <img src="jatayu://mail/img/m%2D1/tok"></p>"#;
    m.put_body(&Body {
        message_id: msg.id,
        html_sanitised: old.into(),
        text: "Look".into(),
        quoted_ranges: Vec::new(),
        signature_range: None,
        parts: Vec::new(),
        remote_images: Vec::new(),
    })
    .unwrap();
    // A draft quoting that message, with a picture pasted while the
    // application was Karma Yoga: both former schemes, straight to Jatayu's.
    let mut draft = Draft::new(account, "me@example.com", Origin::Person);
    draft.body_html = format!(
        r#"<blockquote>{old}</blockquote><img src="everyday://localhost/b1" data-blob="b1">"#
    ) + r#"<img src="karmayoga://localhost/b2" data-blob="b2">"#;
    m.put_draft(&draft).unwrap();

    assert_eq!(m.get_body(msg.id).unwrap().html_sanitised, current);
    let want = format!(
        r#"<blockquote>{current}</blockquote><img src="jatayu://localhost/b1" data-blob="b1">"#
    ) + r#"<img src="jatayu://localhost/b2" data-blob="b2">"#;
    assert_eq!(m.get_draft(draft.id).unwrap().body_html, want);
    assert_eq!(m.list_drafts(account).unwrap()[0].body_html, want);
    assert_eq!(m.list_open_drafts(account).unwrap()[0].body_html, want);

    cleanup_account(store, account);
}

/// Phase 7's split inbox: [`MailStore::category_rules`] starts empty,
/// [`MailStore::set_message_category`] writes through to the thread it
/// recomputes, and [`MailStore::recategorize`] both applies a correction to
/// a message the rules alone got wrong and leaves alone one it already had
/// right.
fn category_rules_and_recategorize_round_trip(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryMatch, CategoryRules};

    let m = mail_store(store);
    let account = AccountId::new();
    assert_eq!(
        m.category_rules(account).unwrap(),
        CategoryRules::default(),
        "no correction saved yet"
    );

    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();
    let thread_id = ThreadId::new();
    let mut msg =
        message(account, thread_id, "Weekly digest", "weekly@example.com", Timestamp::now());
    msg.category = Some(Category::Other);
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Other), "a thread mirrors its message's category");

    // A model's one-off answer: `set_message_category`, no correction saved.
    m.set_message_category(msg.id, Category::Newsletter).unwrap();
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Newsletter));
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Newsletter), "the thread follows the message");
    assert_eq!(
        m.category_rules(account).unwrap(),
        CategoryRules::default(),
        "a model's answer is not a standing correction"
    );

    // A person's correction: saved, and swept over the account's mail --
    // through `correct_category`, not `recategorize`, since a correction is
    // scoped to the sender it names; see
    // [`correction_reaches_only_the_named_sender`] for that scoping proven
    // directly.
    let mut rules = m.category_rules(account).unwrap();
    rules.set_sender("weekly@example.com", Category::Important);
    m.put_category_rules(account, &rules).unwrap();
    let changed = m
        .correct_category(
            account,
            CategoryMatch::Sender("weekly@example.com".into()),
            Category::Important,
        )
        .unwrap();
    assert_eq!(changed, 1, "the one message from the corrected sender");
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Important));
    assert_eq!(
        m.category_rules(account).unwrap(),
        rules,
        "the saved correction round-trips through its sealed row"
    );

    // A person's correction is not a rules answer -- `recategorize`'s
    // backfill must leave it exactly alone, on the same terms
    // [`a_model_set_category_survives_the_backfill`] checks for a model's.
    assert_eq!(
        m.recategorize(account, &rules).unwrap(),
        0,
        "a person's own correction is not fair game for the rules backfill"
    );
}

/// Regression for "one sender correction reshuffles the whole account": a
/// correction on one sender must never reach a different sender's mail,
/// however much the bare rules engine (fed no `List-Id`, since a stored
/// [`Message`] keeps none -- see [`MailStore::recategorize`]'s own docs)
/// would have disagreed with what that other message already carried.
fn correction_reaches_only_the_named_sender(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryMatch};

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    // Sender B: a newsletter, exactly as a fresh sync's `List-Id` header
    // would have categorised it -- a signal `correct_category`'s own sweep
    // never sees again, since a stored `Message` keeps no raw headers.
    let thread_b = ThreadId::new();
    let mut msg_b = message(account, thread_b, "Weekly digest", "b@example.com", Timestamp::now());
    msg_b.category = Some(Category::Newsletter);
    m.ingest(account, vec![IngestMessage { message: msg_b.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    // Sender A: uncategorised, the one this correction actually names.
    let thread_a = ThreadId::new();
    let msg_a = message(account, thread_a, "Hello", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg_a.clone(), mailbox: mailbox.id, uid: 2 }])
        .unwrap();

    let changed = m
        .correct_category(
            account,
            CategoryMatch::Sender("a@example.com".into()),
            Category::Important,
        )
        .unwrap();
    assert_eq!(changed, 1, "only sender A's message should have moved");
    assert_eq!(m.get_message(msg_a.id).unwrap().category, Some(Category::Important));

    // Sender B, never named by the correction, is untouched -- not
    // reshuffled by a bare rules engine that, robbed of the `List-Id` it
    // once had, would otherwise have disagreed with `Newsletter`.
    assert_eq!(
        m.get_message(msg_b.id).unwrap().category,
        Some(Category::Newsletter),
        "a correction on sender A must never reach sender B's mail"
    );

    cleanup_account(store, account);
}

/// [`MailStore::correct_categories`]: several corrections in one sweep,
/// each message given the category of the one that names its sender the
/// way [`crate::mail::CategoryRules::for_sender`] would -- an exact address
/// before a domain whatever their order, and the last of two for the same
/// sender -- stamped [`CategorySource::Person`], with every sender none of
/// them names left exactly as it was. An empty list changes nothing.
fn corrections_for_several_senders_are_one_sweep(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryMatch};

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let now = Timestamp::now();
    let mut uid = 0;
    let mut seed = |from: &str| {
        uid += 1;
        let mut msg = message(account, ThreadId::new(), "Weekly", from, now);
        msg.category = Some(Category::Newsletter);
        m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid }])
            .unwrap();
        msg
    };
    let plain = seed("plain@lists.example");
    // Stored as the sender wrote it; a correction names it lower-cased.
    let twice = seed("Twice@Lists.Example");
    let by_domain = seed("anyone@shop.example");
    let exact = seed("orders@shop.example");
    let untouched = seed("keep@lists.example");

    assert_eq!(m.correct_categories(account, &[]).unwrap(), 0, "nothing to correct");
    assert_eq!(m.get_message(plain.id).unwrap().category, Some(Category::Newsletter));

    let corrections = [
        (CategoryMatch::Sender("plain@lists.example".into()), Category::Other),
        (CategoryMatch::Sender("twice@lists.example".into()), Category::Notification),
        (CategoryMatch::Sender("orders@shop.example".into()), Category::Other),
        // After the exact address above, and still not what that address
        // gets: an exact address always beats a domain.
        (CategoryMatch::Domain("shop.example".into()), Category::Important),
        // The second correction for the same sender is the one that holds.
        (CategoryMatch::Sender("twice@lists.example".into()), Category::Important),
    ];
    let changed = m.correct_categories(account, &corrections).unwrap();
    assert_eq!(changed, 4, "every named sender's one message, and nobody else's");

    for (msg, category) in [
        (&plain, Category::Other),
        (&twice, Category::Important),
        (&by_domain, Category::Important),
        (&exact, Category::Other),
    ] {
        let stored = m.get_message(msg.id).unwrap();
        assert_eq!(stored.category, Some(category), "{}", msg.from.email);
        assert_eq!(stored.category_source, CategorySource::Person, "{}", msg.from.email);
        let (thread, _) = m.thread(msg.thread_id).unwrap();
        assert_eq!(thread.category, Some(category), "the thread follows: {}", msg.from.email);
    }
    let kept = m.get_message(untouched.id).unwrap();
    assert_eq!(kept.category, Some(Category::Newsletter), "a sender nobody named stays put");
    assert_eq!(kept.category_source, CategorySource::Rules);

    assert_eq!(
        m.correct_categories(account, &corrections).unwrap(),
        0,
        "the same corrections again find everything already where they put it"
    );

    cleanup_account(store, account);
}

/// Regression for "one sender correction reshuffles the whole account":
/// `recategorize`'s explicit full backfill must never override a model's
/// own answer, however much `rules` now disagrees with it.
fn a_model_set_category_survives_the_backfill(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryRules};

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Hello", "model@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    // The model's own one-off answer.
    m.set_message_category(msg.id, Category::Important).unwrap();
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Important));

    // A correction on this very sender, pointing the *other* way -- the
    // backfill's own `rules` now flatly disagrees with the model's answer,
    // and must still not act on it.
    let mut rules = CategoryRules::default();
    rules.set_sender("model@example.com", Category::Notification);
    m.put_category_rules(account, &rules).unwrap();

    let changed = m.recategorize(account, &rules).unwrap();
    assert_eq!(changed, 0, "a model-set category is never the backfill's to touch");
    assert_eq!(
        m.get_message(msg.id).unwrap().category,
        Some(Category::Important),
        "the model's own answer must survive recategorize_mail's backfill"
    );

    cleanup_account(store, account);
}

/// The priority inbox's own door into categorisation:
/// [`MailStore::set_message_category_with_source`] is what
/// `jatayu_core::vault::Vault::set_thread_priority` calls to mark one
/// thread [`Category::Priority`] by hand, stamping
/// [`CategorySource::Person`] rather than [`CategorySource::Model`] -- and
/// a person's own mark must outrank both the model-assisted pass's own
/// writer ([`MailStore::set_message_category`], regression-tested here for
/// its new guard too) and a `recategorize` backfill that flatly disagrees,
/// on the same terms [`a_model_set_category_survives_the_backfill`] already
/// proves for a model's answer. Flipping the mark off again --
/// `priority: false` in `set_thread_priority`'s own terms -- is itself a
/// person's action and must win just as cleanly.
fn a_persons_own_mark_outranks_the_model_and_the_backfill(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryRules};

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Hello", "vip@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    m.set_message_category_with_source(msg.id, Category::Priority, CategorySource::Person).unwrap();
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Priority));
    assert_eq!(m.get_message(msg.id).unwrap().category_source, CategorySource::Person);
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Priority), "the thread follows the message");

    // The model-assisted pass's own one-off writer must leave it alone.
    m.set_message_category(msg.id, Category::Important).unwrap();
    assert_eq!(
        m.get_message(msg.id).unwrap().category,
        Some(Category::Priority),
        "a person's own mark must outrank the model-assisted pass"
    );

    // Nor is it the rules backfill's to touch, even one that flatly
    // disagrees -- the same contract a model's answer already gets.
    let mut rules = CategoryRules::default();
    rules.set_sender("vip@example.com", Category::Notification);
    m.put_category_rules(account, &rules).unwrap();
    let changed = m.recategorize(account, &rules).unwrap();
    assert_eq!(changed, 0, "a person's own mark is never the backfill's to touch");
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Priority));

    // Un-marking it is itself a person's action, through the very same
    // door, and must win just as cleanly.
    m.set_message_category_with_source(msg.id, Category::Important, CategorySource::Person)
        .unwrap();
    assert_eq!(m.get_message(msg.id).unwrap().category, Some(Category::Important));
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Important));

    cleanup_account(store, account);
}

/// [`MailStore::set_thread_ai_priority_asked`] round-trips through
/// [`crate::mail::Thread::ai_priority_asked_at_count`],
/// on the same terms its categorisation and auto-draft siblings already
/// keep elsewhere: `None` until asked, the asked-at message count after.
fn priority_asked_marker_round_trips(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Hello", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg, mailbox: mailbox.id, uid: 1 }]).unwrap();

    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.ai_priority_asked_at_count, None, "never asked yet");

    m.set_thread_ai_priority_asked(thread_id, 1).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.ai_priority_asked_at_count, Some(1));

    cleanup_account(store, account);
}

/// Two messages with the same date: the thread's own list, the label and
/// the thread's category must agree on which is newest, or a label written
/// for the one a caller saw last is silently never shown.
fn a_tie_on_date_still_labels_the_message_listed_last(store: &dyn JournalStore) {
    use crate::mail::Category;

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();
    let thread_id = ThreadId::new();
    let at = Timestamp::now() - SignedDuration::from_hours(1);
    let a = message(account, thread_id, "Alert", "bot@example.com", at);
    let b = message(account, thread_id, "Alert", "bot@example.com", at);
    m.ingest(
        account,
        vec![
            IngestMessage { message: a, mailbox: mailbox.id, uid: 1 },
            IngestMessage { message: b, mailbox: mailbox.id, uid: 2 },
        ],
    )
    .unwrap();

    let (_, messages) = m.thread(thread_id).unwrap();
    let last = messages.last().unwrap().id;
    assert!(m.sort_message(last, Category::Notification, "notifications").unwrap());
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.sorted_as.map(|s| s.message), Some(last));
    assert_eq!(thread.category, Some(Category::Notification));

    cleanup_account(store, account);
}

/// The sorting categories are one sealed singleton: the starting list until
/// somebody saves one, then exactly what they saved.
fn mail_sorting_round_trips(store: &dyn JournalStore) {
    use crate::mail::{Category, MailSorting, SortCategory};

    let m = mail_store(store);
    assert_eq!(m.mail_sorting().unwrap(), MailSorting::default(), "the starting list");

    let mine = MailSorting {
        categories: vec![SortCategory {
            id: "travel".into(),
            name: "Travel".into(),
            description: "Flights, trains, hotels.".into(),
            treat_as: Category::Important,
        }],
        window_days: 7,
        follow_up: crate::mail::FollowUpSettings {
            on: false,
            window_days: 30,
            nudge_after_days: 5,
            deadlines: false,
        },
    };
    m.put_mail_sorting(&mine).unwrap();
    assert_eq!(m.mail_sorting().unwrap(), mine);
    m.put_mail_sorting(&MailSorting::default()).unwrap();
    assert_eq!(m.mail_sorting().unwrap(), MailSorting::default(), "replaced, not merged");
}

/// What is said about writing is one sealed singleton on the same terms.
fn mail_writing_round_trips(store: &dyn JournalStore) {
    use crate::mail::MailWriting;

    let m = mail_store(store);
    assert_eq!(m.mail_writing().unwrap(), MailWriting::default(), "the defaults");

    let mine = MailWriting {
        instructions: "Short. No exclamation marks.".into(),
        use_calendar: false,
        learn: false,
        send_checks: vec![crate::mail::SendCheck { text: "The tone is friendly".into(), on: true }],
    };
    m.put_mail_writing(&mine).unwrap();
    assert_eq!(m.mail_writing().unwrap(), mine);
    m.put_mail_writing(&MailWriting::default()).unwrap();
    assert_eq!(m.mail_writing().unwrap(), MailWriting::default(), "replaced, not merged");
}

/// What was learned from sent replies is its own sealed singleton, beside
/// [`MailWriting`](crate::mail::MailWriting) and untouched by saving that.
fn voice_learning_round_trips(store: &dyn JournalStore) {
    use crate::mail::{MailWriting, OfferedReplies, VoiceLearning};

    let m = mail_store(store);
    assert_eq!(m.voice_learning().unwrap(), VoiceLearning::default(), "nothing learned yet");

    let now = Timestamp::now();
    let learned = VoiceLearning {
        notes: "- Says yes in one line.".into(),
        learned_at: Some(now),
        replies_read: 7,
        learned_through: Some(now - SignedDuration::from_hours(3)),
        edited: false,
        offered: vec![OfferedReplies {
            account: AccountId::new(),
            thread: ThreadId::new(),
            message: MailMessageId::new(),
            at: now,
            replies: vec!["Sounds good.".into()],
        }],
    };
    m.put_voice_learning(&learned).unwrap();
    m.put_mail_writing(&MailWriting::default()).unwrap();
    assert_eq!(m.voice_learning().unwrap(), learned, "saving the settings leaves it alone");
    m.put_voice_learning(&VoiceLearning::default()).unwrap();
    assert_eq!(m.voice_learning().unwrap(), VoiceLearning::default(), "replaced, not merged");
}

/// A follow-up names the message it was decided about. It survives what
/// does not answer anybody -- a flag, a draft -- and goes once somebody does;
/// dismissing it keeps the mark, so it is not asked about again.
fn a_follow_up_lasts_until_somebody_answers(store: &dyn JournalStore) {
    use crate::mail::{FollowUp, FollowUpKind, FollowUpMark};

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let drafts = Mailbox::new(account, "Drafts", MailboxRole::Drafts);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&drafts).unwrap();

    let thread_id = ThreadId::new();
    let t0 = Timestamp::now() - SignedDuration::from_hours(5);
    let ask = message(account, thread_id, "Lunch?", "ada@example.com", t0);
    m.ingest(account, vec![IngestMessage { message: ask.clone(), mailbox: inbox.id, uid: 1 }])
        .unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!((thread.follow_up.clone(), thread.follow_up_asked), (None, None));

    let mark = FollowUpMark { message: ask.id, message_count: 1, at: Timestamp::now() };
    let waiting = FollowUp { kind: FollowUpKind::Reply, message: ask.id, since: ask.date };
    assert!(m.set_thread_follow_up(thread_id, mark, Some(waiting.clone())).unwrap());
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.follow_up, Some(waiting.clone()));
    assert_eq!(thread.follow_up_asked, Some(mark));

    m.update_flags(inbox.id, 1, MessageFlags { seen: true, ..Default::default() }).unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.follow_up, Some(waiting.clone()), "reading it");

    // A reply being written, newer than the question, answers nobody yet.
    let mut draft = message(
        account,
        thread_id,
        "Re: Lunch?",
        "me@example.com",
        t0 + SignedDuration::from_hours(1),
    );
    draft.flags.draft = true;
    m.ingest(account, vec![IngestMessage { message: draft, mailbox: drafts.id, uid: 1 }]).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.message_count, 2);
    assert_eq!(thread.follow_up, Some(waiting.clone()), "a draft is not an answer");

    // Dismissed: gone, and the mark stays.
    m.clear_thread_follow_up(thread_id).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.follow_up, None);
    assert_eq!(thread.follow_up_asked, Some(mark));

    // Decided again, then answered: gone.
    let mark = FollowUpMark { message_count: 2, ..mark };
    assert!(m.set_thread_follow_up(thread_id, mark, Some(waiting)).unwrap());
    let reply = message(
        account,
        thread_id,
        "Re: Lunch?",
        "me@example.com",
        t0 + SignedDuration::from_hours(2),
    );
    m.ingest(account, vec![IngestMessage { message: reply, mailbox: inbox.id, uid: 2 }]).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.follow_up, None, "the newest message is not the one it was about");
    assert_eq!(thread.follow_up_asked, Some(mark), "what was asked is still known");

    cleanup_account(store, account);
}

/// An answer about a thread as it was read is not written once another
/// message has arrived: the next pass asks about the thread as it is now.
fn a_follow_up_is_not_written_over_a_thread_that_moved_on(store: &dyn JournalStore) {
    use crate::mail::{FollowUp, FollowUpKind, FollowUpMark};

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let thread_id = ThreadId::new();
    let t0 = Timestamp::now() - SignedDuration::from_hours(5);
    let first = message(account, thread_id, "Contract", "sam@example.com", t0);
    let second = message(
        account,
        thread_id,
        "Re: Contract",
        "sam@example.com",
        t0 + SignedDuration::from_hours(1),
    );
    m.ingest(
        account,
        vec![
            IngestMessage { message: first.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: second, mailbox: inbox.id, uid: 2 },
        ],
    )
    .unwrap();

    let stale = FollowUpMark { message: first.id, message_count: 1, at: Timestamp::now() };
    let about_first = FollowUp { kind: FollowUpKind::Reply, message: first.id, since: first.date };
    assert!(!m.set_thread_follow_up(thread_id, stale, Some(about_first)).unwrap());
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!((thread.follow_up, thread.follow_up_asked), (None, None));
    assert!(
        !m.set_thread_follow_up(ThreadId::new(), stale, None).unwrap(),
        "a thread this store does not have"
    );

    cleanup_account(store, account);
}

/// The count alone does not say a thread is as it was read: a reply sent as
/// its draft is deleted leaves the count where it was. And marking a thread
/// again leaves its follow-up as the store has it -- a dismissal made while
/// the pass was busy is not undone.
fn a_follow_up_needs_the_same_newest_message_not_only_the_same_count(store: &dyn JournalStore) {
    use crate::mail::{FollowUp, FollowUpKind, FollowUpMark};

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let drafts = Mailbox::new(account, "Drafts", MailboxRole::Drafts);
    let sent = Mailbox::new(account, "Sent", MailboxRole::Sent);
    for mailbox in [&inbox, &drafts, &sent] {
        m.put_mailbox(mailbox).unwrap();
    }
    let thread_id = ThreadId::new();
    let t0 = Timestamp::now() - SignedDuration::from_hours(5);
    let ask = message(account, thread_id, "Lunch?", "ada@example.com", t0);
    let mut draft = message(
        account,
        thread_id,
        "Re: Lunch?",
        "me@example.com",
        t0 + SignedDuration::from_hours(1),
    );
    draft.flags.draft = true;
    m.ingest(
        account,
        vec![
            IngestMessage { message: ask.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: draft, mailbox: drafts.id, uid: 1 },
        ],
    )
    .unwrap();
    let mark = FollowUpMark { message: ask.id, message_count: 2, at: Timestamp::now() };
    let waiting = FollowUp { kind: FollowUpKind::Reply, message: ask.id, since: ask.date };

    // Kept as stored by a mark alone: set, then dismissed, then marked again.
    assert!(m.set_thread_follow_up(thread_id, mark, Some(waiting.clone())).unwrap());
    assert!(m.set_thread_follow_up_asked(thread_id, mark).unwrap());
    assert_eq!(m.thread(thread_id).unwrap().0.follow_up, Some(waiting.clone()));
    m.clear_thread_follow_up(thread_id).unwrap();
    assert!(m.set_thread_follow_up_asked(thread_id, mark).unwrap());
    assert_eq!(m.thread(thread_id).unwrap().0.follow_up, None, "still dismissed");

    // The reply is sent and its draft deleted: two messages still.
    m.remove_uids(drafts.id, &[1]).unwrap();
    let reply = message(
        account,
        thread_id,
        "Re: Lunch?",
        "me@example.com",
        t0 + SignedDuration::from_hours(2),
    );
    m.ingest(account, vec![IngestMessage { message: reply, mailbox: sent.id, uid: 1 }]).unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.message_count, 2);
    assert!(!m.set_thread_follow_up(thread_id, mark, Some(waiting)).unwrap());
    assert!(!m.set_thread_follow_up_asked(thread_id, mark).unwrap());
    assert_eq!(m.thread(thread_id).unwrap().0.follow_up, None);

    cleanup_account(store, account);
}

/// [`MailStore::sort_message`] files the message and labels its thread in
/// one go; the label survives what does not change the thread (a flag), and
/// is dropped by what does -- a newer message, or a person filing it.
fn a_sorted_label_lasts_until_the_thread_moves_on(store: &dyn JournalStore) {
    use crate::mail::{Category, SortedAs};

    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let t0 = Timestamp::now() - SignedDuration::from_hours(2);
    let first = message(account, thread_id, "Your order", "shop@example.com", t0);
    m.ingest(account, vec![IngestMessage { message: first.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    assert!(m.sort_message(first.id, Category::Notification, "receipts").unwrap());
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Notification));
    assert_eq!(thread.sorted_as, Some(SortedAs { category: "receipts".into(), message: first.id }));
    assert_eq!(m.get_message(first.id).unwrap().category_source, CategorySource::Model);

    m.update_flags(mailbox.id, 1, MessageFlags { seen: true, ..Default::default() }).unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert!(thread.sorted_as.is_some(), "reading it does not unsort it");

    let second = message(
        account,
        thread_id,
        "Re: Your order",
        "shop@example.com",
        t0 + SignedDuration::from_hours(1),
    );
    m.ingest(account, vec![IngestMessage { message: second.clone(), mailbox: mailbox.id, uid: 2 }])
        .unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.sorted_as, None, "a newer message has not been sorted yet");

    // Sorting an older message labels nothing: the label is the newest's.
    assert!(m.sort_message(first.id, Category::Notification, "receipts").unwrap());
    assert_eq!(m.thread(thread_id).unwrap().0.sorted_as, None);

    assert!(m.sort_message(second.id, Category::Important, "people").unwrap());
    assert_eq!(m.thread(thread_id).unwrap().0.sorted_as.unwrap().category, "people");

    m.set_message_category_with_source(second.id, Category::Priority, CategorySource::Person)
        .unwrap();
    let (thread, _) = m.thread(thread_id).unwrap();
    assert_eq!(thread.category, Some(Category::Priority));
    assert_eq!(thread.sorted_as, None, "a person filed it; the model's label is not theirs");

    assert!(
        !m.sort_message(second.id, Category::Other, "other").unwrap(),
        "a person's own mark is never the model's to replace"
    );
    assert_eq!(m.thread(thread_id).unwrap().0.category, Some(Category::Priority));

    cleanup_account(store, account);
}

/// Regression for "removing a large number of UIDs hits the parameter
/// limit": before the fix, [`MailStore::remove_uids`] built one
/// `uid IN (?2, ?3, ...)` with a parameter per uid, which fails past
/// SQLite's 32,766-parameter limit and Postgres's 65,535 long before
/// 40,000 uids. One thread for the whole batch, deliberately, so the cost
/// this test pays is the removal's own chunking, not a hundred thousand
/// separate `recompute_thread` calls a more realistic (one thread per
/// message) shape would also exercise -- that shape already has its own,
/// `#[ignore]`d benchmark in `jatayu-store-sqlite::mail_scale`.
fn removing_forty_thousand_uids_does_not_hit_the_parameter_limit(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    const N: u32 = 40_000;
    let thread_id = ThreadId::new();
    let base = Timestamp::now();
    let ingest: Vec<IngestMessage> = (0..N)
        .map(|i| {
            let date = base + SignedDuration::from_micros(i64::from(i));
            let msg = message(account, thread_id, "bulk", &format!("sender{i}@example.com"), date);
            IngestMessage { message: msg, mailbox: mailbox.id, uid: i + 1 }
        })
        .collect();
    m.ingest(account, ingest).unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.message_count, N);

    let uids: Vec<u32> = (1..=N).collect();
    let removed = m.remove_uids(mailbox.id, &uids).unwrap();
    assert_eq!(removed.len(), N as usize, "every message was filed nowhere else");
    assert!(m.thread(thread_id).is_err(), "the thread must be gone with its last message");

    cleanup_account(store, account);
}

/// The same regression as just above, for [`MailStore::delete_mailbox`]'s
/// own `uid IN (...)` path through [`MailStore::remove_uids`]'s shared
/// implementation.
fn deleting_a_mailbox_with_forty_thousand_messages_does_not_hit_the_parameter_limit(
    store: &dyn JournalStore,
) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    const N: u32 = 40_000;
    let thread_id = ThreadId::new();
    let base = Timestamp::now();
    let ingest: Vec<IngestMessage> = (0..N)
        .map(|i| {
            let date = base + SignedDuration::from_micros(i64::from(i));
            let msg = message(account, thread_id, "bulk", &format!("sender{i}@example.com"), date);
            IngestMessage { message: msg, mailbox: mailbox.id, uid: i + 1 }
        })
        .collect();
    m.ingest(account, ingest).unwrap();

    let removed = m.delete_mailbox(mailbox.id).unwrap();
    assert_eq!(removed.len(), N as usize);
    assert!(m.list_mailboxes(account).unwrap().is_empty());
    assert!(m.thread(thread_id).is_err());

    cleanup_account(store, account);
}

/// Regression for "archiving a thread doesn't survive a flag change":
/// [`MailStore::hide_thread_from_mailbox`]'s marker must stop the
/// per-thread `thread_mailboxes` recompute every ingest, flag and label
/// write ends in from rebuilding the row it just deleted. `message_mailboxes`
/// itself must *not* be touched: the outbox executor still needs the
/// durable `(mailbox, uid)` to resolve the op against once it actually runs
/// (see `jatayu_service::mail::outbox::VaultLookups` and
/// `jatayu_mail::outbox::archive`), which is why this is a marker
/// suppressing a rebuild, not a second deletion.
fn archiving_survives_a_later_flag_change(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "archive me", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: 7 }])
        .unwrap();

    m.hide_thread_from_mailbox(thread_id, inbox.id).unwrap();
    assert!(
        m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap().threads.is_empty(),
        "archiving hides the thread from the inbox list"
    );
    assert!(
        m.message_by_uid(inbox.id, 7).unwrap().is_some(),
        "the durable mailbox membership must survive the hide -- the outbox executor \
         still needs it to resolve where on the server to act"
    );
    assert!(
        m.message_locations(msg.id).unwrap().contains(&(inbox.id, 7)),
        "and must still be resolvable by (mailbox, uid) for exactly that reason"
    );

    // Star it -- an ordinary flag change, Gmail's own "archive, then star"
    // sequence this regression is named for.
    let mut flags = msg.flags;
    flags.flagged = true;
    m.set_message_flags(msg.id, flags).unwrap();

    assert!(
        m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap().threads.is_empty(),
        "a later flag change must not bring an archived thread back to the inbox"
    );

    cleanup_account(store, account);
}

/// Regression for the same finding's other half: a permanently failed
/// archive's revert must bring the thread back to the mailbox it was hidden
/// from -- clearing [`MailStore::hide_thread_from_mailbox`]'s marker and
/// recomputing from a `message_mailboxes` mapping that was never touched,
/// so the uid a revert needs is exactly the one still there.
fn a_reverted_archive_restores_uid_membership(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "archive then revert", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: 9 }])
        .unwrap();

    m.hide_thread_from_mailbox(thread_id, inbox.id).unwrap();
    assert!(
        m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap().threads.is_empty(),
        "hidden ahead of the revert"
    );

    // The outbox's own revert path, on a permanent failure: exactly
    // `Vault::revert_thread_op`'s `RestoreMailboxes` arm.
    m.restore_thread_mailboxes(thread_id).unwrap();

    let restored =
        m.message_by_uid(inbox.id, 9).unwrap().expect("the uid membership must still be there");
    assert_eq!(restored.id, msg.id);
    let page = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(page.threads.len(), 1, "the thread must be back in the inbox list");
    assert_eq!(page.threads[0].id, thread_id);

    cleanup_account(store, account);
}

/// Regression for "removed messages are never marked dead in the pack
/// store": [`MailStore::remove_uids`] must hand back the pack address of
/// every message it made genuinely dead, and must not hand back one that is
/// still filed under a different mailbox -- a Gmail label removed while
/// another still holds the same physical message is not dead.
fn remove_uids_returns_pack_refs_only_for_genuinely_dead_messages(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let label = Mailbox::new(account, "Work", MailboxRole::Other);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&label).unwrap();

    let mut solo = message(account, ThreadId::new(), "solo", "a@example.com", Timestamp::now());
    solo.pack =
        MailPackRef { account: account.to_string(), pack: PackId::new(), offset: 128, len: 512 };
    let mut shared = message(account, ThreadId::new(), "shared", "b@example.com", Timestamp::now());
    shared.pack =
        MailPackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 256 };

    m.ingest(
        account,
        vec![
            IngestMessage { message: solo.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: shared.clone(), mailbox: inbox.id, uid: 2 },
            IngestMessage { message: shared.clone(), mailbox: label.id, uid: 2 },
        ],
    )
    .unwrap();

    // The shared message loses only one of its two mailboxes: not dead.
    let removed = m.remove_uids(inbox.id, &[2]).unwrap();
    assert!(
        removed.is_empty(),
        "a message still filed under another mailbox must not be reported dead"
    );
    assert!(m.message_by_uid(label.id, 2).unwrap().is_some(), "its other membership must survive");

    // The solo message loses its only mailbox: genuinely dead.
    let removed = m.remove_uids(inbox.id, &[1]).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].0, solo.id);
    assert_eq!(removed[0].1, solo.pack);

    cleanup_account(store, account);
}

/// [`MailStore::delete_mailbox`] shares [`MailStore::remove_uids`]'s own
/// "dead" contract -- see the regression just above -- for a mailbox
/// deleted whole rather than uid by uid.
fn deleting_a_mailbox_returns_pack_refs_for_its_dead_messages(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let mut msg =
        message(account, thread_id, "gone with the mailbox", "a@example.com", Timestamp::now());
    msg.pack =
        MailPackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 64 };
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    let removed = m.delete_mailbox(mailbox.id).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].0, msg.id);
    assert_eq!(removed[0].1, msg.pack);
    assert!(m.list_mailboxes(account).unwrap().is_empty());
    assert!(m.thread(thread_id).is_err(), "the thread must not survive its only mailbox going");

    cleanup_account(store, account);
}

/// Not part of [`run_mail_suite`], for the reason
/// [`library::garbage_collection_keeps_library_covers`](super::library::garbage_collection_keeps_library_covers)
/// is not part of the library suite: it is a question about the *journal*
/// store's [`JournalStore::collect_garbage`], not about mail's own trait.
/// See [`crate::mail::PartRef::blob`] and `MailStore::attachment_blob_refs`
/// for the walk this exercises.
pub(super) fn garbage_collection_learns_about_mail_attachments(store: &dyn JournalStore) {
    let Some(m) = store.mail() else { return };

    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();
    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "attachment", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();

    let attached = store.put_blob(b"a photograph nobody has opened yet").unwrap();
    let orphan = store.put_blob(b"nobody's attachment").unwrap();

    let body = Body {
        message_id: msg.id,
        html_sanitised: String::new(),
        text: "see attached".into(),
        quoted_ranges: Vec::new(),
        signature_range: None,
        parts: vec![PartRef {
            cid: None,
            filename: Some("photo.jpg".into()),
            mime_type: "image/jpeg".into(),
            size: 13,
            blob: Some(attached),
            attached: false,
        }],
        remote_images: Vec::new(),
    };
    m.put_body(&body).unwrap();

    let removed = store.collect_garbage(std::time::Duration::ZERO).unwrap();
    assert_eq!(removed, 1, "exactly the unreferenced blob should be collected");
    assert!(
        store.has_blob(attached).unwrap(),
        "an attachment a body still names is a live reference"
    );
    assert!(!store.has_blob(orphan).unwrap());

    // ...and it stops being one when the body goes -- via the account
    // cascade, the only way a body is removed today.
    store.accounts().unwrap().delete_account(account).unwrap();
    assert_eq!(store.collect_garbage(std::time::Duration::ZERO).unwrap(), 1);
    assert!(!store.has_blob(attached).unwrap(), "an attachment nothing points at is collectable");

    garbage_collection_keeps_what_a_draft_holds(store);
}

/// A draft holds its attachments and the pictures pasted into its body by
/// nothing but its own record, and one scheduled for Monday is written on
/// Friday: the collector's day of grace is not what keeps them. Run with a
/// grace of nothing, so only the reference walk is being asked.
fn garbage_collection_keeps_what_a_draft_holds(store: &dyn JournalStore) {
    use crate::mail::DraftAttachment;
    let m = mail_store(store);

    let account = AccountId::new();
    let attached = store.put_blob(b"a contract waiting to be sent").unwrap();
    let pasted = store.put_blob(b"a screenshot pasted into the body").unwrap();
    let orphan = store.put_blob(b"a blob nothing holds").unwrap();

    let mut draft = Draft::new(account, "me@example.com", Origin::Person);
    draft.attachments = vec![DraftAttachment {
        blob: attached,
        filename: "contract.pdf".into(),
        mime_type: "application/pdf".into(),
    }];
    draft.body_html =
        format!("<p>see below</p><img src=\"jatayu://blob/x\" data-blob=\"{pasted}\">");
    m.put_draft(&draft).unwrap();

    let removed = store.collect_garbage(std::time::Duration::ZERO).unwrap();
    assert_eq!(removed, 1, "only the blob nothing holds");
    assert!(store.has_blob(attached).unwrap(), "a draft's attachment is a live reference");
    assert!(store.has_blob(pasted).unwrap(), "a picture pasted into a draft is a live reference");
    assert!(!store.has_blob(orphan).unwrap());

    // The same for one that is queued to send, which is the state a
    // send-later message waits in.
    draft.state = crate::mail::DraftState::Queued { op: crate::id::OpId::new() };
    m.put_draft(&draft).unwrap();
    assert_eq!(store.collect_garbage(std::time::Duration::ZERO).unwrap(), 0);
    assert!(store.has_blob(attached).unwrap() && store.has_blob(pasted).unwrap());

    // ...and they are collectable once the draft is gone.
    m.delete_draft(draft.id).unwrap();
    assert_eq!(store.collect_garbage(std::time::Duration::ZERO).unwrap(), 2);
    assert!(!store.has_blob(attached).unwrap());
    assert!(!store.has_blob(pasted).unwrap());
}

/// An archived thread that receives a reply in the Inbox is shown there
/// again: the hide covered the messages it was asked for, not the
/// conversation for ever.
fn a_reply_to_an_archived_thread_brings_it_back(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let thread_id = ThreadId::new();
    let first = message(account, thread_id, "Plans", "dana@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: first, mailbox: inbox.id, uid: 1 }]).unwrap();
    m.hide_thread_from_mailbox(thread_id, inbox.id).unwrap();
    assert!(inbox_threads(m, inbox.id).is_empty(), "archived");

    let reply = message(account, thread_id, "Re: Plans", "dana@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: reply, mailbox: inbox.id, uid: 2 }]).unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![thread_id], "the reply brings it back");
}

/// A thread's place in a list is the newest of what is filed there and what the
/// person sent in it: a reply lands only in Sent and still moves it up. Anything
/// else filed elsewhere does not, or autosaving a draft would reorder the Inbox.
fn a_reply_of_your_own_moves_a_thread_up_the_list(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let label = Mailbox::new(account, "Work", MailboxRole::Other);
    let sent = Mailbox::new(account, "Sent", MailboxRole::Sent);
    let drafts = Mailbox::new(account, "Drafts", MailboxRole::Drafts);
    let archive = Mailbox::new(account, "Archive", MailboxRole::Archive);
    for mailbox in [&inbox, &label, &sent, &drafts, &archive] {
        m.put_mailbox(mailbox).unwrap();
    }
    let start = Timestamp::from_second(1_790_000_000).unwrap();
    let hours = |n: i64| start + SignedDuration::from_hours(n);
    let (answered, other) = (ThreadId::new(), ThreadId::new());
    let them = "dana@example.com";

    let arrived = message(account, answered, "Older", them, hours(0));
    let newer = message(account, other, "Newer", them, hours(1));
    m.ingest(
        account,
        vec![
            IngestMessage { message: arrived.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: newer.clone(), mailbox: inbox.id, uid: 2 },
            IngestMessage { message: arrived, mailbox: label.id, uid: 1 },
            IngestMessage { message: newer, mailbox: label.id, uid: 2 },
        ],
    )
    .unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![other, answered], "as they arrived");

    let reply = message(account, answered, "Re: Older", "me@example.com", hours(2));
    m.ingest(account, vec![IngestMessage { message: reply.clone(), mailbox: sent.id, uid: 1 }])
        .unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![answered, other], "the reply moves it up");
    assert_eq!(inbox_threads(m, label.id), vec![answered, other], "in every list it is filed in");

    let draft = message(account, other, "Re: Newer", "me@example.com", hours(3));
    let archived = message(account, other, "Re: Newer", them, hours(4));
    m.ingest(
        account,
        vec![
            IngestMessage { message: draft, mailbox: drafts.id, uid: 1 },
            IngestMessage { message: archived, mailbox: archive.id, uid: 1 },
        ],
    )
    .unwrap();
    assert_eq!(
        inbox_threads(m, inbox.id),
        vec![answered, other],
        "a draft or mail filed only in Archive leaves it where it is"
    );

    // A row says the date it is listed by; the thread's own is still its newest.
    let listed_at = |thread: ThreadId| {
        let page = m.list_threads(inbox.id, &ThreadFilter::default(), None, 50).unwrap();
        page.threads.iter().find(|t| t.id == thread).unwrap().last_date
    };
    assert_eq!(listed_at(answered), hours(2));
    assert_eq!(listed_at(other), hours(1));
    assert_eq!(m.thread(other).unwrap().0.last_date, hours(4));

    let answer = message(account, other, "Re: Newer", them, hours(5));
    m.ingest(account, vec![IngestMessage { message: answer, mailbox: inbox.id, uid: 3 }]).unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![other, answered], "a later arrival overtakes it");

    m.remove_uids(inbox.id, &[3]).unwrap();
    assert_eq!(
        inbox_threads(m, inbox.id),
        vec![answered, other],
        "the arrival gone, the reply leads"
    );

    // Sent forgotten by a `UIDVALIDITY` change, and synced again under new uids.
    m.reset_mailbox(sent.id).unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![other, answered], "no reply on file for now");
    m.ingest(account, vec![IngestMessage { message: reply, mailbox: sent.id, uid: 7 }]).unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![answered, other], "filed again, back up");

    m.remove_uids(sent.id, &[7]).unwrap();
    assert_eq!(
        inbox_threads(m, inbox.id),
        vec![other, answered],
        "the reply gone, as they arrived"
    );

    cleanup_account(store, account);
}

/// What is in Trash or Spam, or a draft, keeps to its own dates: a reply says
/// nothing new about any of them.
fn a_reply_does_not_move_a_thread_up_trash_spam_or_drafts(store: &dyn JournalStore) {
    let m = mail_store(store);
    for role in [MailboxRole::Trash, MailboxRole::Spam, MailboxRole::Drafts] {
        let account = AccountId::new();
        let listed = Mailbox::new(account, role.as_str(), role);
        let sent = Mailbox::new(account, "Sent", MailboxRole::Sent);
        m.put_mailbox(&listed).unwrap();
        m.put_mailbox(&sent).unwrap();
        let start = Timestamp::from_second(1_790_000_000).unwrap();
        let hours = |n: i64| start + SignedDuration::from_hours(n);
        let (answered, other) = (ThreadId::new(), ThreadId::new());
        let older = message(account, answered, "Older", "a@example.com", hours(0));
        let newer = message(account, other, "Newer", "a@example.com", hours(1));
        let reply = message(account, answered, "Re: Older", "me@example.com", hours(2));
        m.ingest(
            account,
            vec![
                IngestMessage { message: older, mailbox: listed.id, uid: 1 },
                IngestMessage { message: newer, mailbox: listed.id, uid: 2 },
                IngestMessage { message: reply, mailbox: sent.id, uid: 1 },
            ],
        )
        .unwrap();
        assert_eq!(inbox_threads(m, listed.id), vec![other, answered], "{}", role.as_str());
        cleanup_account(store, account);
    }
}

/// Once sync removes the thread's membership in the mailbox it was hidden
/// from -- the server move landed -- a later message arriving there is shown,
/// because no marker is left to hide it.
fn a_landed_archive_leaves_no_marker_behind(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let thread_id = ThreadId::new();
    let first = message(account, thread_id, "Plans", "dana@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: first.clone(), mailbox: inbox.id, uid: 1 }])
        .unwrap();
    m.hide_thread_from_mailbox(thread_id, inbox.id).unwrap();
    // The archive reached the server; sync sees uid 1 vanish from the Inbox.
    m.remove_uids(inbox.id, &[1]).unwrap();
    // Re-filed later under a new uid, as a person moving it back would.
    m.ingest(account, vec![IngestMessage { message: first, mailbox: inbox.id, uid: 7 }]).unwrap();
    assert_eq!(inbox_threads(m, inbox.id), vec![thread_id]);
}

/// A message's `snippet` is empty until the body pass sets it -- `message()`
/// builds one with `snippet: String::new()`, standing in for the headers-only
/// row `sync_headers` first ingests. Re-ingesting the same message with its
/// snippet filled in, the way `bodies_pass`'s own `process_body` does once a
/// body has been parsed, is what `Thread::snippet` must pick up: `ingest`
/// hands the freshly written `Message` back to `recompute_thread` as a hint,
/// so this proves the body pass reaches a thread's own row without a second,
/// dedicated write.
fn a_snippet_appears_once_the_body_lands(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let mut msg = message(account, thread_id, "Hello", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.snippet, "", "no body yet");

    msg.snippet = "Just checking in about tomorrow".into();
    m.ingest(account, vec![IngestMessage { message: msg, mailbox: mailbox.id, uid: 1 }]).unwrap();
    assert_eq!(m.thread(thread_id).unwrap().0.snippet, "Just checking in about tomorrow");

    cleanup_account(store, account);
}

/// [`MailStore::set_message_flags`] flagging, then unflagging, a message is
/// what a star/unstar click does optimistically -- see
/// `crate::mail::outbox::apply_optimistic`. `Thread::starred` must follow
/// both moves, immediately, since that is what lets a star show on the row
/// before the outbox op has reached a server at all.
fn star_then_unstar_updates_the_thread(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let msg = message(account, thread_id, "Star me", "a@example.com", Timestamp::now());
    m.ingest(account, vec![IngestMessage { message: msg.clone(), mailbox: mailbox.id, uid: 1 }])
        .unwrap();
    assert!(!m.thread(thread_id).unwrap().0.starred, "not starred yet");

    let mut flags = msg.flags;
    flags.flagged = true;
    m.set_message_flags(msg.id, flags).unwrap();
    assert!(m.thread(thread_id).unwrap().0.starred, "starring flags the thread");

    flags.flagged = false;
    m.set_message_flags(msg.id, flags).unwrap();
    assert!(!m.thread(thread_id).unwrap().0.starred, "unstarring clears it again");

    cleanup_account(store, account);
}

/// A message ingested with [`Message::has_attachments`] set is what the body
/// pass writes once `process_body` has found a part disposed as an
/// attachment -- `Thread::has_attachments` must mirror it the same way
/// `Thread::starred` mirrors a flag.
fn an_attachment_flags_the_thread(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let mut msg = message(account, thread_id, "See attached", "a@example.com", Timestamp::now());
    msg.has_attachments = true;
    m.ingest(account, vec![IngestMessage { message: msg, mailbox: mailbox.id, uid: 1 }]).unwrap();

    assert!(m.thread(thread_id).unwrap().0.has_attachments);

    cleanup_account(store, account);
}

/// The list's Starred and Attachments filters answer what a row's own marks
/// say: true when *any* message in the thread is, the newest or not, wherever
/// it is filed -- [`Thread::starred`] and [`Thread::has_attachments`], never
/// a second opinion of their own. They also combine with the rest of the
/// filter, and page like any other list.
fn a_thread_list_can_keep_to_starred_threads_or_those_with_an_attachment(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let archive = Mailbox::new(account, "Archive", MailboxRole::Archive);
    for mailbox in [&inbox, &archive] {
        m.put_mailbox(mailbox).unwrap();
    }
    let t0 = Timestamp::from_second(1_790_000_000).unwrap();
    let at = |hours: i64| t0 + SignedDuration::from_hours(hours);

    let (plain, starred, attached, both) =
        (ThreadId::new(), ThreadId::new(), ThreadId::new(), ThreadId::new());
    let plain_msg = message(account, plain, "plain", "a@example.com", at(0));

    // The star is on the older message, and the newer one is filed elsewhere.
    let star_old = message(account, starred, "starred", "b@example.com", at(1));
    let star_new = message(account, starred, "Re: starred", "b@example.com", at(2));

    let mut attached_msg = message(account, attached, "attached", "c@example.com", at(3));
    attached_msg.has_attachments = true;

    let mut both_msg = message(account, both, "both", "d@example.com", at(4));
    both_msg.has_attachments = true;

    m.ingest(
        account,
        vec![
            IngestMessage { message: plain_msg, mailbox: inbox.id, uid: 1 },
            IngestMessage { message: star_old.clone(), mailbox: archive.id, uid: 1 },
            IngestMessage { message: star_new, mailbox: inbox.id, uid: 2 },
            IngestMessage { message: attached_msg, mailbox: inbox.id, uid: 3 },
            IngestMessage { message: both_msg.clone(), mailbox: inbox.id, uid: 4 },
        ],
    )
    .unwrap();
    for msg in [&star_old, &both_msg] {
        let mut flags = msg.flags;
        flags.flagged = true;
        m.set_message_flags(msg.id, flags).unwrap();
    }

    let listed = |filter: &ThreadFilter| -> Vec<ThreadId> {
        m.list_threads(inbox.id, filter, None, 50).unwrap().threads.iter().map(|t| t.id).collect()
    };
    let starred_only = ThreadFilter { starred: Some(true), ..Default::default() };
    let attached_only = ThreadFilter { has_attachments: Some(true), ..Default::default() };

    assert_eq!(listed(&ThreadFilter::default()), vec![both, attached, starred, plain]);
    assert_eq!(listed(&starred_only), vec![both, starred], "the older message's star counts");
    assert_eq!(listed(&attached_only), vec![both, attached]);
    assert_eq!(
        listed(&ThreadFilter { starred: Some(true), has_attachments: Some(true), ..attached_only }),
        vec![both],
        "the two together are an AND, as every field of a filter is"
    );
    assert_eq!(
        listed(&ThreadFilter { starred: Some(false), ..Default::default() }),
        vec![attached, plain]
    );
    assert_eq!(
        listed(&ThreadFilter { has_attachments: Some(false), ..Default::default() }),
        vec![starred, plain]
    );

    // Each row says the same as the filter that found it.
    for t in m.list_threads(inbox.id, &starred_only, None, 50).unwrap().threads {
        assert!(t.starred, "a starred row carries its star");
    }

    // Across mailboxes, and across pages.
    let across = m.list_threads_across(&[inbox.id, archive.id], &starred_only, None, 1).unwrap();
    assert_eq!(across.threads.iter().map(|t| t.id).collect::<Vec<_>>(), vec![both]);
    let rest = m
        .list_threads_across(
            &[inbox.id, archive.id],
            &starred_only,
            across.next_cursor.as_deref(),
            50,
        )
        .unwrap();
    assert_eq!(
        rest.threads.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![starred],
        "the thread filed in both mailboxes is listed once on this page"
    );

    // Unstarring takes it straight out: nothing is cached anywhere.
    let mut flags = both_msg.flags;
    flags.flagged = false;
    m.set_message_flags(both_msg.id, flags).unwrap();
    assert_eq!(listed(&starred_only), vec![starred]);

    cleanup_account(store, account);
}

/// What those two filters read is a copy, kept on the rows a list pages over,
/// so everything that can change what a thread's own marks say has to reach
/// it: a message arriving in another mailbox, one leaving, and a new mailbox
/// joining a thread that already carries a mark.
fn the_starred_and_attachment_filters_follow_every_change_to_a_thread(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let label = Mailbox::new(account, "Label", MailboxRole::Other);
    for mailbox in [&inbox, &label] {
        m.put_mailbox(mailbox).unwrap();
    }
    let t0 = Timestamp::from_second(1_790_000_000).unwrap();
    let at = |hours: i64| t0 + SignedDuration::from_hours(hours);
    let starred = ThreadFilter { starred: Some(true), ..Default::default() };
    let attached = ThreadFilter { has_attachments: Some(true), ..Default::default() };
    let listed = |mailbox: MailboxId, filter: &ThreadFilter| -> Vec<ThreadId> {
        m.list_threads(mailbox, filter, None, 50).unwrap().threads.iter().map(|t| t.id).collect()
    };

    let thread = ThreadId::new();
    let first = message(account, thread, "first", "a@example.com", at(0));
    m.ingest(account, vec![IngestMessage { message: first.clone(), mailbox: inbox.id, uid: 1 }])
        .unwrap();
    assert!(listed(inbox.id, &starred).is_empty());
    assert!(listed(inbox.id, &attached).is_empty());

    // An attachment arriving on a later message, filed elsewhere, marks the
    // thread's row in the mailbox that message is not in.
    let mut second = message(account, thread, "second", "a@example.com", at(1));
    second.has_attachments = true;
    m.ingest(account, vec![IngestMessage { message: second.clone(), mailbox: label.id, uid: 1 }])
        .unwrap();
    assert_eq!(listed(inbox.id, &attached), vec![thread]);
    assert_eq!(listed(label.id, &attached), vec![thread], "and its new row there");

    // A star set in one mailbox reads in both.
    let mut flags = first.flags;
    flags.flagged = true;
    m.set_message_flags(first.id, flags).unwrap();
    assert_eq!(listed(inbox.id, &starred), vec![thread]);
    assert_eq!(listed(label.id, &starred), vec![thread]);

    // The message with the attachment goes: the mark goes with it.
    m.remove_uids(label.id, &[1]).unwrap();
    assert!(listed(inbox.id, &attached).is_empty(), "nothing in the thread has one now");
    assert_eq!(listed(inbox.id, &starred), vec![thread], "the star is on another message");

    // Hidden by an optimistic archive and restored: rebuilt with its marks.
    m.hide_thread_from_mailbox(thread, inbox.id).unwrap();
    assert!(listed(inbox.id, &starred).is_empty());
    m.restore_thread_mailboxes(thread).unwrap();
    assert_eq!(listed(inbox.id, &starred), vec![thread]);

    cleanup_account(store, account);
}

/// A row held on to by id, asked about without paging through the mailbox to
/// look for it: what the list does when a filter has hidden a thread and it
/// needs to know whether the thread is still there at all.
fn threads_can_be_asked_about_by_id(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let archive = Mailbox::new(account, "Archive", MailboxRole::Archive);
    for mailbox in [&inbox, &archive] {
        m.put_mailbox(mailbox).unwrap();
    }
    let t0 = Timestamp::from_second(1_790_000_000).unwrap();
    let (kept, moved, snoozed) = (ThreadId::new(), ThreadId::new(), ThreadId::new());
    let keeping = message(account, kept, "kept", "a@example.com", t0);
    let moving = message(account, moved, "moved", "b@example.com", t0);
    let snoozing = message(account, snoozed, "snoozed", "c@example.com", t0);
    m.ingest(
        account,
        vec![
            IngestMessage { message: keeping, mailbox: inbox.id, uid: 1 },
            IngestMessage { message: moving, mailbox: archive.id, uid: 1 },
            IngestMessage { message: snoozing, mailbox: inbox.id, uid: 2 },
        ],
    )
    .unwrap();
    m.set_thread_snoozed_until(snoozed, Some(t0 + SignedDuration::from_hours(24))).unwrap();

    let sorted = |mut ids: Vec<ThreadId>| {
        ids.sort_by_key(|t| t.to_string());
        ids
    };
    let everything = [kept, moved, snoozed, ThreadId::new()];
    let awake = ThreadFilter { snoozed: Some(false), ..Default::default() };

    assert_eq!(
        sorted(m.threads_listed(&[inbox.id], &ThreadFilter::default(), &everything).unwrap()),
        sorted(vec![kept, snoozed]),
        "filed in another mailbox, or unknown altogether, is not listed here"
    );
    assert_eq!(
        m.threads_listed(&[inbox.id], &awake, &everything).unwrap(),
        vec![kept],
        "the filter applies"
    );
    assert_eq!(
        sorted(m.threads_listed(&[inbox.id, archive.id], &awake, &everything).unwrap()),
        sorted(vec![kept, moved]),
        "across mailboxes"
    );
    assert!(m.threads_listed(&[], &awake, &everything).unwrap().is_empty());
    assert!(m.threads_listed(&[inbox.id], &awake, &[]).unwrap().is_empty());

    cleanup_account(store, account);
}

/// Removing the one starred message in a thread must clear
/// [`Thread::starred`] -- a stale `true` left behind by a removal that never
/// re-aggregated would show a star nothing in the thread justifies any more.
fn removing_the_only_starred_message_clears_starred(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let mailbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let starred = message(account, thread_id, "Starred", "a@example.com", Timestamp::now());
    let plain = message(account, thread_id, "Plain", "b@example.com", Timestamp::now());
    m.ingest(
        account,
        vec![
            IngestMessage { message: starred.clone(), mailbox: mailbox.id, uid: 1 },
            IngestMessage { message: plain, mailbox: mailbox.id, uid: 2 },
        ],
    )
    .unwrap();

    let mut flags = starred.flags;
    flags.flagged = true;
    m.set_message_flags(starred.id, flags).unwrap();
    assert!(m.thread(thread_id).unwrap().0.starred);

    m.remove_uids(mailbox.id, &[1]).unwrap();
    assert!(!m.thread(thread_id).unwrap().0.starred, "the only starred message is gone");

    cleanup_account(store, account);
}

fn inbox_threads(m: &dyn MailStore, mailbox: MailboxId) -> Vec<ThreadId> {
    m.list_threads(mailbox, &ThreadFilter::default(), None, 50)
        .unwrap()
        .threads
        .into_iter()
        .map(|t| t.id)
        .collect()
}

fn messages_filed_in_leaves_out_what_a_thread_holds_elsewhere(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let archive = Mailbox::new(account, "Archive", MailboxRole::Archive);
    for mailbox in [&inbox, &archive] {
        m.put_mailbox(mailbox).unwrap();
    }
    let t0 = Timestamp::from_second(1_790_000_000).unwrap();
    let at = |hours: i64| t0 + SignedDuration::from_hours(hours);

    let (asked, not_asked) = (ThreadId::new(), ThreadId::new());
    let archived = message(account, asked, "question", "a@example.com", at(0));
    let reply = message(account, asked, "Re: question", "b@example.com", at(1));
    let both = message(account, asked, "Re: question", "c@example.com", at(2));
    let unasked = message(account, not_asked, "unasked", "d@example.com", at(3));
    // Six hundred threads more, past one chunk of ids.
    let many: Vec<Message> = (0..600)
        .map(|i| message(account, ThreadId::new(), "many", "e@example.com", at(10 + i)))
        .collect();
    let mut ingest = vec![
        IngestMessage { message: archived.clone(), mailbox: archive.id, uid: 1 },
        IngestMessage { message: reply.clone(), mailbox: inbox.id, uid: 1 },
        IngestMessage { message: both.clone(), mailbox: inbox.id, uid: 2 },
        IngestMessage { message: both.clone(), mailbox: archive.id, uid: 2 },
        IngestMessage { message: unasked, mailbox: inbox.id, uid: 3 },
    ];
    for (uid, message) in (4..).zip(&many) {
        ingest.push(IngestMessage { message: message.clone(), mailbox: inbox.id, uid });
    }
    m.ingest(account, ingest).unwrap();

    let ids = |mailbox: MailboxId, threads: &[ThreadId]| -> Vec<MailMessageId> {
        m.messages_filed_in(mailbox, threads).unwrap().into_iter().map(|msg| msg.id).collect()
    };
    assert_eq!(
        ids(inbox.id, &[asked, ThreadId::new()]),
        vec![reply.id, both.id],
        "oldest first, once each, what is filed elsewhere left out"
    );
    assert_eq!(ids(archive.id, &[asked]), vec![archived.id, both.id]);
    assert!(ids(inbox.id, &[]).is_empty());
    let every: Vec<ThreadId> = many.iter().map(|msg| msg.thread_id).collect();
    assert_eq!(
        ids(inbox.id, &every),
        many.iter().map(|msg| msg.id).collect::<Vec<_>>(),
        "more threads than one chunk"
    );

    cleanup_account(store, account);
}

fn uids_filed_without_asks_of_the_message_not_of_the_uid(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let all = Mailbox::new(account, "All Mail", MailboxRole::All);
    let label = Mailbox::new(account, "Travel", MailboxRole::Other);
    for mailbox in [&all, &label] {
        m.put_mailbox(mailbox).unwrap();
    }
    let at = Timestamp::from_second(1_790_000_000).unwrap();
    let mail = |subject| message(account, ThreadId::new(), subject, "a@example.com", at);
    let (same, different, gone, elsewhere) =
        (mail("same"), mail("different"), mail("gone"), mail("elsewhere"));
    let filing = |message: &Message, mailbox: &Mailbox, uid| IngestMessage {
        message: message.clone(),
        mailbox: mailbox.id,
        uid,
    };
    m.ingest(
        account,
        vec![
            filing(&same, &all, 1),
            filing(&same, &label, 1),
            // One message, under a uid of its own in each.
            filing(&different, &all, 2),
            filing(&different, &label, 3),
            filing(&gone, &label, 4),
            // All Mail's uid 5 is another message's altogether.
            filing(&elsewhere, &all, 5),
            filing(&gone, &label, 5),
        ],
    )
    .unwrap();

    let mut uids = m.uids_filed_without(label.id, all.id).unwrap();
    uids.sort_unstable();
    assert_eq!(uids, [5], "only the message All Mail does not hold, under the uid it last had");
    assert!(m.uids_filed_without(all.id, all.id).unwrap().is_empty());

    cleanup_account(store, account);
}

fn a_thread_list_can_keep_to_threads_with_nothing_newer_than_a_date(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let sent = Mailbox::new(account, "Sent", MailboxRole::Sent);
    for mailbox in [&inbox, &sent] {
        m.put_mailbox(mailbox).unwrap();
    }
    let t0 = Timestamp::from_second(1_790_000_000).unwrap();
    let at = |hours: i64| t0 + SignedDuration::from_hours(hours);

    // Old in the Inbox, but answered later from Sent: not old as a whole.
    let (answered, quiet) = (ThreadId::new(), ThreadId::new());
    let asked = message(account, answered, "asked", "a@example.com", at(0));
    let answer = message(account, answered, "Re: asked", "me@example.com", at(10));
    let left = message(account, quiet, "left", "b@example.com", at(5));
    m.ingest(
        account,
        vec![
            IngestMessage { message: asked, mailbox: inbox.id, uid: 1 },
            IngestMessage { message: answer, mailbox: sent.id, uid: 1 },
            IngestMessage { message: left, mailbox: inbox.id, uid: 2 },
        ],
    )
    .unwrap();

    let listed = |before: i64| -> Vec<ThreadId> {
        let filter = ThreadFilter { last_before: Some(at(before)), ..Default::default() };
        m.list_threads(inbox.id, &filter, None, 50).unwrap().threads.iter().map(|t| t.id).collect()
    };
    assert_eq!(listed(8), vec![quiet], "the answered thread's newest message is in Sent, later");
    assert_eq!(listed(5), Vec::<ThreadId>::new(), "before, not at");
    assert_eq!(
        listed(11),
        vec![answered, quiet],
        "in the Inbox's own order, the answered thread placed by its answer"
    );

    cleanup_account(store, account);
}

/// `listed_messages_in` names, by id, what each listed thread has in the
/// one mailbox -- not what it has elsewhere, and nothing of a thread already
/// hidden there -- and `hide_and_enqueue` hides and queues a batch at once.
fn deleting_forever_names_what_is_listed_and_hides_it_in_one_go(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let trash = Mailbox::new(account, "Trash", MailboxRole::Trash);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&trash).unwrap();

    let now = Timestamp::now();
    let split = ThreadId::new();
    let trashed = message(account, split, "Split", "a@example.com", now);
    let kept = message(account, split, "Re: Split", "b@example.com", now);
    let alone_thread = ThreadId::new();
    let alone = message(account, alone_thread, "Alone", "c@example.com", now);
    let hidden_thread = ThreadId::new();
    let hidden = message(account, hidden_thread, "Hidden", "d@example.com", now);
    m.ingest(
        account,
        vec![
            IngestMessage { message: trashed.clone(), mailbox: trash.id, uid: 1 },
            IngestMessage { message: kept.clone(), mailbox: inbox.id, uid: 1 },
            IngestMessage { message: alone.clone(), mailbox: trash.id, uid: 2 },
            IngestMessage { message: hidden.clone(), mailbox: trash.id, uid: 3 },
        ],
    )
    .unwrap();
    m.hide_thread_from_mailbox(hidden_thread, trash.id).unwrap();

    let mut all = m.listed_messages_in(trash.id, None).unwrap();
    all.sort();
    let mut expected = vec![(split, trashed.id), (alone_thread, alone.id)];
    expected.sort();
    assert_eq!(all, expected, "Trash's own copies, of the threads still listed there");
    let some = m.listed_messages_in(trash.id, Some(&[split, hidden_thread])).unwrap();
    assert_eq!(some, vec![(split, trashed.id)], "narrowed to the threads asked about");
    assert!(m.listed_messages_in(trash.id, Some(&[])).unwrap().is_empty());

    let ops: Vec<Op> = [split, alone_thread]
        .iter()
        .map(|&t| Op::new(account, OpKind::Archive, OpTarget::Thread(t), Origin::Person))
        .collect();
    m.hide_and_enqueue(trash.id, &ops).unwrap();
    let listed = m.list_threads(trash.id, &ThreadFilter::default(), None, 10).unwrap();
    assert!(listed.threads.is_empty(), "every thread hidden from Trash");
    let inbox_list = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(inbox_list.threads.len(), 1, "the Inbox half is untouched");
    let due = m.due_ops(account, now + SignedDuration::from_secs(60), 10).unwrap();
    assert_eq!(due.len(), 2, "both ops queued");
    // Recomputing the thread (a flag change) does not bring it back.
    m.set_message_flags(trashed.id, MessageFlags { seen: true, ..MessageFlags::default() })
        .unwrap();
    let listed = m.list_threads(trash.id, &ThreadFilter::default(), None, 10).unwrap();
    assert!(listed.threads.is_empty(), "the markers hold through a recompute");

    cleanup_account(store, account);
}

/// Unhiding a thread from one mailbox puts it back there and leaves a marker
/// another op set elsewhere where it is.
fn unhiding_one_mailbox_leaves_another_hidden(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let trash = Mailbox::new(account, "Trash", MailboxRole::Trash);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&trash).unwrap();
    let thread = ThreadId::new();
    let now = Timestamp::now();
    let a = message(account, thread, "Split", "a@example.com", now);
    let b = message(account, thread, "Re: Split", "b@example.com", now);
    m.ingest(
        account,
        vec![
            IngestMessage { message: a, mailbox: trash.id, uid: 1 },
            IngestMessage { message: b, mailbox: inbox.id, uid: 1 },
        ],
    )
    .unwrap();
    m.hide_thread_from_mailbox(thread, inbox.id).unwrap();
    m.hide_thread_from_mailbox(thread, trash.id).unwrap();

    m.unhide_thread_from_mailbox(thread, trash.id).unwrap();
    let in_trash = m.list_threads(trash.id, &ThreadFilter::default(), None, 10).unwrap();
    assert_eq!(in_trash.threads.len(), 1, "back in Trash");
    let in_inbox = m.list_threads(inbox.id, &ThreadFilter::default(), None, 10).unwrap();
    assert!(in_inbox.threads.is_empty(), "still hidden from the Inbox");

    cleanup_account(store, account);
}

// ---- the fast paths, against what they stand in for ------------------------
//
// Each of these asks a cheaper read or a batched write and the slower,
// one-at-a-time way it replaced the same question, through the same trait, so
// a backend cannot answer the two differently.

/// [`crate::store::mail::unread_badges`] against the sum it replaced: each
/// member's first `list_threads` page of [`UNREAD_BADGE_WINDOW`] threads,
/// snoozed or not, a thread two members list counted once.
///
/// [`UNREAD_BADGE_WINDOW`]: crate::store::mail::UNREAD_BADGE_WINDOW
fn unread_badges_add_up_what_the_lists_show(store: &dyn JournalStore) {
    use crate::store::mail::{UNREAD_BADGE_WINDOW, UnreadBadge, UnreadTarget, unread_badges};
    use std::collections::HashSet;

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    let label = Mailbox::new(account, "Work", MailboxRole::Other);
    m.put_mailbox(&inbox).unwrap();
    m.put_mailbox(&label).unwrap();

    // More threads than the window, a second apart, oldest first. Two in
    // three are unread and every seventh has a second unread message; two
    // of the newest are filed under the label too, and three are snoozed,
    // one of them a shared one.
    let count = UNREAD_BADGE_WINDOW as usize + 30;
    let shared = [count - 3, count - 4];
    let base = Timestamp::now() - SignedDuration::from_hours(2);
    let mut threads = Vec::with_capacity(count);
    let mut batch = Vec::new();
    let mut uid = 0u32;
    for i in 0..count {
        let thread_id = ThreadId::new();
        let date = base + SignedDuration::from_secs(i as i64);
        let mut first = message(account, thread_id, &format!("thread {i}"), "a@example.com", date);
        first.flags.seen = i % 3 == 0;
        uid += 1;
        batch.push(IngestMessage { message: first.clone(), mailbox: inbox.id, uid });
        if i % 7 == 0 {
            uid += 1;
            let second = message(account, thread_id, "again", "b@example.com", date);
            batch.push(IngestMessage { message: second, mailbox: inbox.id, uid });
        }
        if shared.contains(&i) {
            batch.push(IngestMessage { message: first, mailbox: label.id, uid });
        }
        threads.push(thread_id);
    }
    // One only the label has, older than everything.
    let lone = message(account, ThreadId::new(), "lone", "c@example.com", base);
    batch.push(IngestMessage { message: lone, mailbox: label.id, uid: 1 });
    m.ingest(account, batch).unwrap();
    let until = Timestamp::now() + SignedDuration::from_hours(1);
    for i in [4, count - 1, count - 3] {
        m.set_thread_snoozed_until(threads[i], Some(until)).unwrap();
    }

    let target = |key: &str, mailboxes: &[MailboxId], snoozed: bool| UnreadTarget {
        key: key.into(),
        mailboxes: mailboxes.to_vec(),
        snoozed,
    };
    let targets = [
        target("inbox", &[inbox.id], false),
        target("inbox snoozed", &[inbox.id], true),
        target("label", &[label.id], false),
        target("label snoozed", &[label.id], true),
        target("both", &[inbox.id, label.id], false),
        target("both snoozed", &[inbox.id, label.id], true),
        target("twice", &[inbox.id, inbox.id], false),
        target("none", &[], false),
    ];
    let listed = |targets: &[UnreadTarget]| -> Vec<UnreadBadge> {
        targets
            .iter()
            .map(|t| {
                let filter = ThreadFilter { snoozed: Some(t.snoozed), ..Default::default() };
                let mut seen = HashSet::new();
                let mut unread = 0u64;
                for &mailbox in &t.mailboxes {
                    let page = m.list_threads(mailbox, &filter, None, UNREAD_BADGE_WINDOW).unwrap();
                    for thread in page.threads {
                        if seen.insert(thread.id) {
                            unread += u64::from(thread.unread_count);
                        }
                    }
                }
                UnreadBadge { key: t.key.clone(), unread }
            })
            .collect()
    };

    let expected = listed(&targets);
    assert_eq!(unread_badges(m, &targets).unwrap(), expected);

    // And the cases above are the ones they are meant to be.
    let badge = |key: &str| expected.iter().find(|b| b.key == key).unwrap().unread;
    let awake = ThreadFilter { snoozed: Some(false), ..Default::default() };
    let every: u64 = m
        .list_threads(inbox.id, &awake, None, 1_000)
        .unwrap()
        .threads
        .iter()
        .map(|t| u64::from(t.unread_count))
        .sum();
    assert!(badge("inbox") < every, "the window leaves the oldest out");
    assert!(badge("both") < badge("inbox") + badge("label"), "a shared thread counts once");
    assert_eq!(badge("both snoozed"), badge("inbox snoozed"), "the snoozed shared one too");
    assert!(badge("label snoozed") > 0);
    assert_eq!(badge("twice"), badge("inbox"));
    assert_eq!(badge("none"), 0);

    // A read message moves both the same way.
    m.update_flags(inbox.id, uid, MessageFlags { seen: true, ..Default::default() }).unwrap();
    assert_eq!(unread_badges(m, &targets).unwrap(), listed(&targets));

    // The lists themselves, including the app badge's own (unread and
    // snoozed), at a limit that cuts each short.
    let lists = [
        (inbox.id, ThreadFilter { unread: Some(true), snoozed: Some(true), ..Default::default() }),
        (inbox.id, awake),
        (label.id, ThreadFilter::default()),
        (label.id, ThreadFilter { snoozed: Some(true), ..Default::default() }),
    ];
    for limit in [2, 7, UNREAD_BADGE_WINDOW] {
        let slow: Vec<Vec<(ThreadId, u32)>> = lists
            .iter()
            .map(|(mailbox, filter)| {
                let page = m.list_threads(*mailbox, filter, None, limit).unwrap();
                page.threads.iter().map(|t| (t.id, t.unread_count)).collect()
            })
            .collect();
        assert_eq!(m.listed_unread(&lists, limit).unwrap(), slow, "limit {limit}");
    }
    assert!(m.listed_unread(&[], UNREAD_BADGE_WINDOW).unwrap().is_empty());

    cleanup_account(store, account);
}

/// [`MailStore::list_threads_across`] pages several mailboxes exactly as one
/// list of all their rows merged by date would page: ties on the date broken
/// by thread id, a thread filed in two mailboxes at the same date or at
/// different ones, a repeat skipped on its page but still moving the
/// cursor, and a cursor whenever a page came back full. The same with
/// hundreds of mailboxes named, as many as an account with that many
/// labels or folders has: more than a SQL backend can merge one arm each.
fn listing_across_mailboxes_pages_like_one_merged_list(store: &dyn JournalStore) {
    use std::collections::HashSet;

    let m = mail_store(store);
    let account = AccountId::new();
    let boxes = [
        Mailbox::new(account, "INBOX", MailboxRole::Inbox),
        Mailbox::new(account, "Work", MailboxRole::Other),
        Mailbox::new(account, "Later", MailboxRole::Other),
    ];
    for mailbox in &boxes {
        m.put_mailbox(mailbox).unwrap();
    }
    let ids: Vec<MailboxId> = boxes.iter().map(|b| b.id).collect();
    // The same three among 600 that hold nothing.
    let wide: Vec<MailboxId> =
        (0..600).map(|_| MailboxId::new()).chain(ids.iter().copied()).collect();

    // Threads in pairs that share a date. Every fourth is also filed in the
    // next mailbox at the same date; every fifth has a newer reply filed
    // only in the one after, so it is listed there at a later date.
    let base = Timestamp::now() - SignedDuration::from_hours(1);
    let mut uids = [0u32; 3];
    let mut next_uid = |slot: usize| {
        uids[slot] += 1;
        uids[slot]
    };
    let mut threads = Vec::new();
    let mut batch = Vec::new();
    for i in 0..17usize {
        let thread_id = ThreadId::new();
        let date = base + SignedDuration::from_secs((i / 2) as i64);
        let mut first = message(account, thread_id, &format!("thread {i}"), "a@example.com", date);
        first.flags.seen = i % 2 == 0;
        let home = i % 3;
        batch.push(IngestMessage {
            message: first.clone(),
            mailbox: ids[home],
            uid: next_uid(home),
        });
        if i % 4 == 0 {
            let other = (i + 1) % 3;
            batch.push(IngestMessage { message: first, mailbox: ids[other], uid: next_uid(other) });
        }
        if i % 5 == 0 {
            let later = (i + 2) % 3;
            let reply = message(
                account,
                thread_id,
                "reply",
                "b@example.com",
                date + SignedDuration::from_secs(30),
            );
            batch.push(IngestMessage { message: reply, mailbox: ids[later], uid: next_uid(later) });
        }
        threads.push(thread_id);
    }
    m.ingest(account, batch).unwrap();
    m.set_thread_snoozed_until(threads[3], Some(Timestamp::now() + SignedDuration::from_hours(1)))
        .unwrap();

    let filters = [
        ThreadFilter::default(),
        ThreadFilter { snoozed: Some(false), ..Default::default() },
        ThreadFilter { unread: Some(true), snoozed: Some(false), ..Default::default() },
    ];
    for filter in &filters {
        // Every row each mailbox lists on its own, merged.
        let mut rows: Vec<(Timestamp, ThreadId)> = Vec::new();
        for &mailbox in &ids {
            let page = m.list_threads(mailbox, filter, None, 1_000).unwrap();
            rows.extend(page.threads.iter().map(|t| (t.last_date, t.id)));
        }
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_string().cmp(&b.1.to_string())));
        if filter.unread.is_none() {
            assert!(rows.len() > 17, "some threads are listed twice");
        }

        let runs = [2u32, 3, 5, 100].into_iter().flat_map(|n| [(&ids, n), (&wide, n)]);
        for (listed, limit) in runs {
            // Each page is the rows strictly after the last one's key, so a
            // thread listed twice at one date is not listed again when the
            // first of the two ended a page.
            let mut after: Option<(Timestamp, String)> = None;
            let mut cursor: Option<String> = None;
            loop {
                let page = m.list_threads_across(listed, filter, cursor.as_deref(), limit).unwrap();
                let window: Vec<(Timestamp, ThreadId)> = rows
                    .iter()
                    .filter(|(date, id)| {
                        after.as_ref().is_none_or(|(last_date, last_id)| {
                            date < last_date || (date == last_date && id.to_string() > *last_id)
                        })
                    })
                    .take(limit as usize)
                    .copied()
                    .collect();
                let mut seen = HashSet::new();
                let expected: Vec<(ThreadId, Timestamp)> = window
                    .iter()
                    .filter(|(_, id)| seen.insert(*id))
                    .map(|&(date, id)| (id, date))
                    .collect();
                let got: Vec<(ThreadId, Timestamp)> =
                    page.threads.iter().map(|t| (t.id, t.last_date)).collect();
                assert_eq!(got, expected, "{} mailboxes, limit {limit}, {filter:?}", listed.len());
                assert_eq!(page.next_cursor.is_some(), window.len() == limit as usize);
                after = window.last().map(|(date, id)| (*date, id.to_string()));
                match page.next_cursor {
                    Some(next) => cursor = Some(next),
                    None => break,
                }
            }
        }
    }

    cleanup_account(store, account);
}

/// [`MailStore::stored_flags`] reads what [`MailStore::message_by_uid`]
/// would, and [`MailStore::update_flags_many`] leaves the store as the same
/// [`MailStore::update_flags`] calls one at a time would.
fn flag_changes_in_bulk_land_as_one_at_a_time(store: &dyn JournalStore) {
    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let (first, second) = (ThreadId::new(), ThreadId::new());
    let now = Timestamp::now();
    let mut batch = Vec::new();
    for uid in 1..=5u32 {
        let thread = if uid <= 3 { first } else { second };
        let mut msg = message(account, thread, "bulk", "a@example.com", now);
        msg.flags.seen = uid == 2;
        msg.flags.answered = uid == 5;
        batch.push(IngestMessage { message: msg, mailbox: inbox.id, uid });
    }
    m.ingest(account, batch).unwrap();

    let held = |uids: &[u32]| {
        let mut held = std::collections::HashMap::new();
        for &uid in uids {
            if let Some(msg) = m.message_by_uid(inbox.id, uid).unwrap() {
                held.insert(uid, msg.flags);
            }
        }
        held
    };
    let asked: Vec<u32> = (1..=5).chain([99]).collect();
    let stored = m.stored_flags(inbox.id, &asked).unwrap();
    assert_eq!(stored, held(&asked));
    assert_eq!(stored.len(), 5, "a uid the mailbox does not hold is left out");
    // Asked about most of a mailbox, as a server without CONDSTORE asks.
    let many: Vec<u32> = (1..=2_500).collect();
    assert_eq!(m.stored_flags(inbox.id, &many).unwrap(), stored);
    assert!(m.stored_flags(inbox.id, &[]).unwrap().is_empty());

    let seen = MessageFlags { seen: true, ..Default::default() };
    let starred = MessageFlags { seen: true, flagged: true, ..Default::default() };
    m.update_flags_many(inbox.id, &[(1, seen), (2, seen), (3, seen), (4, starred), (99, seen)])
        .unwrap();
    let (thread, messages) = m.thread(first).unwrap();
    assert_eq!(thread.unread_count, 0);
    assert!(messages.iter().all(|msg| msg.flags == seen));
    let (thread, _) = m.thread(second).unwrap();
    assert_eq!(thread.unread_count, 1, "uid 5 was not asked about");
    assert!(thread.starred);
    let after = m.stored_flags(inbox.id, &asked).unwrap();
    assert_eq!(after, held(&asked));
    assert_eq!(after[&4], starred);
    assert_eq!(after[&5], MessageFlags { answered: true, ..Default::default() });
    let unread = m.unread_counts(account).unwrap();
    assert_eq!(unread.iter().find(|(id, _)| *id == inbox.id).map(|(_, n)| *n), Some(1));
    m.update_flags_many(inbox.id, &[]).unwrap();

    cleanup_account(store, account);
}

/// [`MailStore::apply_and_enqueue`]: every change as the single-row method it
/// names would make it, a change naming something gone skipped, and every op
/// enqueued.
fn a_batch_of_local_changes_lands_as_each_alone_would(store: &dyn JournalStore) {
    use crate::store::mail::LocalChange;

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let now = Timestamp::now();
    let (read, labelled, hidden, snoozed) =
        (ThreadId::new(), ThreadId::new(), ThreadId::new(), ThreadId::new());
    let mut batch = Vec::new();
    let mut by_thread = Vec::new();
    for (uid, thread) in [read, read, labelled, hidden, snoozed].into_iter().enumerate() {
        let msg = message(account, thread, "batch", "a@example.com", now);
        by_thread.push(msg.clone());
        batch.push(IngestMessage { message: msg, mailbox: inbox.id, uid: uid as u32 + 1 });
    }
    m.ingest(account, batch).unwrap();

    let seen = MessageFlags { seen: true, ..Default::default() };
    let until = now + SignedDuration::from_hours(3);
    let ops: Vec<Op> = [read, labelled, hidden, snoozed]
        .into_iter()
        .map(|t| Op::new(account, OpKind::MarkRead, OpTarget::Thread(t), Origin::Person))
        .collect();
    m.apply_and_enqueue(
        &[
            LocalChange::Flags(by_thread[0].id, seen),
            LocalChange::Flags(by_thread[1].id, seen),
            LocalChange::Labels(by_thread[2].id, vec!["Work".into()]),
            LocalChange::Hide(hidden, inbox.id),
            LocalChange::Snooze(snoozed, Some(until)),
            LocalChange::Flags(MailMessageId::new(), seen),
            LocalChange::Labels(MailMessageId::new(), Vec::new()),
            LocalChange::Snooze(ThreadId::new(), Some(until)),
        ],
        &ops,
    )
    .unwrap();

    let (thread, messages) = m.thread(read).unwrap();
    assert_eq!(thread.unread_count, 0, "recomputed once both were read");
    assert!(messages.iter().all(|msg| msg.flags.seen));
    let (_, messages) = m.thread(labelled).unwrap();
    assert_eq!(messages[0].labels, vec!["Work".to_string()]);
    let (thread, _) = m.thread(snoozed).unwrap();
    assert!(thread.snoozed_until.is_some());
    let listed = inbox_threads(m, inbox.id);
    assert!(!listed.contains(&hidden), "hidden from the Inbox");
    assert_eq!(listed.len(), 3);
    m.restore_thread_mailboxes(hidden).unwrap();
    assert!(inbox_threads(m, inbox.id).contains(&hidden), "with the marker a hide leaves");
    for op in &ops {
        let stored = m.get_op(op.id).unwrap();
        assert_eq!((stored.kind, stored.target), (op.kind.clone(), op.target));
    }
    m.apply_and_enqueue(&[], &[]).unwrap();

    cleanup_account(store, account);
}

/// The reads that answer from clear columns, against the ones that decrypt:
/// thread records by id, a list's keys and cursor, a message's thread and a
/// key's, the account's message ids, and the drafts a thread view needs.
fn the_reads_that_decrypt_nothing_agree_with_the_ones_that_do(store: &dyn JournalStore) {
    use crate::mail::DraftState;

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let base = Timestamp::now() - SignedDuration::from_hours(1);
    let mut threads = Vec::new();
    let mut messages = Vec::new();
    let mut batch = Vec::new();
    for i in 0..5u32 {
        let thread = ThreadId::new();
        let date = base + SignedDuration::from_secs(i64::from(i / 2));
        let msg = message(account, thread, &format!("thread {i}"), "a@example.com", date);
        batch.push(IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: i + 1 });
        threads.push(thread);
        messages.push(msg);
    }
    m.ingest(account, batch).unwrap();

    let asked = [threads[0], threads[2], threads[4], ThreadId::new()];
    let mut found = m.threads_by_ids(&asked).unwrap();
    found.sort_by_key(|t| t.id);
    let mut expected: Vec<_> = asked[..3].iter().map(|&t| m.thread(t).unwrap().0).collect();
    expected.sort_by_key(|t| t.id);
    assert_eq!(found, expected);
    assert!(m.threads_by_ids(&[]).unwrap().is_empty());

    let filter = ThreadFilter::default();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = m.list_threads(inbox.id, &filter, cursor.as_deref(), 2).unwrap();
        let (keys, next) = m.list_thread_keys(inbox.id, &filter, cursor.as_deref(), 2).unwrap();
        let listed: Vec<_> = page.threads.iter().map(|t| (t.id, t.last_date)).collect();
        assert_eq!(keys, listed);
        assert_eq!(next, page.next_cursor);
        pages += 1;
        match next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert_eq!(pages, 3);

    assert_eq!(m.thread_of(messages[1].id).unwrap(), Some(threads[1]));
    assert_eq!(m.thread_of(MailMessageId::new()).unwrap(), None);
    m.put_message_keys(account, &[("k".into(), messages[1].id)]).unwrap();
    assert_eq!(m.keyed_thread(account, "k").unwrap(), Some((messages[1].id, Some(threads[1]))));
    assert_eq!(m.keyed_thread(account, "never").unwrap(), None);
    assert_eq!(m.keyed_thread(AccountId::new(), "k").unwrap(), None);

    let mut ids = m.message_ids(account).unwrap();
    let date_of = |id: &MailMessageId| messages.iter().find(|msg| msg.id == *id).unwrap().date;
    assert!(ids.windows(2).all(|w| date_of(&w[0]) >= date_of(&w[1])), "newest first");
    ids.sort();
    let mut each = Vec::new();
    m.each_message(account, &mut |msg| each.push(msg.id)).unwrap();
    each.sort();
    assert_eq!(ids, each);

    let now = Timestamp::now();
    let states = [
        (DraftState::Editing, 1),
        (DraftState::Queued { op: crate::id::OpId::new() }, 2),
        (DraftState::Sent, 3),
        (DraftState::Sent, 48),
        (DraftState::Discarded, 4),
    ];
    for (state, hours) in states {
        let mut draft = Draft::new(account, "me@example.com", Origin::Person);
        draft.state = state;
        draft.updated_at = now - SignedDuration::from_hours(hours);
        m.put_draft(&draft).unwrap();
    }
    let since = now - SignedDuration::from_hours(24);
    let live = m.list_live_drafts(account, since).unwrap();
    let wanted: Vec<Draft> = m
        .list_drafts(account)
        .unwrap()
        .into_iter()
        .filter(|d| match d.state {
            DraftState::Editing | DraftState::Queued { .. } => true,
            DraftState::Sent => d.updated_at >= since,
            DraftState::Discarded => false,
        })
        .collect();
    assert_eq!(live, wanted);
    assert_eq!(live.len(), 3);

    cleanup_account(store, account);
}

/// [`MailStore::correct_categories_in`]: only the messages it is handed,
/// only the senders or domains it names, each written as a person's own mark
/// with the category of the correction naming it (an address before a
/// domain) and its thread recomputed; the same again changes nothing.
fn a_correction_over_some_messages_reaches_only_those(store: &dyn JournalStore) {
    use crate::mail::{Category, CategoryMatch};

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let now = Timestamp::now();
    let senders = [
        "news@a.example",
        "news@a.example",
        "News@A.example",
        "boss@b.example",
        "boss@b.example",
        "friend@c.example",
    ];
    let mut messages = Vec::new();
    let mut batch = Vec::new();
    for (i, from) in senders.into_iter().enumerate() {
        let msg = message(account, ThreadId::new(), "correct", from, now);
        batch.push(IngestMessage { message: msg.clone(), mailbox: inbox.id, uid: i as u32 + 1 });
        messages.push(msg);
    }
    m.ingest(account, batch).unwrap();

    // Every message but the third.
    let handed: Vec<MailMessageId> =
        messages.iter().enumerate().filter(|(i, _)| *i != 2).map(|(_, msg)| msg.id).collect();
    // The domain says Newsletter; the boss's own address, named after it,
    // still wins for the boss: an address before a domain.
    let corrections = [
        (CategoryMatch::Sender("news@a.example".into()), Category::Newsletter),
        (CategoryMatch::Domain("b.example".into()), Category::Newsletter),
        (CategoryMatch::Sender("boss@b.example".into()), Category::Important),
    ];
    assert_eq!(m.correct_categories_in(&handed, &corrections).unwrap(), 4);
    for (i, msg) in messages.iter().enumerate() {
        let stored = m.get_message(msg.id).unwrap();
        let wanted = match i {
            0 | 1 => Some(Category::Newsletter),
            3 | 4 => Some(Category::Important),
            _ => None,
        };
        match wanted {
            Some(category) => {
                assert_eq!(stored.category, Some(category), "message {i}");
                assert_eq!(stored.category_source, CategorySource::Person);
                assert_eq!(m.thread(msg.thread_id).unwrap().0.category, Some(category));
            }
            None => assert_ne!(stored.category_source, CategorySource::Person, "message {i}"),
        }
    }
    assert_eq!(m.correct_categories_in(&handed, &corrections).unwrap(), 0);
    assert_eq!(m.correct_categories_in(&[], &corrections).unwrap(), 0);

    cleanup_account(store, account);
}

/// [`MailStore::attachment_blob_refs`] finds every blob a body holds -- its
/// parts' and its cached remote images' -- however many pages of bodies it
/// reads them in.
fn blob_refs_reach_every_body_however_many_there_are(store: &dyn JournalStore) {
    use crate::id::BlobId;
    use crate::mail::RemoteImage;

    let m = mail_store(store);
    let account = AccountId::new();
    let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
    m.put_mailbox(&inbox).unwrap();
    let now = Timestamp::now();
    let mut batch = Vec::new();
    let mut bodies = Vec::new();
    let mut held = Vec::new();
    for i in 0..450u32 {
        let msg = message(account, ThreadId::new(), "body", "a@example.com", now);
        let part = BlobId::of(format!("part {i} of {account}").as_bytes());
        held.push(part);
        let mut remote_images = Vec::new();
        if i % 50 == 0 {
            let cached = BlobId::of(format!("picture {i} of {account}").as_bytes());
            held.push(cached);
            remote_images.push(RemoteImage {
                original_url: format!("https://example.com/{i}.png"),
                token: format!("token-{i}"),
                cached_blob: Some(cached),
            });
        }
        bodies.push(Body {
            message_id: msg.id,
            html_sanitised: String::new(),
            text: String::new(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: vec![PartRef {
                cid: None,
                filename: Some(format!("{i}.pdf")),
                mime_type: "application/pdf".into(),
                size: 10,
                blob: Some(part),
                attached: true,
            }],
            remote_images,
        });
        batch.push(IngestMessage { message: msg, mailbox: inbox.id, uid: i + 1 });
    }
    m.ingest(account, batch).unwrap();
    m.put_bodies(&bodies).unwrap();

    let refs: std::collections::HashSet<BlobId> =
        m.attachment_blob_refs().unwrap().into_iter().collect();
    assert!(held.iter().all(|blob| refs.contains(blob)), "every page of bodies was read");

    cleanup_account(store, account);
}
