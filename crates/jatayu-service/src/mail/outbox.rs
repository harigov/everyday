//! Draining one account's outbox: the seam between
//! [`jatayu_mail::outbox::execute`], which knows how to run one [`Op`]
//! against a live session, and the vault, which is the only place that
//! knows what a thread, a message or a draft actually is. Nothing in
//! `jatayu-mail` imports a vault -- see that crate's `outbox` module docs
//! -- so this is where the two meet: [`VaultLookups`] answers
//! `jatayu_mail::outbox::Lookups` by reading the vault, and
//! [`drain_outbox`] is the loop that fetches due ops, runs each one, and
//! writes back what happened.
//!
//! # How the sync agent should call this
//!
//! Three triggers, all cheap to get wrong in the same direction -- calling
//! too rarely, which is a slow inbox, not a bug:
//!
//! 1. **After connecting**, and **after every `IDLE` wake.** A
//!    `MailSession::idle` return is already the sync engine's cue to resync
//!    the mailbox; draining the outbox in the same breath means an op that
//!    has been sitting since the last wake goes out immediately rather than
//!    waiting for its own timer. `crate::mail::sync::task::run_account_with`
//!    places its own call to [`drain_outbox`] at the top of its loop, which
//!    is both of these moments at once: the loop's first turn follows
//!    connecting directly, and every later turn follows an `IDLE` wake.
//! 2. **Whenever [`Service::outbox_notify`] fires.** A write command's
//!    [`Service::notify_outbox`] wakes the very `tokio::select!` an account
//!    task is almost certainly already blocked in between an `IDLE` and its
//!    next poll, so undo send's countdown and an archive's confirmation do
//!    not wait for either trigger above to come around on its own.
//! 3. **On a short timer while ops are pending.** [`DrainReport::pending`]
//!    says whether this call's `due_ops` page came back full -- the account
//!    task keeps calling [`drain_outbox`] back-to-back for as long as it
//!    does, then falls back to a slower timer (a few seconds is plenty;
//!    `not_before` is what actually paces retries and undo-send) once it
//!    comes back short. See `crate::mail::sync::task::drain_until_caught_up`.
//!
//! # Recovering from a crash mid-drain
//!
//! [`OpState::InFlight`] means "a drain claimed this op and has not yet
//! said how it went" -- ordinarily a moment inside one loop iteration of
//! [`drain_outbox`], between the `transition_to(InFlight)` near its top and
//! the `Done`/`Pending`/`Failed` at its bottom. A crash, or the process
//! simply being killed, in between leaves an op sitting there for good --
//! nothing else ever moves an op *out* of `InFlight`, so without recovery
//! it would wait forever for a drain that already happened.
//! [`recover_inflight_ops`], called once by
//! `crate::mail::sync::task::run_account_with` before its very first drain,
//! is that recovery: every `InFlight` op for the account goes back to
//! `Pending`. A `Send` op gets one extra check, since the crash could have
//! happened *after* SMTP already accepted the message -- see
//! [`already_sent`].
//!
//! # A draft's server copy, and a reply's `References` chain
//!
//! Both used to be approximated here -- a stale server copy remembered only
//! in this process's memory, and a reply's `In-Reply-To`/`References`
//! synthesised from a decrypted [`Message`] row rather than read from the
//! parent's genuine bytes -- and both are now exact: [`Draft::server_copy`]
//! persists the first, on the draft itself, so a restart still finds the
//! stale copy to delete; [`VaultLookups::parent_raw`] reads the second
//! straight out of the pack store `crate::mail::sync::wiring` opens, the same
//! bytes the parent was originally ingested from.

use std::sync::Arc;
use std::time::Duration;

use jatayu_core::id::{AccountId, BlobId, DraftId, MailMessageId, MailboxId, OpId, ThreadId};
use jatayu_core::mail::{Draft, DraftState, MailboxRole, Op, OpKind, OpState, OpTarget};
use jatayu_mail::outbox::{
    ExecContext, Executed, Located, Lookups, Sender, execute, execute_relocations, is_retryable,
    relocates, same_run,
};
use jatayu_mail::session::{MailError, MailSession};

use crate::ctx::Scope;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Change, Kind, Notification};
use crate::service::{Service, blocking};

/// How many due ops one [`drain_outbox`] call fetches and runs. Bounded so
/// one call cannot hold the vault's writer for an unbounded backlog; the
/// module docs' calling convention is what lets the account task simply
/// call again when [`DrainReport::pending`] says there is more.
///
/// Five hundred rather than the twenty-five it was, because a run of
/// archives, trashes or moves now goes to the server as one command (see
/// [`drain_outbox`]), and a page is the longest a run can be. At twenty-five,
/// Quick Cleanup's thousand-conversation delete was forty moves with a
/// three-second pause after each.
const DRAIN_BATCH: u32 = 500;

/// This outbox's own schedule, as a [`crate::retry::RetryPolicy`] -- wraps
/// [`jatayu_core::mail::backoff_for_attempt`] exactly, rather than
/// re-deriving its table here: per phase 9.3 of
/// `docs/plans/architecture-refactor.md`, "the table lives in core... don't
/// move it". Unlimited attempts, the same as the function it wraps: a
/// retryable op keeps its `not_before` growing, capped at the table's last
/// entry, until it succeeds, is cancelled, or fails for a reason that was
/// never retryable to begin with.
fn outbox_table() -> crate::retry::RetryPolicy {
    crate::retry::RetryPolicy::from_fn(
        |attempts: u32| {
            Duration::try_from(jatayu_core::mail::backoff_for_attempt(attempts))
                .expect("RETRY_BACKOFF's entries are all positive durations")
        },
        None,
    )
}

/// What one [`drain_outbox`] pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrainReport {
    /// Ops this pass ran, whatever the outcome.
    pub attempted: u32,
    /// Ops that reached [`OpState::Done`].
    pub done: u32,
    /// Ops that failed with a retryable error and went back to
    /// [`OpState::Pending`] with a later `not_before`.
    pub retried: u32,
    /// Ops that failed permanently: [`OpState::Failed`]`{ permanent: true }`,
    /// with the optimistic local change reversed.
    pub failed: u32,
    /// `true` when this pass's `due_ops` page came back at [`DRAIN_BATCH`] --
    /// a hint, not a promise, that calling again immediately would find
    /// more due work rather than an empty page.
    pub pending: bool,
    /// Of the ops done, the archives, trashes, moves and deletes: mail moved
    /// between mailboxes, whose new places only a sync pass learns -- off
    /// Gmail, a moved message has a new uid the vault does not know yet.
    pub relocated: u32,
}

/// Fetch `account`'s due ops and run each one against `session` and
/// `sender`, in order. See the module docs for exactly when the sync
/// agent's per-account task should call this.
pub async fn drain_outbox<S, T>(
    svc: &Arc<Service>,
    account: AccountId,
    session: &mut S,
    sender: &T,
) -> CommandResult<DrainReport>
where
    S: MailSession,
    T: Sender,
{
    drain(svc, account, session, sender, Due::All).await
}

/// [`drain_outbox`], but only the sends that are due: what a sync pass stops
/// for between one mailbox and the next, so a message somebody pressed Send
/// on does not wait for the rest of the pass. Everything else waits for the
/// drain after the pass, where it always ran -- an archive is already shown
/// archived, and a pass is no place to start moving mail it is still
/// listing.
pub async fn drain_due_sends<S, T>(
    svc: &Arc<Service>,
    account: AccountId,
    session: &mut S,
    sender: &T,
) -> CommandResult<DrainReport>
where
    S: MailSession,
    T: Sender,
{
    drain(svc, account, session, sender, Due::Sends).await
}

/// Which of the due ops one [`drain`] takes on.
#[derive(Clone, Copy)]
enum Due {
    All,
    /// Read past every thread op ([`Vault::due_unthreaded_ops`]), so a
    /// backlog of a bulk action's moves cannot hide a send behind
    /// [`DRAIN_BATCH`].
    ///
    /// [`Vault::due_unthreaded_ops`]: jatayu_core::Vault::due_unthreaded_ops
    Sends,
}

