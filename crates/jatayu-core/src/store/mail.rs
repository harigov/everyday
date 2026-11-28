//! Storage for mail: mailboxes, messages, threads, bodies, drafts and the
//! outbox.
//!
//! `docs/plans/mail.md` calls this phase 2's storage half, plus the
//! draft/outbox records phase 3 needs early. Eight tables in one trait
//! (compare [`library::LibraryStore`](super::library), which is three) --
//! justified by how tightly they depend on each other: an ingested header
//! updates a thread's aggregates in the same write, a flag change updates
//! the same aggregates by a different door, and a removal can delete a
//! thread outright. Splitting mailboxes from messages from threads across
//! separate traits would not remove that coupling, only hide it behind a
//! seam nothing crosses cleanly.
//!
//! # Two views of a thread, on purpose
//!
//! [`MailStore::thread`] answers with a [`Thread`]'s own aggregates --
//! `message_count`, `unread_count`, `last_date` -- counted over *every*
//! message in it, in whichever mailboxes they are filed under. A mailbox's
//! own list, [`MailStore::list_threads`], pages over `thread_mailboxes`
//! instead, which keeps a *second*, per-mailbox count of the same thread:
//! how many of its messages are actually filed in *this* mailbox, and when
//! the most recent of those arrived, or of what the person sent in the thread
//! if that is later. A reply lands only in Sent, and moves the thread up every
//! list it is filed in, as an answer to it would, Trash, Spam and Drafts apart.
//! The two are otherwise allowed to disagree -- a draft being saved, mail that
//! landed only in Archive, or a label applied to one message but not the rest,
//! must not make every mailbox it touches jump to the top of its own list. A
//! thread read from a list carries that second date as its `last_date`, so a
//! row always says the date it is listed by. [`MailStore::ingest`],
//! [`MailStore::update_flags`], [`MailStore::update_labels`] and
//! [`MailStore::remove_uids`] all recompute both views, in the same write,
//! every time either one could have changed.
//!
//! # Clear columns
//!
//! What an index is built from, and nothing else: a mailbox's role and its
//! sync cursors (a folder called "Sent" is not a secret, and a sync task has
//! to read them before it has decrypted anything); a message's thread,
//! date, flags (packed, see [`crate::mail::MessageFlags::bits`]), size,
//! category and pack address; a thread's own aggregates; an op's account,
//! state, origin *kind* and `not_before`; a draft's account, state, origin
//! kind and `in_reply_to`. Every subject, every address, every body, every
//! label name and every folder's actual name stay sealed -- see
//! `jatayu-store-sql`'s own module docs for the exact table, which this
//! trait's implementation must agree with column for column.

use crate::error::Result;
use crate::id::{AccountId, BlobId, DraftId, MailMessageId, MailboxId, OpId, ThreadId};
use crate::mail::{
    Body, Category, CategoryRules, CategorySource, ContactBook, Draft, DraftState, Invite,
    MailSorting, MailWriting, Mailbox, Message, MessageFlags, Op, RemoteImageSettings, Thread,
};
use crate::packstore::PackRef;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One header the sync engine fetched, on its way into [`MailStore::ingest`].
///
/// `message` already carries its resolved [`crate::mail::Message::thread_id`]
/// -- threading itself (the server's own thread id where one exists, JWZ
/// where it does not) is `jatayu-mail`'s job, done before this is built,
/// not this trait's. `mailbox` and `uid` are where the sync engine found it,
/// which is what lets the same physical message arrive twice under two
/// different Gmail labels without being two rows: `ingest` upserts by
/// `message.id`, and writes one `message_mailboxes` row per distinct
/// `(mailbox, uid)` an [`IngestMessage`] named for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestMessage {
    pub message: Message,
    pub mailbox: MailboxId,
    pub uid: u32,
}

/// Filters for [`MailStore::list_threads`]. `None` on any field means "do
/// not filter on this at all"; every set field is ANDed with the rest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ThreadFilter {
    /// `Some(true)` for only threads with an unread message in this
    /// mailbox; `Some(false)` for only fully-read ones.
    pub unread: Option<bool>,
    pub category: Option<Category>,
    /// `Some(true)` for only snoozed threads (`snoozed_until` in the
    /// future); `Some(false)` for only threads that are not.
    pub snoozed: Option<bool>,
    /// Only threads whose newest message, in whichever mailbox it is filed,
    /// is dated before this -- [`Thread::last_date`], not the per-mailbox
    /// date the list is ordered by. What Quick Cleanup's "older than" asks:
    /// a conversation with anything newer is not old mail.
    pub last_before: Option<Timestamp>,
    /// `Some(true)` for only threads with a starred message, in whichever
    /// mailbox it is filed -- what [`Thread::starred`] says; `Some(false)`
    /// for only threads with none.
    pub starred: Option<bool>,
    /// The same for an attachment -- what [`Thread::has_attachments`] says.
    pub has_attachments: Option<bool>,
}

/// How many of one mailbox's threads carry one category -- a row of
/// [`MailStore::category_counts`]. `category` is `None` for the threads not
/// categorised yet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCount {
    pub category: Option<Category>,
    /// Threads carrying it.
    pub threads: u64,
    /// Of those, the ones with something unread in this mailbox.
    pub unread: u64,
}

/// One badge the mail sidebar shows: the unread total of `mailboxes`' threads,
/// either the ones not snoozed (`snoozed: false`, an ordinary mailbox or a
/// unified row of several) or only the snoozed ones (`snoozed: true`, the
/// Snoozed row). `key` is the caller's own name for the badge, handed back
/// unchanged in [`UnreadBadge::key`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadTarget {
    pub key: String,
    pub mailboxes: Vec<MailboxId>,
    pub snoozed: bool,
}

/// What [`UnreadTarget`] asked for: the sum of [`Thread::unread_count`] over
/// the newest [`UNREAD_BADGE_WINDOW`] threads each member mailbox lists
/// (newest first, filtered by `snoozed` exactly as `list_threads` filters),
/// a thread listed by two members counted once. The window is what the
/// sidebar has always counted, so the numbers do not move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadBadge {
    pub key: String,
    pub unread: u64,
}

/// How many of each mailbox's newest threads an [`UnreadBadge`] counts.
pub const UNREAD_BADGE_WINDOW: u32 = 200;

/// Every badge `targets` ask for, counted from
/// [`MailStore::listed_unread`] -- each member mailbox's list read once, however
/// many targets name it, and nothing decrypted. See [`UnreadBadge`] for what
/// each number is.
pub fn unread_badges(store: &dyn MailStore, targets: &[UnreadTarget]) -> Result<Vec<UnreadBadge>> {
    use std::collections::{HashMap, HashSet};
    let mut lists: Vec<(MailboxId, ThreadFilter)> = Vec::new();
    let mut index: HashMap<(MailboxId, bool), usize> = HashMap::new();
    for target in targets {
        for &mailbox in &target.mailboxes {
            index.entry((mailbox, target.snoozed)).or_insert_with(|| {
                lists.push((
                    mailbox,
                    ThreadFilter { snoozed: Some(target.snoozed), ..Default::default() },
                ));
                lists.len() - 1
            });
        }
    }
    let rows = store.listed_unread(&lists, UNREAD_BADGE_WINDOW)?;
    Ok(targets
        .iter()
        .map(|target| {
            let mut seen = HashSet::new();
            let mut unread = 0u64;
            for &mailbox in &target.mailboxes {
                let Some(list) = index.get(&(mailbox, target.snoozed)).and_then(|&i| rows.get(i))
                else {
                    continue;
                };
                for &(thread, count) in list {
                    if seen.insert(thread) {
                        unread += u64::from(count);
                    }
                }
            }
            UnreadBadge { key: target.key.clone(), unread }
        })
        .collect())
}

/// One optimistic local change, as [`MailStore::apply_and_enqueue`] makes it:
/// each is exactly what the single-row method it names does.
#[derive(Debug, Clone, PartialEq)]
pub enum LocalChange {
    /// [`MailStore::set_message_flags`].
    Flags(MailMessageId, MessageFlags),
    /// [`MailStore::set_message_labels`].
    Labels(MailMessageId, Vec<String>),
    /// [`MailStore::hide_thread_from_mailbox`].
    Hide(ThreadId, MailboxId),
    /// [`MailStore::set_thread_snoozed_until`].
    Snooze(ThreadId, Option<Timestamp>),
}

/// One page of a listing as `(thread, listed-by date)` keys, and the cursor
/// for the next -- what [`MailStore::list_thread_keys`] answers.
pub type ThreadKeyPage = (Vec<(ThreadId, Timestamp)>, Option<String>);

