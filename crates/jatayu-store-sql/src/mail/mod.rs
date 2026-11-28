//! Mail: mailboxes, messages, threads, bodies, drafts and the outbox.
//!
//! See [`jatayu_core::store::mail`] for the trait this implements and the
//! two-views-of-a-thread design it is built around, and this crate's own
//! module docs for the exact clear columns. The heavy, multi-table writes
//! (ingest, a flag or label change, removal, a `UIDVALIDITY` reset) live in
//! [`write`], because [`MailStore`]'s `impl` has to be one block and that
//! block would otherwise be the longest file in the crate; what stays here
//! is the [`Record`] shape of each table and every read.

mod threads;
mod write;

#[cfg(any(test, feature = "testing"))]
pub use write::run_recategorize_staleness_regression;

use jatayu_core::error::Result;
use jatayu_core::id::{
    AccountId, BlobId, DraftId, MailMessageId, MailboxId, OpId, PackId, ThreadId,
};
use jatayu_core::mail::{
    Body, Category, CategoryMatch, CategoryRules, CategorySource, ContactBook, Draft, Invite,
    MailSorting, MailWriting, Mailbox, Message, MessageFlags, Op, OpTarget, RemoteImageSettings,
    Thread,
};
use jatayu_core::packstore::PackRef;
use jatayu_core::store::mail::{
    CategoryCount, IngestMessage, LocalChange, MailStore, ThreadFilter, ThreadPage, body_aad,
    category_rules_aad, contacts_aad, draft_aad, draft_blob_refs_of, mail_sorting_aad,
    mail_writing_aad, mailbox_aad, message_aad, op_aad, remote_image_settings_aad,
    voice_learning_aad,
};
use jiff::Timestamp;
use std::collections::HashSet;

use crate::conn::{Sql, SqlExt, ToValue, Value, Where};
use crate::record::Record;
use crate::{SqlStore, from_us, to_us, vals};

impl Record for Mailbox {
    const TABLE: &'static str = "mailboxes";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("account_id", self.account_id.to_string().to_value()),
            ("role", self.role.as_str().to_value()),
            ("uidvalidity", i64::from(self.uidvalidity).to_value()),
            ("uidnext", i64::from(self.uidnext).to_value()),
            ("highest_modseq", (self.highest_modseq as i64).to_value()),
        ]
    }
}

impl Record for Message {
    const TABLE: &'static str = "mail_messages";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("account_id", self.account_id.to_string().to_value()),
            ("thread_id", self.thread_id.to_string().to_value()),
            ("date_us", to_us(self.date).to_value()),
            ("flags", self.flags.bits().to_value()),
            ("has_attachments", self.has_attachments.to_value()),
            ("size", (self.size as i64).to_value()),
            ("category", self.category.map(|c| c.as_str()).to_value()),
            ("pack_id", self.pack.pack.to_string().to_value()),
            ("pack_offset", (self.pack.offset as i64).to_value()),
            ("pack_len", i64::from(self.pack.len).to_value()),
        ]
    }
}

impl Record for Thread {
    const TABLE: &'static str = "threads";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("account_id", self.account_id.to_string().to_value()),
            ("last_date_us", to_us(self.last_date).to_value()),
            ("unread", i64::from(self.unread_count).to_value()),
            ("category", self.category.map(|c| c.as_str()).to_value()),
            ("snoozed_until_us", self.snoozed_until.map(to_us).to_value()),
        ]
    }
}

impl Record for Draft {
    const TABLE: &'static str = "drafts";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("account_id", self.account_id.to_string().to_value()),
            ("in_reply_to", self.in_reply_to.map(|id| id.to_string()).to_value()),
            ("state", self.state.as_str().to_value()),
            ("origin", self.origin.kind().to_value()),
            ("updated_us", to_us(self.updated_at).to_value()),
        ]
    }
}

impl Record for Op {
    const TABLE: &'static str = "ops";

    fn columns(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("account_id", self.account_id.to_string().to_value()),
            ("state", self.state.as_str().to_value()),
            ("origin", self.origin.kind().to_value()),
            ("not_before_us", to_us(self.not_before).to_value()),
            // `NULL` for an op whose `OpTarget` is not `Thread` (a `Draft`
            // today; `Message` is never actually minted -- see
            // `crate::schema`'s own docs on this column) -- what
            // `ops_for_thread` reads back to answer "what has recently
            // happened to this thread", including a failed op, so a thread
            // can say "Couldn't archive: {error}" beside itself.
            (
                "thread_id",
                match self.target {
                    OpTarget::Thread(id) => Some(id.to_string()),
                    OpTarget::Message(_) | OpTarget::Draft(_) => None,
                }
                .to_value(),
            ),
        ]
    }
}

impl MailStore for SqlStore {
    // ---- mailboxes ----------------------------------------------------------

    fn list_mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>> {
        let rows = self.read().records(
            "SELECT id, data FROM mailboxes WHERE account_id = ?1 ORDER BY id",
            &vals![account.to_string()],
        )?;
        self.collect(rows, mailbox_aad)
    }

    fn get_mailbox(&self, id: MailboxId) -> Result<Mailbox> {
        self.get(id)
    }

    fn put_mailbox(&self, mailbox: &Mailbox) -> Result<()> {
        self.upsert(mailbox)
    }

    fn delete_mailbox(&self, id: MailboxId) -> Result<Vec<(MailMessageId, PackRef)>> {
        write::delete_mailbox(self, id)
    }

    // ---- bulk header ingest ------------------------------------------------

    fn ingest(&self, account: AccountId, messages: Vec<IngestMessage>) -> Result<()> {
        write::ingest(self, account, messages)
    }

    // ---- flag / label changes, and removal -----------------------------------

    fn update_flags(&self, mailbox: MailboxId, uid: u32, flags: MessageFlags) -> Result<()> {
        write::update_flags(self, mailbox, uid, flags)
    }

    fn update_flags_many(&self, mailbox: MailboxId, changes: &[(u32, MessageFlags)]) -> Result<()> {
        write::update_flags_many(self, mailbox, changes)
    }

