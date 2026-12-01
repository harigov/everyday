//! The write half of the mail domain: ingest, flag and label changes,
//! removal, and the two kinds of reset a `UIDVALIDITY` change or a deleted
//! mailbox both boil down to -- plus the one function all four share,
//! [`recompute_thread`], which is what keeps a [`Thread`]'s own aggregates
//! and its per-mailbox rows in `thread_mailboxes` from ever drifting apart
//! from the `messages` and `message_mailboxes` rows they are counted from.
//!
//! # Why a free function, not a method
//!
//! [`MailStore`] is one trait, so its `impl` has to be one block (Rust
//! refuses two `impl MailStore for SqlStore` blocks in the same crate) --
//! which is exactly the file-length problem splitting the module is meant to
//! solve. The way out is the one every other multi-table domain in this
//! crate that needed it already took ([`crate::purpose::forget_purposes`],
//! [`crate::purpose::set_purpose`]): the heavy logic lives here as plain
//! functions taking `&SqlStore` and, where they share a transaction with
//! sibling writes, `&mut dyn Sql` directly, and [`super::MailStore`]'s
//! `impl` block is a one-line call into each.

use std::collections::{BTreeMap, BTreeSet};

use jatayu_core::error::{Error, Result};
use jatayu_core::id::{AccountId, MailMessageId, MailboxId, PackId, ThreadId};
use jatayu_core::mail::{
    Address, Category, CategoryMatch, CategoryRules, CategorySource, Invite, MailboxRole, Message,
    MessageFlags, Op, OpTarget, SortedAs, Thread,
    categorize::{self, CategorizeInput},
};
use jatayu_core::packstore::PackRef;
use jatayu_core::record::RecordDescriptor;
use jatayu_core::store::mail::{IngestMessage, LocalChange, MailStore, message_aad, thread_aad};

use crate::conn::{Sql, SqlExt, Value, Where};
use crate::record::upsert_stmt;
use crate::{SqlStore, from_us, placeholders, vals};

/// A batch of [`IngestMessage`]s closes at this many rows -- "a few hundred,
/// committed per batch," per the plan's own words for the first sync pass.
/// Unlike [`crate::record::upsert_batched`] this does not also cap by
/// bytes: each batch here does more work per row (a `message_mailboxes`
/// row, and a recompute per distinct thread touched) than a plain upsert
/// does, so the row count alone already bounds how long one batch holds the
/// writer.
const INGEST_BATCH_ROWS: usize = 500;

/// The number of `?` placeholders any `IN (...)` this module builds allows
/// itself, whatever list it is built from.
///
/// SQLite refuses a prepared statement with more than 32,766 bound
/// parameters; Postgres, 65,535. A mailbox -- or a single removal call --
/// can hold tens of thousands of messages (`docs/plans/mail.md`'s own speed
/// budget names a hundred thousand), which is well past the smaller of the
/// two limits if every uid, message id or mailbox id in the list became its
/// own placeholder in one statement. 500 leaves a wide margin under either
/// limit while keeping the round-trip count for even the largest mailbox in
/// the low hundreds, not the tens of thousands a one-row-at-a-time loop
/// would need.
pub(super) const IN_CHUNK: usize = 500;

/// See [`jatayu_core::store::mail::MailStore::ingest`].
pub(super) fn ingest(
    store: &SqlStore,
    _account: AccountId,
    messages: Vec<IngestMessage>,
) -> Result<()> {
    if messages.is_empty() {
        return Ok(());
    }
    for batch in messages.chunks(INGEST_BATCH_ROWS) {
        let mut conn = store.write();
        let mut tx = conn.begin()?;
        let mut touched: BTreeMap<ThreadId, Vec<&Message>> = BTreeMap::new();
        for im in batch {
            let sealed = store.seal(&message_aad(im.message.id), &im.message)?;
            let (sql, args) = upsert_stmt(&im.message, sealed);
            tx.execute(&sql, &args)?;
            let already_filed = tx
                .query_opt(
                    "SELECT 1 FROM message_mailboxes WHERE message_id = ?1 AND mailbox_id = ?2",
                    &vals![im.message.id.to_string(), im.mailbox.to_string()],
                )?
                .is_some();
            tx.execute(
                "INSERT INTO message_mailboxes (message_id, mailbox_id, uid) VALUES (?1, ?2, ?3)
                 ON CONFLICT (message_id, mailbox_id) DO UPDATE SET uid = ?3",
                &vals![im.message.id.to_string(), im.mailbox.to_string(), i64::from(im.uid)],
            )?;
            if !already_filed {
                // Mail newly arriving in a mailbox a thread was hidden from --
                // a reply landing in the Inbox of an archived conversation --
                // brings the thread back, as every mail client does. The
                // hide was about the messages that were there when it was
                // asked for, not about the conversation for ever.
                tx.execute(
                    "DELETE FROM hidden_thread_mailboxes WHERE thread_id = ?1 AND mailbox_id = ?2",
                    &vals![im.message.thread_id.to_string(), im.mailbox.to_string()],
                )?;
            }
            touched.entry(im.message.thread_id).or_default().push(&im.message);
        }
        for (thread_id, hints) in &touched {
            recompute_thread(store, tx.as_mut(), *thread_id, hints)?;
        }
        tx.commit()?;
    }
    Ok(())
}