async fn drain<S, T>(
    svc: &Arc<Service>,
    account: AccountId,
    session: &mut S,
    sender: &T,
    which: Due,
) -> CommandResult<DrainReport>
where
    S: MailSession,
    T: Sender,
{
    let vault = svc.require()?;
    let now = svc.now();
    let mut ops = blocking({
        let vault = vault.clone();
        move || {
            Ok(match which {
                Due::All => vault.due_ops(account, now, DRAIN_BATCH)?,
                Due::Sends => vault.due_unthreaded_ops(account, now, DRAIN_BATCH)?,
            })
        }
    })
    .await?;

    let mut report = DrainReport { pending: ops.len() as u32 == DRAIN_BATCH, ..Default::default() };
    if matches!(which, Due::Sends) {
        ops.retain(|op| matches!(op.kind, OpKind::Send));
    }
    if ops.is_empty() {
        return Ok(report);
    }
    let lookups = VaultLookups {
        svc: svc.clone(),
        account,
        gmail: session.capabilities().gmail,
        packs: svc.packs(),
    };
    let mut signed_out = false;
    let mut deleted: Vec<(MailboxId, Vec<MailMessageId>)> = Vec::new();

    // In order, but a run of archives, trashes or moves of one kind --
    // what a bulk action queues, an op per conversation -- goes to the
    // server together: one `SELECT` and one command per mailbox rather than
    // two round trips per conversation, which on a large Gmail account is
    // about twelve seconds each. Each op still ends in its own state.
    let mut ops = ops.into_iter().peekable();
    while let Some(first) = ops.next() {
        let mut run = vec![first];
        if runs_together(&run[0]) {
            while let Some(next) =
                ops.next_if(|op| runs_together(op) && same_run(&op.kind, &run[0].kind))
            {
                run.push(next);
            }
        }
        // Taken as stored, not as read above: a send stopped, undone or
        // discarded since then stays stopped -- see `Vault::claim_ops`.
        let run = {
            let vault = vault.clone();
            blocking(move || Ok(vault.claim_ops(&run)?)).await?
        };
        if run.is_empty() {
            continue;
        }
        report.attempted += run.len() as u32;

        let mut ctx = ExecContext { session, sender, lookups: &lookups };
        let outcomes = if run.len() == 1 {
            vec![execute(&run[0], &mut ctx).await]
        } else {
            execute_relocations(&run, &mut ctx).await
        };
        for (mut op, outcome) in run.into_iter().zip(outcomes) {
            settle(svc, &vault, account, &mut op, outcome, &mut report, &mut signed_out).await?;
            if op.state == OpState::Done && relocates(&op.kind) {
                report.relocated += 1;
            }
            if let (OpState::Done, OpKind::DeleteForever { from, messages }) = (&op.state, op.kind)
            {
                deleted.push((from, messages));
            }
        }
    }

    forget_deleted(svc, &vault, deleted).await;
    Ok(report)
}

/// Take what a delete forever just removed from the server out of the vault
/// too -- the rows, the pack frames, the search index -- rather than leave
/// it findable until the next sync of that mailbox notices it gone. The same
/// removal [`crate::mail::sync::passes`] makes when it does, once per mailbox
/// for everything this drain deleted there, with one index commit.
///
/// Best-effort, as that removal is: the server already agrees, and the next
/// sync takes out whatever this could not.
async fn forget_deleted(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    deleted: Vec<(MailboxId, Vec<MailMessageId>)>,
) {
    if deleted.is_empty() {
        return;
    }
    let vault = vault.clone();
    let removed = blocking(move || {
        let mut by_mailbox: std::collections::BTreeMap<MailboxId, Vec<u32>> =
            std::collections::BTreeMap::new();
        for (from, messages) in deleted {
            // A draft deleted from Drafts or All Mail is gone from both: on
            // Gmail one message is filed in each, and Trash, where it went,
            // comes back with the next sync of Trash.
            let a_draft = vault.mailbox(from).is_ok_and(|m| draft_place(m.role));
            for message in messages {
                for (mailbox, uid) in vault.mail_message_locations(message)? {
                    if mailbox == from || a_draft {
                        by_mailbox.entry(mailbox).or_default().push(uid);
                    }
                }
            }
        }
        let mut removed = Vec::new();
        for (mailbox, uids) in by_mailbox {
            removed.extend(vault.remove_mail_uids(mailbox, &uids)?);
        }
        Ok(removed)
    })
    .await;
    match removed {
        Ok(removed) => forget_removed(svc, removed).await,
        Err(e) => {
            tracing::warn!(error = %e, "deleted for good, but could not take it out of the vault yet");
        }
    }
}

/// What [`Vault::remove_mail_uids`](jatayu_core::Vault::remove_mail_uids)
/// made dead, out of the pack store and the search index too -- on the
/// blocking pool, since marking a frame dead syncs a file and an index
/// commit writes a segment and reloads the reader.
async fn forget_removed(
    svc: &Arc<Service>,
    removed: Vec<(MailMessageId, jatayu_core::packstore::PackRef)>,
) {
    if removed.is_empty() {
        return;
    }
    let (packs, index) = (svc.packs(), svc.mail_index());
    let _ = blocking(move || {
        if let Some(packs) = packs {
            let refs: Vec<_> = removed.iter().map(|(_, r)| r.clone()).collect();
            if let Err(e) = packs.mark_dead(&refs) {
                tracing::warn!(error = %e, "could not mark a deleted message's pack frame dead");
            }
        }
        if let Some(index) = index {
            let keys: Vec<String> = removed.iter().map(|(id, _)| id.to_string()).collect();
            if let Err(e) = index.delete(&keys).and_then(|()| index.commit()) {
                tracing::warn!(error = %e, "could not remove a deleted message from the search index");
            }
        }
        Ok(())
    })
    .await;
}

/// Whether `op` can go to the server in one command with its neighbours:
/// an archive, trash or move of a whole thread. See
/// [`jatayu_mail::outbox::execute_relocations`].
fn runs_together(op: &Op) -> bool {
    relocates(&op.kind) && matches!(op.target, OpTarget::Thread(_))
}