    fn stored_flags(
        &self,
        mailbox: MailboxId,
        uids: &[u32],
    ) -> Result<std::collections::HashMap<u32, MessageFlags>> {
        // The clear `flags` column is `MessageFlags::bits`, written beside
        // the sealed copy by every upsert, so nothing needs decrypting.
        const SELECT: &str = "SELECT mm.uid, m.flags FROM message_mailboxes mm \
             JOIN mail_messages m ON m.id = mm.message_id";
        let mut out = std::collections::HashMap::with_capacity(uids.len());
        let mut keep = |rows: Vec<crate::conn::Row>, wanted: Option<&HashSet<u32>>| -> Result<()> {
            for r in rows {
                let uid = r.i64(0)? as u32;
                if wanted.is_none_or(|w| w.contains(&uid)) {
                    let flags = MessageFlags::from_bits(r.i64(1)?);
                    out.entry(uid).or_insert(flags);
                }
            }
            Ok(())
        };
        if uids.len() > STORED_FLAGS_WHOLE_MAILBOX {
            // Most of the mailbox, as a server without `CONDSTORE` reports
            // it: one walk of it beats a hundred `IN` lists.
            let wanted: HashSet<u32> = uids.iter().copied().collect();
            let rows = self.read().query(
                &format!("{SELECT} WHERE mm.mailbox_id = ?1"),
                &vals![mailbox.to_string()],
            )?;
            keep(rows, Some(&wanted))?;
        } else {
            for chunk in uids.chunks(write::IN_CHUNK) {
                let (where_sql, args) = Where::new()
                    .eq("mm.mailbox_id", mailbox.to_string())
                    .in_list("mm.uid", chunk.iter().map(|&uid| i64::from(uid)))
                    .finish();
                keep(self.read().query(&format!("{SELECT} WHERE {where_sql}"), &args)?, None)?;
            }
        }
        Ok(out)
    }

    fn update_labels(&self, mailbox: MailboxId, uid: u32, labels: Vec<String>) -> Result<()> {
        write::update_labels(self, mailbox, uid, labels)
    }

    fn remove_uids(
        &self,
        mailbox: MailboxId,
        uids: &[u32],
    ) -> Result<Vec<(MailMessageId, PackRef)>> {
        write::remove_uids(self, mailbox, uids)
    }

    // ---- the inbox query ----------------------------------------------------