/// One page of [`Thread`]s, keyset-paged -- see `jatayu-store-sql::keyset`
/// for why a mailbox pages this way rather than by offset.
///
/// `next_cursor` is opaque, exactly the way
/// [`KeyCursor::encode`](../../jatayu_store_sql/keyset/struct.KeyCursor.html#method.encode)
/// is: a caller holds the string and hands it back as `cursor` on the next
/// call, and never inspects it. `None` means this was the last page. The
/// type carrying it is `String`, not the store crate's own cursor type,
/// because this trait lives in a crate that `jatayu-store-sql` depends on,
/// never the other way round.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadPage {
    pub threads: Vec<Thread>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

/// The persistence contract for mail.
pub trait MailStore: Send + Sync {
    // ---- mailboxes --------------------------------------------------------

    /// Every mailbox synced for `account`, in no particular order -- a
    /// handful to a few dozen rows, so sorting for display is the caller's
    /// business, the same contract [`AccountStore::list_accounts`]
    /// (`super::accounts::AccountStore::list_accounts`) makes.
    fn list_mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>>;

    fn get_mailbox(&self, id: MailboxId) -> Result<Mailbox>;

    /// Insert or replace, including its sync cursors. Implementations must
    /// be idempotent.
    fn put_mailbox(&self, mailbox: &Mailbox) -> Result<()>;

    /// Delete the mailbox and every `message_mailboxes` /
    /// `thread_mailboxes` row naming it, recomputing (and, where a thread's
    /// last member elsewhere is also gone, deleting) every thread this
    /// touches. Messages that are members of another mailbox too --
    /// Gmail's All Mail, most often -- survive; a message with no mailbox
    /// left at all is deleted along with its body.
    ///
    /// Returns every message this deletion made genuinely dead -- no
    /// mailbox names it any more -- paired with the [`PackRef`] it was
    /// stored under, on the same terms [`MailStore::remove_uids`] does: the
    /// caller is expected to tell the pack store and the search index to
    /// forget each one.
    fn delete_mailbox(&self, id: MailboxId) -> Result<Vec<(MailMessageId, PackRef)>>;

    // ---- bulk header ingest ------------------------------------------------

    /// Upsert every message in `messages`, their `message_mailboxes` rows,
    /// and recompute every thread and `thread_mailboxes` row any of them
    /// touched -- see the module docs for what "recompute" means for each.
    ///
    /// One call is one unit of durability from the caller's point of view,
    /// but not necessarily one transaction: a first sync hands this
    /// thousands of headers, and an implementation may batch internally
    /// (see `jatayu-store-sql`'s `upsert_batched`) so a giant mailbox
    /// never holds the vault's single writer for the length of the whole
    /// call. `messages` empty is a no-op.
    fn ingest(&self, account: AccountId, messages: Vec<IngestMessage>) -> Result<()>;

    // ---- flag / label changes, and removal, by (mailbox, uid) --------------

    /// Change the flags of the message filed as `uid` in `mailbox`,
    /// recomputing the thread it belongs to and every `thread_mailboxes` row
    /// naming it. A `(mailbox, uid)` this store has never ingested is not an
    /// error -- the sync engine's own diff can name a uid that arrived and
    /// left between two syncs -- and is a no-op.
    fn update_flags(&self, mailbox: MailboxId, uid: u32, flags: MessageFlags) -> Result<()>;

    /// [`MailStore::update_flags`] for many uids of one mailbox, each change
    /// made exactly as that makes one -- but a few hundred to a transaction,
    /// each thread they touch recomputed once per transaction rather than
    /// once per message. A uid this store does not hold is a no-op.
    ///
    /// A change that fails loses only itself: every other change still
    /// lands, and the first error comes back once all have been tried. A
    /// caller that keeps a server's change cursor (`HIGHESTMODSEQ`) should
    /// hold it back on an error, or the lost change is never reported again.
    fn update_flags_many(&self, mailbox: MailboxId, changes: &[(u32, MessageFlags)]) -> Result<()> {
        let mut first_err = None;
        for &(uid, flags) in changes {
            if let Err(e) = self.update_flags(mailbox, uid, flags) {
                first_err.get_or_insert(e);
            }
        }
        first_err.map_or(Ok(()), Err)
    }

    /// The flags stored for each of `uids` filed in `mailbox`, read from the
    /// clear column -- nothing is decrypted. A uid the mailbox does not hold
    /// is left out. What sync compares a server's report against, to write
    /// only what changed.
    fn stored_flags(
        &self,
        mailbox: MailboxId,
        uids: &[u32],
    ) -> Result<std::collections::HashMap<u32, MessageFlags>> {
        let mut out = std::collections::HashMap::with_capacity(uids.len());
        for &uid in uids {
            if let Some(m) = self.message_by_uid(mailbox, uid)? {
                out.insert(uid, m.flags);
            }
        }
        Ok(out)
    }

    /// Replace the label set of the message filed as `uid` in `mailbox`.
    /// Whole-set rather than add/remove, the same contract
    /// [`crate::account::Account::identities`]'s callers already keep for a
    /// list a caller has fully in hand: the sync engine reads the server's
    /// `X-GM-LABELS` (or IMAP keywords) whole and hands the whole set back.
    fn update_labels(&self, mailbox: MailboxId, uid: u32, labels: Vec<String>) -> Result<()>;

    /// Remove every message named by `(mailbox, uid)` in `uids` from that
    /// mailbox -- an `EXPUNGE`, or a Gmail label removed. Recomputes the
    /// thread and every `thread_mailboxes` row each touched message
    /// belonged to; a message left with no mailbox at all is deleted, body
    /// and all. `uids` empty is a no-op.
    ///
    /// Returns every message that removal made genuinely dead -- deleted
    /// because no mailbox named it any more -- paired with the [`PackRef`]
    /// it was stored under. A message still filed under a *different*
    /// mailbox (one Gmail label removed while another still holds the same
    /// physical message) is not dead and is not in the result. What the
    /// caller does with it is not this trait's business -- see
    /// `jatayu_service::mail::sync::passes` for the sync engine's own
    /// removal path, which is what actually tells the pack store to mark
    /// each one dead and the search index to forget it.
    fn remove_uids(
        &self,
        mailbox: MailboxId,
        uids: &[u32],
    ) -> Result<Vec<(MailMessageId, PackRef)>>;

    // ---- the inbox query ----------------------------------------------------