/// Write down how one op went, and do whatever that outcome asks for.
///
/// `signed_out` is set the first time an op finds the credential no longer
/// good, so a run of five hundred that all found it says so once.
async fn settle(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    account: AccountId,
    op: &mut Op,
    outcome: jatayu_mail::session::Result<Executed>,
    report: &mut DrainReport,
    signed_out: &mut bool,
) -> CommandResult<()> {
    match outcome {
        Ok(executed) => {
            // The op's own state is durable *before* `on_success`'s
            // follow-up writes run, not after: a `Send` or `AppendDraft`
            // that reached the server has done the one thing this op
            // promises, and a failure in `on_success` (the draft's own
            // `save_draft`, say, racing a lock the person's compose
            // window holds) must not leave the op stuck `InFlight` --
            // see the module docs' recovery path for what that would
            // otherwise cost on the very next restart.
            op.transition_to(OpState::Done)?;
            persist_op(vault, op).await?;
            report.done += 1;
            if let Err(e) = on_success(svc, vault, op, executed).await {
                tracing::warn!(
                    error = %e,
                    op = %op.id,
                    "a mail op completed but its own follow-up write failed"
                );
            }
        }
        Err(MailError::Auth(reason)) => {
            // The credential this op just tried is no longer good --
            // not a reason to give up on the op itself. A permanently
            // failed `Send` reverses the draft back to `Editing` (see
            // `on_permanent_failure`), which is wrong here: the person
            // already asked for this to be sent, and the moment they
            // sign back in it should simply go, not need asking again.
            // So the op stays alive, `Pending` with the ordinary
            // backoff, while the account itself is moved to
            // `NeedsSignIn` -- the same state a credential failure at
            // connect time already produces, just reached from deeper
            // in an already-open session. See `crate::mail::sync::sender`
            // for the one retry-with-a-fresh-token this crate allows
            // itself before ever surfacing `Auth` at all.
            //
            // `outbox_table`'s delay is read *before* `attempts` is
            // bumped -- it wraps `backoff_for_attempt`, documented as
            // 0-indexed ("the first retry, after attempt 0 failed,
            // waits `RETRY_BACKOFF[0]`"), so reading it after
            // incrementing would make the very first retry wait the
            // *second* schedule entry (a minute) instead of the first
            // (thirty seconds), and every later retry one step further
            // out than the schedule promises.
            let backoff = outbox_table().delay_for(op.attempts);
            op.attempts += 1;
            op.last_error = Some(reason.clone());
            op.not_before = svc.now() + backoff;
            op.transition_to(OpState::Pending)?;
            persist_op(vault, op).await?;
            if !std::mem::replace(signed_out, true) {
                mark_account_needs_sign_in(svc, vault, account, &reason).await;
            }
            note_send_retry(svc, vault, op).await;
            report.retried += 1;
        }
        Err(err) if is_retryable(&err) => {
            // See the `Auth` arm above for why the backoff is read
            // before `attempts` is bumped.
            let backoff = outbox_table().delay_for(op.attempts);
            op.attempts += 1;
            op.last_error = Some(err.to_string());
            op.not_before = svc.now() + backoff;
            op.transition_to(OpState::Pending)?;
            persist_op(vault, op).await?;
            note_send_retry(svc, vault, op).await;
            report.retried += 1;
        }
        Err(err) => {
            op.attempts += 1;
            let message = err.to_string();
            op.last_error = Some(message.clone());
            op.transition_to(OpState::Failed { permanent: true, message })?;
            persist_op(vault, op).await?;
            if let Err(e) = on_permanent_failure(svc, vault, op).await {
                // A permanent failure's own reversal is best-effort on
                // the same reasoning `on_success`'s follow-up write
                // already is, a few lines above: the op itself is
                // already durable, and a local storage hiccup while
                // reverting it must never propagate up through this
                // `?` and take the whole account task down with it --
                // see this function's own module docs, and
                // `on_permanent_failure`'s, for exactly the crash this
                // used to be.
                tracing::warn!(
                    error = %e,
                    op = %op.id,
                    "a mail op failed permanently but reverting its local effect failed too"
                );
            }
            report.failed += 1;
        }
    }
    Ok(())
}

/// Ops of `account`'s left [`OpState::InFlight`] by a crash mid-drain --
/// called once, before the account task's very first
/// [`drain_outbox`], so nothing sits waiting forever for a drain that
/// already happened and will not come round again on its own; nothing else
/// ever moves an op out of `InFlight`.
///
/// Every one goes back to [`OpState::Pending`] with `attempts` bumped, as
/// if it had failed once -- which, in effect, it did: whatever ran it never
/// got to say how it went. A [`OpKind::Send`] gets one extra check first,
/// through [`already_sent`]: the crash could have happened *after* SMTP
/// already accepted the message and before this process recorded that, in
/// which case simply re-queuing it would send it twice.
pub async fn recover_inflight_ops<S: MailSession>(
    svc: &Arc<Service>,
    account: AccountId,
    session: &mut S,
) -> CommandResult<()> {
    let vault = svc.require()?;
    let stranded = blocking({
        let vault = vault.clone();
        move || Ok(vault.in_flight_ops(account)?)
    })
    .await?;

    for mut op in stranded {
        if let OpTarget::Draft(id) = op.target
            && matches!(op.kind, OpKind::Send)
            && already_sent(&vault, session, id).await?
        {
            op.transition_to(OpState::Done)?;
            persist_op(&vault, &op).await?;
            if let Err(e) = mark_draft_sent(svc, &vault, id).await {
                tracing::warn!(
                    error = %e,
                    op = %op.id,
                    "a recovered send was found already on the server, but marking its draft sent failed"
                );
            }
            continue;
        }

        op.attempts += 1;
        op.last_error = Some("recovered after an interrupted drain".into());
        op.transition_to(OpState::Pending)?;
        persist_op(&vault, &op).await?;
    }

    reconcile_stranded_drafts(svc, &vault, account).await
}

/// The other half of recovering from a crash mid-drain, alongside
/// [`recover_inflight_ops`]'s own `InFlight` sweep just above: an op is
/// persisted [`OpState::Done`] (or `Failed { permanent: true }`) *before*
/// its own follow-up write runs -- see this module's docs on why, and
/// [`on_success`] and [`on_permanent_failure`] for those follow-up writes
/// themselves -- so a crash in that gap leaves a draft still
/// [`DraftState::Queued`] naming an op that has already, genuinely,
/// finished. Nothing else ever moves a draft out of `Queued` again:
/// [`jatayu_core::Vault::queue_draft_send`] refuses a draft that is not
/// `Editing`, and [`jatayu_core::Vault::undo_send`] refuses one whose op
/// is not `Pending`, so without this a restarted account task leaves the
/// compose window showing "sending…" forever, with no send, no cancel and
/// no retry able to touch it.
///
/// Called once per account, right alongside [`recover_inflight_ops`]'s own
/// recovery (same call site, same crash), over every draft the account
/// has -- there is no cheaper way to find "drafts named by a since-finished
/// op" than by walking from the draft side, since an [`Op`] does not itself
/// know whether the draft that named it has already moved on.
async fn reconcile_stranded_drafts(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    account: AccountId,
) -> CommandResult<()> {
    let vault_for_list = vault.clone();
    let drafts = blocking(move || Ok(vault_for_list.drafts(account)?)).await?;

    for draft in drafts {
        let DraftState::Queued { op: op_id } = draft.state else { continue };
        let vault_for_op = vault.clone();
        let op = match blocking(move || Ok(vault_for_op.op(op_id)?)).await {
            Ok(op) => op,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    draft = %draft.id,
                    op = %op_id,
                    "could not read a queued draft's own op while reconciling a crash"
                );
                continue;
            }
        };
        let outcome = match op.state {
            OpState::Done => mark_draft_sent(svc, vault, draft.id).await,
            OpState::Cancelled => revert_queued_send(svc, vault, draft.id, op_id, None).await,
            OpState::Failed { permanent: true, .. } => {
                let error = op.last_error.clone().or_else(|| Some("it failed".into()));
                revert_queued_send(svc, vault, draft.id, op_id, error).await
            }
            // `Pending` and `InFlight` -- genuinely still on its way, the
            // latter already handled by the `InFlight` sweep above this
            // call -- and `Failed { permanent: false }`, which goes back to
            // `Pending` on its own next retry: the draft is right to still
            // say `Queued` in every one of these.
            OpState::Pending | OpState::InFlight | OpState::Failed { permanent: false, .. } => {
                continue;
            }
        };
        if let Err(e) = outcome {
            tracing::warn!(
                error = %e,
                draft = %draft.id,
                op = %op_id,
                "could not reconcile a draft stranded `Queued` by a crash"
            );
        }
    }
    Ok(())
}