    fn list_threads(
        &self,
        mailbox: MailboxId,
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage> {
        threads::list_threads(self, mailbox, filter, cursor, limit)
    }

    fn list_threads_across(
        &self,
        mailboxes: &[MailboxId],
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage> {
        threads::list_threads_across(self, mailboxes, filter, cursor, limit)
    }

    fn threads_listed(
        &self,
        mailboxes: &[MailboxId],
        filter: &ThreadFilter,
        threads: &[ThreadId],
    ) -> Result<Vec<ThreadId>> {
        threads::threads_listed(self, mailboxes, filter, threads)
    }

    fn listed_unread(
        &self,
        lists: &[(MailboxId, ThreadFilter)],
        limit: u32,
    ) -> Result<Vec<Vec<(ThreadId, u32)>>> {
        threads::listed_unread(self, lists, limit)
    }

    fn list_thread_keys(
        &self,
        mailbox: MailboxId,
        filter: &ThreadFilter,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<jatayu_core::store::mail::ThreadKeyPage> {
        threads::list_thread_keys(self, mailbox, filter, cursor, limit)
    }

    fn threads_by_ids(&self, ids: &[ThreadId]) -> Result<Vec<Thread>> {
        threads::threads_by_ids(self, ids)
    }

    fn threads_in_category(
        &self,
        account: AccountId,
        category: jatayu_core::mail::Category,
        cursor: Option<&str>,
        limit: u32,
    ) -> Result<ThreadPage> {
        threads::threads_in_category(self, account, category, cursor, limit)
    }

    // ---- thread detail ------------------------------------------------------

    fn thread(&self, id: ThreadId) -> Result<(Thread, Vec<Message>)> {
        let thread: Thread = self.get(id)?;
        let rows = self.read().records(
            "SELECT id, data FROM mail_messages WHERE thread_id = ?1 ORDER BY date_us, id",
            &vals![id.to_string()],
        )?;
        let messages: Vec<Message> = self.collect(rows, message_aad)?;
        Ok((thread, messages))
    }

    fn merge_threads(&self, keep: ThreadId, others: &[ThreadId]) -> Result<()> {
        write::merge_threads(self, keep, others)
    }

    fn get_message(&self, id: MailMessageId) -> Result<Message> {
        self.get(id)
    }

    fn thread_of(&self, id: MailMessageId) -> Result<Option<ThreadId>> {
        let row = self.read().query_opt(
            "SELECT thread_id FROM mail_messages WHERE id = ?1",
            &vals![id.to_string()],
        )?;
        row.map(|r| {
            r.text(0)?.parse().map_err(|e: <ThreadId as std::str::FromStr>::Err| {
                jatayu_core::error::Error::Invalid(e.to_string())
            })
        })
        .transpose()
    }

    // ---- bodies ------------------------------------------------------------
    //
    // Hand-written rather than through `Record`/`upsert`: that machinery
    // always names its primary key column `id`, and `bodies`' own primary
    // key is `message_id` -- the plan's schema, followed exactly. A body
    // has no clear column beyond it either, so there is nothing `Record`
    // would have bought here even if the column were named to fit.

    fn put_body(&self, body: &Body) -> Result<()> {
        let sealed = self.seal(&body_aad(body.message_id), body)?;
        self.write().execute(
            "INSERT INTO bodies (message_id, data) VALUES (?1, ?2)
             ON CONFLICT (message_id) DO UPDATE SET data = ?2",
            &vals![body.message_id.to_string(), sealed],
        )?;
        Ok(())
    }

    fn put_bodies(&self, bodies: &[Body]) -> Result<()> {
        if bodies.is_empty() {
            return Ok(());
        }
        let mut sealed = Vec::with_capacity(bodies.len());
        for body in bodies {
            sealed
                .push((body.message_id.to_string(), self.seal(&body_aad(body.message_id), body)?));
        }
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        for (message_id, data) in sealed {
            tx.execute(
                "INSERT INTO bodies (message_id, data) VALUES (?1, ?2)
                 ON CONFLICT (message_id) DO UPDATE SET data = ?2",
                &vals![message_id, data],
            )?;
        }
        tx.commit()
    }

    fn get_body(&self, message_id: MailMessageId) -> Result<Body> {
        let sealed = self
            .read()
            .sealed(
                "SELECT data FROM bodies WHERE message_id = ?1",
                &vals![message_id.to_string()],
            )?
            .ok_or_else(|| jatayu_core::error::Error::not_found("body", message_id))?;
        let mut body: Body = self.unseal(&body_aad(message_id), &sealed)?;
        // Stored before the rename, it names the old scheme; every reader
        // gets the current one. See `jatayu_core::legacy::current_scheme`.
        jatayu_core::legacy::move_to_current_scheme(&mut body.html_sanitised);
        Ok(body)
    }

    // ---- drafts ------------------------------------------------------------

    fn put_draft(&self, draft: &Draft) -> Result<()> {
        self.upsert(draft)
    }

    fn get_draft(&self, id: DraftId) -> Result<Draft> {
        self.get(id).map(current_scheme)
    }

    fn list_drafts(&self, account: AccountId) -> Result<Vec<Draft>> {
        let rows = self.read().records(
            "SELECT id, data FROM drafts WHERE account_id = ?1 ORDER BY updated_us DESC",
            &vals![account.to_string()],
        )?;
        Ok(self.collect(rows, draft_aad)?.into_iter().map(current_scheme).collect())
    }

    fn list_open_drafts(&self, account: AccountId) -> Result<Vec<Draft>> {
        let rows = self.read().records(
            "SELECT id, data FROM drafts WHERE account_id = ?1 AND state IN ('editing', 'queued') \
             ORDER BY updated_us DESC",
            &vals![account.to_string()],
        )?;
        Ok(self.collect(rows, draft_aad)?.into_iter().map(current_scheme).collect())
    }

    fn list_live_drafts(&self, account: AccountId, sent_since: Timestamp) -> Result<Vec<Draft>> {
        let rows = self.read().records(
            "SELECT id, data FROM drafts WHERE account_id = ?1 \
             AND (state IN ('editing', 'queued') OR (state = 'sent' AND updated_us >= ?2)) \
             ORDER BY updated_us DESC",
            &vals![account.to_string(), to_us(sent_since)],
        )?;
        Ok(self.collect(rows, draft_aad)?.into_iter().map(current_scheme).collect())
    }

    fn delete_draft(&self, id: DraftId) -> Result<()> {
        self.delete_by_id::<Draft>(id)?;
        Ok(())
    }

    // ---- the outbox ----------------------------------------------------------

    fn enqueue_op(&self, op: &Op) -> Result<()> {
        self.upsert(op)
    }

    fn due_ops(&self, account: AccountId, now: Timestamp, limit: u32) -> Result<Vec<Op>> {
        // `not_before_us` alone does not mean "creation order": the drain
        // loop's own retry arm pushes a failed op's `not_before` forward by
        // its backoff, which can easily land *after* a younger op's own
        // `not_before` for the very same target -- an `Unlabel` queued a
        // moment after a `Label` that just failed transiently is due
        // *sooner* than the `Label` it must not race ahead of. The `NOT
        // EXISTS` below holds an op back for as long as an *earlier-created*
        // op against the same thread is still `pending` and not yet due
        // itself -- so a target's own ops never drain out of the order they
        // were queued in, no matter how their individual backoffs happen to
        // fall. It does *not* hold an op back merely because an earlier
        // sibling is *also* due this instant: both are then returned
        // together (see the `ORDER BY` below for why that is still safe),
        // exactly as before this existed, so two ops queued back to back
        // against the same thread still drain in the same `drain_outbox`
        // pass they always could. `id` is a UUIDv7
        // ([`crate::id`]'s own `new`), whose textual form sorts exactly in
        // creation order, so comparing it as ordinary text is enough; no
        // separate "created at" column is needed for this.
        //
        // Only `thread_id` -- populated for `OpTarget::Thread` alone, see
        // this file's own `Record for Op` impl -- can group ops by target
        // in SQL without decrypting every row, so this ordering guarantee
        // is thread-scoped: two ops against the same `Draft` (an
        // `AppendDraft` racing a `DiscardDraft`, say) are not held back by
        // each other here. `thread_id IS NULL` never matches itself in the
        // `NOT EXISTS` subquery -- SQL's `NULL = NULL` is never true -- so
        // a `Draft`-targeted op is always immediately eligible, exactly the
        // pre-existing behaviour for those.
        //
        // Holding an op back only ever affects other ops sharing its own
        // `thread_id`; an unrelated thread's ops are untouched by this
        // clause and drain exactly as before, so one stuck target can never
        // block the rest of the account's outbox.
        let mut sql = "SELECT id, data FROM ops o \
             WHERE o.account_id = ?1 AND o.state = 'pending' AND o.not_before_us <= ?2 \
             AND NOT EXISTS ( \
                 SELECT 1 FROM ops earlier \
                 WHERE earlier.thread_id = o.thread_id \
                   AND earlier.state = 'pending' \
                   AND earlier.id < o.id \
                   AND earlier.not_before_us > ?2 \
             )"
        .to_string();
        // `id ASC`, not `not_before_us ASC`: once both an earlier- and a
        // later-created op for the same thread are due in the same call
        // (the case the `NOT EXISTS` above lets through on purpose), their
        // `not_before` values alone can still be in the wrong order --
        // exactly the `Label`/`Unlabel` backoff shape this whole method's
        // docs describe -- while `id`, a creation-ordered UUIDv7, never is.
        // Ordering the *whole* page by `id` rather than only breaking ties
        // with it costs nothing else: `not_before_us <= ?2` has already
        // decided *which* ops are due this call, so this only ever reorders
        // ops that were already going to run in the same pass.
        self.page(&mut sql, "id ASC", Some(limit), 0);
        let rows = self.read().records(&sql, &vals![account.to_string(), to_us(now)])?;
        self.collect(rows, op_aad)
    }

    fn due_unthreaded_ops(
        &self,
        account: AccountId,
        now: Timestamp,
        limit: u32,
    ) -> Result<Vec<Op>> {
        // `thread_id` is set for `OpTarget::Thread` alone (see this file's
        // `Record for Op`), so this is every op on a draft or a message --
        // none of which `due_ops`' `NOT EXISTS` ever holds back.
        let mut sql = "SELECT id, data FROM ops \
             WHERE account_id = ?1 AND state = 'pending' AND not_before_us <= ?2 \
             AND thread_id IS NULL"
            .to_string();
        self.page(&mut sql, "id ASC", Some(limit), 0);
        let rows = self.read().records(&sql, &vals![account.to_string(), to_us(now)])?;
        self.collect(rows, op_aad)
    }

    // Must agree with `due_ops`' hold-back rule above: an op this counts as
    // the next moment to wake for has to be one `due_ops` hands out at that
    // moment, or the account task wakes to drain nothing. The conformance
    // suite's `an_op_held_back_by_its_elder_waits_for_the_elders_time` pins
    // the two together.
    fn next_pending_op_at(&self, account: AccountId) -> Result<Option<Timestamp>> {
        // Only the oldest pending op of each thread: a younger one is held
        // back by `due_ops`' `NOT EXISTS` for as long as its elder is pending
        // and not yet due, and becomes drainable no sooner than that elder
        // does. Counting its own `not_before` -- often already past, behind
        // an elder backing off -- woke the account task to drain an op
        // `due_ops` would not hand it, over and over.
        let row = self.read().query_opt(
            "SELECT MIN(o.not_before_us) FROM ops o \
             WHERE o.account_id = ?1 AND o.state = 'pending' \
             AND NOT EXISTS ( \
                 SELECT 1 FROM ops earlier \
                 WHERE earlier.thread_id = o.thread_id \
                   AND earlier.state = 'pending' \
                   AND earlier.id < o.id \
             )",
            &vals![account.to_string()],
        )?;
        Ok(row.and_then(|r| r.opt_i64(0).transpose()).transpose()?.map(from_us))
    }

    fn in_flight_ops(&self, account: AccountId) -> Result<Vec<Op>> {
        let mut sql =
            "SELECT id, data FROM ops WHERE account_id = ?1 AND state = 'in_flight'".to_string();
        self.page(&mut sql, "not_before_us ASC", None, 0);
        let rows = self.read().records(&sql, &vals![account.to_string()])?;
        self.collect(rows, op_aad)
    }

    fn update_op(&self, op: &Op) -> Result<()> {
        self.upsert(op)
    }

    fn get_op(&self, id: OpId) -> Result<Op> {
        self.get(id)
    }

    fn ops_by_origin(&self, kind: &str, limit: u32) -> Result<Vec<Op>> {
        let mut sql = "SELECT id, data FROM ops WHERE origin = ?1".to_string();
        self.page(&mut sql, "not_before_us DESC", Some(limit), 0);
        let rows = self.read().records(&sql, &vals![kind])?;
        self.collect(rows, op_aad)
    }

    fn ops_for_thread(&self, thread: ThreadId, limit: u32) -> Result<Vec<Op>> {
        let mut sql = "SELECT id, data FROM ops WHERE thread_id = ?1".to_string();
        self.page(&mut sql, "not_before_us DESC", Some(limit), 0);
        let rows = self.read().records(&sql, &vals![thread.to_string()])?;
        self.collect(rows, op_aad)
    }

    // ---- resolution and reset ------------------------------------------------

    fn message_locations(&self, id: MailMessageId) -> Result<Vec<(MailboxId, u32)>> {
        let rows = self.read().query(
            "SELECT mailbox_id, uid FROM message_mailboxes WHERE message_id = ?1",
            &vals![id.to_string()],
        )?;
        rows.into_iter()
            .map(|r| {
                let mailbox: MailboxId =
                    r.text(0)?.parse().map_err(|e: <MailboxId as std::str::FromStr>::Err| {
                        jatayu_core::error::Error::Invalid(e.to_string())
                    })?;
                Ok((mailbox, r.i64(1)? as u32))
            })
            .collect()
    }

    fn message_by_uid(&self, mailbox: MailboxId, uid: u32) -> Result<Option<Message>> {
        let row = self.read().query_opt(
            "SELECT m.id, m.data FROM mail_messages m
             JOIN message_mailboxes mm ON mm.message_id = m.id
             WHERE mm.mailbox_id = ?1 AND mm.uid = ?2",
            &vals![mailbox.to_string(), i64::from(uid)],
        )?;
        let Some(row) = row else { return Ok(None) };
        let mid: MailMessageId =
            row.text(0)?.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                jatayu_core::error::Error::Invalid(e.to_string())
            })?;
        Ok(Some(self.unseal(&message_aad(mid), &row.bytes(1)?)?))
    }

    fn thread_filings(
        &self,
        threads: &[ThreadId],
    ) -> Result<Vec<(ThreadId, MailMessageId, MailboxId, u32)>> {
        let invalid = |e: String| jatayu_core::error::Error::Invalid(e);
        let mut out = Vec::new();
        for chunk in threads.chunks(write::IN_CHUNK) {
            let holes = (1..=chunk.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ");
            let args: Vec<Value> = chunk.iter().map(|t| Value::Text(t.to_string())).collect();
            let rows = self.read().query(
                &format!(
                    "SELECT m.thread_id, mm.message_id, mm.mailbox_id, mm.uid \
                     FROM message_mailboxes mm JOIN mail_messages m ON m.id = mm.message_id \
                     WHERE m.thread_id IN ({holes})"
                ),
                &args,
            )?;
            for r in rows {
                out.push((
                    r.text(0)?.parse().map_err(|e: <ThreadId as std::str::FromStr>::Err| {
                        invalid(e.to_string())
                    })?,
                    r.text(1)?.parse().map_err(
                        |e: <MailMessageId as std::str::FromStr>::Err| invalid(e.to_string()),
                    )?,
                    r.text(2)?.parse().map_err(|e: <MailboxId as std::str::FromStr>::Err| {
                        invalid(e.to_string())
                    })?,
                    r.i64(3)? as u32,
                ));
            }
        }
        Ok(out)
    }

    fn message_by_key(&self, account: AccountId, key: &str) -> Result<Option<MailMessageId>> {
        let row = self.read().query_opt(
            "SELECT k.message_id FROM mail_message_keys k \
             JOIN mail_messages m ON m.id = k.message_id \
             WHERE k.account_id = ?1 AND k.key = ?2",
            &vals![account.to_string(), key.to_string()],
        )?;
        row.map(|r| {
            r.text(0)?.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                jatayu_core::error::Error::Invalid(e.to_string())
            })
        })
        .transpose()
    }