    /// One mailbox's threads, newest first by what is filed in *this mailbox*
    /// or was sent in the thread, keyset-paged over `thread_mailboxes (mailbox_id, last_date_us DESC,
    /// thread_id)` -- the index the plan names as the one the inbox reads.
    /// Returns [`Thread`] summaries only, never a message body, each with
    /// `last_date` set to the date it is listed by.
    fn list_threads(
        &self,
        mailbox: MailboxId,
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage>;

    /// Threads from any of `mailboxes`, merged into one list: newest
    /// activity first, on the same keyset [`MailStore::list_threads`] pages
    /// one mailbox by -- each thread placed as [`MailStore::list_threads`]
    /// places it in whichever listed mailbox holds it -- with the same `filter` applied
    /// to every one. Typically one mailbox of the same role from each
    /// account, which is what the unified Inbox is; [`MailStore::list_threads`]
    /// is exactly this method with one mailbox in the slice, and must
    /// answer identically to it.
    ///
    /// `mailboxes` empty is an empty page, never "every mailbox".
    ///
    /// A thread filed in two of the listed mailboxes -- a Gmail label and
    /// the inbox, both asked for -- has a row in each, and is returned once
    /// per *page*: a second row landing on the same page as the first is
    /// skipped. One landing on a later page is not, since a page cannot
    /// know what an earlier one held; a caller that might list such a pair
    /// dedupes by [`Thread::id`] as it appends pages. Mailboxes of the same
    /// role from different accounts can never share a thread, so the
    /// unified Inbox never sees this.
    fn list_threads_across(
        &self,
        mailboxes: &[MailboxId],
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage>;

    /// Which of `threads` [`MailStore::list_threads_across`] would find in
    /// `mailboxes` under `filter`, on whichever page -- for a caller holding a
    /// row it needs to ask about by id rather than page through a mailbox to
    /// look for it. In no particular order, each thread once. Either list
    /// empty is an empty answer.
    fn threads_listed(
        &self,
        mailboxes: &[MailboxId],
        filter: &ThreadFilter,
        threads: &[ThreadId],
    ) -> Result<Vec<ThreadId>>;

    /// For each of `lists`, the first page [`MailStore::list_threads`] would
    /// answer for that mailbox and filter with `limit` -- the same threads in
    /// the same order -- as each thread's id and [`Thread::unread_count`],
    /// read from clear columns rather than decrypted. What the unread badges
    /// count (see [`unread_badges`]).
    fn listed_unread(
        &self,
        lists: &[(MailboxId, ThreadFilter)],
        limit: u32,
    ) -> Result<Vec<Vec<(ThreadId, u32)>>> {
        lists
            .iter()
            .map(|(mailbox, filter)| {
                Ok(self
                    .list_threads(*mailbox, filter, None, limit)?
                    .threads
                    .iter()
                    .map(|t| (t.id, t.unread_count))
                    .collect())
            })
            .collect()
    }

    /// [`MailStore::list_threads`] without the threads: each listed thread's
    /// id and the date it is listed by, and the same cursor. Nothing is
    /// decrypted, for a caller that needs only which threads, in order.
    fn list_thread_keys(
        &self,
        mailbox: MailboxId,
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadKeyPage> {
        let page = self.list_threads(mailbox, filter, cursor, limit)?;
        Ok((page.threads.iter().map(|t| (t.id, t.last_date)).collect(), page.next_cursor))
    }

    /// The threads named in `ids` that this store has, each its own record
    /// as [`MailStore::thread`] answers it, without the messages. In no
    /// particular order; an id it does not have is left out.
    fn threads_by_ids(&self, ids: &[ThreadId]) -> Result<Vec<Thread>> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            match self.thread(id) {
                Ok((thread, _)) => out.push(thread),
                Err(crate::error::Error::NotFound { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Every thread of `account`'s carrying `category`, across every
    /// mailbox, newest first. What a split-inbox tab reads, once phase 7
    /// assigns categories -- the query works today against whatever
    /// `category` this store already holds.
    fn threads_in_category(
        &self,
        account: AccountId,
        category: Category,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage>;

    // ---- thread detail ------------------------------------------------------

    /// One thread's own record, and every message in it, oldest first --
    /// what opening a thread reads. Bodies are not included; a reader asks
    /// for each with [`MailStore::get_body`] as it draws them, which is what
    /// keeps opening a thread from paying for every message's text at once.
    fn thread(&self, id: ThreadId) -> Result<(Thread, Vec<Message>)>;

    /// Fold `others` into `keep`: every message currently filed under one
    /// of `others` moves to `keep`, `keep`'s own aggregates and
    /// `thread_mailboxes` rows are recomputed from the result, and every
    /// thread in `others` -- left with no messages at all -- is deleted
    /// along with its own `thread_mailboxes` rows, the same way
    /// [`MailStore::remove_uids`] already deletes a thread emptied by a
    /// removal.
    ///
    /// What a real threading `Merge` resolves to when a message's
    /// `References` chain names more than one thread this account already
    /// has -- two separate conversations turning out, on new evidence, to
    /// be the same one. `others` empty is a no-op.
    fn merge_threads(&self, keep: ThreadId, others: &[ThreadId]) -> Result<()>;

    /// One message by its own id, headers and flags only — never its body.
    /// What `jatayu-service::mail::view` reads to find a message's sender
    /// before it will answer a `remote_image` request for it: a permission
    /// check needs the `From` address, and a thread view already has a
    /// `Vec<Message>` in hand for everything else, so this exists only for
    /// the caller that has nothing but the id. Also what composing a reply or
    /// a forward reads a subject, quoted body and recipients from, and what
    /// the outbox executor's `Lookups` reads a reply's parent from.
    fn get_message(&self, id: MailMessageId) -> Result<Message>;

    /// The thread message `id` is in, or `None` for a message this store
    /// does not have -- from the clear column, nothing decrypted.
    fn thread_of(&self, id: MailMessageId) -> Result<Option<ThreadId>> {
        match self.get_message(id) {
            Ok(m) => Ok(Some(m.thread_id)),
            Err(crate::error::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    // ---- bodies ------------------------------------------------------------

    fn put_body(&self, body: &Body) -> Result<()>;

    /// [`MailStore::put_body`] for a whole batch, in one transaction where
    /// the backend can offer one -- what the bodies pass calls instead of a
    /// loop, so committing a batch of a hundred messages is one fsync
    /// rather than a hundred. The default just loops; a backend with no
    /// notion of a multi-statement transaction loses nothing by not
    /// overriding it.
    fn put_bodies(&self, bodies: &[Body]) -> Result<()> {
        for body in bodies {
            self.put_body(body)?;
        }
        Ok(())
    }

    fn get_body(&self, message_id: MailMessageId) -> Result<Body>;

    // ---- drafts ------------------------------------------------------------

    fn put_draft(&self, draft: &Draft) -> Result<()>;

    /// One draft by id -- what the compose window opens, and what
    /// `send_draft`/`undo_send`/`discard_draft` all load before deciding
    /// whether the state transition they are asked for is legal.
    fn get_draft(&self, id: DraftId) -> Result<Draft>;

    /// Every draft of `account`'s, most recently touched first -- Drafts,
    /// unfiltered; the interface narrows by [`crate::mail::DraftState`]
    /// itself, the same way a shelf narrows by
    /// [`crate::library::ItemStatus`] in Rust rather than in a second query
    /// shape.
    fn list_drafts(&self, account: AccountId) -> Result<Vec<Draft>>;

    /// `account`'s drafts still being written or queued to send, most recently
    /// touched first -- every draft but the sent and discarded ones, which
    /// pile up (one per message ever sent) and which the Outbox and a
    /// thread's moved replies never need decrypting. A backend with a state
    /// column filters there; this default filters [`list_drafts`].
    ///
    /// [`list_drafts`]: MailStore::list_drafts
    fn list_open_drafts(&self, account: AccountId) -> Result<Vec<Draft>> {
        Ok(self
            .list_drafts(account)?
            .into_iter()
            .filter(|d| matches!(d.state, DraftState::Editing | DraftState::Queued { .. }))
            .collect())
    }

    /// [`MailStore::list_open_drafts`], and the sent drafts touched at or
    /// after `sent_since` besides -- what a thread shows its replies on their
    /// way out from. Most recently touched first.
    fn list_live_drafts(&self, account: AccountId, sent_since: Timestamp) -> Result<Vec<Draft>> {
        Ok(self
            .list_drafts(account)?
            .into_iter()
            .filter(|d| match d.state {
                DraftState::Editing | DraftState::Queued { .. } => true,
                DraftState::Sent => d.updated_at >= sent_since,
                DraftState::Discarded => false,
            })
            .collect())
    }

    fn delete_draft(&self, id: DraftId) -> Result<()>;

    // ---- the outbox ----------------------------------------------------------

    fn enqueue_op(&self, op: &Op) -> Result<()>;

    /// Every op of `account`'s that is [`crate::mail::OpState::Pending`] and
    /// due -- `not_before <= now` -- oldest due first, capped at `limit`.
    /// What the account task's drain loop reads on every pass.
    fn due_ops(&self, account: AccountId, now: Timestamp, limit: u32) -> Result<Vec<Op>>;

    /// [`MailStore::due_ops`], but only the ops aimed at no thread: every op
    /// on a draft -- `Send`, `AppendDraft`, `DiscardDraft` -- and any on a
    /// single message. What a drain that wants only the sends reads, so a
    /// backlog of thread moves ahead of a send in creation order cannot hide
    /// it past `limit`. None of these is ever held back behind another op.
    fn due_unthreaded_ops(&self, account: AccountId, now: Timestamp, limit: u32)
    -> Result<Vec<Op>>;

    /// The earliest `not_before` among `account`'s
    /// [`crate::mail::OpState::Pending`] ops, due or not -- `None` when
    /// there are none. What the account task's `select!` sleeps until, so an
    /// undo-send or a send-at op is woken the moment its window expires
    /// rather than on [`crate::mailsync`]'s own poll cadence; the same path
    /// paces retry backoff, since a backed-off op is `Pending` with a later
    /// `not_before` like any other.
    ///
    /// An op [`MailStore::due_ops`] holds back behind an older pending op of
    /// the same thread does not count: it cannot drain before that elder
    /// does, so its own `not_before`, already past, is no moment to wake for.
    fn next_pending_op_at(&self, account: AccountId) -> Result<Option<Timestamp>>;

    /// Every op of `account`'s left [`crate::mail::OpState::InFlight`] --
    /// normally a moment between one `drain_outbox` pass claiming an op and
    /// that same pass finishing it, but a crash or a kill between the two
    /// strands it there for good, since nothing else ever moves an op out of
    /// `InFlight`. What the account task reads once, before its first drain,
    /// to put every stranded op back to work.
    fn in_flight_ops(&self, account: AccountId) -> Result<Vec<Op>>;

    /// Replace an op whole -- a state transition, an attempt counted, a
    /// `last_error` recorded. Callers build the next value with
    /// [`crate::mail::Op::transition_to`] rather than this trait offering a
    /// narrower "just the state" update, on the same reasoning every other
    /// `save_*` in this crate takes a whole record: two writers narrowing
    /// different fields of the same op at once is not a thing the outbox
    /// ever does, since only the drain loop that holds it in flight ever
    /// writes to it.
    fn update_op(&self, op: &Op) -> Result<()>;

    /// One op by id -- what `undo_send` reads before it dares cancel it: it
    /// must see the *current* state and `not_before`, not the ones the
    /// caller happened to hold from when it was enqueued a second ago.
    fn get_op(&self, id: OpId) -> Result<Op>;

    /// Every op whose [`crate::mail::Origin::kind`] is `kind` -- `"assistant"`,
    /// `"mcp"`, `"routine"`, `"person"` -- most recently updated first,
    /// capped at `limit`. What answers "what did the assistant do": the
    /// caller reads `origin` off each returned op for the conversation or
    /// client it names, since only the kind is a clear column.
    fn ops_by_origin(&self, kind: &str, limit: u32) -> Result<Vec<Op>>;

    /// The last `limit` ops whose [`crate::mail::OpTarget`] named `thread`
    /// directly, most recently due first -- including a failed one, so a
    /// thread's own "recent actions" line can say "Couldn't archive:
    /// {error}" beside itself, not only what eventually succeeded. What a
    /// thread's "archived by the assistant"/"moved by an MCP client" marks
    /// read `origin` off.
    ///
    /// An op whose target is a [`DraftId`] (or, if one is ever minted, a bare
    /// [`MailMessageId`]) never appears here: only a [`ThreadId`] target is
    /// tracked by the clear column this reads, on the reasoning
    /// `jatayu-store-sql`'s own `Record` impl for [`Op`] gives for leaving
    /// the other two `None`.
    fn ops_for_thread(&self, thread: ThreadId, limit: u32) -> Result<Vec<Op>>;

    // ---- resolution and reset ------------------------------------------------

    /// Every `(mailbox, uid)` pair message `id` is currently filed under --
    /// the forward direction of [`MailStore::message_by_uid`], and what the
    /// outbox executor's `Lookups` implementation resolves a thread or
    /// message target against before it can `STORE`, `MOVE` or label
    /// anything on a live session. A Gmail message under two labels answers
    /// with two pairs; a plain IMAP message ordinarily answers with one.
    fn message_locations(&self, id: MailMessageId) -> Result<Vec<(MailboxId, u32)>>;

    /// Every `(thread, message, mailbox, uid)` filing of every message in
    /// `threads`, in one read -- what opening a thread and a page of search
    /// results ask, rather than [`MailStore::message_locations`] once per
    /// message.
    fn thread_filings(
        &self,
        threads: &[ThreadId],
    ) -> Result<Vec<(ThreadId, MailMessageId, MailboxId, u32)>>;

    /// The message filed as `uid` in `mailbox`, or `None`.
    fn message_by_uid(&self, mailbox: MailboxId, uid: u32) -> Result<Option<Message>>;

    /// The message `key` names in `account` -- a keyed hash of a
    /// `Message-ID`, see `Vault::mail_message_key` -- or `None`, also for a
    /// key whose message is gone. What sync asks before storing a message it
    /// has not seen this run: the same message filed in a second mailbox
    /// (Gmail's Sent and All Mail) must be one row, whatever task saw it
    /// first.
    fn message_by_key(&self, account: AccountId, key: &str) -> Result<Option<MailMessageId>>;

    /// What `key` names in `account`, as [`MailStore::message_by_key`] finds
    /// it but telling apart the two ways it can find nothing: `None` for a key
    /// never stored, and `Some((id, None))` for one still naming a message
    /// since deleted -- when another row with the same `Message-ID` may be
    /// stored, unkeyed, since the key went to the first. `Some((id,
    /// Some(thread)))` names a live message and the thread it is in, from
    /// clear columns.
    fn keyed_thread(
        &self,
        account: AccountId,
        key: &str,
    ) -> Result<Option<(MailMessageId, Option<ThreadId>)>> {
        match self.message_by_key(account, key)? {
            Some(id) => Ok(Some((id, self.thread_of(id)?))),
            None => Ok(None),
        }
    }

    /// Remember which message each key names. A key already naming a live
    /// message keeps it: the first row stored is the one. A key naming a
    /// message since deleted is taken over.
    ///
    /// Removing a message leaves its key in place, still naming it: that is
    /// how [`MailStore::keyed_thread`] can say "since deleted" rather than
    /// "never stored".
    fn put_message_keys(&self, account: AccountId, keys: &[(String, MailMessageId)]) -> Result<()>;

    /// Drop `key` from `account` if the message it names is gone, and keep it
    /// if that message is still there. Threading calls this once a full scan
    /// has found no other row with the same `Message-ID`, so the next lookup
    /// of that key reads "never stored" without another scan.
    fn forget_dead_message_key(&self, account: AccountId, key: &str) -> Result<()>;

    /// Drop every `account` key whose message is gone, once there are more
    /// than `above` of them; returns how many went. A dead key is kept on
    /// purpose (a reply to an expunged message can still find a copy of it
    /// stored under the same `Message-ID`, see [`MailStore::keyed_thread`]),
    /// but not without bound: past `above` the oldest replies' chance of
    /// meeting one is worth less than the rows. A store with no keys answers
    /// 0, as this default does.
    fn prune_dead_message_keys(&self, account: AccountId, above: u64) -> Result<u64> {
        let _ = (account, above);
        Ok(0)
    }

    /// Have `account`'s messages stored before keys existed been keyed (and
    /// their duplicates merged)? See [`MailStore::mark_account_keyed`].
    fn account_keyed(&self, account: AccountId) -> Result<bool>;

    /// Say `account`'s existing messages are keyed, so it is done once.
    fn mark_account_keyed(&self, account: AccountId) -> Result<()>;

    /// Call `each` with every message `account` has stored, one at a time --
    /// what keying the existing ones reads. A full, decrypting scan.
    fn each_message(&self, account: AccountId, each: &mut dyn FnMut(Message)) -> Result<()>;

    /// Fold `others` into `keep`, which is the same message stored more than
    /// once: each of their mailbox filings moves to `keep` (or goes, where
    /// `keep` is filed there already), they and their bodies are deleted, and
    /// every thread involved is recomputed. Returns the rows deleted with the
    /// pack address each was stored under, as
    /// [`MailStore::remove_uids`] does, for the caller to mark dead and take
    /// out of the search index.
    fn merge_messages(
        &self,
        keep: MailMessageId,
        others: &[MailMessageId],
    ) -> Result<Vec<(MailMessageId, PackRef)>>;

    /// Recompute every thread of `account` whose unread count still counts
    /// a draft, as counts did before drafts were left out of them, once per
    /// account: a second call does nothing. Returns how many were.
    fn recount_draft_unread(&self, account: AccountId) -> Result<usize>;

    /// The message in `account` whose `Message-ID` header is
    /// `message_id_header`, or `None`. What rematching after a
    /// `UIDVALIDITY` reset uses instead of trusting the uids the server
    /// handed out before: a message's `Message-ID` does not change when its
    /// uid does.
    fn message_by_message_id_header(
        &self,
        account: AccountId,
        message_id_header: &str,
    ) -> Result<Option<Message>>;

    /// Every uid this store believes is currently filed in `mailbox` --
    /// what a `UID SEARCH` diff (or QRESYNC's `VANISHED`, on a client that
    /// has it) is compared against to find what the server no longer has.
    fn uid_set(&self, mailbox: MailboxId) -> Result<Vec<u32>>;

    /// The uids in `mailbox` of every message not also filed in `other`.
    ///
    /// Asked of the message rather than by comparing the two mailboxes' uids:
    /// a message is filed once per mailbox, so two copies a server holds under
    /// one `Message-ID` can leave the same message under different uids in
    /// each.
    fn uids_filed_without(&self, mailbox: MailboxId, other: MailboxId) -> Result<Vec<u32>>;

    /// Every message in `mailbox` whose body has not been fetched yet, with
    /// its uid *in that mailbox*, newest first, capped at `limit` -- what
    /// the bodies pass reads instead of walking every uid `mailbox` has and
    /// decrypting each one to ask.
    ///
    /// "Not fetched yet" is `pack_len = 0` -- the sentinel a header ingested
    /// before its body arrives is stored with (a real sealed pack's length
    /// is never zero, even for an empty message, because the AEAD overhead
    /// alone is non-zero; `jatayu-service`'s sync engine is the one place
    /// that writes and reads this sentinel by name, as
    /// `mail::sync::ingest::pending_pack_ref`/`is_pending`) -- so this is a
    /// query over a clear column, the same terms [`MailStore::uid_set`] and
    /// [`MailStore::unread_counts`] already run on, not a decrypt of every
    /// row in the mailbox the way scanning [`MailStore::message_by_uid`]
    /// one uid at a time would be.
    fn pending_bodies(&self, mailbox: MailboxId, limit: u32) -> Result<Vec<(Message, u32)>>;

    /// Forget every `message_mailboxes` row naming `mailbox`, and reset its
    /// sync cursors to zero, without touching the messages themselves or any
    /// *other* mailbox's membership. What a `UIDVALIDITY` change asks for:
    /// the uids this store remembered for this mailbox may now point at
    /// different messages, so the safe answer is to forget the mapping and
    /// resync it, rematching by `Message-ID` where possible rather than
    /// trusting a uid that means something new. Threads and
    /// `thread_mailboxes` rows this mailbox touched are recomputed exactly
    /// as [`MailStore::remove_uids`] would recompute them for every uid it
    /// held.
    fn reset_mailbox(&self, mailbox: MailboxId) -> Result<()>;

    // ---- optimistic local writes -------------------------------------------
    //
    // What a person's own action writes locally, in the same vault write
    // that enqueues the `Op` telling the account task to make the server
    // agree -- see `docs/plans/mail.md`'s "What an action does" and
    // `jatayu_service::domains::mail`, the one caller of every method
    // below. Each is keyed by the id the interface already holds *before*
    // any op has reached a server, which is why these are not simply
    // `update_flags`/`update_labels` again: those two are keyed by
    // `(mailbox, uid)`, the sync engine's own vocabulary for a change the
    // server has already confirmed, and a just-enqueued op has nothing of
    // the kind to offer yet.

    /// Set message `id`'s flags directly, ahead of the server confirming
    /// them -- the optimistic half of [`crate::mail::apply_optimistic`] for
    /// [`crate::mail::OpKind::MarkRead`], `MarkUnread`, `Star` and `Unstar`.
    /// Recomputes the thread it belongs to, on the same terms
    /// [`MailStore::update_flags`] does. A message id this store has never
    /// ingested is a no-op, not an error -- a permanently failed op's revert
    /// racing a message that was deleted by a concurrent sync must not
    /// itself fail.
    fn set_message_flags(&self, id: MailMessageId, flags: MessageFlags) -> Result<()>;

    /// As [`MailStore::set_message_flags`], for
    /// [`crate::mail::OpKind::Label`] and [`crate::mail::OpKind::Unlabel`].
    fn set_message_labels(&self, id: MailMessageId, labels: Vec<String>) -> Result<()>;

    /// Set message `id`'s [`crate::mail::Invite`] directly -- what
    /// `respond_to_invite` calls once it has queued the `REPLY`, so
    /// [`crate::mail::Invite::my_response`] reflects the answer immediately
    /// rather than waiting for the reply to round-trip back through sync. No
    /// thread recompute, unlike [`MailStore::set_message_flags`]: an
    /// invitation is not one of the aggregates a [`crate::mail::Thread`] row
    /// keeps. A message id this store has never ingested is a no-op, on the
    /// same terms `set_message_flags` already is.
    fn set_message_invite(&self, id: MailMessageId, invite: Option<Invite>) -> Result<()>;

    /// Set what message `id` keeps of its `List-Unsubscribe` header -- what
    /// an unsubscribe calls once it has asked the sender, to stamp
    /// [`crate::mail::ListUnsubscribe::asked_at`], and to keep the header of
    /// a message synced before headers were kept once it has been read from
    /// the message itself. No thread recompute, as for
    /// [`MailStore::set_message_invite`]. A message id this store has never
    /// ingested is a no-op.
    fn set_message_unsubscribe(
        &self,
        id: MailMessageId,
        unsubscribe: Option<crate::mail::ListUnsubscribe>,
    ) -> Result<()>;

    /// Hide `thread` from `mailbox`'s own list -- the optimistic half of
    /// [`crate::mail::OpKind::Archive`], [`crate::mail::OpKind::Trash`] and
    /// [`crate::mail::OpKind::Move`]: the `thread_mailboxes` row for
    /// `(thread, mailbox)` is deleted, and the pair is durably marked
    /// hidden so a later flag or label write's recomputation (every one of
    /// which rebuilds `thread_mailboxes` from `message_mailboxes`) does not
    /// quietly bring it back before the op has even reached a server.
    /// `message_mailboxes` itself is left exactly as it was: it is what
    /// resolves the op against a real `(mailbox, uid)` to act on, so this
    /// is only ever the client's own record of what it has *asked for*,
    /// kept apart from what the server has *confirmed* -- Gmail's own
    /// "archive" (dropping the `\Inbox` label) becomes durably true only
    /// once that confirmation lands. A thread with no row for `mailbox` is
    /// still marked hidden, so a flag change immediately after does not
    /// resurrect it either.
    fn hide_thread_from_mailbox(&self, thread: ThreadId, mailbox: MailboxId) -> Result<()>;

    /// The exact inverse of [`MailStore::hide_thread_from_mailbox`]: clear
    /// every hidden marker it left for `thread`, then recompute every
    /// `thread_mailboxes` row for `thread` from `message_mailboxes` --
    /// which [`MailStore::hide_thread_from_mailbox`] never touched, so this
    /// reconstructs exactly the row it hid, uid included, restoring
    /// whichever ones a permanently failed `Archive`, `Trash` or `Move` op
    /// hid.
    fn restore_thread_mailboxes(&self, thread: ThreadId) -> Result<()>;

    /// Clear the one marker [`MailStore::hide_thread_from_mailbox`] left for
    /// `(thread, mailbox)`, then recompute `thread`'s `thread_mailboxes` rows
    /// -- what a permanently failed op that hid it there undoes. Unlike
    /// [`MailStore::restore_thread_mailboxes`], a marker another op still
    /// waiting left in a different mailbox stays where it is.
    fn unhide_thread_from_mailbox(&self, thread: ThreadId, mailbox: MailboxId) -> Result<()>;

    /// Every message filed in `mailbox` whose thread is listed there -- not
    /// hidden by an op still waiting -- as `(thread, message)` ids, decrypting
    /// nothing; only `threads`' when given. What deleting threads for good
    /// from a Trash or Spam, or emptying one, names its ops from.
    fn listed_messages_in(
        &self,
        mailbox: MailboxId,
        threads: Option<&[ThreadId]>,
    ) -> Result<Vec<(ThreadId, MailMessageId)>>;

    /// [`MailStore::hide_thread_from_mailbox`] for each thread-targeted op's
    /// thread, and [`MailStore::enqueue_op`] for each op, all in one
    /// transaction: emptying a Trash of thousands is one commit rather than
    /// two per conversation, and never half done.
    fn hide_and_enqueue(&self, mailbox: MailboxId, ops: &[Op]) -> Result<()>;

    /// Every one of `changes`, each made exactly as the method it names makes
    /// it, then every op in `ops` enqueued -- in one transaction where the
    /// backend has them. A thread whose messages a flag or label change
    /// touched is recomputed once, after all of them, rather than once per
    /// message. What a batch thread action writes: one commit for the batch,
    /// not two per thread.
    fn apply_and_enqueue(&self, changes: &[LocalChange], ops: &[Op]) -> Result<()> {
        for change in changes {
            match change {
                LocalChange::Flags(id, flags) => self.set_message_flags(*id, *flags)?,
                LocalChange::Labels(id, labels) => self.set_message_labels(*id, labels.clone())?,
                LocalChange::Hide(thread, mailbox) => {
                    self.hide_thread_from_mailbox(*thread, *mailbox)?
                }
                LocalChange::Snooze(thread, until) => {
                    self.set_thread_snoozed_until(*thread, *until)?
                }
            }
        }
        for op in ops {
            self.enqueue_op(op)?;
        }
        Ok(())
    }

    /// Set message `id`'s own category directly -- what the model-assisted
    /// categorisation pass writes once it has an answer for a message the
    /// rules could only call `Other`, on the same optimistic-write terms
    /// [`MailStore::set_message_flags`] already keeps. Recomputes the
    /// thread it belongs to, so the answer reaches `thread.category`
    /// immediately, and writes [`crate::mail::CategorySource::Model`]
    /// alongside it, which is what keeps a later [`MailStore::recategorize`]
    /// backfill from ever overwriting this answer. Deliberately narrower
    /// than [`MailStore::recategorize`]: this never touches
    /// [`crate::mail::CategoryRules`], because a model's one-off answer is
    /// not a standing correction the way a person's own is.
    ///
    /// A no-op -- the category it is handed is dropped, not written -- when
    /// the message it is asked to recategorise already carries
    /// [`crate::mail::CategorySource::Person`]. A person's own mark (a VIP
    /// correction, or one thread set through
    /// [`crate::vault::Vault::set_thread_priority`]) was made on
    /// purpose, and the model-assisted pass re-reading the same thread a
    /// minute later must not quietly talk them out of it; only another
    /// person's own action -- through this same door, or through
    /// [`MailStore::set_message_category_with_source`] -- may ever replace
    /// it. This is the one asymmetry in an otherwise optimistic write: every
    /// other case behaves exactly as before.
    fn set_message_category(&self, id: MailMessageId, category: Category) -> Result<()>;

    /// As [`MailStore::set_message_category`], but letting the caller name
    /// which [`CategorySource`] to stamp, rather than always
    /// [`CategorySource::Model`] -- what
    /// [`crate::vault::Vault::set_thread_priority`] calls so that one
    /// thread marked by hand records [`CategorySource::Person`], the same
    /// source a VIP correction writes, and for the same reason: so that
    /// neither [`MailStore::recategorize`]'s backfill nor
    /// [`MailStore::set_message_category`]'s own model-pass writer -- see
    /// its guard above -- ever overwrites it. Recomputes the thread it
    /// belongs to, on the same terms `set_message_category` does. A message
    /// id this store has never ingested is a no-op, on the same terms
    /// `set_message_category` already is.
    fn set_message_category_with_source(
        &self,
        id: MailMessageId,
        category: Category,
        source: CategorySource,
    ) -> Result<()>;

    /// Set (or clear, with `None`) `thread`'s own `snoozed_until` -- the
    /// optimistic write behind [`crate::mail::OpKind::Snooze`], and also
    /// what the minute scheduler calls with `None` once a snooze's moment
    /// has passed (see [`MailStore::due_snoozed_threads`]), since bringing a
    /// thread back from snooze needs no server round trip at all -- snooze
    /// is local-only, per the plan's phase 7 section.
    fn set_thread_snoozed_until(&self, thread: ThreadId, until: Option<Timestamp>) -> Result<()>;

    /// Record that `jatayu_service::mail::ai`'s categorisation pass has now
    /// asked about `thread`, at `message_count` -- see
    /// [`crate::mail::Thread::ai_categorize_asked_at_count`]. A no-op if
    /// `thread` has since been deleted (its last message removed between
    /// the ask and this write), the same tolerance
    /// [`MailStore::set_thread_snoozed_until`] already has for the same
    /// race.
    fn set_thread_ai_categorize_asked(&self, thread: ThreadId, message_count: u32) -> Result<()>;

    /// As [`MailStore::set_thread_ai_categorize_asked`], for the auto-draft
    /// pass -- see
    /// [`crate::mail::Thread::ai_auto_draft_asked_at_count`].
    fn set_thread_ai_auto_draft_asked(&self, thread: ThreadId, message_count: u32) -> Result<()>;

    /// As [`MailStore::set_thread_ai_categorize_asked`], for the
    /// model-assisted pass that promotes an `Important` thread to
    /// [`Category::Priority`] -- see
    /// [`crate::mail::Thread::ai_priority_asked_at_count`].
    fn set_thread_ai_priority_asked(&self, thread: ThreadId, message_count: u32) -> Result<()>;

    /// As [`MailStore::set_thread_ai_categorize_asked`], for sorting on a
    /// decision model -- see [`crate::mail::Thread::ai_sorted`].
    fn set_thread_ai_sorted(&self, thread: ThreadId, mark: crate::mail::SortMark) -> Result<()>;

    /// The follow-up pass's answer for one thread: its
    /// [`crate::mail::Thread::follow_up_asked`] set to `mark` and its
    /// [`crate::mail::Thread::follow_up`] to `follow_up`, together -- but only
    /// while the thread still has `mark.message_count` messages and
    /// `mark.message` is still its newest message that is not a draft. One
    /// that has moved on since it was read -- even with the same count, a
    /// reply sent as its draft is deleted -- is left as it is, for the next
    /// pass to ask about afresh, rather than given an answer about a message
    /// that is no longer its newest. Answers whether it wrote; a thread this
    /// store does not have is `false`.
    fn set_thread_follow_up(
        &self,
        thread: ThreadId,
        mark: crate::mail::FollowUpMark,
        follow_up: Option<crate::mail::FollowUp>,
    ) -> Result<bool>;

    /// Only [`crate::mail::Thread::follow_up_asked`], on the terms
    /// [`MailStore::set_thread_follow_up`] writes it, with the thread's
    /// follow-up left exactly as stored -- for a thread asked about already,
    /// whose count only a draft moved. A follow-up dismissed meanwhile stays
    /// dismissed.
    fn set_thread_follow_up_asked(
        &self,
        thread: ThreadId,
        mark: crate::mail::FollowUpMark,
    ) -> Result<bool>;

    /// The deadline pass asked about a thread:
    /// [`crate::mail::Thread::deadline_asked`] set to `mark`, on the terms
    /// [`MailStore::set_thread_follow_up_asked`] writes its mark -- only while
    /// the thread is still as it was read. Answers whether it wrote.
    fn set_thread_deadline_asked(
        &self,
        thread: ThreadId,
        mark: crate::mail::FollowUpMark,
    ) -> Result<bool>;

    /// A person dismissed a thread's follow-up: it goes, and
    /// [`crate::mail::Thread::follow_up_asked`] stays, so it is not asked
    /// about again until something new arrives. A thread this store does not
    /// have is a no-op.
    fn clear_thread_follow_up(&self, thread: ThreadId) -> Result<()>;

    /// Every thread, across every account, whose `snoozed_until` is set and
    /// has passed `now` -- what the minute scheduler reads to decide which
    /// threads return to the inbox this tick. Oldest-due first, capped at
    /// `limit` the same way [`MailStore::due_ops`] is, so one very large
    /// backlog of snoozes cannot make a single tick unbounded.
    fn due_snoozed_threads(&self, now: Timestamp, limit: u32) -> Result<Vec<ThreadId>>;

    // ---- unread counts --------------------------------------------------------

    /// Every mailbox of `account`'s, paired with how many of its threads
    /// are unread in it -- a clear-column aggregate over `thread_mailboxes`
    /// that decrypts nothing at all. What the app bar's badge and the
    /// mailbox list's counts both read.
    fn unread_counts(&self, account: AccountId) -> Result<Vec<(MailboxId, u64)>>;

    /// `mailbox`'s threads counted by category, one row per category that
    /// has any -- what the inbox's category tabs show beside each name. A
    /// snoozed thread is left out, as [`MailStore::list_threads`] leaves it
    /// out of the list those tabs filter. A clear-column aggregate, like
    /// [`MailStore::unread_counts`]: nothing is decrypted.
    fn category_counts(&self, mailbox: MailboxId) -> Result<Vec<CategoryCount>>;

    // ---- the Overview's mail widgets ----------------------------------------

    /// Every message of `account`'s dated in `[from, to)`, oldest first,
    /// leaving out any a spam folder holds -- what the Overview's "who sends
    /// you the most" and "mail coming in" are counted from.
    ///
    /// A decrypt of every row in the window rather than a clear-column
    /// aggregate, and it has to be: who a message is from and who it went to
    /// are sealed, and those are the whole question. The window is what keeps
    /// it bounded -- the interface asks for at most a quarter at a time.
    ///
    /// Spam is left out here rather than by the caller because only the store
    /// can see which folders a message is filed in. Trash is not: mail
    /// somebody deleted unread is still mail they were sent, and the sender
    /// who fills the bin is the one most worth knowing about.
    fn messages_between(
        &self,
        account: AccountId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Message>>;

    /// The messages of `threads` that are filed in `mailbox`, oldest first
    /// (`date`, then `id`). An id naming no thread adds nothing; any number of
    /// ids may be asked for at once.
    ///
    /// What Quick Cleanup and the Feed's newsletter finder count. A thread is
    /// listed in an Inbox because one of its messages is there, and the rest
    /// of it may be archived, in Trash or in Spam. Reading these rather than
    /// every message in a window of the whole account is also what keeps the
    /// count to what it can use.
    fn messages_filed_in(&self, mailbox: MailboxId, threads: &[ThreadId]) -> Result<Vec<Message>>;

    // ---- garbage collection --------------------------------------------------

    /// Every attachment or inline-image blob a synced message's [`Body`]
    /// still names, across every account -- what
    /// [`JournalStore::collect_garbage`](super::JournalStore::collect_garbage)
    /// treats as live. See `crate::mail::PartRef::blob`.
    fn attachment_blob_refs(&self) -> Result<Vec<BlobId>>;

    /// Every blob any draft still holds, in any state and for any account:
    /// the files attached to it ([`Draft::attachments`]) and the pictures
    /// pasted into its body (`<img data-blob>` in [`Draft::body_html`]),
    /// as [`draft_blob_refs_of`] reads them.
    ///
    /// What [`JournalStore::collect_garbage`](super::JournalStore::collect_garbage)
    /// also treats as live. A draft is the one place a blob can be wanted for
    /// longer than the collector's grace: a message written on Friday and
    /// scheduled for Monday, or left open in a window over a weekend, holds
    /// its attachments by nothing but this record. Without this walk the
    /// first sweep after a day deleted them, and the message went out -- or
    /// was sent later -- without them. An outbox [`Op`] names its draft, not
    /// a blob, so this is the whole of what a queued send needs.
    fn draft_blob_refs(&self) -> Result<Vec<BlobId>>;

    /// Every pack id `account`'s messages currently point at, deduplicated
    /// -- the "store's referenced-pack query" half of a
    /// [`crate::packstore::ReferencedSnapshot`], so a
    /// [`crate::packstore::PackStore::compact`] call's own orphan sweep can
    /// tell an old pack nothing references any more (safe to reclaim) from
    /// one still holding live mail (not). See that method's own docs for
    /// the whole of the contract this feeds, and
    /// [`MailStore::referenced_snapshot`] for the ordinary way to reach it.
    fn referenced_pack_ids(&self, account: AccountId) -> Result<Vec<crate::id::PackId>>;

    /// A [`crate::packstore::ReferencedSnapshot`] safe to hand
    /// [`crate::packstore::PackStore::compact`]: reads `packs`'s own
    /// [`crate::packstore::PackStore::high_water_mark`] *first*, and only
    /// then calls [`MailStore::referenced_pack_ids`] -- the ordering
    /// [`crate::packstore::ReferencedSnapshot`]'s whole safety argument
    /// depends on, so every caller in this codebase builds a snapshot
    /// through this method rather than the two pieces by hand.
    fn referenced_snapshot(
        &self,
        packs: &dyn crate::packstore::PackStore,
        account: AccountId,
    ) -> Result<crate::packstore::ReferencedSnapshot> {
        let high_water = packs.high_water_mark(&account.to_string())?;
        let referenced = self.referenced_pack_ids(account)?;
        Ok(crate::packstore::ReferencedSnapshot::new(referenced, high_water))
    }

    /// Rewrite the pack address of every message a
    /// [`crate::packstore::PackStore::compact`] call moved, in one
    /// transaction -- the "commit" half of that method's own two-step
    /// contract; see its docs for the whole of it. For each `(old, new)`
    /// pair, whichever `mail_messages` row currently names `old`'s exact
    /// pack, offset and length is updated to `new`'s instead; a row that no
    /// longer matches `old` -- the message was deleted by a concurrent
    /// removal between `compact` returning and this call running -- is left
    /// alone, since there is nothing left for the remap to reach.
    ///
    /// # The calling contract this exists to make possible
    ///
    /// A caller of `PackStore::compact` must call this, and see it return
    /// `Ok`, before it calls `PackStore::drop_packs` on the same result's
    /// obsolete packs, and must not let anything else it does not control
    /// run in between (a concurrent `compact` on the same account, most of
    /// all -- the vault's single-writer invariant is what every caller
    /// today relies on to rule that out). Concretely: `compact`, then
    /// `remap_packs`, then `drop_packs` -- exactly the sequence
    /// `jatayu_service::mail::sync::task` runs between an account's sync
    /// passes; see that module's own docs for where and when.
    fn remap_packs(&self, account: AccountId, remap: &[(PackRef, PackRef)]) -> Result<()>;

    // ---- remote-image permissions --------------------------------------------

    /// The standing allow-list -- senders and domains someone has said yes
    /// to for good. `RemoteImageSettings::default()` (nobody allowed yet)
    /// when nothing has been saved, on the same reasoning
    /// `AgentStore::settings` returns a real, off default rather than an
    /// `Option` every caller would have to unwrap the same way.
    fn remote_image_settings(&self) -> Result<RemoteImageSettings>;

    fn put_remote_image_settings(&self, settings: &RemoteImageSettings) -> Result<()>;

    // ---- the contact index --------------------------------------------------

    /// The whole sealed contact book -- see [`crate::mail::ContactBook`]'s
    /// own docs for why this is one small row rather than a query over
    /// every message. `ContactBook::default()` (nobody written to or heard
    /// from yet) when nothing has been saved, on the same reasoning
    /// [`MailStore::remote_image_settings`] answers a real, empty default.
    fn contacts(&self) -> Result<ContactBook>;

    fn put_contacts(&self, book: &ContactBook) -> Result<()>;

    // ---- categorisation -------------------------------------------------

    /// `account`'s sealed corrections — see [`crate::mail::categorize`].
    /// [`CategoryRules::default`] (nobody has corrected anything yet) when
    /// nothing has been saved, on the same reasoning
    /// [`MailStore::remote_image_settings`] answers a real, empty default.
    fn category_rules(&self, account: AccountId) -> Result<CategoryRules>;

    fn put_category_rules(&self, account: AccountId, rules: &CategoryRules) -> Result<()>;

    /// Re-run [`crate::mail::categorize::categorize`] over every message of
    /// `account` whose category is still `None`, or whose
    /// [`crate::mail::CategorySource`] is [`crate::mail::CategorySource::Rules`],
    /// against `rules` — recomputing each touched thread's own aggregate
    /// category alongside it, and writing
    /// [`crate::mail::CategorySource::Rules`] back for whichever it
    /// changed. Returns how many messages changed.
    ///
    /// What `recategorize_mail`'s one-off backfill calls: a full sweep of
    /// the account, but a deliberately *narrow* one — a message whose
    /// category a model already answered, or a person already corrected by
    /// name (through [`MailStore::set_message_category`] or
    /// [`MailStore::correct_category`] respectively), is never one of the
    /// messages this call is allowed to touch, however much `rules` would
    /// now disagree with it. Only a rules-only answer, including no answer
    /// at all, is ever fair game — see [`crate::mail::CategorySource`]'s own
    /// docs for why that ranking exists. A full decrypt of every message in
    /// the account, on the same accepted terms
    /// [`MailStore::message_by_message_id_header`]'s own docs give a
    /// full-account scan: rare, deliberate, and never on a sync's hot path.
    ///
    /// Only the signals a stored [`Message`] still carries — its sender, its
    /// Gmail labels, and the contact book — are available here; the raw
    /// `List-Id`/`Precedence` headers a fresh sync sees are not kept on the
    /// row, so a message once ingested is re-categorised on sender, label
    /// and correction alone. See `crate::mail::categorize`'s own docs on
    /// [`crate::mail::categorize::CategorizeInput`] for why that is an
    /// accepted gap rather than a missing feature.
    fn recategorize(&self, account: AccountId, rules: &CategoryRules) -> Result<u32>;

    /// Apply one person's standing correction — every message of
    /// `account`'s whose sender matches `target` (see
    /// [`crate::mail::CategoryMatch`]) is set to `category`, and
    /// [`crate::mail::CategorySource::Person`] is written alongside it,
    /// recomputing each touched thread's own aggregate category too.
    /// Returns how many messages changed.
    ///
    /// Deliberately narrower than [`MailStore::recategorize`], and in the
    /// opposite direction: this never consults [`crate::mail::CategoryRules`]
    /// to decide who is eligible, and it overrides *any* existing category
    /// — a model's own answer included — for a message matching `target`,
    /// because naming one sender or domain by hand is exactly the
    /// deliberate, narrow act that should outrank whatever answered before
    /// it. What it must never do is reach a message whose sender does not
    /// match `target` at all — the bug this exists to fix let one
    /// correction reshuffle every category in the account, including
    /// messages from senders the correction never named.
    ///
    /// What [`Vault::correct_mail_category`](crate::Vault::correct_mail_category)
    /// calls, once its own caller has already saved the correction itself
    /// via [`MailStore::put_category_rules`] — this method only sweeps the
    /// account; recording the standing rule for *future* mail is a separate
    /// step its caller is responsible for.
    fn correct_category(
        &self,
        account: AccountId,
        target: crate::mail::CategoryMatch,
        category: Category,
    ) -> Result<u32>;

    /// [`MailStore::correct_category`] for several senders or domains at
    /// once, in one sweep of the account rather than one each -- a sweep
    /// decrypts every message the account has, so a person moving forty
    /// senders out of Newsletters waits for one, not forty. A message is
    /// matched the way [`crate::mail::CategoryRules::for_sender`] matches: an
    /// exact address before a domain, and the last of either when two name
    /// it. An empty `corrections` changes nothing. Returns how many messages
    /// changed.
    fn correct_categories(
        &self,
        account: AccountId,
        corrections: &[(crate::mail::CategoryMatch, Category)],
    ) -> Result<u32>;

    /// Every message id `account` has, from the clear column, newest first
    /// -- what [`MailStore::correct_categories_in`] is handed in chunks, so a
    /// caller can let other writes in between them, and so a sweep cut off
    /// part way (the vault locked) has already done the mail anyone sees.
    fn message_ids(&self, account: AccountId) -> Result<Vec<MailMessageId>> {
        let mut dated = Vec::new();
        self.each_message(account, &mut |m| dated.push((m.date, m.id)))?;
        dated.sort_by(|a, b| b.cmp(a));
        Ok(dated.into_iter().map(|(_, id)| id).collect())
    }

    /// [`MailStore::correct_categories`] over only the messages named in
    /// `ids`: each one a correction names is given that correction's category
    /// (an exact address before a domain, the last of either) with
    /// [`CategorySource::Person`], read afresh inside the write that changes
    /// it, and every thread touched is recomputed in that same write. The
    /// messages no correction names are read on a reader and never hold the
    /// writer. Returns how many changed.
    fn correct_categories_in(
        &self,
        ids: &[MailMessageId],
        corrections: &[(crate::mail::CategoryMatch, Category)],
    ) -> Result<u32>;

    // ---- sorting by a decision model ------------------------------------

    /// The categories mail is sorted into -- see [`crate::mail::sorting`].
    /// [`MailSorting::default`] (the starting list) when nothing has been
    /// saved, on the same reasoning [`MailStore::remote_image_settings`]
    /// answers a real default.
    fn mail_sorting(&self) -> Result<MailSorting>;

    fn put_mail_sorting(&self, sorting: &MailSorting) -> Result<()>;
    /// What the person has said about how mail is written for them. The
    /// defaults until somebody saves it.
    fn mail_writing(&self) -> Result<MailWriting>;
    /// Replace it.
    fn put_mail_writing(&self, writing: &MailWriting) -> Result<()>;
    /// What writing help has learned from the replies the person sent -- see
    /// [`crate::mail::learning`]. Nothing learned until something is saved.
    fn voice_learning(&self) -> Result<crate::mail::VoiceLearning>;
    /// Replace it.
    fn put_voice_learning(&self, learning: &crate::mail::VoiceLearning) -> Result<()>;

    /// A decision model's answer for one message: its category set to
    /// `category`, [`crate::mail::CategorySource::Model`] written beside it,
    /// its thread recomputed, and the thread's
    /// [`crate::mail::Thread::sorted_as`] set to `sorted_as` for this
    /// message -- in one transaction, so a thread is never shown filed
    /// under one tab with the label of another.
    ///
    /// On [`MailStore::set_message_category`]'s terms otherwise: a message
    /// carrying [`crate::mail::CategorySource::Person`] is left as it is,
    /// and one this store does not have is a no-op. Answers whether it
    /// wrote anything.
    fn sort_message(&self, id: MailMessageId, category: Category, sorted_as: &str) -> Result<bool>;
}

// ---- associated data --------------------------------------------------

pub fn mailbox_aad(id: MailboxId) -> Vec<u8> {
    format!("everyday.mailbox.v1:{id}").into_bytes()
}

pub fn message_aad(id: MailMessageId) -> Vec<u8> {
    format!("everyday.mail_message.v1:{id}").into_bytes()
}

pub fn thread_aad(id: ThreadId) -> Vec<u8> {
    format!("everyday.thread.v1:{id}").into_bytes()
}

/// Bound to the message it belongs to, not to a `BodyId` of its own -- a
/// body has no id but the message's, the same one-to-one relationship
/// `entries.summary` has with `entries.data`.
pub fn body_aad(id: MailMessageId) -> Vec<u8> {
    format!("everyday.mail_body.v1:{id}").into_bytes()
}

/// One account's row of [`crate::mail::CategoryRules`] -- per-account,
/// unlike [`remote_image_settings_aad`] and [`contacts_aad`], because a
/// correction on one mailbox says nothing about another.
pub fn category_rules_aad(account: AccountId) -> Vec<u8> {
    format!("everyday.mail_category_rules.v1:{account}").into_bytes()
}

pub fn draft_aad(id: DraftId) -> Vec<u8> {
    format!("everyday.draft.v1:{id}").into_bytes()
}

/// Every blob `draft` holds: its attachments, and the pictures pasted into
/// its body. See [`MailStore::draft_blob_refs`] for why this matters to the
/// collector.
///
/// The body is HTML the compose sheet wrote, with each pasted picture an
/// `<img data-blob="<blob id>">` (the `jatayu-mail` crate's `compose`
/// module names the attribute). A picture is normally an attachment too, but the body is
/// read as well, because a picture whose attachment entry was lost should
/// still keep its bytes. Scanned for the attribute rather than parsed as
/// HTML: a draft is sealed text of any shape, and an attribute that is not
/// quite well formed is exactly the one that must not be missed. Whatever
/// follows `data-blob=` that is not a blob id is skipped.
pub fn draft_blob_refs_of(draft: &Draft) -> Vec<BlobId> {
    let mut out: Vec<BlobId> = draft.attachments.iter().map(|a| a.blob).collect();
    out.extend(picture_blobs(&draft.body_html));
    out
}

/// The blob ids named by `data-blob` attributes in `html`.
fn picture_blobs(html: &str) -> Vec<BlobId> {
    const ATTRIBUTE: &str = "data-blob";
    // Lower-cased for the search only: ASCII case-folding keeps every byte
    // offset, so a position found in it is the same position in `html`.
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find(ATTRIBUTE) {
        let start = from + at + ATTRIBUTE.len();
        from = start;
        let Some(rest) = html[start..].trim_start().strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let value = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..].split(quote).next(),
            Some(_) => rest.split(|c: char| c.is_whitespace() || c == '>').next(),
            None => None,
        };
        if let Some(blob) = value.and_then(|v| v.parse::<BlobId>().ok()) {
            out.push(blob);
        }
    }
    out
}

pub fn op_aad(id: OpId) -> Vec<u8> {
    format!("everyday.op.v1:{id}").into_bytes()
}

/// The one row of [`RemoteImageSettings`], sealed the way `AgentSettings`'s
/// singleton row is -- a fixed associated data rather than one keyed by an
/// id, because there is exactly one of these per vault.
pub fn remote_image_settings_aad() -> Vec<u8> {
    b"everyday.mail_remote_image_settings.v1".to_vec()
}

/// The one row of [`crate::mail::MailSorting`], sealed on the same terms
/// [`remote_image_settings_aad`] is.
pub fn mail_sorting_aad() -> Vec<u8> {
    b"everyday.mail_sorting.v1".to_vec()
}

/// The one row of [`crate::mail::MailWriting`], sealed on the same terms
/// [`remote_image_settings_aad`] is.
pub fn mail_writing_aad() -> Vec<u8> {
    b"everyday.mail_writing.v1".to_vec()
}

/// The one row of [`crate::mail::VoiceLearning`], sealed on the same terms
/// [`remote_image_settings_aad`] is.
pub fn voice_learning_aad() -> Vec<u8> {
    b"everyday.mail_voice_learning.v1".to_vec()
}

/// The one row of [`crate::mail::ContactBook`], sealed on the same terms
/// [`remote_image_settings_aad`] is.
pub fn contacts_aad() -> Vec<u8> {
    b"everyday.mail_contacts.v1".to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_aad_differs_by_id_and_by_kind() {
        let same = uuid::Uuid::now_v7();
        assert_ne!(mailbox_aad(MailboxId(same)), message_aad(MailMessageId(same)));
        assert_ne!(message_aad(MailMessageId(same)), thread_aad(ThreadId(same)));
        assert_ne!(thread_aad(ThreadId(same)), draft_aad(DraftId(same)));
        assert_ne!(draft_aad(DraftId(same)), op_aad(OpId(same)));
        assert_ne!(message_aad(MailMessageId(same)), body_aad(MailMessageId(same)));
        assert_ne!(mailbox_aad(MailboxId::new()), mailbox_aad(MailboxId::new()));
    }

    #[test]
    fn a_drafts_blobs_are_its_attachments_and_the_pictures_in_its_body() {
        use crate::mail::{DraftAttachment, Origin};
        let (file, picture, lone) = (BlobId::of(b"file"), BlobId::of(b"pic"), BlobId::of(b"lone"));
        let mut draft = Draft::new(AccountId::new(), "me@example.com", Origin::Person);
        draft.attachments = vec![DraftAttachment {
            blob: file,
            filename: "a.pdf".into(),
            mime_type: "application/pdf".into(),
        }];
        draft.body_html = format!(
            "<p>hi</p><img src=\"jatayu://x\" data-blob=\"{picture}\">\
             <IMG DATA-BLOB = '{lone}' alt=x><img data-blob=\"not a blob\"><img data-blob>"
        );
        assert_eq!(draft_blob_refs_of(&draft), vec![file, picture, lone]);

        draft.body_html = format!("<img data-blob={picture}>");
        draft.attachments.clear();
        assert_eq!(draft_blob_refs_of(&draft), vec![picture]);
        draft.body_html.clear();
        assert!(draft_blob_refs_of(&draft).is_empty());
    }
}