/// Whether a recovered `Send` op's draft has already reached the server --
/// asked of the server itself, via [`MailSession::search_message_id`],
/// because local state is exactly what a crash mid-drain cannot be trusted
/// to answer this from. Tried against every mailbox
/// [`jatayu_mail::outbox::search_roles`] names for this account, in
/// order, stopping at the first hit -- see that function's own docs for why
/// Sent alone is not enough off Gmail: the only thing that ever puts a sent
/// copy there on a plain IMAP account is this crate's own Sent-append,
/// which runs *after* the send, so a crash inside that gap leaves Sent
/// empty even though the message went out. `false` -- "not found, or could
/// not check" -- is the conservative answer either way: it sends again,
/// which duplicates a message rather than silently dropping one, and a
/// duplicate is the smaller mistake. A draft with no `message_id` yet was
/// never actually built by [`jatayu_mail::outbox::execute`] before the
/// crash, so there is nothing a search could find; `false` without asking.
async fn already_sent<S: MailSession>(
    vault: &Arc<jatayu_core::Vault>,
    session: &mut S,
    draft_id: DraftId,
) -> CommandResult<bool> {
    let vault_for_draft = vault.clone();
    let draft = blocking(move || Ok(vault_for_draft.draft(draft_id)?)).await?;
    let Some(message_id) = draft.message_id else { return Ok(false) };

    for &role in jatayu_mail::outbox::search_roles(session.capabilities().gmail) {
        let Some(mailbox_name) = special_use(vault, draft.account_id, role).await? else {
            continue;
        };
        match session.search_message_id(&mailbox_name, &message_id).await {
            Ok(Some(_)) => return Ok(true),
            Ok(None) => continue,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    mailbox = %mailbox_name,
                    "could not check whether a recovered send already reached the server; \
                     trying the next mailbox"
                );
                continue;
            }
        }
    }
    Ok(false)
}

/// [`persist_op`] for a run of ops, in one trip to the blocking pool.
async fn persist_op(vault: &Arc<jatayu_core::Vault>, op: &Op) -> CommandResult<()> {
    let vault = vault.clone();
    let op = op.clone();
    blocking(move || Ok(vault.update_op(&op)?)).await
}

/// Move `account`'s own record to [`jatayu_core::account::AccountStatus::NeedsSignIn`]
/// after an op-level `Auth` failure -- the drain loop's own counterpart to
/// `crate::mail::sync::task`'s connect-time handling of the same error, reached
/// from deeper inside an already-open session instead. Errors loading the
/// account are swallowed: the op itself has already been kept alive by the
/// caller regardless, and there is nothing more useful to do with a vault
/// read failing here than there would be anywhere else in this best-effort
/// path.
async fn mark_account_needs_sign_in(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    account: AccountId,
    reason: &str,
) {
    svc.token_cache().forget(&account.to_string()).await;
    let vault_for_account = vault.clone();
    let loaded = blocking(move || Ok(vault_for_account.account(account)?)).await;
    if let Ok(acct) = loaded {
        crate::mail::sync::credential::mark_needs_sign_in(vault, &acct, reason, svc.now());
        crate::trouble::sign_in_needed(svc, vault, account);
    }
}

/// What a successfully executed op does beyond marking itself `Done`:
/// `Send` marks the draft sent and, since the contact index only ever
/// learns "sent to" from a `Sent`-role mailbox the sync engine may not get
/// to for a while, records its recipients right away too. `AppendDraft`
/// remembers where the fresh copy landed.
async fn on_success(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    op: &Op,
    executed: Executed,
) -> CommandResult<()> {
    match executed {
        Executed::Ok => Ok(()),
        Executed::Sent { sent_append_error, .. } => {
            let OpTarget::Draft(id) = op.target else {
                return Ok(()); // guarded by `jatayu_mail::outbox::send`'s own contract
            };
            if let Some(note) = sent_append_error {
                // The message itself is already gone by the time
                // `jatayu_mail::outbox::send` hands this back -- see that
                // function's own docs for why this is a log line, not a
                // failure.
                tracing::warn!(op = %op.id, error = %note, "sent, but the Sent copy was not appended");
            }
            mark_draft_sent(svc, vault, id).await?;
            forget_sent_copy(svc, vault, id).await;
            // Its copy is out of Drafts: one batch change redraws the list,
            // the counts and the open thread -- whose card for the reply
            // `VaultLookups::sent` already had say "Sent" -- as a sync
            // pass's does.
            svc.events().changed(Change::new(Kind::Thread, crate::events::Op::Updated));
            // The thread shows the reply from its draft until the server's
            // copy is stored (`get_thread`'s `sending`); a pass now fetches
            // that copy rather than leaving it for the next poll.
            if let Some(statuses) = svc.mail_statuses() {
                statuses.nudge(op.account_id);
            }
            Ok(())
        }
        Executed::Appended { uid, message_id, replaced } => {
            let OpTarget::Draft(id) = op.target else { return Ok(()) };
            let drafts_mailbox = special_use(vault, op.account_id, MailboxRole::Drafts).await?;
            let vault = vault.clone();
            let removed = blocking(move || {
                // The copy just uploaded, when it can be named. Without
                // `APPENDUID` (and not found by its `Message-ID`) it cannot,
                // and the next `AppendDraft` finds nothing to replace: an
                // extra copy on such a server, never a wrong deletion.
                let fresh = match (uid, drafts_mailbox) {
                    (Some(uid), Some(mailbox)) => {
                        Some(jatayu_core::mail::DraftServerCopy { mailbox, uid, message_id })
                    }
                    _ => None,
                };
                // `Vault::with_draft`, not a bare read-modify-save: only
                // `server_copy` is this write's business, but `AppendDraft`
                // runs on the account task's own schedule, entirely
                // separately from a person still typing, and a
                // read-modify-save racing their own debounced autosave
                // used to be able to win with a draft whose `server_copy`
                // was still the *previous* value -- see `Vault::with_draft`'s
                // own docs.
                let mut gone = None;
                let draft = vault.with_draft(id, |draft| {
                    if replaced {
                        gone = std::mem::replace(&mut draft.server_copy, fresh.clone());
                    } else if fresh.is_some() {
                        // The old copy would not go: still on the server, no
                        // longer this draft's, left for sync to show.
                        draft.server_copy = fresh.clone();
                    }
                    true
                })?;
                // The copy this one replaced is off the server already; out of
                // the thread now, not at the next sync of Drafts.
                let fresh_uid = fresh.as_ref().map(|f| f.uid);
                let removed = match gone.filter(|old| Some(old.uid) != fresh_uid) {
                    Some(old) => forget_copy(&vault, draft.account_id, &old).unwrap_or_else(|e| {
                        tracing::warn!(error = %e, "could not forget a draft's replaced copy");
                        Vec::new()
                    }),
                    None => Vec::new(),
                };
                // Thrown away while the upload was on its way: too late for
                // `append_draft` to refuse, and `Vault::discard_draft` found no
                // copy to delete yet. There is one now.
                if matches!(draft.state, DraftState::Discarded) && draft.server_copy.is_some() {
                    vault.enqueue_op(&Op::new(
                        draft.account_id,
                        OpKind::DiscardDraft,
                        OpTarget::Draft(id),
                        draft.origin,
                    ))?;
                }
                Ok(removed)
            })
            .await?;
            forget_removed(svc, removed).await;
            Ok(())
        }
    }
}

/// What a permanently failed op undoes: the batch actions' local effect for
/// a thread-targeted op, and a queued send's draft state (plus, when it was
/// an invite RSVP, the invitation's own `my_response`) for `Send`.
/// `AppendDraft` made no optimistic local change to undo -- `save_draft`
/// writes the person's own text regardless of whether the server copy
/// ever lands -- so it is left alone.
///
/// Tolerant, throughout, of the one record a permanent failure names
/// having already gone missing by the time this runs -- a thread merged
/// into another, a draft deleted from under a `Send` that failed for
/// reasons that had nothing to do with the server (see [`vault_err`]'s own
/// docs on why a merely *local* failure -- a locked vault, a full disk --
/// is retried rather than ever reaching here as `permanent` in the first
/// place). `Error::NotFound` is logged and swallowed rather than
/// `?`-propagated: there is nothing left to revert, which is not a reason
/// to take the rest of the account's outbox down with it.
async fn on_permanent_failure(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    op: &Op,
) -> CommandResult<()> {
    match op.target {
        OpTarget::Thread(thread) => {
            let vault = vault.clone();
            let kind = op.kind.clone();
            let op_id = op.id;
            blocking(move || match vault.revert_thread_op(thread, &kind) {
                Ok(()) => Ok(()),
                Err(jatayu_core::Error::NotFound { .. }) => {
                    tracing::warn!(
                        op = %op_id,
                        thread = %thread,
                        "a permanently failed op's own thread is already gone; nothing to revert"
                    );
                    Ok(())
                }
                Err(e) => Err(e.into()),
            })
            .await
        }
        OpTarget::Draft(id) if matches!(op.kind, OpKind::Send) => {
            revert_queued_send(svc, vault, id, op.id, op.last_error.clone()).await
        }
        // `AppendDraft`, and a `Message`-targeted op -- nothing in phase 3's
        // command surface enqueues the latter; see the module docs on
        // `jatayu_mail::outbox::Lookups::message_locations` for the
        // shape a future caller would need.
        _ => Ok(()),
    }
}