    fn keyed_thread(
        &self,
        account: AccountId,
        key: &str,
    ) -> Result<Option<(MailMessageId, Option<ThreadId>)>> {
        let row = self.read().query_opt(
            "SELECT k.message_id, m.thread_id FROM mail_message_keys k \
             LEFT JOIN mail_messages m ON m.id = k.message_id \
             WHERE k.account_id = ?1 AND k.key = ?2",
            &vals![account.to_string(), key.to_string()],
        )?;
        let invalid = |e: String| jatayu_core::error::Error::Invalid(e);
        row.map(|r| {
            let message: MailMessageId = r
                .text(0)?
                .parse()
                .map_err(|e: <MailMessageId as std::str::FromStr>::Err| invalid(e.to_string()))?;
            let thread = r
                .opt_text(1)?
                .map(|t| {
                    t.parse::<ThreadId>()
                        .map_err(|e: <ThreadId as std::str::FromStr>::Err| invalid(e.to_string()))
                })
                .transpose()?;
            Ok((message, thread))
        })
        .transpose()
    }

    fn put_message_keys(&self, account: AccountId, keys: &[(String, MailMessageId)]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let account = account.to_string();
        let mut conn = self.write();
        let mut tx = conn.begin()?;
        for (key, message) in keys {
            // A key left naming a message since deleted is taken over.
            tx.execute(
                "INSERT INTO mail_message_keys (account_id, key, message_id) VALUES (?1, ?2, ?3) \
                 ON CONFLICT (account_id, key) DO UPDATE SET message_id = ?3 \
                 WHERE NOT EXISTS (SELECT 1 FROM mail_messages m \
                                   WHERE m.id = mail_message_keys.message_id)",
                &vals![account.clone(), key.clone(), message.to_string()],
            )?;
        }
        tx.commit()
    }