/// See [`jatayu_core::store::mail::MailStore::update_flags`].
pub(super) fn update_flags(
    store: &SqlStore,
    mailbox: MailboxId,
    uid: u32,
    flags: MessageFlags,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some((mid, mut message)) = message_at(store, tx.as_mut(), mailbox, uid)? else {
        return Ok(()); // a uid this store never ingested: a no-op, per the trait's docs
    };
    let thread_id = message.thread_id;
    message.flags = flags;
    let sealed = store.seal(&message_aad(mid), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::update_flags_many`]:
/// [`update_flags`] for each change, [`INGEST_BATCH_ROWS`] of them to a
/// transaction, with each thread they touch recomputed once at the end of
/// it rather than after every message.
///
/// A batch that fails (one row that will not unseal, or a database error
/// part way) is rolled back and made again one change at a time, so only the
/// changes that fail on their own are lost, as when every change was its own
/// [`update_flags`]. The batches after it still run. The first error is
/// returned once every change has been tried.
pub(super) fn update_flags_many(
    store: &SqlStore,
    mailbox: MailboxId,
    changes: &[(u32, MessageFlags)],
) -> Result<()> {
    let mut first_err = None;
    for batch in changes.chunks(INGEST_BATCH_ROWS) {
        // The failed batch's writer guard is gone by the time this returns,
        // so `update_flags` can take the (non-reentrant) writer again.
        if update_flags_batch(store, mailbox, batch).is_ok() {
            continue;
        }
        for &(uid, flags) in batch {
            if let Err(e) = update_flags(store, mailbox, uid, flags) {
                first_err.get_or_insert(e);
            }
        }
    }
    first_err.map_or(Ok(()), Err)
}

/// One transaction of [`update_flags_many`].
fn update_flags_batch(
    store: &SqlStore,
    mailbox: MailboxId,
    batch: &[(u32, MessageFlags)],
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let mut touched: BTreeSet<ThreadId> = BTreeSet::new();
    for &(uid, flags) in batch {
        let Some((mid, mut message)) = message_at(store, tx.as_mut(), mailbox, uid)? else {
            continue; // a uid this store never ingested: a no-op, as in `update_flags`
        };
        message.flags = flags;
        let sealed = store.seal(&message_aad(mid), &message)?;
        let (sql, args) = upsert_stmt(&message, sealed);
        tx.execute(&sql, &args)?;
        touched.insert(message.thread_id);
    }
    for thread_id in touched {
        recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    }
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::update_labels`].
pub(super) fn update_labels(
    store: &SqlStore,
    mailbox: MailboxId,
    uid: u32,
    labels: Vec<String>,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some((mid, mut message)) = message_at(store, tx.as_mut(), mailbox, uid)? else {
        return Ok(());
    };
    let thread_id = message.thread_id;
    message.labels = labels;
    let sealed = store.seal(&message_aad(mid), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    // Labels do not change a thread's counts or dates, but the plan is
    // explicit that a label change "updates the thread rows" -- recomputing
    // is what keeps that promise true even once a category rule someday
    // reads a label, rather than leaving today's cheap case looking correct
    // by accident.
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// The message filed as `uid` in `mailbox`, decrypted, or `None`.
fn message_at(
    store: &SqlStore,
    tx: &mut dyn Sql,
    mailbox: MailboxId,
    uid: u32,
) -> Result<Option<(MailMessageId, Message)>> {
    let row = tx.query_opt(
        "SELECT m.id, m.data FROM mail_messages m
         JOIN message_mailboxes mm ON mm.message_id = m.id
         WHERE mm.mailbox_id = ?1 AND mm.uid = ?2",
        &vals![mailbox.to_string(), i64::from(uid)],
    )?;
    let Some(row) = row else { return Ok(None) };
    let mid: MailMessageId = row
        .text(0)?
        .parse()
        .map_err(|e: <MailMessageId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
    let message: Message = store.unseal(&message_aad(mid), &row.bytes(1)?)?;
    Ok(Some((mid, message)))
}

/// The message named `id`, decrypted, or `None` -- the by-id counterpart of
/// [`message_at`], for the optimistic writes below that are keyed by a
/// message id the caller already holds rather than by a `(mailbox, uid)`
/// pair the sync engine would have to have confirmed first.
fn message_by_id(store: &SqlStore, tx: &mut dyn Sql, id: MailMessageId) -> Result<Option<Message>> {
    let Some(row) =
        tx.query_opt("SELECT data FROM mail_messages WHERE id = ?1", &vals![id.to_string()])?
    else {
        return Ok(None);
    };
    Ok(Some(store.unseal(&message_aad(id), &row.bytes(0)?)?))
}

/// See [`jatayu_core::store::mail::MailStore::set_message_flags`].
pub(super) fn set_message_flags(
    store: &SqlStore,
    id: MailMessageId,
    flags: MessageFlags,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(()); // deleted since the caller last looked: nothing to revert
    };
    let thread_id = message.thread_id;
    message.flags = flags;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::set_message_labels`].
pub(super) fn set_message_labels(
    store: &SqlStore,
    id: MailMessageId,
    labels: Vec<String>,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(());
    };
    let thread_id = message.thread_id;
    message.labels = labels;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::set_message_invite`]. No
/// [`recompute_thread`] call, unlike [`set_message_flags`] and
/// [`set_message_labels`] just above: an invitation is not one of the
/// aggregates a thread row keeps.
pub(super) fn set_message_invite(
    store: &SqlStore,
    id: MailMessageId,
    invite: Option<Invite>,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(()); // deleted since the caller last looked: nothing to update
    };
    message.invite = invite;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::set_message_unsubscribe`].
/// No [`recompute_thread`], as for [`set_message_invite`]: nothing a thread
/// row keeps is drawn from it.
pub(super) fn set_message_unsubscribe(
    store: &SqlStore,
    id: MailMessageId,
    unsubscribe: Option<jatayu_core::mail::ListUnsubscribe>,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(()); // deleted since the caller last looked: nothing to update
    };
    message.unsubscribe = unsubscribe;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::set_message_category`].
///
/// A no-op whenever the message already carries
/// [`CategorySource::Person`] -- a person's own mark, through a VIP
/// correction or [`set_message_category_with_source`], outranks whatever
/// the model-assisted pass decides about the same message next; see that
/// trait method's own docs for why. Checked here, ahead of the write,
/// rather than left to `sweep_categories`'s own `eligible` closures: this
/// is the single-message path neither `recategorize` nor `correct_category`
/// goes through, so it needs the guard for itself.
pub(super) fn set_message_category(
    store: &SqlStore,
    id: MailMessageId,
    category: Category,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(());
    };
    if message.category_source == CategorySource::Person {
        return Ok(());
    }
    let thread_id = message.thread_id;
    message.category = Some(category);
    // A model's own one-off answer -- the one write path, besides ingest
    // and a person's correction, that ever sets a category, so this is the
    // one place `CategorySource::Model` is ever written. What later tells
    // `recategorize`'s backfill this message is no longer its rules-only
    // answer to overwrite -- see that type's own docs.
    message.category_source = CategorySource::Model;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::sort_message`].
///
/// [`set_message_category`], with the thread's label written in the same
/// transaction once [`recompute_thread`] has settled what the thread now
/// is -- and only if this message is still its newest, since the label is
/// for the message it was decided about, and recompute clears one that is
/// not (see there).
pub(super) fn sort_message(
    store: &SqlStore,
    id: MailMessageId,
    category: Category,
    sorted_as: &str,
) -> Result<bool> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(false);
    };
    if message.category_source == CategorySource::Person {
        return Ok(false);
    }
    let thread_id = message.thread_id;
    message.category = Some(category);
    message.category_source = CategorySource::Model;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;

    let newest = tx.query_opt(
        "SELECT id FROM mail_messages WHERE thread_id = ?1 ORDER BY date_us DESC, id DESC LIMIT 1",
        &vals![thread_id.to_string()],
    )?;
    let is_newest = match &newest {
        Some(row) => row.text(0)? == id.to_string(),
        None => false,
    };
    if is_newest
        && let Some(row) =
            tx.query_opt("SELECT data FROM threads WHERE id = ?1", &vals![thread_id.to_string()])?
    {
        let mut thread: Thread = store.unseal(&thread_aad(thread_id), &row.bytes(0)?)?;
        thread.sorted_as = Some(SortedAs { category: sorted_as.to_string(), message: id });
        let sealed = store.seal(&thread_aad(thread_id), &thread)?;
        let (sql, args) = upsert_stmt(&thread, sealed);
        tx.execute(&sql, &args)?;
    }
    tx.commit()?;
    Ok(true)
}

/// See
/// [`jatayu_core::store::mail::MailStore::set_message_category_with_source`].
pub(super) fn set_message_category_with_source(
    store: &SqlStore,
    id: MailMessageId,
    category: Category,
    source: CategorySource,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(mut message) = message_by_id(store, tx.as_mut(), id)? else {
        return Ok(());
    };
    let thread_id = message.thread_id;
    message.category = Some(category);
    message.category_source = source;
    let sealed = store.seal(&message_aad(id), &message)?;
    let (sql, args) = upsert_stmt(&message, sealed);
    tx.execute(&sql, &args)?;
    recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::hide_thread_from_mailbox`].
///
/// Deletes `thread`'s row from `mailbox`'s own `thread_mailboxes` list, as
/// the very first version of this function did, but also records a marker
/// in `hidden_thread_mailboxes` naming the pair -- the fix for "archiving a
/// thread doesn't survive a flag change". [`message_mailboxes`] is
/// deliberately left untouched: it is what the outbox executor's own
/// `Lookups` resolves an `Archive`, `Trash` or `Move` op against to find
/// which `(mailbox, uid)` to actually tell the server about (see
/// `jatayu_service::mail::outbox::VaultLookups` and
/// `jatayu_mail::outbox::archive`), so deleting it here -- before the op
/// has even reached a connection -- would leave the op with nothing to act
/// on. The marker is what [`recompute_thread_mailboxes`] now consults
/// before it would otherwise rebuild the very row this call just deleted:
/// every flag or label write ends there, which is exactly what used to
/// undo an archive the moment the next star or mark-read ran. Gmail's own
/// "archive" -- dropping the `\Inbox` label's membership -- becomes durably
/// true only once the op executes; until then this is the client's honest
/// picture of what it has *asked for*, kept apart from `message_mailboxes`,
/// which stays the client's honest picture of what the server has actually
/// confirmed. When the sync engine later observes the real server-side
/// move, its own `remove_uids`/`ingest` calls update `message_mailboxes`
/// for real -- see [`remove_uids_tx`] -- and this marker is left stale but
/// harmless: with the row it was suppressing already gone for good, there
/// is nothing left for [`recompute_thread_mailboxes`] to need suppressing.
/// A thread with no row for `mailbox` is a no-op past the marker insert,
/// which is itself idempotent.
pub(super) fn hide_thread_from_mailbox(
    store: &SqlStore,
    thread: ThreadId,
    mailbox: MailboxId,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    hide_in(tx.as_mut(), thread, mailbox)?;
    tx.commit()
}

/// [`hide_thread_from_mailbox`]'s two statements, inside a transaction the
/// caller holds.
fn hide_in(tx: &mut dyn Sql, thread: ThreadId, mailbox: MailboxId) -> Result<()> {
    let (thread_s, mailbox_s) = (thread.to_string(), mailbox.to_string());
    tx.execute(
        "INSERT INTO hidden_thread_mailboxes (thread_id, mailbox_id) VALUES (?1, ?2)
         ON CONFLICT (thread_id, mailbox_id) DO NOTHING",
        &vals![thread_s.clone(), mailbox_s.clone()],
    )?;
    tx.execute(
        "DELETE FROM thread_mailboxes WHERE thread_id = ?1 AND mailbox_id = ?2",
        &vals![thread_s, mailbox_s],
    )?;
    Ok(())
}

/// See [`jatayu_core::store::mail::MailStore::restore_thread_mailboxes`].
///
/// The exact inverse of [`hide_thread_from_mailbox`]: every marker it left
/// in `hidden_thread_mailboxes` for `thread` is cleared, and
/// [`recompute_thread_mailboxes`] rebuilds `thread_mailboxes` from
/// `message_mailboxes` -- which [`hide_thread_from_mailbox`] never touched
/// in the first place, so this reconstructs exactly the row that call hid,
/// uid and all, with no snapshot to have kept anywhere.
pub(super) fn restore_thread_mailboxes(store: &SqlStore, thread: ThreadId) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    tx.execute(
        "DELETE FROM hidden_thread_mailboxes WHERE thread_id = ?1",
        &vals![thread.to_string()],
    )?;
    recompute_thread_mailboxes(tx.as_mut(), thread)?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::unhide_thread_from_mailbox`].
pub(super) fn unhide_thread_from_mailbox(
    store: &SqlStore,
    thread: ThreadId,
    mailbox: MailboxId,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    tx.execute(
        "DELETE FROM hidden_thread_mailboxes WHERE thread_id = ?1 AND mailbox_id = ?2",
        &vals![thread.to_string(), mailbox.to_string()],
    )?;
    recompute_thread_mailboxes(tx.as_mut(), thread)?;
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::hide_and_enqueue`]: the
/// marker and the row [`hide_thread_from_mailbox`] writes for each op's
/// thread, and the op itself, in one transaction. Sealed before the writer
/// is taken, as every batch here is.
pub(super) fn hide_and_enqueue(store: &SqlStore, mailbox: MailboxId, ops: &[Op]) -> Result<()> {
    if ops.is_empty() {
        return Ok(());
    }
    let sealed = ops
        .iter()
        .map(|op| Ok((op, store.seal(&Op::aad(op.id), op)?)))
        .collect::<Result<Vec<_>>>()?;
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    for (op, data) in sealed {
        if let OpTarget::Thread(thread) = op.target {
            hide_in(tx.as_mut(), thread, mailbox)?;
        }
        let (sql, args) = upsert_stmt(op, data);
        tx.execute(&sql, &args)?;
    }
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::apply_and_enqueue`]: each
/// change as its own single-row function above makes it, every thread a
/// message change touched recomputed once, then the ops -- one transaction.
/// The ops are sealed before the writer is taken, as every batch here is; a
/// message is sealed inside, because it is read afresh there first, as
/// [`set_message_flags`] reads it.
pub(super) fn apply_and_enqueue(
    store: &SqlStore,
    changes: &[LocalChange],
    ops: &[Op],
) -> Result<()> {
    if changes.is_empty() && ops.is_empty() {
        return Ok(());
    }
    let sealed = ops
        .iter()
        .map(|op| Ok((op, store.seal(&Op::aad(op.id), op)?)))
        .collect::<Result<Vec<_>>>()?;
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let mut touched: BTreeSet<ThreadId> = BTreeSet::new();
    for change in changes {
        match change {
            LocalChange::Flags(id, flags) => {
                // Deleted since the caller last looked: nothing to write.
                let Some(mut message) = message_by_id(store, tx.as_mut(), *id)? else { continue };
                message.flags = *flags;
                let sealed = store.seal(&message_aad(*id), &message)?;
                let (sql, args) = upsert_stmt(&message, sealed);
                tx.execute(&sql, &args)?;
                touched.insert(message.thread_id);
            }
            LocalChange::Labels(id, labels) => {
                let Some(mut message) = message_by_id(store, tx.as_mut(), *id)? else { continue };
                message.labels.clone_from(labels);
                let sealed = store.seal(&message_aad(*id), &message)?;
                let (sql, args) = upsert_stmt(&message, sealed);
                tx.execute(&sql, &args)?;
                touched.insert(message.thread_id);
            }
            LocalChange::Hide(thread, mailbox) => hide_in(tx.as_mut(), *thread, *mailbox)?,
            LocalChange::Snooze(thread, until) => snooze_in(store, tx.as_mut(), *thread, *until)?,
        }
    }
    for thread_id in touched {
        recompute_thread(store, tx.as_mut(), thread_id, &[])?;
    }
    for (op, data) in sealed {
        let (sql, args) = upsert_stmt(op, data);
        tx.execute(&sql, &args)?;
    }
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::set_thread_snoozed_until`].
pub(super) fn set_thread_snoozed_until(
    store: &SqlStore,
    thread: ThreadId,
    until: Option<jiff::Timestamp>,
) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    snooze_in(store, tx.as_mut(), thread, until)?;
    tx.commit()
}