/// Put a `Send`-queued draft back to [`DraftState::Editing`], and -- when it
/// was an invite RSVP -- undo the optimistic
/// [`jatayu_core::mail::Invite::my_response`] `respond_to_invite` set
/// before the reply ever reached anyone, via
/// [`jatayu_core::Vault::revert_invite_response`]; when it was an
/// unsubscribe's email, take back the "asked" on the message it was about,
/// via [`jatayu_core::Vault::forget_unsubscribe_asked`]. Shared between
/// [`on_permanent_failure`] (the op just failed for good) and
/// [`reconcile_stranded_drafts`] (a crash between that failure and this very
/// write left the draft `Queued` regardless) -- both are "this `Send` is not
/// going to happen after all", reached from different doors.
///
/// The draft's own `in_reply_to` is what names the invitation this RSVP
/// answers -- the same field an ordinary reply threads under, and the field
/// `respond_to_invite_inner` would need to set on its own RSVP draft for
/// this to have anything to revert; that call site lives in
/// `jatayu_service::domains::mail`, outside this module.
///
/// Uses [`jatayu_core::Vault::with_draft`] rather than a bare
/// read-modify-write: this races the exact same debounced autosave that
/// method's own docs describe, and a permanent failure landing between a
/// person's own keystroke-driven save and this write must not be the write
/// that wins by clobbering the other.
async fn revert_queued_send(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    id: DraftId,
    op_id: OpId,
    error: Option<String>,
) -> CommandResult<()> {
    let vault_for_draft = vault.clone();
    let send_error = error.clone();
    let (reverted, thread) = blocking(move || {
        let mut reverted = false;
        let draft = match vault_for_draft.with_draft(id, |d| {
            if matches!(d.state, DraftState::Queued { op: queued } if queued == op_id) {
                d.state = DraftState::Editing;
                d.send_error = send_error;
                reverted = true;
                true
            } else {
                false
            }
        }) {
            Ok(draft) => draft,
            Err(jatayu_core::Error::NotFound { .. }) => {
                tracing::warn!(
                    op = %op_id,
                    draft = %id,
                    "a permanently failed send's own draft is already gone; nothing to revert"
                );
                return Ok((None, None));
            }
            Err(e) => return Err(e.into()),
        };
        let reverted = reverted.then(|| draft.subject.clone());
        // An unsubscribe's email that never went: the message it was sent
        // about must stop saying its sender was asked.
        if let Some(asked) = draft.unsubscribes {
            vault_for_draft.forget_unsubscribe_asked(asked)?;
        }
        // `in_reply_to` alone does not mean this draft answered an
        // invitation -- it is set on every ordinary reply too, since that
        // is also the field the thread view uses to find a message's
        // parent. The one field an RSVP draft sets and an ordinary reply
        // never does is `calendar_part`: `respond_to_invite_inner` (in
        // `jatayu_service::domains::mail`) attaches the iTIP `REPLY` part
        // there specifically so `jatayu-mail`'s outbox knows to send it as
        // a calendar reply, and nothing else populates that field. Skipping
        // this check would mean any unrelated reply in an invitation's
        // thread that later bounces permanently un-answers the invitation
        // locally, even though the organiser already has -- and keeps -- a
        // real acceptance sent days earlier.
        let Some(parent) = draft.in_reply_to else { return Ok((reverted, None)) };
        if draft.calendar_part.is_none() {
            return Ok((reverted, None));
        }
        vault_for_draft.revert_invite_response(parent)?;
        Ok((reverted, vault_for_draft.mail_message(parent).ok().map(|m| m.thread_id)))
    })
    .await?;

    // A send that failed used to look like nothing more than the draft coming
    // back: the reason was only ever on the op. The draft keeps it now, for
    // the compose window, and this says so wherever the person is.
    if reverted.is_some() {
        draft_changed(svc, id);
    }
    if let (Some(subject), Some(error)) = (reverted, error) {
        tracing::warn!(op = %op_id, draft = %id, error = %error, "a send failed for good");
        svc.events().notify(
            Notification::warning(format!("Not sent: {}", subject_or_none(&subject)))
                .body(format!("{error}. It is back in Drafts."))
                .domain(Scope::Mail)
                .for_user()
                .key(format!("mail-send:{id}")),
        );
    }

    // Best-effort: a client that never learns the RSVP was reverted still
    // has the truthful `Invite::my_response` the moment it next reads the
    // thread, which every mail command already re-fetches from the vault
    // rather than trusting a cache -- this event only saves it the wait for
    // that next read to happen on its own.
    if let Some(thread) = thread {
        svc.events().changed(crate::events::Change {
            kind: crate::events::Kind::Thread,
            op: crate::events::Op::Updated,
            id: Some(thread.to_string()),
            ids: Vec::new(),
            origin: None,
        });
    }
    Ok(())
}

/// After this many failed attempts at a `Send` still being retried, the
/// person is told: about ten minutes in, past a dropped connection or a
/// server briefly refusing, and long before the hourly retries go on for
/// days.
const SEND_RETRIES_BEFORE_TELLING: u32 = 4;

fn subject_or_none(subject: &str) -> &str {
    let subject = subject.trim();
    if subject.is_empty() { "(no subject)" } else { subject }
}

/// A `Send` that failed and will be tried again: its draft says why (it is
/// still queued, so nothing else on screen would), and after
/// [`SEND_RETRIES_BEFORE_TELLING`] attempts a notification does too.
/// Best-effort, like every follow-up write here.
async fn note_send_retry(svc: &Arc<Service>, vault: &Arc<jatayu_core::Vault>, op: &Op) {
    let (OpKind::Send, OpTarget::Draft(id)) = (&op.kind, op.target) else { return };
    let Some(error) = op.last_error.clone() else { return };
    let vault = vault.clone();
    let noted = error.clone();
    let written = blocking(move || {
        let mut first = false;
        let draft = vault.with_draft(id, |d| {
            if d.send_error.as_deref() == Some(noted.as_str()) {
                return false;
            }
            first = d.send_error.is_none();
            d.send_error = Some(noted);
            true
        })?;
        Ok((draft, first))
    })
    .await;
    let (draft, first) = match written {
        Ok(draft) => draft,
        Err(e) => {
            tracing::warn!(error = %e, draft = %id, "could not note why a send is being retried");
            return;
        }
    };
    // Even when the reason is the one already noted: the Outbox shows when
    // it will be tried next, and that has moved.
    draft_changed(svc, id);
    tracing::warn!(op = %op.id, draft = %id, attempts = op.attempts, error = %error, "a send failed and will be retried");
    // Once, at the threshold -- or the first time one already past it is
    // noted at all, as a send stuck since before drafts kept the reason is.
    let past = op.attempts > SEND_RETRIES_BEFORE_TELLING && first;
    if op.attempts == SEND_RETRIES_BEFORE_TELLING || past {
        svc.events().notify(
            Notification::warning(format!("Not sent yet: {}", subject_or_none(&draft.subject)))
                .body(format!("{error}. It will be tried again."))
                .domain(Scope::Mail)
                .for_user()
                .key(format!("mail-send:{id}")),
        );
    }
}