    fn forget_dead_message_key(&self, account: AccountId, key: &str) -> Result<()> {
        self.write().execute(
            "DELETE FROM mail_message_keys WHERE account_id = ?1 AND key = ?2 \
             AND NOT EXISTS (SELECT 1 FROM mail_messages m \
                             WHERE m.id = mail_message_keys.message_id)",
            &vals![account.to_string(), key.to_string()],
        )?;
        Ok(())
    }

    fn prune_dead_message_keys(&self, account: AccountId, above: u64) -> Result<u64> {
        const DEAD: &str = "FROM mail_message_keys WHERE account_id = ?1 \
             AND NOT EXISTS (SELECT 1 FROM mail_messages m \
                             WHERE m.id = mail_message_keys.message_id)";
        let dead = self
            .read()
            .scalar_i64(&format!("SELECT COUNT(*) {DEAD}"), &vals![account.to_string()])?;
        let dead = u64::try_from(dead).unwrap_or(0);
        if dead <= above {
            return Ok(0);
        }
        self.write().execute(&format!("DELETE {DEAD}"), &vals![account.to_string()])?;
        Ok(dead)
    }

    fn account_keyed(&self, account: AccountId) -> Result<bool> {
        Ok(self
            .read()
            .query_opt(
                "SELECT 1 FROM mail_keyed_accounts WHERE account_id = ?1",
                &vals![account.to_string()],
            )?
            .is_some())
    }

    fn mark_account_keyed(&self, account: AccountId) -> Result<()> {
        self.write().execute(
            "INSERT INTO mail_keyed_accounts (account_id) VALUES (?1) \
             ON CONFLICT (account_id) DO NOTHING",
            &vals![account.to_string()],
        )?;
        Ok(())
    }