/// [`set_thread_snoozed_until`] inside a transaction the caller holds. A
/// thread with no row is a no-op.
fn snooze_in(
    store: &SqlStore,
    tx: &mut dyn Sql,
    thread: ThreadId,
    until: Option<jiff::Timestamp>,
) -> Result<()> {
    let Some(row) =
        tx.query_opt("SELECT data FROM threads WHERE id = ?1", &vals![thread.to_string()])?
    else {
        return Ok(());
    };
    let mut t: Thread = store.unseal(&thread_aad(thread), &row.bytes(0)?)?;
    t.snoozed_until = until;
    let sealed = store.seal(&thread_aad(thread), &t)?;
    let (sql, args) = upsert_stmt(&t, sealed);
    tx.execute(&sql, &args)?;
    Ok(())
}

/// Read-modify-write `thread`'s sealed record through `patch`, on the exact
/// terms [`set_thread_snoozed_until`] already does: a `thread` with no row
/// (deleted since whoever is calling this last looked) is a no-op rather
/// than an error. What
/// [`jatayu_core::store::mail::MailStore::set_thread_ai_categorize_asked`]
/// and its auto-draft sibling both are, once `patch` names which field.
pub(super) fn patch_thread(
    store: &SqlStore,
    thread: ThreadId,
    patch: impl FnOnce(&mut Thread),
) -> Result<()> {
    patch_thread_when(store, thread, |_, t| {
        patch(t);
        Ok(true)
    })
    .map(|_| ())
}

/// [`patch_thread`] for a change that may decide, inside the same
/// transaction, not to be made: `patch` sees the transaction and the thread,
/// and answers whether to write. Answers whether it wrote; a thread this
/// store does not have is `false`.
fn patch_thread_when(
    store: &SqlStore,
    thread: ThreadId,
    patch: impl FnOnce(&mut dyn Sql, &mut Thread) -> Result<bool>,
) -> Result<bool> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(row) =
        tx.query_opt("SELECT data FROM threads WHERE id = ?1", &vals![thread.to_string()])?
    else {
        return Ok(false);
    };
    let mut t: Thread = store.unseal(&thread_aad(thread), &row.bytes(0)?)?;
    if !patch(&mut *tx, &mut t)? {
        return Ok(false);
    }
    let sealed = store.seal(&thread_aad(thread), &t)?;
    let (sql, args) = upsert_stmt(&t, sealed);
    tx.execute(&sql, &args)?;
    tx.commit()?;
    Ok(true)
}

/// The id of `thread`'s newest message that is not a draft -- what a
/// follow-up is about, since a reply still being written answers nobody.
/// Ties on date settle by id, as everywhere else.
fn newest_sent_message(tx: &mut dyn Sql, thread: ThreadId) -> Result<Option<String>> {
    tx.query_opt(
        "SELECT id FROM mail_messages WHERE thread_id = ?1 AND flags & 8 = 0 \
         ORDER BY date_us DESC, id DESC LIMIT 1",
        &vals![thread.to_string()],
    )?
    .map(|row| row.text(0))
    .transpose()
}

/// See
/// [`jatayu_core::store::mail::MailStore::set_thread_ai_categorize_asked`].
pub(super) fn set_thread_ai_categorize_asked(
    store: &SqlStore,
    thread: ThreadId,
    message_count: u32,
) -> Result<()> {
    patch_thread(store, thread, |t| t.ai_categorize_asked_at_count = Some(message_count))
}

/// See [`jatayu_core::store::mail::MailStore::set_thread_ai_sorted`].
pub(super) fn set_thread_ai_sorted(
    store: &SqlStore,
    thread: ThreadId,
    mark: jatayu_core::mail::SortMark,
) -> Result<()> {
    patch_thread(store, thread, |t| t.ai_sorted = Some(mark))
}

/// See [`jatayu_core::store::mail::MailStore::set_thread_follow_up`]:
/// refused, in the same transaction as the write, for a thread whose count or
/// newest message has moved on since the pass read it, so a message arriving
/// between the check and the write cannot slip past it.
pub(super) fn set_thread_follow_up(
    store: &SqlStore,
    thread: ThreadId,
    mark: jatayu_core::mail::FollowUpMark,
    follow_up: Option<jatayu_core::mail::FollowUp>,
) -> Result<bool> {
    patch_thread_when(store, thread, |tx, t| {
        if !still_as_read(tx, t, &mark)? {
            return Ok(false);
        }
        t.follow_up_asked = Some(mark);
        t.follow_up = follow_up;
        Ok(true)
    })
}

/// See
/// [`jatayu_core::store::mail::MailStore::set_thread_follow_up_asked`].
pub(super) fn set_thread_follow_up_asked(
    store: &SqlStore,
    thread: ThreadId,
    mark: jatayu_core::mail::FollowUpMark,
) -> Result<bool> {
    patch_thread_when(store, thread, |tx, t| {
        if !still_as_read(tx, t, &mark)? {
            return Ok(false);
        }
        t.follow_up_asked = Some(mark);
        Ok(true)
    })
}

/// See [`jatayu_core::store::mail::MailStore::set_thread_deadline_asked`].
pub(super) fn set_thread_deadline_asked(
    store: &SqlStore,
    thread: ThreadId,
    mark: jatayu_core::mail::FollowUpMark,
) -> Result<bool> {
    patch_thread_when(store, thread, |tx, t| {
        if !still_as_read(tx, t, &mark)? {
            return Ok(false);
        }
        t.deadline_asked = Some(mark);
        Ok(true)
    })
}

/// Whether `t` is as the follow-up pass read it for `mark`: the same count,
/// and the same newest message that is not a draft.
fn still_as_read(
    tx: &mut dyn Sql,
    t: &Thread,
    mark: &jatayu_core::mail::FollowUpMark,
) -> Result<bool> {
    Ok(t.message_count == mark.message_count
        && newest_sent_message(tx, t.id)?.as_deref() == Some(mark.message.to_string().as_str()))
}

/// See
/// [`jatayu_core::store::mail::MailStore::set_thread_ai_auto_draft_asked`].
pub(super) fn set_thread_ai_auto_draft_asked(
    store: &SqlStore,
    thread: ThreadId,
    message_count: u32,
) -> Result<()> {
    patch_thread(store, thread, |t| t.ai_auto_draft_asked_at_count = Some(message_count))
}

/// See
/// [`jatayu_core::store::mail::MailStore::set_thread_ai_priority_asked`].
pub(super) fn set_thread_ai_priority_asked(
    store: &SqlStore,
    thread: ThreadId,
    message_count: u32,
) -> Result<()> {
    patch_thread(store, thread, |t| t.ai_priority_asked_at_count = Some(message_count))
}