/// Mark draft `id` [`jatayu_core::mail::DraftState::Sent`] and teach the
/// contact index its recipients -- the write a `Send` op's own success makes
/// true, and also what [`recover_inflight_ops`] applies directly once
/// [`already_sent`] has confirmed a recovered send without this process
/// having run [`jatayu_mail::outbox::execute`] for it at all this time.
async fn mark_draft_sent(
    svc: &Arc<Service>,
    vault: &Arc<jatayu_core::Vault>,
    id: DraftId,
) -> CommandResult<()> {
    let vault_for_draft = vault.clone();
    let draft = blocking(move || {
        // `Vault::with_draft`, not a bare read-modify-save -- see its own
        // docs for the autosave race a `Send` op's own success (or, from
        // `recover_inflight_ops`, a crash-recovered one) must not lose to.
        Ok(vault_for_draft.with_draft(id, mark_sent)?)
    })
    .await?;
    if let Some(contacts) = svc.mail_contacts() {
        for addr in draft.to.iter().chain(draft.cc.iter()) {
            contacts.record_sent_to(&addr.email, &addr.name);
        }
        contacts.persist_if_dirty(vault);
    }
    Ok(())
}

/// Draft `draft` reached the server: sent, with no reason left on it for not
/// being. `false`, skipping the write, when it says so already --
/// [`VaultLookups::sent`] gets there the moment SMTP accepts, and
/// [`mark_draft_sent`] comes after the tidying.
fn mark_sent(draft: &mut Draft) -> bool {
    if matches!(draft.state, DraftState::Sent) && draft.send_error.is_none() {
        return false;
    }
    draft.state = DraftState::Sent;
    draft.send_error = None;
    true
}

/// Take a sent draft's last copy in Drafts out of the vault -- see
/// [`forget_copy`] -- now that the send has taken it off the server. Left
/// until the next sync of Drafts noticed it gone, the conversation stayed in
/// the Drafts list.
///
/// Best-effort, and harmless when the removal on the server failed: the next
/// sync brings the copy back, and it is the sent draft's again.
async fn forget_sent_copy(svc: &Arc<Service>, vault: &Arc<jatayu_core::Vault>, id: DraftId) {
    let vault = vault.clone();
    let removed = blocking(move || {
        let draft = vault.draft(id)?;
        let Some(copy) = draft.server_copy else { return Ok(Vec::new()) };
        Ok(forget_copy(&vault, draft.account_id, &copy)?)
    })
    .await;
    match removed {
        Ok(removed) => forget_removed(svc, removed).await,
        Err(e) => tracing::warn!(error = %e, draft = %id, "could not forget a sent draft's copy"),
    }
}

/// Tell an open window that a draft changed under it: sent, back to be
/// written, or failing and being tried again. Nothing the outbox writes goes
/// through a command, so nothing else announces it -- a reply that had gone
/// went on saying "Sending…" in its thread until a sync pass happened to
/// bring in mail.
fn draft_changed(svc: &Arc<Service>, id: DraftId) {
    svc.events().changed(Change {
        id: Some(id.to_string()),
        ..Change::new(Kind::Draft, crate::events::Op::Updated)
    });
}

/// Take one of a draft's own server copies out of the vault, by its
/// `Message-ID`, or the mailbox name and uid the draft remembered it under:
/// every filing of it but Trash and Spam, since on Gmail the one message is
/// in Drafts and All Mail both, and under any label Gmail gave it -- Important,
/// most often, for a reply in a conversation it rates. Left in All Mail, or
/// under a label, it no longer matched its draft's copy and came back as a
/// draft card of its own until a sync pass reaped it: under the reply being
/// written, one card per autosave, there after an upload and gone after the
/// next pass. The copy is off the server -- deleted, or on Gmail moved to
/// Trash and purged there -- so no filing of it but Trash's can still be
/// true, and one left in Trash is no thread's to show. Only where a draft
/// lives ([`draft_place`]) for a copy found by uid, which may be another
/// message.
///
/// Not by uid, which finds nothing on Gmail -- or the wrong message: sync
/// files a draft under the Drafts label at All Mail's uid, not the Drafts uid
/// the upload was given (see [`DraftServerCopy::is`]). Every copy an autosave
/// replaced stayed in its thread, as somebody else's draft, while the person
/// was still writing the one it was a copy of.
///
/// [`DraftServerCopy::is`]: jatayu_core::mail::DraftServerCopy::is
///
/// A removal that fails is logged and the rest go on: what was removed before
/// it still has pack frames and index entries for the caller to forget.
fn forget_copy(
    vault: &jatayu_core::Vault,
    account: AccountId,
    copy: &jatayu_core::mail::DraftServerCopy,
) -> jatayu_core::Result<Vec<(MailMessageId, jatayu_core::packstore::PackRef)>> {
    let mailboxes = vault.mailboxes(account)?;
    let Some(drafts) = mailboxes.iter().find(|m| m.remote_name == copy.mailbox) else {
        return Ok(Vec::new());
    };
    // By `Message-ID` when the copy has a real one, through the keyed index
    // sync stores every message under -- one lookup -- and by uid only when
    // it has none. A copy never synced is not found, and has nothing here to
    // forget.
    let by_id = copy.real_message_id();
    let found = match by_id {
        Some(id) => match vault.mail_message_by_header(account, id)? {
            Some(id) => Some(vault.mail_message(id)?),
            None => None,
        },
        None => vault.message_by_uid(drafts.id, copy.uid)?,
    };
    let Some(message) = found else {
        return Ok(Vec::new());
    };
    let mut removed = Vec::new();
    for (mailbox, uid) in vault.mail_message_locations(message.id)? {
        let role = mailboxes.iter().find(|m| m.id == mailbox).map(|m| m.role);
        let stale = match by_id {
            Some(_) => !role.is_some_and(MailboxRole::empties),
            None => mailbox == drafts.id || role.is_some_and(draft_place),
        };
        if stale {
            match vault.remove_mail_uids(mailbox, &[uid]) {
                Ok(dead) => removed.extend(dead),
                Err(e) => tracing::warn!(error = %e, "could not forget a filing of a draft's copy"),
            }
        }
    }
    Ok(removed)
}

/// Where a draft lives on the server: Drafts, and on Gmail All Mail too, where
/// the same message is filed beside it.
fn draft_place(role: MailboxRole) -> bool {
    matches!(role, MailboxRole::Drafts | MailboxRole::All)
}

async fn special_use(
    vault: &Arc<jatayu_core::Vault>,
    account: AccountId,
    role: MailboxRole,
) -> CommandResult<Option<String>> {
    let vault = vault.clone();
    blocking(move || {
        Ok(vault.mailboxes(account)?.into_iter().find(|m| m.role == role).map(|m| m.remote_name))
    })
    .await
}

/// Bring every thread whose snooze has passed back to the inbox, and say
/// so. Called from the minute scheduler (`scheduler::tick`), not from a
/// command: nobody asks for this, the clock does.
pub async fn release_due_snoozes(svc: &Arc<Service>) -> CommandResult<usize> {
    let Some(vault) = svc.get() else { return Ok(0) };
    if !vault.is_writable() || !vault.supports_mail() {
        return Ok(0);
    }
    let now = svc.now();
    let due = blocking({
        let vault = vault.clone();
        move || Ok(vault.due_snoozed_threads(now, 200)?)
    })
    .await?;
    if due.is_empty() {
        return Ok(0);
    }
    let ids: Vec<String> = due.iter().map(ToString::to_string).collect();
    blocking({
        let vault = vault.clone();
        let due = due.clone();
        move || {
            for thread in due {
                vault.release_snooze(thread)?;
            }
            Ok(())
        }
    })
    .await?;
    svc.events().changed(crate::events::Change {
        kind: crate::events::Kind::Thread,
        op: crate::events::Op::Updated,
        id: None,
        ids,
        origin: None,
    });
    Ok(due.len())
}