    fn each_message(&self, account: AccountId, each: &mut dyn FnMut(Message)) -> Result<()> {
        let rows = self.read().records(
            "SELECT id, data FROM mail_messages WHERE account_id = ?1",
            &vals![account.to_string()],
        )?;
        for (id, data) in rows {
            let mid: MailMessageId =
                id.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                    jatayu_core::error::Error::Invalid(e.to_string())
                })?;
            each(self.unseal(&message_aad(mid), &data)?);
        }
        Ok(())
    }

    fn merge_messages(
        &self,
        keep: MailMessageId,
        others: &[MailMessageId],
    ) -> Result<Vec<(MailMessageId, PackRef)>> {
        write::merge_messages(self, keep, others)
    }

    fn recount_draft_unread(&self, account: AccountId) -> Result<usize> {
        write::recount_draft_unread(self, account)
    }

    fn message_by_message_id_header(
        &self,
        account: AccountId,
        message_id_header: &str,
    ) -> Result<Option<Message>> {
        // No clear column carries `Message-ID` -- see this trait's own docs
        // for why the plan's schema leaves it sealed, and why that is an
        // acceptable cost here: a `UIDVALIDITY` reset is rare, and this scan
        // is bounded to one account's messages, never the whole vault.
        let rows = self.read().records(
            "SELECT id, data FROM mail_messages WHERE account_id = ?1",
            &vals![account.to_string()],
        )?;
        for (id, data) in rows {
            let mid: MailMessageId =
                id.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                    jatayu_core::error::Error::Invalid(e.to_string())
                })?;
            let message: Message = self.unseal(&message_aad(mid), &data)?;
            if message.message_id_header == message_id_header {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    fn uid_set(&self, mailbox: MailboxId) -> Result<Vec<u32>> {
        let rows = self.read().query(
            "SELECT uid FROM message_mailboxes WHERE mailbox_id = ?1",
            &vals![mailbox.to_string()],
        )?;
        rows.into_iter().map(|r| Ok(r.i64(0)? as u32)).collect()
    }

    fn uids_filed_without(&self, mailbox: MailboxId, other: MailboxId) -> Result<Vec<u32>> {
        let rows = self.read().query(
            "SELECT mm.uid FROM message_mailboxes mm
             WHERE mm.mailbox_id = ?1 AND NOT EXISTS (
               SELECT 1 FROM message_mailboxes o
               WHERE o.message_id = mm.message_id AND o.mailbox_id = ?2
             )",
            &vals![mailbox.to_string(), other.to_string()],
        )?;
        rows.into_iter().map(|r| Ok(r.i64(0)? as u32)).collect()
    }

    fn pending_bodies(&self, mailbox: MailboxId, limit: u32) -> Result<Vec<(Message, u32)>> {
        // `m.pack_len = 0` is the clear-column sentinel this trait's own
        // docs name -- see `MailStore::pending_bodies` -- so this is a
        // query over `mail_messages`' clear columns, exactly like
        // `uid_set` above, not a decrypt of every row `mailbox` has.
        //
        // `CROSS JOIN` fixes the join order on SQLite: down the partial
        // `mail_messages_pending_bodies` index, newest first, probing each
        // pending message's membership here. Left to itself the planner walks
        // every message the mailbox holds -- all of All Mail, on Gmail, on
        // every pass -- and sorts what is left. A settled mailbox has nothing
        // in that index, so asking costs nothing. Postgres reads it as the
        // inner join it is and plans by its own statistics.
        let mut sql = "SELECT m.id, mm.uid, m.data FROM mail_messages m
             CROSS JOIN message_mailboxes mm
             WHERE mm.message_id = m.id AND mm.mailbox_id = ?1 AND m.pack_len = 0"
            .to_string();
        self.page(&mut sql, "m.date_us DESC", Some(limit), 0);
        let rows = self.read().query(&sql, &vals![mailbox.to_string()])?;
        rows.into_iter()
            .map(|r| {
                let mid: MailMessageId = r.text(0)?.parse().map_err(
                    |e: <MailMessageId as std::str::FromStr>::Err| {
                        jatayu_core::error::Error::Invalid(e.to_string())
                    },
                )?;
                let uid = r.i64(1)? as u32;
                let message: Message = self.unseal(&message_aad(mid), &r.bytes(2)?)?;
                Ok((message, uid))
            })
            .collect()
    }

    fn reset_mailbox(&self, mailbox: MailboxId) -> Result<()> {
        write::reset_mailbox(self, mailbox)
    }

    // ---- optimistic local writes -------------------------------------------

    fn set_message_flags(&self, id: MailMessageId, flags: MessageFlags) -> Result<()> {
        write::set_message_flags(self, id, flags)
    }

    fn set_message_labels(&self, id: MailMessageId, labels: Vec<String>) -> Result<()> {
        write::set_message_labels(self, id, labels)
    }

    fn set_message_invite(&self, id: MailMessageId, invite: Option<Invite>) -> Result<()> {
        write::set_message_invite(self, id, invite)
    }

    fn set_message_unsubscribe(
        &self,
        id: MailMessageId,
        unsubscribe: Option<jatayu_core::mail::ListUnsubscribe>,
    ) -> Result<()> {
        write::set_message_unsubscribe(self, id, unsubscribe)
    }

    fn set_message_category(
        &self,
        id: MailMessageId,
        category: jatayu_core::mail::Category,
    ) -> Result<()> {
        write::set_message_category(self, id, category)
    }

    fn set_message_category_with_source(
        &self,
        id: MailMessageId,
        category: Category,
        source: CategorySource,
    ) -> Result<()> {
        write::set_message_category_with_source(self, id, category, source)
    }

    fn hide_thread_from_mailbox(&self, thread: ThreadId, mailbox: MailboxId) -> Result<()> {
        write::hide_thread_from_mailbox(self, thread, mailbox)
    }

    fn restore_thread_mailboxes(&self, thread: ThreadId) -> Result<()> {
        write::restore_thread_mailboxes(self, thread)
    }

    fn unhide_thread_from_mailbox(&self, thread: ThreadId, mailbox: MailboxId) -> Result<()> {
        write::unhide_thread_from_mailbox(self, thread, mailbox)
    }

    fn listed_messages_in(
        &self,
        mailbox: MailboxId,
        threads: Option<&[ThreadId]>,
    ) -> Result<Vec<(ThreadId, MailMessageId)>> {
        // Joined to `thread_mailboxes` on the same mailbox, which is what
        // "listed" means: a thread an op has already hidden there has no row.
        const SELECT: &str = "SELECT m.thread_id, mm.message_id FROM message_mailboxes mm
             JOIN mail_messages m ON m.id = mm.message_id
             JOIN thread_mailboxes tm ON tm.thread_id = m.thread_id AND tm.mailbox_id = mm.mailbox_id";
        let parse = |rows: Vec<crate::conn::Row>| -> Result<Vec<(ThreadId, MailMessageId)>> {
            rows.into_iter()
                .map(|r| {
                    let invalid = |e: String| jatayu_core::error::Error::Invalid(e);
                    let thread: ThreadId =
                        r.text(0)?.parse().map_err(|e: <ThreadId as std::str::FromStr>::Err| {
                            invalid(e.to_string())
                        })?;
                    let message: MailMessageId = r.text(1)?.parse().map_err(
                        |e: <MailMessageId as std::str::FromStr>::Err| invalid(e.to_string()),
                    )?;
                    Ok((thread, message))
                })
                .collect()
        };
        let Some(threads) = threads else {
            let rows = self.read().query(
                &format!("{SELECT} WHERE mm.mailbox_id = ?1"),
                &vals![mailbox.to_string()],
            )?;
            return parse(rows);
        };
        let mut out = Vec::new();
        for chunk in threads.chunks(write::IN_CHUNK) {
            let (where_sql, args) = Where::new()
                .eq("mm.mailbox_id", mailbox.to_string())
                .in_list("m.thread_id", chunk.iter().map(|t| t.to_string()))
                .finish();
            out.extend(parse(self.read().query(&format!("{SELECT} WHERE {where_sql}"), &args)?)?);
        }
        Ok(out)
    }

    fn hide_and_enqueue(&self, mailbox: MailboxId, ops: &[Op]) -> Result<()> {
        write::hide_and_enqueue(self, mailbox, ops)
    }

    fn apply_and_enqueue(&self, changes: &[LocalChange], ops: &[Op]) -> Result<()> {
        write::apply_and_enqueue(self, changes, ops)
    }

    fn set_thread_snoozed_until(&self, thread: ThreadId, until: Option<Timestamp>) -> Result<()> {
        write::set_thread_snoozed_until(self, thread, until)
    }

    fn set_thread_ai_categorize_asked(&self, thread: ThreadId, message_count: u32) -> Result<()> {
        write::set_thread_ai_categorize_asked(self, thread, message_count)
    }

    fn set_thread_ai_auto_draft_asked(&self, thread: ThreadId, message_count: u32) -> Result<()> {
        write::set_thread_ai_auto_draft_asked(self, thread, message_count)
    }

    fn set_thread_ai_priority_asked(&self, thread: ThreadId, message_count: u32) -> Result<()> {
        write::set_thread_ai_priority_asked(self, thread, message_count)
    }

    fn set_thread_ai_sorted(
        &self,
        thread: ThreadId,
        mark: jatayu_core::mail::SortMark,
    ) -> Result<()> {
        write::set_thread_ai_sorted(self, thread, mark)
    }

    fn set_thread_follow_up(
        &self,
        thread: ThreadId,
        mark: jatayu_core::mail::FollowUpMark,
        follow_up: Option<jatayu_core::mail::FollowUp>,
    ) -> Result<bool> {
        write::set_thread_follow_up(self, thread, mark, follow_up)
    }

    fn set_thread_follow_up_asked(
        &self,
        thread: ThreadId,
        mark: jatayu_core::mail::FollowUpMark,
    ) -> Result<bool> {
        write::set_thread_follow_up_asked(self, thread, mark)
    }

    fn set_thread_deadline_asked(
        &self,
        thread: ThreadId,
        mark: jatayu_core::mail::FollowUpMark,
    ) -> Result<bool> {
        write::set_thread_deadline_asked(self, thread, mark)
    }

    fn clear_thread_follow_up(&self, thread: ThreadId) -> Result<()> {
        write::patch_thread(self, thread, |t| {
            t.follow_up = None;
        })
    }

    fn due_snoozed_threads(&self, now: Timestamp, limit: u32) -> Result<Vec<ThreadId>> {
        let mut sql = "SELECT id FROM threads WHERE snoozed_until_us IS NOT NULL \
             AND snoozed_until_us <= ?1"
            .to_string();
        self.page(&mut sql, "snoozed_until_us ASC", Some(limit), 0);
        let rows = self.read().query(&sql, &vals![to_us(now)])?;
        rows.into_iter()
            .map(|r| {
                r.text(0)?.parse().map_err(|e: <ThreadId as std::str::FromStr>::Err| {
                    jatayu_core::error::Error::Invalid(e.to_string())
                })
            })
            .collect()
    }

    // ---- unread counts --------------------------------------------------------

    fn unread_counts(&self, account: AccountId) -> Result<Vec<(MailboxId, u64)>> {
        // `CAST(... AS BIGINT)`: summing a `BIGINT` column is exact in
        // SQLite and a `numeric` in Postgres, which this driver cannot
        // decode -- the same cast `purpose.rs` and `tasks.rs` already
        // reach for over `SUM(end_us - start_us)`.
        let rows = self.read().query(
            "SELECT mb.id, CAST(COALESCE(SUM(tm.unread), 0) AS BIGINT)
             FROM mailboxes mb
             LEFT JOIN thread_mailboxes tm ON tm.mailbox_id = mb.id
             WHERE mb.account_id = ?1
             GROUP BY mb.id",
            &vals![account.to_string()],
        )?;
        rows.into_iter()
            .map(|r| {
                let id: MailboxId =
                    r.text(0)?.parse().map_err(|e: <MailboxId as std::str::FromStr>::Err| {
                        jatayu_core::error::Error::Invalid(e.to_string())
                    })?;
                Ok((id, r.u64(1)?))
            })
            .collect()
    }

    fn category_counts(&self, mailbox: MailboxId) -> Result<Vec<CategoryCount>> {
        // The same `CAST(... AS BIGINT)` as `unread_counts`, for the same
        // reason: Postgres answers `SUM` as a `numeric` this driver cannot
        // decode.
        let rows = self.read().query(
            "SELECT t.category, CAST(COUNT(*) AS BIGINT),
                    CAST(COALESCE(SUM(CASE WHEN tm.unread > 0 THEN 1 ELSE 0 END), 0) AS BIGINT)
             FROM thread_mailboxes tm
             JOIN threads t ON t.id = tm.thread_id
             WHERE tm.mailbox_id = ?1 AND t.snoozed_until_us IS NULL
             GROUP BY t.category",
            &vals![mailbox.to_string()],
        )?;
        rows.into_iter()
            .map(|r| {
                Ok(CategoryCount {
                    category: r.opt_text(0)?.and_then(|c| Category::parse(&c)),
                    threads: r.u64(1)?,
                    unread: r.u64(2)?,
                })
            })
            .collect()
    }

    // ---- the Overview's mail widgets ------------------------------------------

    fn messages_between(
        &self,
        account: AccountId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Message>> {
        // Spam is decided by the folder, which is a clear column, so it is
        // filtered here rather than decrypted and thrown away.
        let rows = self.read().records(
            "SELECT m.id, m.data FROM mail_messages m
             WHERE m.account_id = ?1 AND m.date_us >= ?2 AND m.date_us < ?3
               AND NOT EXISTS (
                   SELECT 1 FROM message_mailboxes mm
                   JOIN mailboxes mb ON mb.id = mm.mailbox_id
                   WHERE mm.message_id = m.id AND mb.role = 'spam'
               )
             ORDER BY m.date_us, m.id",
            &vals![account.to_string(), to_us(from), to_us(to)],
        )?;
        self.collect(rows, message_aad)
    }

    fn messages_filed_in(&self, mailbox: MailboxId, threads: &[ThreadId]) -> Result<Vec<Message>> {
        // In chunks, so no number of threads reaches a backend's limit on
        // bound parameters -- see `removing_forty_thousand_uids_...` in the
        // conformance suite for the limit this keeps under.
        let mut messages = Vec::new();
        for chunk in threads.chunks(500) {
            let (where_sql, args) = Where::new()
                .eq("mm.mailbox_id", mailbox.to_string())
                .in_list("m.thread_id", chunk.iter().map(|t| t.to_string()))
                .finish();
            let rows = self.read().records(
                &format!(
                    "SELECT m.id, m.data FROM mail_messages m
                     JOIN message_mailboxes mm ON mm.message_id = m.id WHERE {where_sql}"
                ),
                &args,
            )?;
            messages.extend(self.collect::<Message, _>(rows, message_aad)?);
        }
        messages.sort_by(|a, b| a.date.cmp(&b.date).then(a.id.cmp(&b.id)));
        Ok(messages)
    }

    // ---- garbage collection --------------------------------------------------

    fn attachment_blob_refs(&self) -> Result<Vec<BlobId>> {
        // A page of bodies at a time, by key, each dropped before the next is
        // read: the table is gigabytes, and reading it whole held every body
        // in memory at once.
        let mut out = Vec::new();
        let mut after = String::new();
        loop {
            let mut sql = "SELECT message_id, data FROM bodies WHERE message_id > ?1".to_string();
            self.page(&mut sql, "message_id ASC", Some(BLOB_REFS_PAGE), 0);
            let rows = self.read().records(&sql, &vals![after.clone()])?;
            let last_page = rows.len() < BLOB_REFS_PAGE as usize;
            for (id, data) in rows {
                let mid: MailMessageId =
                    id.parse().map_err(|e: <MailMessageId as std::str::FromStr>::Err| {
                        jatayu_core::error::Error::Invalid(e.to_string())
                    })?;
                let body: Body = self.unseal(&body_aad(mid), &data)?;
                out.extend(body.parts.into_iter().filter_map(|p| p.blob));
                // A remote image cached the first time it was allowed is a blob
                // held by this body and nothing else.
                out.extend(body.remote_images.into_iter().filter_map(|r| r.cached_blob));
                after = id;
            }
            if last_page {
                return Ok(out);
            }
        }
    }

    fn draft_blob_refs(&self) -> Result<Vec<BlobId>> {
        // Every draft, whatever its state or account: see the trait's docs.
        let rows = self.read().records("SELECT id, data FROM drafts", &[])?;
        let drafts = self.collect::<Draft, _>(rows, draft_aad)?;
        Ok(drafts.iter().flat_map(draft_blob_refs_of).collect())
    }

    fn referenced_pack_ids(&self, account: AccountId) -> Result<Vec<PackId>> {
        let rows = self.read().query(
            "SELECT DISTINCT pack_id FROM mail_messages WHERE account_id = ?1",
            &vals![account.to_string()],
        )?;
        rows.into_iter()
            .map(|r| {
                r.text(0)?.parse().map_err(|e: <PackId as std::str::FromStr>::Err| {
                    jatayu_core::error::Error::Invalid(e.to_string())
                })
            })
            .collect()
    }

    fn remap_packs(&self, account: AccountId, remap: &[(PackRef, PackRef)]) -> Result<()> {
        write::remap_packs(self, account, remap)
    }

    // ---- remote-image permissions --------------------------------------------
    //
    // Hand-written rather than through `Record`/`upsert`, on exactly
    // `agent_settings`' own reasoning (`crate::agent::AgentStore::settings`):
    // a fixed `id = 1` row is not a record with an id of its own, and there
    // is only ever one of these per vault.

    fn remote_image_settings(&self) -> Result<RemoteImageSettings> {
        let sealed =
            self.read().sealed("SELECT data FROM mail_remote_image_settings WHERE id = 1", &[])?;
        match sealed {
            Some(sealed) => self.unseal(&remote_image_settings_aad(), &sealed),
            None => Ok(RemoteImageSettings::default()),
        }
    }

    fn put_remote_image_settings(&self, settings: &RemoteImageSettings) -> Result<()> {
        let data = self.seal(&remote_image_settings_aad(), settings)?;
        self.write().execute(
            "INSERT INTO mail_remote_image_settings (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    // ---- the contact index ----------------------------------------------------

    fn contacts(&self) -> Result<ContactBook> {
        let sealed = self.read().sealed("SELECT data FROM mail_contacts WHERE id = 1", &[])?;
        match sealed {
            Some(sealed) => self.unseal(&contacts_aad(), &sealed),
            None => Ok(ContactBook::default()),
        }
    }

    fn put_contacts(&self, book: &ContactBook) -> Result<()> {
        let data = self.seal(&contacts_aad(), book)?;
        self.write().execute(
            "INSERT INTO mail_contacts (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    // ---- categorisation -------------------------------------------------

    fn category_rules(&self, account: AccountId) -> Result<CategoryRules> {
        let sealed = self.read().sealed(
            "SELECT data FROM mail_category_rules WHERE account_id = ?1",
            &vals![account.to_string()],
        )?;
        match sealed {
            Some(sealed) => self.unseal(&category_rules_aad(account), &sealed),
            None => Ok(CategoryRules::default()),
        }
    }

    fn put_category_rules(&self, account: AccountId, rules: &CategoryRules) -> Result<()> {
        let data = self.seal(&category_rules_aad(account), rules)?;
        self.write().execute(
            "INSERT INTO mail_category_rules (account_id, data) VALUES (?1, ?2)
             ON CONFLICT (account_id) DO UPDATE SET data = ?2",
            &vals![account.to_string(), data],
        )?;
        Ok(())
    }

    fn recategorize(&self, account: AccountId, rules: &CategoryRules) -> Result<u32> {
        write::recategorize(self, account, rules)
    }

    fn correct_category(
        &self,
        account: AccountId,
        target: CategoryMatch,
        category: Category,
    ) -> Result<u32> {
        write::correct_category(self, account, target, category)
    }

    fn correct_categories(
        &self,
        account: AccountId,
        corrections: &[(CategoryMatch, Category)],
    ) -> Result<u32> {
        write::correct_categories(self, account, corrections)
    }

    fn message_ids(&self, account: AccountId) -> Result<Vec<MailMessageId>> {
        write::message_ids(self, account)
    }

    fn correct_categories_in(
        &self,
        ids: &[MailMessageId],
        corrections: &[(CategoryMatch, Category)],
    ) -> Result<u32> {
        write::correct_categories_in(self, ids, corrections)
    }

    // ---- sorting by a decision model -------------------------------------

    fn mail_sorting(&self) -> Result<MailSorting> {
        let sealed = self.read().sealed("SELECT data FROM mail_sorting WHERE id = 1", &[])?;
        match sealed {
            Some(sealed) => self.unseal(&mail_sorting_aad(), &sealed),
            None => Ok(MailSorting::default()),
        }
    }

    fn put_mail_sorting(&self, sorting: &MailSorting) -> Result<()> {
        let data = self.seal(&mail_sorting_aad(), sorting)?;
        self.write().execute(
            "INSERT INTO mail_sorting (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    fn mail_writing(&self) -> Result<MailWriting> {
        let sealed = self.read().sealed("SELECT data FROM mail_writing WHERE id = 1", &[])?;
        match sealed {
            Some(sealed) => self.unseal(&mail_writing_aad(), &sealed),
            None => Ok(MailWriting::default()),
        }
    }

    fn put_mail_writing(&self, writing: &MailWriting) -> Result<()> {
        let data = self.seal(&mail_writing_aad(), writing)?;
        self.write().execute(
            "INSERT INTO mail_writing (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    fn voice_learning(&self) -> Result<jatayu_core::mail::VoiceLearning> {
        let sealed =
            self.read().sealed("SELECT data FROM mail_voice_learning WHERE id = 1", &[])?;
        match sealed {
            Some(sealed) => self.unseal(&voice_learning_aad(), &sealed),
            None => Ok(jatayu_core::mail::VoiceLearning::default()),
        }
    }

    fn put_voice_learning(&self, learning: &jatayu_core::mail::VoiceLearning) -> Result<()> {
        let data = self.seal(&voice_learning_aad(), learning)?;
        self.write().execute(
            "INSERT INTO mail_voice_learning (id, data) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET data = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    fn sort_message(&self, id: MailMessageId, category: Category, sorted_as: &str) -> Result<bool> {
        write::sort_message(self, id, category, sorted_as)
    }
}

/// How many bodies [`MailStore::attachment_blob_refs`] holds at once.
const BLOB_REFS_PAGE: u32 = 200;

/// Past this many uids, [`MailStore::stored_flags`] reads the mailbox's whole
/// list once rather than in `IN` chunks.
const STORED_FLAGS_WHOLE_MAILBOX: usize = 2_000;

/// A draft written before the rename names the old scheme in its HTML; every
/// reader gets the current one. See `jatayu_core::legacy::current_scheme`.
fn current_scheme(mut draft: Draft) -> Draft {
    jatayu_core::legacy::move_to_current_scheme(&mut draft.body_html);
    draft
}