/// See [`jatayu_core::store::mail::MailStore::merge_threads`].
///
/// Re-seals every message moving out of `others`, not a bare `UPDATE` of
/// the clear `thread_id` column: `Message::thread_id` is also part of the
/// sealed `data` this row carries (the `Record` impl for `Message`, above,
/// writes `thread_id` from the in-memory value on every upsert), so a
/// caller that later decrypts one of these rows -- `thread`,
/// `message_by_uid`, every reader -- must see the same answer the clear
/// column does. [`recompute_thread`] for
/// `keep` and for each of `others` in turn is what then deletes `others`'
/// own rows: with every message moved away, each recompute counts zero
/// messages left under that id and takes the "nothing left of this thread
/// anywhere" branch it already has for an ordinary removal that empties a
/// thread.
pub(super) fn merge_threads(store: &SqlStore, keep: ThreadId, others: &[ThreadId]) -> Result<()> {
    if others.is_empty() {
        return Ok(());
    }
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    for &other in others {
        if other == keep {
            continue; // never asked to merge a thread into itself
        }
        let rows = tx.records(
            "SELECT id, data FROM mail_messages WHERE thread_id = ?1",
            &vals![other.to_string()],
        )?;
        for (id, data) in rows {
            let mid: MailMessageId =
                id.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                    Error::Invalid(e.to_string())
                })?;
            let mut message: Message = store.unseal(&message_aad(mid), &data)?;
            message.thread_id = keep;
            let sealed = store.seal(&message_aad(mid), &message)?;
            let (sql, args) = upsert_stmt(&message, sealed);
            tx.execute(&sql, &args)?;
        }
    }
    recompute_thread(store, tx.as_mut(), keep, &[])?;
    for &other in others {
        if other != keep {
            recompute_thread(store, tx.as_mut(), other, &[])?;
        }
    }
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::remove_uids`].
pub(super) fn remove_uids(
    store: &SqlStore,
    mailbox: MailboxId,
    uids: &[u32],
) -> Result<Vec<(MailMessageId, PackRef)>> {
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let removed = remove_uids_tx(store, tx.as_mut(), mailbox, uids)?;
    tx.commit()?;
    Ok(removed)
}

/// The shared body of [`remove_uids`], [`reset_mailbox`] and
/// [`delete_mailbox`]: drop every named `(mailbox, uid)` membership, delete
/// any message that no mailbox names any more (body included), and
/// recompute every thread touched.
///
/// Every `IN (...)` this builds is chunked to [`IN_CHUNK`] items at a time
/// -- `uids` alone can be tens of thousands long (a mailbox holding that
/// many messages, or `delete_mailbox` handing this every uid it ever
/// tracked), and one placeholder per item past either backend's own limit
/// is exactly what used to make this fail; see [`IN_CHUNK`]'s own docs.
///
/// Returns every message that became genuinely dead -- no mailbox names it
/// any more -- paired with the pack address it was stored under, read back
/// before the row naming it is deleted (afterwards, nothing else remembers
/// it). A message still filed under a *different* mailbox (a Gmail label
/// the removal did not touch) is not dead, and is not in the result: see
/// [`jatayu_core::store::mail::MailStore::remove_uids`]'s own docs for why
/// only "no mailbox left at all" counts.
fn remove_uids_tx(
    store: &SqlStore,
    tx: &mut dyn Sql,
    mailbox: MailboxId,
    uids: &[u32],
) -> Result<Vec<(MailMessageId, PackRef)>> {
    if uids.is_empty() {
        return Ok(Vec::new());
    }
    let mailbox_s = mailbox.to_string();

    // Every `(message_id, thread_id)` pair a removed uid named, gathered
    // chunk by chunk so the two statements below never bind more than
    // `IN_CHUNK` uids at once.
    let mut touched: Vec<(String, String)> = Vec::with_capacity(uids.len());
    for chunk in uids.chunks(IN_CHUNK) {
        let holes = placeholders(2, chunk.len());
        let mut args = vec![Value::Text(mailbox_s.clone())];
        args.extend(chunk.iter().map(|u| Value::Int(i64::from(*u))));

        let rows = tx.query(
            &format!(
                "SELECT mm.message_id, m.thread_id FROM message_mailboxes mm
                 JOIN mail_messages m ON m.id = mm.message_id
                 WHERE mm.mailbox_id = ?1 AND mm.uid IN ({holes})"
            ),
            &args,
        )?;
        for row in rows {
            touched.push((row.text(0)?, row.text(1)?));
        }
        tx.execute(
            &format!("DELETE FROM message_mailboxes WHERE mailbox_id = ?1 AND uid IN ({holes})"),
            &args,
        )?;
    }
    if touched.is_empty() {
        return Ok(Vec::new());
    }

    // A message stays alive as long as *any* mailbox still names it -- one
    // Gmail label removed while another still holds the same physical
    // message is not what "dead" means here. Batch the check, again in
    // chunks, rather than one `COUNT(*)` round trip per touched message:
    // the common case is a mailbox holding tens of thousands of messages
    // that share no other mailbox at all, and that case must not cost tens
    // of thousands of round trips just because it used to cost one
    // over-wide `IN (...)` instead.
    let touched_ids: Vec<String> = touched.iter().map(|(id, _)| id.clone()).collect();
    let mut still_has_a_mailbox: BTreeSet<String> = BTreeSet::new();
    for chunk in touched_ids.chunks(IN_CHUNK) {
        let holes = placeholders(1, chunk.len());
        let args: Vec<Value> = chunk.iter().cloned().map(Value::Text).collect();
        let rows = tx.query(
            &format!(
                "SELECT DISTINCT message_id FROM message_mailboxes WHERE message_id IN ({holes})"
            ),
            &args,
        )?;
        for row in rows {
            still_has_a_mailbox.insert(row.text(0)?);
        }
    }

    let mut orphan_threads: BTreeSet<ThreadId> = BTreeSet::new();
    let mut orphan_ids: Vec<String> = Vec::new();
    for (message_id, thread_id) in &touched {
        if let Ok(tid) = thread_id.parse::<ThreadId>() {
            orphan_threads.insert(tid);
        }
        if !still_has_a_mailbox.contains(message_id) {
            orphan_ids.push(message_id.clone());
        }
    }

    // Read each dead message's pack address before deleting its row --
    // `mail_messages` is the only place that address lives, so this is the
    // last moment it can be read at all.
    let mut removed = Vec::with_capacity(orphan_ids.len());
    for chunk in orphan_ids.chunks(IN_CHUNK) {
        let holes = placeholders(1, chunk.len());
        let args: Vec<Value> = chunk.iter().cloned().map(Value::Text).collect();
        let rows = tx.query(
            &format!(
                "SELECT id, account_id, pack_id, pack_offset, pack_len FROM mail_messages \
                 WHERE id IN ({holes})"
            ),
            &args,
        )?;
        for row in rows {
            let id: MailMessageId =
                row.text(0)?.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                    Error::Invalid(e.to_string())
                })?;
            let account = row.text(1)?;
            let pack: PackId = row
                .text(2)?
                .parse()
                .map_err(|e: <PackId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
            let offset = row.i64(3)? as u64;
            let len = row.i64(4)? as u32;
            removed.push((id, PackRef { account, pack, offset, len }));
        }
        // No mailbox holds this message any more: it, and its body, are
        // gone -- an `EXPUNGE`d message, or the last Gmail label removed.
        tx.execute(&format!("DELETE FROM bodies WHERE message_id IN ({holes})"), &args)?;
        tx.execute(&format!("DELETE FROM mail_messages WHERE id IN ({holes})"), &args)?;
        // Its `mail_message_keys` row stays, naming a message now gone. That
        // is how threading tells "never stored" from "stored, then deleted":
        // a second row with the same `Message-ID` (a larger list copy, or a
        // sent copy beside its draft) never got the key, since the first
        // row held it, and is still there to be found by a scan. See
        // `MailStore::keyed_thread`. Dedupe reads a dead key as absent,
        // the next row stored under it takes it over, and threading drops it
        // once a scan has found nothing (`forget_dead_message_key`).
    }

    for thread_id in orphan_threads {
        recompute_thread(store, tx, thread_id, &[])?;
    }
    Ok(removed)
}

/// See [`jatayu_core::store::mail::MailStore::recount_draft_unread`].
///
/// Finds them by the clear columns alone: a thread holding a draft not
/// flagged `\Seen` whose stored count is not what [`recompute_thread`] would
/// now make it. Once per account: `mail_draft_recounted_accounts` (schema
/// v26) remembers it was done, in the same write, and nothing is scanned
/// again.
pub(super) fn recount_draft_unread(store: &SqlStore, account: AccountId) -> Result<usize> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    if tx
        .query_opt(
            "SELECT 1 FROM mail_draft_recounted_accounts WHERE account_id = ?1",
            &vals![account.to_string()],
        )?
        .is_some()
    {
        return Ok(0);
    }
    let rows = tx.query(
        "SELECT t.id FROM threads t \
         WHERE t.account_id = ?1 \
           AND t.id IN (SELECT thread_id FROM mail_messages \
                        WHERE account_id = ?1 AND flags & 9 = 8) \
           AND t.unread != (SELECT COUNT(*) FROM mail_messages m \
                            WHERE m.thread_id = t.id AND m.flags & 9 = 0)",
        &vals![account.to_string()],
    )?;
    for row in &rows {
        let thread: ThreadId = row
            .text(0)?
            .parse()
            .map_err(|e: <ThreadId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
        recompute_thread(store, tx.as_mut(), thread, &[])?;
    }
    tx.execute(
        "INSERT INTO mail_draft_recounted_accounts (account_id) VALUES (?1) \
         ON CONFLICT (account_id) DO NOTHING",
        &vals![account.to_string()],
    )?;
    tx.commit()?;
    Ok(rows.len())
}

/// See [`jatayu_core::store::mail::MailStore::merge_messages`].
pub(super) fn merge_messages(
    store: &SqlStore,
    keep: MailMessageId,
    others: &[MailMessageId],
) -> Result<Vec<(MailMessageId, PackRef)>> {
    let others: Vec<String> =
        others.iter().filter(|o| **o != keep).map(ToString::to_string).collect();
    if others.is_empty() {
        return Ok(Vec::new());
    }
    let keep_s = keep.to_string();
    let parse_thread = |text: String| -> Result<ThreadId> {
        text.parse()
            .map_err(|e: <ThreadId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))
    };
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let Some(row) =
        tx.query_opt("SELECT thread_id FROM mail_messages WHERE id = ?1", &vals![keep_s.clone()])?
    else {
        return Ok(Vec::new()); // gone since the caller looked: nothing to fold into
    };
    let mut threads = BTreeSet::from([parse_thread(row.text(0)?)?]);
    let mut removed = Vec::with_capacity(others.len());
    for other in others {
        let Some(row) = tx.query_opt(
            "SELECT thread_id, account_id, pack_id, pack_offset, pack_len FROM mail_messages \
             WHERE id = ?1",
            &vals![other.clone()],
        )?
        else {
            continue;
        };
        threads.insert(parse_thread(row.text(0)?)?);
        let pack: PackId = row
            .text(2)?
            .parse()
            .map_err(|e: <PackId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
        let pack = PackRef {
            account: row.text(1)?,
            pack,
            offset: row.i64(3)? as u64,
            len: row.i64(4)? as u32,
        };
        // A mailbox both are filed in keeps `keep`'s filing; the rest move.
        tx.execute(
            "DELETE FROM message_mailboxes WHERE message_id = ?1 AND mailbox_id IN \
             (SELECT mailbox_id FROM message_mailboxes WHERE message_id = ?2)",
            &vals![other.clone(), keep_s.clone()],
        )?;
        tx.execute(
            "UPDATE message_mailboxes SET message_id = ?1 WHERE message_id = ?2",
            &vals![keep_s.clone(), other.clone()],
        )?;
        tx.execute(
            "UPDATE mail_message_keys SET message_id = ?1 WHERE message_id = ?2",
            &vals![keep_s.clone(), other.clone()],
        )?;
        tx.execute("DELETE FROM bodies WHERE message_id = ?1", &vals![other.clone()])?;
        tx.execute("DELETE FROM mail_messages WHERE id = ?1", &vals![other.clone()])?;
        let id: MailMessageId =
            other.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                Error::Invalid(e.to_string())
            })?;
        removed.push((id, pack));
    }
    for thread in threads {
        recompute_thread(store, tx.as_mut(), thread, &[])?;
    }
    tx.commit()?;
    Ok(removed)
}

/// See [`jatayu_core::store::mail::MailStore::reset_mailbox`].
///
/// Deliberately **not** built on [`remove_uids_tx`], even though both start
/// by clearing `message_mailboxes` rows: a `UIDVALIDITY` change means the
/// uids this store remembered may now name different messages, not that the
/// messages themselves are gone. `remove_uids_tx` deletes a message once no
/// mailbox names it any more, which is exactly right for a genuine
/// `EXPUNGE` and exactly wrong here -- it would destroy the very rows
/// [`jatayu_core::store::mail::MailStore::message_by_message_id_header`]
/// exists to rematch against. So this only forgets the mapping: every
/// `message_mailboxes` row naming this mailbox, and every `thread_mailboxes`
/// row it was the reason for, while the `messages` rows -- and each
/// message's membership in *other* mailboxes -- are left exactly as they
/// were.
///
/// Sent's filings also say where a thread sits in its other lists, so forgetting
/// them moves those rows back, until the mailbox's next sync files the replies
/// again: left alone, a reply gone from the server would hold its thread up.
pub(super) fn reset_mailbox(store: &SqlStore, mailbox: MailboxId) -> Result<()> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let replied_to = tx.query(
        "SELECT DISTINCT m.thread_id FROM message_mailboxes mm \
         JOIN mail_messages m ON m.id = mm.message_id \
         JOIN mailboxes mb ON mb.id = mm.mailbox_id \
         WHERE mm.mailbox_id = ?1 AND mb.role = ?2",
        &vals![mailbox.to_string(), MailboxRole::Sent.as_str()],
    )?;
    tx.execute("DELETE FROM message_mailboxes WHERE mailbox_id = ?1", &vals![mailbox.to_string()])?;
    tx.execute("DELETE FROM thread_mailboxes WHERE mailbox_id = ?1", &vals![mailbox.to_string()])?;
    for row in &replied_to {
        let thread: ThreadId = row
            .text(0)?
            .parse()
            .map_err(|e: <ThreadId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
        recompute_thread_mailboxes(tx.as_mut(), thread)?;
    }
    tx.execute(
        "UPDATE mailboxes SET uidvalidity = 0, uidnext = 0, highest_modseq = 0 WHERE id = ?1",
        &vals![mailbox.to_string()],
    )?;
    // The sealed copy of the cursors must agree with the clear columns just
    // rewritten, or a caller reading the record back would see cursors that
    // do not match what a fresh sync actually resumes from.
    if let Some(row) =
        tx.query_opt("SELECT data FROM mailboxes WHERE id = ?1", &vals![mailbox.to_string()])?
    {
        let mut mb: jatayu_core::mail::Mailbox =
            store.unseal(&jatayu_core::store::mail::mailbox_aad(mailbox), &row.bytes(0)?)?;
        mb.uidvalidity = 0;
        mb.uidnext = 0;
        mb.highest_modseq = 0;
        let sealed = store.seal(&jatayu_core::store::mail::mailbox_aad(mailbox), &mb)?;
        let (sql, sql_args) = upsert_stmt(&mb, sealed);
        tx.execute(&sql, &sql_args)?;
    }
    tx.commit()
}

/// See [`jatayu_core::store::mail::MailStore::delete_mailbox`].
///
/// The `uid` scan below is a plain `WHERE mailbox_id = ?1`, not an
/// `IN (...)` -- reading every uid a mailbox holds never binds more than
/// one parameter, however many rows come back, so [`IN_CHUNK`] has nothing
/// to do here. [`remove_uids_tx`], which this hands the whole list to, is
/// what chunks the uids themselves once it builds its own `IN (...)`
/// clauses over them.
pub(super) fn delete_mailbox(
    store: &SqlStore,
    id: MailboxId,
) -> Result<Vec<(MailMessageId, PackRef)>> {
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    let uids: Vec<u32> = tx
        .query("SELECT uid FROM message_mailboxes WHERE mailbox_id = ?1", &vals![id.to_string()])?
        .into_iter()
        .map(|r| Ok(r.i64(0)? as u32))
        .collect::<Result<_>>()?;
    let removed = remove_uids_tx(store, tx.as_mut(), id, &uids)?;
    tx.execute("DELETE FROM thread_mailboxes WHERE mailbox_id = ?1", &vals![id.to_string()])?;
    tx.execute("DELETE FROM mailboxes WHERE id = ?1", &vals![id.to_string()])?;
    tx.commit()?;
    Ok(removed)
}

/// Recompute [`Thread`] `thread_id`'s own aggregates and every
/// `thread_mailboxes` row naming it, from the `messages` and
/// `message_mailboxes` rows that currently exist -- the one place all four
/// writers above (ingest, a flag change, a label change, a removal) meet, so
/// the two views of a thread the module docs describe can never drift apart
/// from each other.
///
/// `hints` are messages this same call just wrote, offered so that creating
/// a *new* thread can seed its subject and participants without a second
/// decrypt of anything: the caller already holds the one message that
/// justified minting the thread. An `update_flags` or `remove_uids` call,
/// which touches only a thread that must already exist, passes none.
///
/// # `thread.category`
///
/// Always overwritten here, from whichever message in the thread now has
/// the latest `date_us` -- a thread's category is never its own decision,
/// only a mirror of its newest message's, the same way `last_date` already
/// is. That is what makes `set_thread_category`'s correction reach the
/// thread at all: it (through [`crate::mail::CategoryRules`] and
/// [`MailStore::recategorize`](jatayu_core::store::mail::MailStore::recategorize))
/// only ever sets a *message's* category, and this is the one place that
/// answer becomes what a thread list actually shows.
///
/// Two consequences of that for [`crate::mail::Category::Priority`], worth
/// spelling out because nothing had to be added here to get either one:
///
/// * A thread whose newest message is the one a VIP correction,
///   [`jatayu_core::vault::Vault::set_thread_priority`] or the
///   model-assisted pass marked `Priority` shows as `Priority` the moment
///   that write lands -- it already is the message with the latest
///   `date_us`, so the very next `recompute_thread` (the one each of those
///   writers triggers itself) picks it up for free.
/// * Once the person's own reply becomes the newest message, the thread
///   stops showing `Priority` on its own, with no extra code anywhere: the
///   rules engine never answers `Priority` for a fresh message (see
///   `crate::mail::categorize`'s own precedence list), so the reply's
///   category -- computed at ingest like any other message's -- is
///   whatever the rules say, almost never `Priority`, and this function
///   simply mirrors that new newest message the way it always does. The
///   one case this does *not* reach is a thread whose newest message was
///   already the person's own at the moment `set_thread_priority` was
///   called -- marking an *earlier* inbound message `Priority` then cannot
///   make the thread show it, since the truly newest message (the already-
///   sent reply) is what this function mirrors regardless; see
///   [`jatayu_core::vault::Vault::set_thread_priority`]'s own docs, which
///   accept exactly that as the fallback case rather than reaching into
///   this function to special-case it.
pub(super) fn recompute_thread(
    store: &SqlStore,
    tx: &mut dyn Sql,
    thread_id: ThreadId,
    hints: &[&Message],
) -> Result<()> {
    // Unread is neither `SEEN` nor `DRAFT` (`MessageFlags::bits`): a draft
    // on the server seldom carries `\Seen`, and is not mail anybody has
    // still to read -- it used to make its thread's row look unread.
    let agg = tx.query_opt(
        "SELECT COUNT(*), COALESCE(SUM(CASE WHEN flags & 9 = 0 THEN 1 ELSE 0 END), 0), \
         COALESCE(MAX(date_us), 0), \
         (SELECT category FROM mail_messages WHERE thread_id = ?1 ORDER BY date_us DESC, id DESC LIMIT 1), \
         COALESCE(MAX(CASE WHEN flags & 4 != 0 THEN 1 ELSE 0 END), 0), \
         COALESCE(MAX(CASE WHEN has_attachments THEN 1 ELSE 0 END), 0), \
         (SELECT id FROM mail_messages WHERE thread_id = ?1 ORDER BY date_us DESC, id DESC LIMIT 1) \
         FROM mail_messages WHERE thread_id = ?1",
        &vals![thread_id.to_string()],
    )?;
    let (count, unread, last_date_us, category, starred, has_attachments, newest_id) = match &agg {
        Some(row) => (
            row.i64(0)?,
            row.i64(1)?,
            row.i64(2)?,
            row.opt_text(3)?.and_then(|c| Category::parse(&c)),
            row.i64(4)? != 0,
            row.i64(5)? != 0,
            row.opt_text(6)?,
        ),
        None => (0, 0, 0, None, false, false, None),
    };

    if count == 0 {
        // Nothing left of this thread anywhere: it, and every per-mailbox
        // row naming it, are gone -- "removal... deleting an empty one."
        tx.execute("DELETE FROM threads WHERE id = ?1", &vals![thread_id.to_string()])?;
        tx.execute(
            "DELETE FROM thread_mailboxes WHERE thread_id = ?1",
            &vals![thread_id.to_string()],
        )?;
        // `recompute_thread_mailboxes` is also the only place that clears a
        // stale `hidden_thread_mailboxes` marker, and this branch used to
        // return before ever reaching it -- harmless on IMAP, where a new
        // thread id is minted per conversation, but not on Gmail, whose
        // thread id is deterministic: a thread that empties here and later
        // gets a new message (or the same one comes back on a re-sync)
        // reuses this exact id, and would otherwise inherit an
        // optimistic-archive marker left over from before it ever emptied.
        // `message_mailboxes`/`mail_messages` are already empty for this
        // thread by this point, so this call's own `NOT IN` subquery drops
        // every marker unconditionally, exactly like the manual delete just
        // above -- it does no less than that delete already did.
        recompute_thread_mailboxes(tx, thread_id)?;
        return Ok(());
    }

    let existing =
        tx.query_opt("SELECT data FROM threads WHERE id = ?1", &vals![thread_id.to_string()])?;
    let mut thread: Thread = match existing {
        Some(row) => store.unseal(&thread_aad(thread_id), &row.bytes(0)?)?,
        None => seed_thread(store, tx, thread_id, hints)?,
    };
    // A new participant seen on any hint message joins the list; an
    // already-known one (by address, case-insensitively) is left alone
    // rather than duplicated or reordered.
    merge_participants(&mut thread.participants, hints);
    thread.last_date = from_us(last_date_us);
    thread.message_count = count as u32;
    thread.unread_count = unread as u32;
    thread.category = category;
    thread.starred = starred;
    thread.has_attachments = has_attachments;
    let (snippet, newest_source) = newest_snippet(store, tx, hints, newest_id.as_deref())?;
    thread.snippet = snippet;
    // A decision model's label is for the message it was decided about. A
    // newer one arriving, or a person settling the category themselves,
    // leaves a label that no longer describes what the thread is filed as
    // -- so it goes, and the next sorting pass (if any) decides afresh.
    if let Some(sorted) = &thread.sorted_as
        && (newest_id.as_deref() != Some(sorted.message.to_string().as_str())
            || newest_source == Some(CategorySource::Person))
    {
        thread.sorted_as = None;
    }
    // A follow-up is about the newest message that is not a draft -- a reply
    // being written does not answer anybody yet. Once another one is newest,
    // somebody has answered, and what is waiting is the next pass's to say.
    // Asked only of the few threads that have one, not of every thread an
    // initial sync recomputes.
    if let Some(follow_up) = &thread.follow_up
        && newest_sent_message(tx, thread_id)?.as_deref()
            != Some(follow_up.message.to_string().as_str())
    {
        thread.follow_up = None;
    }

    let sealed = store.seal(&thread_aad(thread_id), &thread)?;
    let (sql, args) = upsert_stmt(&thread, sealed);
    tx.execute(&sql, &args)?;

    recompute_thread_mailboxes(tx, thread_id)?;
    Ok(())
}

/// Build a brand-new [`Thread`] for a thread id that has never had a row --
/// the first message of a new conversation. Prefers `hints` (already in
/// hand, no extra decrypt); falls back to decrypting whatever this thread's
/// messages already are, for the rare caller that reaches a not-yet-created
/// thread with no hint of its own (a `reset_mailbox` or `remove_uids` call
/// racing a thread that somehow never got its row -- not expected in
/// ordinary operation, but a fallback that answers correctly costs one
/// query on a path that should never be hot).
fn seed_thread(
    store: &SqlStore,
    tx: &mut dyn Sql,
    thread_id: ThreadId,
    hints: &[&Message],
) -> Result<Thread> {
    let now = jiff::Timestamp::now();
    if let Some(first) = hints.first() {
        let mut participants = Vec::new();
        merge_participants(&mut participants, hints);
        return Ok(Thread {
            id: thread_id,
            account_id: first.account_id,
            subject: first.subject.clone(),
            participants,
            last_date: now,
            message_count: 0,
            unread_count: 0,
            category: None,
            snoozed_until: None,
            snippet: String::new(),
            starred: false,
            has_attachments: false,
            ai_categorize_asked_at_count: None,
            ai_auto_draft_asked_at_count: None,
            ai_priority_asked_at_count: None,
            sorted_as: None,
            ai_sorted: None,
            follow_up: None,
            follow_up_asked: None,
            deadline_asked: None,
        });
    }

    let rows = tx.records(
        "SELECT id, data FROM mail_messages WHERE thread_id = ?1 ORDER BY date_us",
        &vals![thread_id.to_string()],
    )?;
    let mut account_id = None;
    let mut subject = String::new();
    let mut participants = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (id, data) in &rows {
        let mid: MailMessageId = id
            .parse()
            .map_err(|e: <ThreadId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
        let m: Message = store.unseal(&message_aad(mid), data)?;
        if account_id.is_none() {
            account_id = Some(m.account_id);
        }
        if subject.is_empty() {
            subject.clone_from(&m.subject);
        }
        for addr in std::iter::once(&m.from).chain(m.to.iter()).chain(m.cc.iter()) {
            if seen.insert(addr.email.to_lowercase()) {
                participants.push(addr.clone());
            }
        }
    }
    Ok(Thread {
        id: thread_id,
        account_id: account_id.ok_or_else(|| {
            Error::Invalid(format!("thread {thread_id} has messages but no account"))
        })?,
        subject,
        participants,
        last_date: now,
        message_count: 0,
        unread_count: 0,
        category: None,
        snoozed_until: None,
        snippet: String::new(),
        starred: false,
        has_attachments: false,
        ai_categorize_asked_at_count: None,
        ai_auto_draft_asked_at_count: None,
        ai_priority_asked_at_count: None,
        sorted_as: None,
        ai_sorted: None,
        follow_up: None,
        follow_up_asked: None,
        deadline_asked: None,
    })
}

/// The snippet [`recompute_thread`] writes into [`Thread::snippet`]: the
/// newest message's own, read from `hints` when it is already in hand (the
/// caller just wrote it, in this same call -- true of every ingest, which is
/// also how the body pass's snippet reaches a thread, since `process_body`
/// sets [`Message::snippet`] and then hands the updated message back through
/// [`jatayu_core::store::mail::MailStore::ingest`] as a hint), or by a
/// single extra decrypt of the newest message otherwise. Bounded to at most
/// one decrypt per recompute, whatever the thread's size -- the same
/// "extend, don't add a second pass" trade [`recompute_thread`]'s own docs
/// describe.
/// The newest message's snippet, and where its category came from -- read
/// together because both come out of the one decrypt.
fn newest_snippet(
    store: &SqlStore,
    tx: &mut dyn Sql,
    hints: &[&Message],
    newest_id: Option<&str>,
) -> Result<(String, Option<CategorySource>)> {
    let Some(newest_id) = newest_id else { return Ok((String::new(), None)) };
    if let Some(m) = hints.iter().find(|m| m.id.to_string() == newest_id) {
        return Ok((m.snippet.clone(), Some(m.category_source)));
    }
    let mid: MailMessageId = newest_id
        .parse()
        .map_err(|e: <MailMessageId as std::str::FromStr>::Err| Error::Invalid(e.to_string()))?;
    Ok(message_by_id(store, tx, mid)?
        .map(|m| (m.snippet, Some(m.category_source)))
        .unwrap_or_default())
}

fn merge_participants(participants: &mut Vec<Address>, hints: &[&Message]) {
    let mut seen: std::collections::HashSet<String> =
        participants.iter().map(|a| a.email.to_lowercase()).collect();
    for m in hints {
        for addr in std::iter::once(&m.from).chain(m.to.iter()).chain(m.cc.iter()) {
            if seen.insert(addr.email.to_lowercase()) {
                participants.push(addr.clone());
            }
        }
    }
}

/// Whether what the person sent in a thread moves it up this mailbox's list. A
/// reply lands only in Sent, but it is as much the conversation moving as an
/// answer to it would be. Not in the lists of what has been thrown away or is
/// not finished: a reply says nothing new about a message in Trash or Spam, or a
/// draft that has not changed.
///
/// `schema::v20` holds the same list, as a migration must, in its own words.
fn moved_by_a_reply(role: Option<MailboxRole>) -> bool {
    !matches!(role, Some(MailboxRole::Trash | MailboxRole::Spam | MailboxRole::Drafts))
}

/// Recompute every `thread_mailboxes` row for `thread_id`, one per mailbox
/// any of its messages is currently filed in, and delete any row for a
/// mailbox that no longer holds one -- the per-mailbox half of
/// [`recompute_thread`].
fn recompute_thread_mailboxes(tx: &mut dyn Sql, thread_id: ThreadId) -> Result<()> {
    // A marker whose mailbox no longer holds any of the thread's messages has
    // done its job: the server-side move landed and sync removed the
    // membership. Left in place it would hide the thread from that mailbox
    // for ever, including from mail that arrives there later.
    tx.execute(
        "DELETE FROM hidden_thread_mailboxes WHERE thread_id = ?1 AND mailbox_id NOT IN ( \
           SELECT mm.mailbox_id FROM message_mailboxes mm \
           JOIN mail_messages m ON m.id = mm.message_id WHERE m.thread_id = ?2 \
         )",
        &vals![thread_id.to_string(), thread_id.to_string()],
    )?;
    // Said of the whole thread rather than per mailbox: what its row draws
    // (`Thread::starred`, `Thread::has_attachments`), so what the list's
    // filters must answer, whichever mailbox the message is filed in. The last
    // is what the person sent in it, which `moved_by_a_reply` lists sort by too.
    let (starred, has_attachments, sent_us) = match tx.query_opt(
        "SELECT COALESCE(MAX(CASE WHEN flags & 4 != 0 THEN 1 ELSE 0 END), 0), \
         COALESCE(MAX(CASE WHEN has_attachments THEN 1 ELSE 0 END), 0), \
         (SELECT COALESCE(MAX(m.date_us), 0) FROM mail_messages m \
            JOIN message_mailboxes mm ON mm.message_id = m.id \
            JOIN mailboxes mb ON mb.id = mm.mailbox_id \
            WHERE m.thread_id = ?2 AND mb.role = ?3) \
         FROM mail_messages WHERE thread_id = ?1",
        &vals![thread_id.to_string(), thread_id.to_string(), MailboxRole::Sent.as_str()],
    )? {
        Some(row) => (row.i64(0)? != 0, row.i64(1)? != 0, row.i64(2)?),
        None => (false, false, 0),
    };
    // The `NOT IN` sub-select is what keeps this from rebuilding a row
    // `hide_thread_from_mailbox` just deleted on purpose:
    // `message_mailboxes` still names the mailbox (the op has not reached a
    // server yet, so it must), but `hidden_thread_mailboxes` says the
    // person -- or the assistant, or a routine -- already asked to have it
    // hidden. See that function's own docs for the whole design.
    let rows = tx.query(
        "SELECT mm.mailbox_id, COALESCE(SUM(CASE WHEN m.flags & 9 = 0 THEN 1 ELSE 0 END), 0), \
         COALESCE(MAX(m.date_us), 0), mb.role \
         FROM message_mailboxes mm JOIN mail_messages m ON m.id = mm.message_id \
         LEFT JOIN mailboxes mb ON mb.id = mm.mailbox_id \
         WHERE m.thread_id = ?1 \
           AND mm.mailbox_id NOT IN ( \
             SELECT mailbox_id FROM hidden_thread_mailboxes WHERE thread_id = ?2 \
           ) \
         GROUP BY mm.mailbox_id, mb.role",
        &vals![thread_id.to_string(), thread_id.to_string()],
    )?;
    let mut live = Vec::with_capacity(rows.len());
    for row in &rows {
        let mailbox_id = row.text(0)?;
        let unread = row.i64(1)?;
        let newest_here = row.i64(2)?;
        let role = row.opt_text(3)?.and_then(|r| MailboxRole::parse(&r));
        let last_date_us =
            if moved_by_a_reply(role) { newest_here.max(sent_us) } else { newest_here };
        tx.execute(
            "INSERT INTO thread_mailboxes
               (thread_id, mailbox_id, last_date_us, unread, starred, has_attachments)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (thread_id, mailbox_id) DO UPDATE SET
               last_date_us = ?3, unread = ?4, starred = ?5, has_attachments = ?6",
            &vals![
                thread_id.to_string(),
                mailbox_id.clone(),
                last_date_us,
                unread,
                starred,
                has_attachments
            ],
        )?;
        live.push(mailbox_id);
    }
    if live.is_empty() {
        tx.execute(
            "DELETE FROM thread_mailboxes WHERE thread_id = ?1",
            &vals![thread_id.to_string()],
        )?;
    } else {
        // Not chunked to `IN_CHUNK`, unlike every other `IN (...)` this
        // module builds: `live` is one row per *mailbox* a single thread's
        // messages are currently filed under, which even a message under
        // every Gmail label anyone has ever created stays orders of
        // magnitude under either backend's parameter limit. It also could
        // not be chunked correctly if it ever grew that large -- a `NOT IN`
        // does not decompose across several statements the way an `IN`
        // does, since each chunk would delete everything the *other*
        // chunks were about to keep.
        let holes = placeholders(2, live.len());
        let mut args = vec![Value::Text(thread_id.to_string())];
        args.extend(live.into_iter().map(Value::Text));
        tx.execute(
            &format!(
                "DELETE FROM thread_mailboxes WHERE thread_id = ?1 AND mailbox_id NOT IN ({holes})"
            ),
            &args,
        )?;
    }
    Ok(())
}

/// See [`jatayu_core::store::mail::MailStore::recategorize`].
///
/// A full decrypt of every message `account` has, on the accepted terms that
/// function's own docs give -- the same trade
/// [`jatayu_core::store::mail::MailStore::message_by_message_id_header`]
/// already makes for a full-account scan. Only messages the rules engine is
/// still allowed to speak for -- see [`sweep_categories`] -- are ever
/// written back.
pub(super) fn recategorize(
    store: &SqlStore,
    account: AccountId,
    rules: &CategoryRules,
) -> Result<u32> {
    // `MailStore::contacts` is a trait method, brought into scope by the
    // `use` above -- the contact book is vault-wide, so it is read once
    // rather than once per batch.
    let contacts = store.contacts()?;
    sweep_categories(
        store,
        account,
        |message| message.category.is_none() || message.category_source == CategorySource::Rules,
        |message| {
            let input = CategorizeInput {
                from: &message.from.email,
                // `List-Id` does not survive on a stored `Message` -- see
                // this function's own trait docs -- so a message that would
                // have read as a newsletter purely on that header, and was
                // never corrected or model-answered since, is the accepted
                // gap in re-running the rules from storage alone.
                // `List-Unsubscribe` is kept (`Message::unsubscribe`, when it
                // named a usable link) for mail synced since it was; older
                // mail is the same gap.
                list_id: None,
                list_unsubscribe: message
                    .unsubscribe
                    .as_ref()
                    .and_then(|u| u.links.first())
                    .map(String::as_str),
                precedence: None,
                auto_submitted: None,
                subject: Some(&message.subject),
                gmail_labels: &message.labels,
                ever_written_to: contacts.has_sent_to(&message.from.email),
            };
            (categorize::categorize(&input, rules), CategorySource::Rules)
        },
    )
}

/// See [`jatayu_core::store::mail::MailStore::correct_category`].
pub(super) fn correct_category(
    store: &SqlStore,
    account: AccountId,
    target: CategoryMatch,
    category: Category,
) -> Result<u32> {
    correct_categories(store, account, &[(target, category)])
}

/// See [`jatayu_core::store::mail::MailStore::correct_categories`]: one
/// sweep, each message given the category of the correction that names it,
/// an exact address before a domain and the last of either.
pub(super) fn correct_categories(
    store: &SqlStore,
    account: AccountId,
    corrections: &[(CategoryMatch, Category)],
) -> Result<u32> {
    if corrections.is_empty() {
        return Ok(0);
    }
    let pick = |email: &str| picked_category(corrections, email);
    sweep_categories(
        store,
        account,
        |message| pick(&message.from.email).is_some(),
        // `eligible` has already said a correction names this sender, so the
        // fallback is never reached.
        |message| (pick(&message.from.email).unwrap_or(Category::Other), CategorySource::Person),
    )
}

/// The category the correction naming `email` gives -- an exact address
/// before a domain, and the last of either -- or `None` when none names it.
fn picked_category(corrections: &[(CategoryMatch, Category)], email: &str) -> Option<Category> {
    let named = |by_sender: bool| {
        corrections
            .iter()
            .rev()
            .find(|(target, _)| {
                matches!(target, CategoryMatch::Sender(_)) == by_sender
                    && matches_target(target, email)
            })
            .map(|(_, category)| *category)
    };
    named(true).or_else(|| named(false))
}

/// See [`jatayu_core::store::mail::MailStore::correct_categories_in`]:
/// [`correct_categories`]'s sweep over `ids` alone.
pub(super) fn correct_categories_in(
    store: &SqlStore,
    ids: &[MailMessageId],
    corrections: &[(CategoryMatch, Category)],
) -> Result<u32> {
    if corrections.is_empty() {
        return Ok(0);
    }
    let pick = |email: &str| picked_category(corrections, email);
    sweep_ids(
        store,
        ids,
        |message| pick(&message.from.email).is_some(),
        |message| (pick(&message.from.email).unwrap_or(Category::Other), CategorySource::Person),
    )
}

/// See [`jatayu_core::store::mail::MailStore::message_ids`]: newest first,
/// straight down `mail_messages_by_account_date`.
pub(super) fn message_ids(store: &SqlStore, account: AccountId) -> Result<Vec<MailMessageId>> {
    store
        .read()
        .query(
            "SELECT id FROM mail_messages WHERE account_id = ?1 ORDER BY date_us DESC",
            &vals![account.to_string()],
        )?
        .into_iter()
        .map(|row| {
            row.text(0)?.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                Error::Invalid(e.to_string())
            })
        })
        .collect()
}

/// Whether `email` is the one address or domain `target` names -- an exact
/// match, case-insensitively, for [`CategoryMatch::Sender`], or the domain
/// half of `email` for [`CategoryMatch::Domain`]. Mirrors
/// [`CategoryRules::for_sender`]'s own matching, but as a yes/no scope test
/// rather than a category lookup: what keeps [`correct_category`]'s sweep to
/// the one sender or domain a correction actually named, rather than every
/// message in the account -- the bug this whole module change exists to fix.
fn matches_target(target: &CategoryMatch, email: &str) -> bool {
    let email = email.trim().to_ascii_lowercase();
    match target {
        CategoryMatch::Sender(s) => s.eq_ignore_ascii_case(&email),
        CategoryMatch::Domain(d) => {
            email.rsplit_once('@').is_some_and(|(_, domain)| domain.eq_ignore_ascii_case(d))
        }
    }
}

/// Shared body of [`recategorize`] and [`correct_category`]: scan every
/// message id of `account`'s, then, batch by batch, decide and (if
/// `resolve` disagrees with what is already there) rewrite each one
/// `eligible` accepts. Batched at [`INGEST_BATCH_ROWS`] rows per
/// transaction, the same size `ingest` itself batches at, so a large
/// mailbox's sweep never holds the vault's single writer for the length of
/// the whole account. Returns how many messages changed.
///
/// # Why every message is re-read inside its own batch transaction
///
/// The id scan above is not itself a transaction, and does not need to be:
/// all it decides is which messages exist, which is safe to let drift
/// slightly stale (a message ingested a moment later simply is not swept
/// this time, exactly as `ingest` racing this call already has to tolerate
/// on every other write path). What must never be stale is what gets
/// written back. Before this fix, a message's *decrypted contents* were
/// captured once, at the same time as the id scan, and reused, unmodified
/// but for `category`, all the way into whichever batch's transaction
/// finally wrote it back -- so a flag or label change from a concurrent
/// sync landing in that window was silently reverted by this sweep's own,
/// now-stale, whole-record upsert.
///
/// The fix is [`message_by_id`]: every message `eligible` and `resolve` are
/// even asked about is read fresh, from inside its own batch's write
/// transaction, immediately before either function runs -- the same
/// targeted read-modify-write [`set_message_category`] already does for one
/// message at a time. `eligible` and `resolve` see, and this writes back,
/// whatever the row actually holds at that moment, with only `category` and
/// `category_source` ever changed on it.
fn sweep_categories(
    store: &SqlStore,
    account: AccountId,
    eligible: impl Fn(&Message) -> bool,
    resolve: impl Fn(&Message) -> (Category, CategorySource),
) -> Result<u32> {
    sweep_categories_with_hook(store, account, eligible, resolve, || {})
}

/// [`sweep_categories`], with one extra seam: `after_scan` runs once, right
/// after the id scan below and before the first batch's write transaction
/// opens -- exactly the window whose staleness this whole module was fixed
/// for. Every production caller goes through [`sweep_categories`], which
/// supplies a no-op; only this crate's own regression coverage
/// (`run_recategorize_staleness_regression`) calls this directly, with a
/// hook that makes a real, committed, concurrent write through the
/// ordinary [`MailStore`] surface -- see that function's own docs for why a
/// hook, rather than a real second thread, is what proves the fix
/// deterministically.
fn sweep_categories_with_hook(
    store: &SqlStore,
    account: AccountId,
    eligible: impl Fn(&Message) -> bool,
    resolve: impl Fn(&Message) -> (Category, CategorySource),
    after_scan: impl FnOnce(),
) -> Result<u32> {
    let ids = message_ids(store, account)?;
    after_scan();
    sweep_ids(store, &ids, eligible, resolve)
}

/// The batches of [`sweep_categories`], over `ids`.
///
/// Each batch is read on a reader first, and only the messages `eligible`
/// accepts as they stand are read again, afresh, inside the batch's write
/// transaction -- so a sweep for one sender holds the writer for that
/// sender's mail, not for decrypting the whole account. What `eligible`
/// passes over cannot become eligible meanwhile: nothing writes a message's
/// sender, and nothing hands a category back to the rules once a model or a
/// person has answered it. Every thread a batch changed is recomputed in the
/// same transaction.
fn sweep_ids(
    store: &SqlStore,
    ids: &[MailMessageId],
    eligible: impl Fn(&Message) -> bool,
    resolve: impl Fn(&Message) -> (Category, CategorySource),
) -> Result<u32> {
    let mut changed = 0u32;
    for batch in ids.chunks(INGEST_BATCH_ROWS) {
        let (where_sql, args) =
            Where::new().in_list("id", batch.iter().map(|id| id.to_string())).finish();
        let rows = store
            .read()
            .records(&format!("SELECT id, data FROM mail_messages WHERE {where_sql}"), &args)?;
        let mut candidates = Vec::new();
        for (id, data) in rows {
            let mid: MailMessageId =
                id.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                    Error::Invalid(e.to_string())
                })?;
            let message: Message = store.unseal(&message_aad(mid), &data)?;
            if eligible(&message) {
                candidates.push(mid);
            }
        }
        if candidates.is_empty() {
            continue;
        }

        let mut conn = store.write();
        let mut tx = conn.begin()?;
        let mut touched: BTreeSet<ThreadId> = BTreeSet::new();
        for mid in candidates {
            // Fresh, from inside this transaction -- see `sweep_categories`'
            // own docs on why. `None` means a concurrent removal took the
            // message since: nothing left to sweep.
            let Some(mut message) = message_by_id(store, tx.as_mut(), mid)? else {
                continue;
            };
            if !eligible(&message) {
                continue;
            }
            let (category, source) = resolve(&message);
            if message.category != Some(category) || message.category_source != source {
                message.category = Some(category);
                message.category_source = source;
                let sealed = store.seal(&message_aad(mid), &message)?;
                let (sql, args) = upsert_stmt(&message, sealed);
                tx.execute(&sql, &args)?;
                touched.insert(message.thread_id);
                changed += 1;
            }
        }
        for thread_id in touched {
            recompute_thread(store, tx.as_mut(), thread_id, &[])?;
        }
        tx.commit()?;
    }
    Ok(changed)
}

/// See [`jatayu_core::store::mail::MailStore::remap_packs`].
///
/// One transaction, on the same "all or nothing" terms every other
/// multi-row write in this module keeps: a caller that sees this return
/// `Ok` may safely call
/// [`jatayu_core::packstore::PackStore::drop_packs`] on the packs `remap`
/// moved messages out of, per that method's own two-step contract.
pub(super) fn remap_packs(
    store: &SqlStore,
    account: AccountId,
    remap: &[(PackRef, PackRef)],
) -> Result<()> {
    if remap.is_empty() {
        return Ok(());
    }
    let mut conn = store.write();
    let mut tx = conn.begin()?;
    for (old, new) in remap {
        let row = tx.query_opt(
            "SELECT id, data FROM mail_messages
             WHERE account_id = ?1 AND pack_id = ?2 AND pack_offset = ?3 AND pack_len = ?4",
            &vals![
                account.to_string(),
                old.pack.to_string(),
                old.offset as i64,
                i64::from(old.len)
            ],
        )?;
        // Not there any more -- the message this pair named was deleted (an
        // `EXPUNGE`, a removed Gmail label with nowhere else left) between
        // `compact` returning and this call running. There is nothing left
        // for the remap to reach; the pack it pointed at is already about
        // to be dropped along with everything else `compact` obsoleted.
        let Some(row) = row else { continue };
        let mid: MailMessageId =
            row.text(0)?.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                Error::Invalid(e.to_string())
            })?;
        let mut message: Message = store.unseal(&message_aad(mid), &row.bytes(1)?)?;
        message.pack = new.clone();
        let sealed = store.seal(&message_aad(mid), &message)?;
        let (sql, args) = upsert_stmt(&message, sealed);
        tx.execute(&sql, &args)?;
    }
    tx.commit()
}

/// Regression coverage for "`recategorize` writes back stale message
/// copies", shared by every driver's own test suite the way
/// [`jatayu_core::packstore::run_pack_store_suite`] is -- see that
/// function's own docs for why this lives beside the code it is proving
/// rather than in the backend-agnostic conformance suite: reproducing the
/// bug needs a write landing in the exact middle of the sweep, which only a
/// hook into this crate's own implementation, not the
/// [`jatayu_core::store::mail::MailStore`] trait every backend answers to
/// alike, can guarantee deterministically.
///
/// # Why a hook, not two real threads
///
/// The bug this pins down only ever showed up under real concurrency: a
/// flag change landing after [`sweep_categories`]'s own id scan but before
/// the affected message's batch transaction ran. Reproducing that with two
/// genuine OS threads would mean racing against however long one batch
/// takes to process -- a window of microseconds once a sweep is down to a
/// single message, far too narrow to hit reliably from outside. A hook run
/// at the exact seam removes the timing question entirely: the concurrent
/// write happens, for certain, in the one place that matters, every time
/// this runs.
#[cfg(any(test, feature = "testing"))]
pub fn run_recategorize_staleness_regression(store: &SqlStore) {
    use jatayu_core::account::{Account, Provider};
    use jatayu_core::mail::{Mailbox, MailboxRole};
    use jatayu_core::store::accounts::AccountStore;

    eprintln!("--- recategorize staleness regression ---");

    let account = Account::new(Provider::Custom, "staleness@example.com");
    let account_id = account.id;
    store.put_account(&account).unwrap();
    let mailbox = Mailbox::new(account_id, "INBOX", MailboxRole::Inbox);
    store.put_mailbox(&mailbox).unwrap();

    let thread_id = ThreadId::new();
    let message_id = MailMessageId::new();
    let message = Message {
        id: message_id,
        account_id,
        thread_id,
        message_id_header: format!("<{message_id}@staleness.example>"),
        date: jiff::Timestamp::now(),
        from: Address::bare("someone@example.com"),
        to: Vec::new(),
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: "staleness regression".into(),
        snippet: String::new(),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 3,
        category: None,
        category_source: CategorySource::Rules,
        pack: PackRef { account: account_id.to_string(), pack: PackId::new(), offset: 0, len: 0 },
        gmail: None,
        invite: None,
        unsubscribe: None,
    };
    store.ingest(account_id, vec![IngestMessage { message, mailbox: mailbox.id, uid: 1 }]).unwrap();

    // Interleave a concurrent flag change -- through the ordinary
    // `MailStore` surface, exactly as sync would make one -- right after
    // the sweep's own id scan and before it writes anything back. See this
    // function's own docs on why a hook, not a real race, is what proves
    // this deterministically.
    let starred = MessageFlags { flagged: true, ..MessageFlags::default() };
    let changed = sweep_categories_with_hook(
        store,
        account_id,
        |_message| true,
        |_message| (Category::Important, CategorySource::Rules),
        || {
            store.set_message_flags(message_id, starred).unwrap();
        },
    )
    .unwrap();
    assert_eq!(changed, 1, "the one message must have been swept");

    let after = store.get_message(message_id).unwrap();
    assert_eq!(after.category, Some(Category::Important), "the sweep's own answer must still land");
    assert_eq!(
        after.flags, starred,
        "a flag change that landed mid-sweep must survive it, not be reverted by a stale rewrite"
    );

    eprintln!("--- recategorize staleness regression passed ---");
}