/// Answers [`jatayu_mail::outbox::Lookups`] by reading a vault. See the
/// module docs for where a reply's `References` chain and a draft's server
/// copy come from.
struct VaultLookups {
    svc: Arc<Service>,
    account: AccountId,
    /// Captured once, from the live session's own connect-time handshake
    /// (`MailSession::capabilities`), rather than read from the vault on
    /// every call -- see the trait method's own docs for why.
    gmail: bool,
    /// Where [`VaultLookups::parent_raw`] reads a reply's parent's genuine
    /// bytes from. `None` only when the pack store failed to open at all
    /// (`mail::sync::wiring::open`'s own tolerance for that) -- `parent_raw`
    /// answers `MailError::Protocol` rather than panicking when it is.
    packs: Option<Arc<dyn jatayu_core::packstore::PackStore>>,
}

impl VaultLookups {
    fn vault(&self) -> CommandResult<Arc<jatayu_core::Vault>> {
        self.svc.require()
    }

    /// Every `(mailbox, uid)` `id` is filed under, turned into
    /// [`Located`]s -- except, on a Gmail account, the ones that are really
    /// a label membership rather than a place the message physically lives.
    ///
    /// `docs/plans/mail.md`'s Gmail folder rule means `\Inbox` and every
    /// user label reach the vault as [`jatayu_core::mail::Mailbox`] rows
    /// of their own (see
    /// `crate::mail::sync::discovery`'s own module docs) so that
    /// `message_mailboxes` can name a thread's presence under them the same
    /// way it names presence in a real folder -- but a label was never
    /// `SELECT`able, and the uid paired with it is All Mail's, not a uid in
    /// some mailbox named after the label. Handing either straight to
    /// [`jatayu_mail::outbox::execute`] is what let it `SELECT` a label
    /// by name (a permanent failure on `\Inbox`, since no such mailbox
    /// exists to select) or store flags by an All Mail uid against whatever
    /// real mailbox happened to share the label's name. So on Gmail this
    /// filters down to exactly the five real, synced mailboxes
    /// (`crate::mail::sync::discovery::GMAIL_SYNCED_ROLES`) before anything
    /// downstream ever sees a [`Located`] -- a label membership never
    /// becomes one. Every mailbox is real on a non-Gmail account, so
    /// nothing is filtered there.
    fn locations_of(&self, id: MailMessageId) -> jatayu_mail::session::Result<Vec<Located>> {
        let vault = self.vault().map_err(lookup_err)?;
        let pairs = vault.mail_message_locations(id).map_err(vault_err)?;
        let mut out = Vec::with_capacity(pairs.len());
        for (mailbox, uid) in pairs {
            let mailbox = vault.mailbox(mailbox).map_err(vault_err)?;
            if self.gmail && !is_gmail_selectable(mailbox.role) {
                continue;
            }
            out.push(Located { mailbox: mailbox.remote_name, uid });
        }
        Ok(out)
    }
}

/// Is `role` one of Gmail's five genuinely `SELECT`able mailboxes -- see
/// [`VaultLookups::locations_of`]'s own docs. `\Inbox` ([`MailboxRole::Inbox`])
/// and every user label ([`MailboxRole::Other`]) are excluded on purpose:
/// both are label memberships on Gmail, never folders.
fn is_gmail_selectable(role: MailboxRole) -> bool {
    matches!(
        role,
        MailboxRole::All
            | MailboxRole::Sent
            | MailboxRole::Drafts
            | MailboxRole::Spam
            | MailboxRole::Trash
    )
}

impl Lookups for VaultLookups {
    fn thread_locations(&self, thread: ThreadId) -> jatayu_mail::session::Result<Vec<Located>> {
        let vault = self.vault().map_err(lookup_err)?;
        let (_, messages) = vault.thread(thread).map_err(vault_err)?;
        let mut out = Vec::new();
        for message in messages {
            out.extend(self.locations_of(message.id)?);
        }
        Ok(out)
    }

    fn message_locations(
        &self,
        message: MailMessageId,
    ) -> jatayu_mail::session::Result<Vec<Located>> {
        self.locations_of(message)
    }

    fn special_use(&self, role: MailboxRole) -> jatayu_mail::session::Result<Option<String>> {
        let vault = self.vault().map_err(lookup_err)?;
        Ok(vault
            .mailboxes(self.account)
            .map_err(vault_err)?
            .into_iter()
            .find(|m| m.role == role)
            .map(|m| m.remote_name))
    }

    fn mailbox_name(&self, mailbox: MailboxId) -> jatayu_mail::session::Result<String> {
        let vault = self.vault().map_err(lookup_err)?;
        Ok(vault.mailbox(mailbox).map_err(vault_err)?.remote_name)
    }

    fn mailbox_role(
        &self,
        mailbox: MailboxId,
    ) -> jatayu_mail::session::Result<Option<MailboxRole>> {
        let vault = self.vault().map_err(lookup_err)?;
        match vault.mailbox(mailbox) {
            Ok(found) => Ok(Some(found.role)),
            Err(jatayu_core::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(vault_err(e)),
        }
    }

    fn is_gmail(&self) -> bool {
        self.gmail
    }

    fn draft(&self, id: DraftId) -> jatayu_mail::session::Result<Draft> {
        let vault = self.vault().map_err(lookup_err)?;
        vault.draft(id).map_err(vault_err)
    }

    fn set_draft_message_id(
        &self,
        id: DraftId,
        message_id: &str,
    ) -> jatayu_mail::session::Result<()> {
        let vault = self.vault().map_err(lookup_err)?;
        // `Vault::with_draft`, not a bare read-modify-save: this is the
        // very write `Vault::with_draft`'s own docs name as the one whose
        // loss duplicates a message on retry -- an autosave interleaving
        // between the old read and the old save could win with a draft
        // whose `message_id` was still `None`, so the next attempt minted
        // a *second* id, skipped `already_delivered` entirely (it only
        // ever checks a *retry*), and sent the message twice.
        vault
            .with_draft(id, |draft| {
                draft.message_id = Some(message_id.to_string());
                true
            })
            .map(|_| ())
            .map_err(vault_err)
    }

    fn sent(&self, id: DraftId) {
        let Ok(vault) = self.vault() else { return };
        match vault.with_draft(id, mark_sent) {
            Ok(_) => draft_changed(&self.svc, id),
            // `on_success` says it again once the tidying after the send is
            // done; this was only ever the early word.
            Err(e) => {
                tracing::warn!(error = %e, draft = %id, "could not mark a sent draft sent yet")
            }
        }
    }

    fn draft_server_copy(&self, id: DraftId) -> jatayu_mail::session::Result<Option<Located>> {
        let vault = self.vault().map_err(lookup_err)?;
        let draft = vault.draft(id).map_err(vault_err)?;
        Ok(draft.server_copy.map(|c| Located { mailbox: c.mailbox, uid: c.uid }))
    }

    fn draft_server_copy_message_id(
        &self,
        id: DraftId,
    ) -> jatayu_mail::session::Result<Option<String>> {
        let vault = self.vault().map_err(lookup_err)?;
        let draft = vault.draft(id).map_err(vault_err)?;
        Ok(draft.server_copy.and_then(|c| c.message_id))
    }

    fn message_id_header(&self, id: MailMessageId) -> jatayu_mail::session::Result<Option<String>> {
        let vault = self.vault().map_err(lookup_err)?;
        Ok(vault.mail_message(id).ok().map(|m| m.message_id_header))
    }

    /// Reads the parent's genuine raw bytes out of the pack store --
    /// exactly the bytes it was ingested from, so `mime::parse` ->
    /// `compose::reply_headers` sees its real `References` header, not a
    /// reconstruction of just the fields this crate happens to keep in the
    /// clear.
    fn parent_raw(&self, id: MailMessageId) -> jatayu_mail::session::Result<Vec<u8>> {
        let vault = self.vault().map_err(lookup_err)?;
        let m = vault.mail_message(id).map_err(vault_err)?;
        let packs = self
            .packs
            .as_ref()
            .ok_or_else(|| MailError::Protocol("the mail pack store is not open".into()))?;
        packs.read(&m.pack).map_err(|e| MailError::Protocol(e.to_string()))
    }

    fn attachment_bytes(&self, blob: BlobId) -> jatayu_mail::session::Result<Vec<u8>> {
        let vault = self.vault().map_err(lookup_err)?;
        vault.blob(blob).map_err(vault_err)
    }

    fn message_id_domain(&self) -> String {
        self.svc
            .get()
            .and_then(|v| v.account(self.account).ok())
            .map(|a| a.address.rsplit('@').next().unwrap_or("localhost").to_string())
            .unwrap_or_else(|| "localhost".to_string())
    }

    fn sender_name(&self, address: &str) -> Option<String> {
        let account = self.svc.get()?.account(self.account).ok()?;
        let name = account
            .identities
            .iter()
            .find(|i| i.address.eq_ignore_ascii_case(address))
            .map(|i| i.name.clone())
            .or_else(|| {
                account.address.eq_ignore_ascii_case(address).then(|| account.display_name.clone())
            })?;
        let name = name.trim();
        (!name.is_empty() && !name.eq_ignore_ascii_case(address)).then(|| name.to_string())
    }

    fn remote_image_url(
        &self,
        message: MailMessageId,
        token: &str,
    ) -> jatayu_mail::session::Result<Option<String>> {
        let vault = self.vault().map_err(lookup_err)?;
        // A quoted message deleted since the draft was written is not worth
        // failing a send over: its images are simply left out.
        let Ok(body) = vault.body(message) else { return Ok(None) };
        Ok(body.remote_images.into_iter().find(|r| r.token == token).map(|r| r.original_url))
    }
}

/// Is `code` -- one of [`jatayu_service::error::codes`](crate::error::codes)
/// -- a *local* storage failure worth retrying rather than a genuinely wrong
/// request? [`Error::Locked`](jatayu_core::Error::Locked) (another writer
/// holds the vault right now), an IO error (a full disk, a transient
/// permission failure) and a backend error (whatever a Postgres connection
/// pool exhausted looks like today) each say nothing about whether *this*
/// op was ever going to succeed -- unlike `NotFound`, `Invalid` or
/// `Decrypt`, which say the exact same thing every time this op is tried
/// again. Read before every [`MailError`] this module mints from a vault
/// read gone wrong, so a locked vault or a full disk backs off and tries
/// again instead of reversing whatever the person just asked for and
/// telling them it failed.
///
/// Not merged with `meeting::pipeline::retry::is_transient` -- see
/// `crate::retry::tests::pipeline_and_outbox_classifiers_disagree_by_design`
/// for the decision, checked directly against both functions.
pub(crate) fn is_transient_local_failure(code: &str) -> bool {
    matches!(code, codes::LOCKED | codes::IO | codes::BACKEND)
}

fn lookup_err(e: CommandError) -> jatayu_mail::session::MailError {
    if is_transient_local_failure(&e.code) {
        // `MailError::Network` purely for `is_retryable`'s sake -- nothing
        // here touched a socket, but "is this worth trying again" is
        // exactly what that variant already means to the drain loop, and
        // minting a new variant just to say the same thing would only give
        // `is_retryable` a second case to keep in sync with this one.
        jatayu_mail::session::MailError::Network(e.to_string())
    } else {
        jatayu_mail::session::MailError::Protocol(e.to_string())
    }
}

fn vault_err(e: jatayu_core::Error) -> jatayu_mail::session::MailError {
    lookup_err(e.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::Error;

    /// The regression for "every vault/storage error is classified as a
    /// permanent server failure": a locked vault says nothing about
    /// whether the op itself was ever going to succeed, so it must come
    /// back retryable, not permanent.
    #[test]
    fn a_locked_vault_is_retried_not_treated_as_permanent() {
        let err = vault_err(Error::Locked);
        assert!(matches!(err, MailError::Network(_)), "{err:?}");
        assert!(is_retryable(&err));
    }

    /// An IO error (a full disk, a transient permission failure) is the
    /// same shape as a locked vault: local, and worth retrying.
    #[test]
    fn an_io_error_is_retried_not_treated_as_permanent() {
        let io = std::io::Error::other("disk full");
        let err = vault_err(Error::io("/tmp/example", io));
        assert!(matches!(err, MailError::Network(_)), "{err:?}");
        assert!(is_retryable(&err));
    }

    /// A record that genuinely does not exist is the opposite: trying
    /// again would fail the exact same way every time, so this must stay
    /// permanent.
    #[test]
    fn a_missing_record_stays_permanent() {
        let err = vault_err(Error::not_found("draft", "some-id"));
        assert!(matches!(err, MailError::Protocol(_)), "{err:?}");
        assert!(!is_retryable(&err));
    }

    /// Phase 9.3's pinning step: the literal seconds
    /// [`jatayu_core::mail::backoff_for_attempt`] answers with, as
    /// `drain_outbox`'s two call sites (`Err(MailError::Auth(..))` and
    /// `Err(err) if is_retryable(&err)`) actually use it -- fixed here,
    /// in this crate, even though the table itself lives in
    /// `jatayu-core` and is pinned there too; this is what a caller of
    /// `outbox_table()` must keep seeing once phase 9.3 wraps it.
    #[test]
    fn outbox_backoff_seconds_are_pinned() {
        let expected = [30u64, 60, 300, 900, 3600, 3600, 3600].map(std::time::Duration::from_secs);
        for (attempts, want) in expected.into_iter().enumerate() {
            let got = jatayu_core::mail::backoff_for_attempt(attempts as u32);
            assert_eq!(
                std::time::Duration::try_from(got).unwrap(),
                want,
                "attempts already made: {attempts}"
            );
        }
    }

    /// [`outbox_table`] must answer exactly what
    /// [`jatayu_core::mail::backoff_for_attempt`] does -- it is a wrapper,
    /// not a second implementation.
    #[test]
    fn outbox_table_matches_backoff_for_attempt_exactly() {
        let policy = outbox_table();
        for attempts in 0..10u32 {
            assert_eq!(
                policy.delay_for(attempts),
                Duration::try_from(jatayu_core::mail::backoff_for_attempt(attempts)).unwrap(),
                "attempts already made: {attempts}"
            );
        }
        assert_eq!(policy.max_attempts(), None, "an outbox op never gives up on its own");
    }

    /// Phase 9.3's pinning step: [`is_transient_local_failure`]'s verdict
    /// on a representative set of codes, fixed before the retry mechanism
    /// moves. Also the evidence for why it must stay separate from
    /// `meeting::pipeline::retry::is_transient`: that classifier says
    /// `true` for `NETWORK`/`TIMED_OUT`/`RATE_LIMITED` and `false` for
    /// `LOCKED`/`IO`/`BACKEND` -- the exact opposite of this one. A
    /// vault/storage failure and a provider/network failure are different
    /// domains that happen to share the word "transient"; unioning them
    /// would make a genuinely wrong request (in pipeline's world) retry
    /// forever, or a full disk (in outbox's world) fail permanently.
    #[test]
    fn is_transient_local_failure_verdicts_are_pinned() {
        for code in [codes::LOCKED, codes::IO, codes::BACKEND] {
            assert!(is_transient_local_failure(code), "{code} must be a transient local failure");
        }
        for code in [
            codes::NETWORK,
            codes::TIMED_OUT,
            codes::RATE_LIMITED,
            codes::FORBIDDEN,
            codes::NOT_FOUND,
            codes::INVALID,
            codes::DECRYPT_FAILED,
        ] {
            assert!(
                !is_transient_local_failure(code),
                "{code} must not be a transient local failure"
            );
        }
    }
}
