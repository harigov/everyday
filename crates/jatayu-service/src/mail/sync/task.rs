//! [`run_account`]: one account's whole supervised task.
//!
//! Connect, sync every mailbox, drain the outbox, hold `IDLE` (or poll, on a
//! server without it) until something changes or the account's own sync
//! interval elapses ([`Account::sync_interval`], a minute unless the person
//! chose otherwise -- see [`poll_interval`]), and do it all again -- for as
//! long as the supervisor keeps this key alive. See `crate::supervisor`'s
//! module doc for the restart-with-backoff and stop-on-lock machinery this
//! task's `Result` and `Ok(Outcome::Done)` answers drive.
//!
//! # Telling an open window what a pass brought in
//!
//! Nothing a pass writes goes through a command, so nothing a command would
//! announce is announced for it: left alone, a window showing the inbox
//! keeps drawing the list it loaded before the new mail arrived. So once a
//! pass has finished, the loop below asks the
//! [`StatusRegistry`](crate::mail::sync::status::StatusRegistry) whether
//! `passes::sync_headers` marked anything changed on the way through, and
//! if it did, raises one batch [`Kind::Thread`] change -- no `id`, which
//! every client reads as "reload the list" -- for the whole pass.
//!
//! Generic over [`MailSession`] and over how a connection is made
//! ([`run_account_with`]'s `connect`), so [`tests`](super::tests) can drive
//! the whole state machine -- auth failure, a network error, a clean stop --
//! against a fake session with no socket at all. [`run_account`] is the one
//! production instance, built on [`jatayu_mail::imap::ImapSession`].
//!
//! # New mail first
//!
//! A full pass lists every mailbox and fetches every body, which on a big
//! account is seconds before anything after it can run. So when `IDLE`
//! reports activity, [`passes::quick_pass`] runs first: the uids at or above
//! what the last look saw, their headers and their bodies, announced and
//! handed to sorting ([`Service::sort_new_mail`]) the moment they are stored.
//! Only then does the loop go round to the outbox and the full pass.
//!
//! The same runs when mail arrived while nothing was listening. `IDLE`
//! reports only what changes after it starts, and the `SELECT` before it has
//! already counted anything that came in during the pass. Left alone, that
//! mail waited for the sync interval. A `UIDNEXT` from that `SELECT` past the
//! one the pass saw is that mail.
//!
//! # Where the outbox is drained
//!
//! `crate::mail::outbox`'s own module docs name three moments a drain should
//! happen. [`drain_until_caught_up`], called once at the top of the loop
//! below, is two of them at once: the loop's very first turn follows
//! [`connect`](run_account_with)'s success directly ("after connecting"),
//! and every later turn is reached only by falling out of the `IDLE`/poll
//! `select!` at the bottom of the loop ("after every `IDLE` wake"). The
//! third -- "whenever [`Service::outbox_notify`] fires" -- is its own arm in
//! both of that `select!`'s branches, `continue`ing straight back round to
//! the drain at the top rather than waiting out the rest of the poll or
//! `IDLE` call.
//!
//! A fourth arm, [`sleep_until_due`], answers a moment none of those three
//! cover: an op that is enqueued *not yet due* -- undo-send's five-to-thirty
//! second window, send-at, a backed-off retry -- becomes due while this
//! task is already parked in `IDLE` or the poll sleep, with nobody about to
//! notify it and no reason for `IDLE` itself to fire. Without this, that op
//! would simply wait for the sync interval (a minute by default, up to a
//! day if the person chose that) or the next unrelated wake to come around.
//! [`next_pending_wake`] reads the earliest `not_before` still `Pending` for
//! this account once per loop turn, and the `select!`s race a sleep to
//! exactly that instant alongside their other arms -- `None`, when nothing
//! is pending, is a branch that simply never wins.
//!
//! # A full pass only when one is owed
//!
//! A turn woken by the outbox -- a notification, or an op come due -- drains
//! and goes straight back to waiting. It used to run a full pass after the
//! drain as every turn did, and a send pressed in its undo window was woken
//! for too early, found nothing due, and then waited behind that pass: on
//! Nov 19 2026 one waited 2 m 40 s. A pass is owed on the first turn, after
//! a nudge, after inbox activity, and once the sync interval has passed
//! since the last one -- which a turn that only drained does not start
//! again. It is owed, too, after a drain that moved mail -- off Gmail a moved
//! message's new uid is known only to a pass -- and whenever the `SELECT`
//! before `IDLE` finds the inbox changed since the last pass (its
//! `HIGHESTMODSEQ` or `EXISTS`), since `IDLE` hears only what changes after
//! it starts. When only its flags or labels changed -- the trace each of the
//! app's own actions leaves -- [`passes::reconcile_selected`] reads those on
//! the inbox alone instead, and the turn goes on into `IDLE`.
//!
//! The pass can still be the slow thing between a send and the server, two
//! ways, and both are closed: a pass about to start waits for an op due
//! within [`HOLD_PASS_FOR`] first ([`hold_for_imminent_op`]), and a pass
//! already running sends what comes due between two of its mailboxes
//! ([`passes::sync_once_with`], [`SendDueMail`]).
//!
//! # Cancelling `IDLE` without losing the connection
//!
//! [`MailSession::idle`] takes the session's own connection out for as long
//! as the call lasts and only hands it back once the call itself returns --
//! see [`jatayu_mail::imap::ImapSession::idle`]'s own docs. Racing the
//! call in a `tokio::select!` the way an earlier version of this loop did
//! is exactly wrong, then: the instant any other arm wins, the idle future
//! is dropped mid-flight, and with it the connection `session_mut` would
//! need for the very next drain -- every op due right after an `IDLE` wake
//! (which is most of them, since a nudge or an outbox notification is what
//! wakes this loop) failed with a non-retryable "mid-IDLE" error and was
//! reverted. [`wait_for_wake`] is this loop's one race of everything that
//! should end an `IDLE` early; rather than racing it *against* the call,
//! the loop below sends on a wake channel `session.idle` is watching and
//! then awaits the call through to its own clean return, exactly the way
//! this same loop already asks `idle` to stop for the supervisor's own
//! `stop` signal. As defence in depth, a session found missing between
//! drains -- which this fix means should no longer actually happen --
//! reads as [`MailError::Network`] (retryable) rather than
//! [`MailError::Protocol`] (permanent); see
//! [`jatayu_mail::imap::ImapSession::session_mut`]'s own docs.

use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jatayu_core::Vault;
use jatayu_core::account::{Account, DEFAULT_SYNC_MINUTES, EndpointSecurity};
use jatayu_core::id::AccountId;
use jatayu_mail::imap::{self, ImapSession, Security};
use jatayu_mail::session::{Credential, IdleEvent, MailError, MailSession};
use tokio::sync::watch;

use crate::error::CommandResult;
use crate::events::{Change, Kind, Op};
use crate::mail::sync::discovery::{LabelMailboxes, SyncedMailbox};
use crate::mail::sync::ingest::ThreadIndex;
use crate::mail::sync::sender::LazySmtpSender;
use crate::mail::sync::status::{Phase, StatusRegistry};
use crate::mail::sync::{credential, passes};
use crate::service::Service;
use crate::supervisor::{Outcome, TaskError, TaskResult};

/// What [`poll_interval`] answers when it cannot read the account's own
/// choice: [`DEFAULT_SYNC_MINUTES`], the same as an account that never made
/// one. How often the task re-syncs even when nothing has told it to is
/// otherwise the account's own [`Account::sync_interval`] -- the plan's
/// "every N minutes for the other mailboxes", with N now the person's to
/// choose, and what stands in for `IDLE` on a server, or an `IdleEvent`,
/// that never fires.
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(DEFAULT_SYNC_MINUTES as u64 * 60);

/// How long [`drain_until_caught_up`] waits between drain attempts while ops
/// remain due, interruptibly -- "a few seconds is plenty" per
/// `crate::mail::outbox`'s own module docs. `not_before` is what actually paces
/// retries and undo-send; this is only how promptly a due op is noticed.
const OUTBOX_RETRY_INTERVAL: Duration = Duration::from_secs(3);

/// The one production instance of [`run_account_with`]: connects over real
/// IMAP and sends over real SMTP, lazily. What
/// [`crate::mail::sync::wiring::ensure_account_task`] registers with the
/// supervisor.
pub async fn run_account(
    svc: Arc<Service>,
    vault: Arc<Vault>,
    account_id: AccountId,
    stop: watch::Receiver<bool>,
) -> TaskResult {
    run_account_with(svc, vault, account_id, stop, connect_over_imap, LazySmtpSender::new).await
}

async fn connect_over_imap(
    account: Account,
    credential: Credential,
) -> jatayu_mail::session::Result<ImapSession> {
    let security = match account.imap.security {
        EndpointSecurity::Tls => Security::Tls,
        EndpointSecurity::StartTls => Security::StartTls,
    };
    imap::connect(&account.imap.host, account.imap.port, security, credential).await
}

/// One account's whole task, generic over the session type and how one is
/// obtained, and over the sender type and how *it* is built -- see the
/// module docs. `build_sender` is called once, after a live session is in
/// hand, with the same `Account` [`connect`](Self) used -- production hands
/// it [`LazySmtpSender::new`] directly, since that function's own signature
/// already matches; a test hands it a closure building a fake.
///
/// Every attempt that ends in an error is counted towards the account's
/// outage, and one that has gone on long enough is said -- see
/// [`crate::trouble`]. Counted here, around the whole attempt, because an
/// attempt ends in an error at a dozen places and a missed one would be an
/// outage nobody hears about.
pub async fn run_account_with<S, C, Fut, T, B>(
    svc: Arc<Service>,
    vault: Arc<Vault>,
    account_id: AccountId,
    stop: watch::Receiver<bool>,
    connect: C,
    build_sender: B,
) -> TaskResult
where
    S: MailSession,
    C: Fn(Account, Credential) -> Fut,
    Fut: Future<Output = jatayu_mail::session::Result<S>>,
    T: jatayu_mail::outbox::Sender,
    B: FnOnce(Account, Arc<Service>, Arc<Vault>) -> T,
{
    let attempt =
        run_attempt(svc.clone(), vault.clone(), account_id, stop, connect, build_sender).await;
    if let Err(e) = &attempt {
        // Never reached the server, as opposed to reached it and been refused:
        // what `crate::trouble` needs to tell a machine that is offline from
        // an account that has stopped.
        let unreachable =
            e.downcast_ref::<MailError>().is_some_and(|m| matches!(m, MailError::Network(_)));
        crate::trouble::mail_failed(&svc, &vault, account_id, &e.to_string(), unreachable);
    }
    attempt
}

/// One attempt of [`run_account_with`]: connect, then pass, drain and wait
/// until stopped or something fails.
async fn run_attempt<S, C, Fut, T, B>(
    svc: Arc<Service>,
    vault: Arc<Vault>,
    account_id: AccountId,
    mut stop: watch::Receiver<bool>,
    connect: C,
    build_sender: B,
) -> TaskResult
where
    S: MailSession,
    C: Fn(Account, Credential) -> Fut,
    Fut: Future<Output = jatayu_mail::session::Result<S>>,
    T: jatayu_mail::outbox::Sender,
    B: FnOnce(Account, Arc<Service>, Arc<Vault>) -> T,
{
    if *stop.borrow() {
        return Ok(Outcome::Done);
    }

    // The account may have been deleted, or had mail switched off, between
    // the supervisor deciding to (re)start this key and this attempt
    // actually running.
    let Ok(account) = vault.account(account_id) else { return Ok(Outcome::Done) };
    if !account.services.mail {
        return Ok(Outcome::Done);
    }

    let Some(packs) = svc.packs() else {
        return Err(unavailable("the mail pack store is not open"));
    };
    let Some(index) = svc.mail_index() else {
        return Err(unavailable("the mail search index is not open"));
    };
    let statuses = svc.mail_statuses().unwrap_or_default();
    // Before connecting, so a long first scan leaves no session idling.
    passes::key_existing_mail(
        &vault,
        account_id,
        &packs,
        &index,
        svc.mail_unread_cache().as_ref(),
        &statuses,
    )
    .await;
    passes::recount_draft_unread(&vault, account_id, svc.mail_unread_cache().as_ref(), &statuses)
        .await;
    statuses.set_phase(account_id, Phase::Connecting, 0, 0);

    let credential = match credential::resolve(&svc, &vault, &account).await {
        credential::Resolved::Ready(c) => c,
        credential::Resolved::NeedsSignIn(reason) => {
            credential::mark_needs_sign_in(&vault, &account, &reason, svc.now());
            crate::trouble::sign_in_needed(&svc, &vault, account_id);
            statuses.set_idle(account_id);
            return Ok(Outcome::Done);
        }
        credential::Resolved::Transient(message) => {
            statuses.set_error(account_id, message.clone());
            // The provider's sign-in endpoint could not be reached, or did not
            // answer sensibly: as far as an outage goes, the server was not
            // reached.
            return Err(Box::new(MailError::Network(message)));
        }
    };

    // The credential IMAP just rejected may be a cached access token that
    // is merely stale -- forgotten so the *next* attempt (after the person
    // signs in again, or on this same account's next restart) resolves a
    // genuinely fresh one rather than handing out the same bad token again.
    // See `crate::mail::sync::sender`'s module docs for the equivalent
    // reasoning on the SMTP side.
    let mut session = match connect(account.clone(), credential).await {
        Ok(session) => session,
        Err(e) => {
            return handle_session_error(&svc, &vault, &account, account_id, &statuses, e).await;
        }
    };

    let identities: Vec<String> =
        crate::mail::address::own_addresses(&account).into_iter().collect();
    let ctx = passes::SyncContext {
        vault: &vault,
        account_id,
        packs,
        index,
        statuses: &statuses,
        attachment_cap_bytes: account.attachment_cap_bytes,
        index_commit: passes::CommitPacer::new(),
        unread_cache: svc.mail_unread_cache(),
        contacts: svc.mail_contacts(),
        identities,
    };
    let mut labels = LabelMailboxes::new(&vault, account_id);
    let mut threads = match ThreadIndex::for_vault(&vault) {
        Ok(threads) => threads,
        Err(e) => return Err(unavailable(&e.to_string())),
    };
    // `sync_account`'s way of waking this task early -- see
    // `StatusRegistry::nudge`.
    let mut nudged = statuses.subscribe(account_id);
    // What a write command's `Service::notify_outbox` wakes -- see the
    // module docs' "where the outbox is drained".
    let outbox_notify = svc.outbox_notify(account_id);
    let sender = build_sender(account.clone(), svc.clone(), vault.clone());

    // Before this task's very first drain: any op a previous run of this
    // same account left `InFlight` -- stranded by a crash between claiming
    // it and recording how it went -- goes back to work now, rather than
    // sitting forever waiting for a drain that already happened. See
    // `crate::mail::outbox`'s own module docs for why nothing else ever notices.
    if let Err(e) = crate::mail::outbox::recover_inflight_ops(&svc, account_id, &mut session).await
    {
        statuses.set_error(account_id, e.to_string());
        return Err(e.to_string().into());
    }

    // Started by this unlock's first attempt and kept by every later one: see
    // `StatusRegistry::compaction`, and `maybe_compact`'s own docs for the
    // whole of the rate limit.
    statuses.compaction(account_id, svc.instant(), FIRST_COMPACTION_AFTER);

    // What the last full pass found -- the inbox `IDLE` waits on is one of
    // them -- kept across the turns that run none. See the module docs'
    // "a full pass only when one is owed".
    let mut mailboxes: Vec<SyncedMailbox> = Vec::new();
    // Whether this turn owes a full pass: the first does, and so does every
    // turn after a wake but the outbox's own.
    let mut pass_due = true;
    // When the account's sync interval asks for a pass again, however often
    // the outbox wakes the task meanwhile. Moved on as each pass ends.
    let mut next_pass_at = tokio::time::Instant::now();

    'turn: loop {
        if *stop.borrow() {
            return Ok(Outcome::Done);
        }

        let drained =
            match drain_until_caught_up(&svc, account_id, &mut session, &sender, &mut stop).await {
                Ok(drained) => drained,
                Err(e) => {
                    statuses.set_error(account_id, e.to_string());
                    return Err(e.to_string().into());
                }
            };
        if *stop.borrow() {
            return Ok(Outcome::Done);
        }
        // Mail moved between mailboxes has places only a pass learns: off
        // Gmail, a new uid in the mailbox it went to, which the next op on it
        // needs.
        if drained.relocated > 0 {
            pass_due = true;
        }
        // A nudge raised while draining -- a send that just went asks for the
        // pass that fetches its Sent copy -- is a pass owed now, not after an
        // `IDLE` begun only to be ended again.
        if nudged.has_changed().unwrap_or(false) {
            nudged.borrow_and_update();
            pass_due = true;
        }

        let passing =
            pass_due || mailboxes.is_empty() || tokio::time::Instant::now() >= next_pass_at;
        if passing {
            // An op about to come due -- a send whose undo window is running
            // out, nearly always -- goes before the pass, not after it.
            match hold_for_imminent_op(&vault, account_id, &sender, &mut stop).await {
                Hold::Stop => return Ok(Outcome::Done),
                Hold::Waited => {
                    if let Err(e) =
                        drain_until_caught_up(&svc, account_id, &mut session, &sender, &mut stop)
                            .await
                    {
                        statuses.set_error(account_id, e.to_string());
                        return Err(e.to_string().into());
                    }
                    if *stop.borrow() {
                        return Ok(Outcome::Done);
                    }
                }
                Hold::Nothing => {}
            }
            // This pass is what any nudge so far asked for -- a send just
            // drained above asking for its Sent copy, most often. Left
            // standing, it would start a second pass the moment this one ends.
            nudged.borrow_and_update();

            // Mail somebody wants to hear about is announced the moment its
            // batch is stored -- see `announce_new_mail` -- rather than once
            // every other mailbox and every body has been fetched too, which
            // on a large account, or behind a message with a big attachment,
            // is a while. Waited on beside the pass, never instead of it: the
            // pass is only ever finished, not dropped. Mail that comes due to
            // send during the pass goes between two of its mailboxes.
            let mut send_due = SendDueMail::new(&svc, account_id, &sender);
            let passed = {
                let news = statuses.news(account_id);
                let pass = passes::sync_once_after(
                    &ctx,
                    &mut session,
                    &mut labels,
                    &mut threads,
                    &mut send_due,
                    &mailboxes,
                );
                tokio::pin!(pass);
                loop {
                    tokio::select! {
                        passed = &mut pass => break passed,
                        () = news.notified() => announce_new_mail(&svc, &statuses, account_id),
                    }
                }
            };
            mailboxes = match passed {
                Ok(mailboxes) => mailboxes,
                Err(e) => {
                    // What the pass stored and noted before it failed is in
                    // the vault, and is news only once: the failure can be
                    // ready in the same poll as the note's wake-up, and the
                    // loop above may have broken out without announcing it.
                    // And what it changed is told to an open list, banner or
                    // not: nothing else reloads it until a pass goes through.
                    announce_new_mail(&svc, &statuses, account_id);
                    tell_mailboxes_changed(&svc, &statuses, account_id);
                    tell_changed(&svc, &statuses, account_id);
                    // And what it indexed is made searchable: an attempt that
                    // ends here may be the last before a lock.
                    passes::commit_index(&ctx.index).await;
                    return handle_session_error(&svc, &vault, &account, account_id, &statuses, e)
                        .await;
                }
            };
            // A drain during the pass that could not write down how a send
            // went ends this attempt, as one at the top of the loop does: its
            // op may be left `InFlight`, and only a restart's
            // `recover_inflight_ops` takes that back.
            if let Some(e) = send_due.failed {
                tell_changed(&svc, &statuses, account_id);
                statuses.set_error(account_id, e.to_string());
                return Err(e.to_string().into());
            }
            let synced_at = svc.now();
            credential::mark_ok(&vault, &account, synced_at);
            statuses.set_synced(account_id, synced_at);
            // Before anything below tells a window to look: what it reads back
            // after hearing of a change is a pass that is over, not one still
            // syncing, which drew a spinner and a poll every two seconds.
            statuses.set_phase(account_id, Phase::Idling, 0, 0);
            crate::trouble::mail_synced(&svc, &vault, account_id);
            tell_mailboxes_changed(&svc, &statuses, account_id);
            // See the module docs' "telling an open window": a background
            // pass writes under no command, so this is the only announcement
            // its new mail ever gets. One batch change for the whole pass --
            // not one per thread, since a first sync lands thousands and the
            // window needs telling once -- and none at all for a pass that
            // found nothing new, which with a one-minute interval is nearly
            // every pass.
            tell_changed(&svc, &statuses, account_id);
            // Whatever was noted after the last announcement during the pass
            // -- the replies settled once every mailbox is stored, most
            // often. Taken even when nothing was noted, so a pass that found
            // none does not leave an earlier pass's note behind. See
            // `arrivals`.
            announce_new_mail(&svc, &statuses, account_id);
            // New inbox mail is sorted now, not at the scheduler's next tick:
            // under most notification rules it is the sorting that decides
            // whether it is announced at all. Bodies are in by now, and the
            // model reads them.
            sort_arrivals(&svc, &statuses, account_id);

            // Between passes, with the bodies pass idle and the outbox
            // already drained above: see `packstore`'s own module docs for
            // why nowhere else is safe. Rate-limited internally; see
            // `maybe_compact`'s own docs.
            maybe_compact(
                &vault,
                &ctx.packs,
                account_id,
                &stop,
                &statuses,
                svc.instant(),
                &svc.state.backup,
            )
            .await;

            // Read as every pass ends rather than once when the task started,
            // so an interval changed in Settings applies from the very next
            // wait without restarting the task -- and `save_account` nudges
            // this task as it saves, ending whatever wait the old interval
            // had it in.
            next_pass_at = tokio::time::Instant::now() + poll_interval(&vault, account_id).await;
        }
        pass_due = true;

        // Undo-send and send-at are both a `Pending` op whose `not_before`
        // is the only thing standing between it and a drain; so is a
        // backed-off retry. Waiting out the sync interval (or `IDLE`, which
        // may not fire again for a while on a quiet mailbox) for one of
        // those would mean a five-second undo window taking up to a minute
        // -- or, on an account set to sync hourly, an hour -- to actually
        // send. `next_wake` is `None` whenever nothing is pending, in which
        // case its branch below never fires -- exactly the outcome racing it
        // against `stop`, a nudge and a notify already gives the other
        // branches.
        let mut next_wake = next_pending_wake(&vault, account_id).await;
        // Something "due now" straight after a drain that found nothing to
        // run is `next_pending_op_at` disagreeing with `due_ops` in the store
        // -- see `MailStore::next_pending_op_at` -- and waking at once for it
        // would be a loop of drains with nothing to do.
        if !passing && drained.attempted == 0 && next_wake == Some(Duration::ZERO) {
            next_wake = Some(DUE_BUT_NOT_DRAINED_RETRY);
        }
        // A send whose undo window runs out while this turn waits: its SMTP
        // connection is opened meanwhile, so it goes the moment it is due
        // rather than after a handshake of its own. See `Sender::warm`.
        let warm_sender = match next_wake {
            Some(wait) if wait <= HOLD_PASS_FOR => send_due_within(&vault, account_id, wait).await,
            _ => false,
        };
        // What is left of the sync interval since the last pass: a turn
        // that only drained the outbox does not start it again.
        let poll = next_pass_at.saturating_duration_since(tokio::time::Instant::now());

        // `IDLE` on the inbox -- All Mail, on Gmail, since that is where its
        // messages physically live -- re-issued (inside `ImapSession::idle`
        // itself) every twenty-five minutes; this task's own `poll` is
        // shorter unless the person chose otherwise, so the mailboxes `IDLE`
        // says nothing about still get their `changes_since` sweep on a
        // cadence, not only when the inbox happens to change.
        let can_idle = session.capabilities().idle && idle_mailbox(&mut mailboxes).is_some();
        if !can_idle {
            let wake = wait_for_wake(&mut stop, &mut nudged, &outbox_notify, next_wake, poll);
            match warming(wake, &sender, warm_sender).await {
                Wake::Stop => return Ok(Outcome::Done),
                Wake::OutboxNotify | Wake::Due => pass_due = false,
                Wake::Nudge | Wake::Poll => {}
            }
            continue;
        }
        let Some(target) = idle_mailbox(&mut mailboxes) else { continue };

        // `sync_once` above leaves the session `SELECT`ed on whichever
        // mailbox its own last pass looked at -- almost never the inbox,
        // since `discovery::discover` sorts it first and every mailbox
        // after it is visited later -- and a drain leaves it on Drafts or
        // Sent. `IDLE` reports activity only for the mailbox currently
        // selected, so without this, new inbox mail raises no `EXISTS` here
        // at all and this task would sit `IDLE` on some other mailbox until
        // the sync interval came back around.
        let remote_name = target.remote_name.clone();
        // At most twice: once more after a reconcile, whose `FETCH`es are
        // where the server tells of mail that came or went meanwhile -- an
        // `EXISTS` or `EXPUNGE` the fetch drops, and that `IDLE`, begun after
        // it, would never hear again.
        let mut reconciled = false;
        loop {
            let selected = match session.select(&remote_name).await {
                Ok(state) => state,
                Err(e) => {
                    return handle_session_error(&svc, &vault, &account, account_id, &statuses, e)
                        .await;
                }
            };
            // Mail that reached the inbox after the pass listed it, and before
            // this `SELECT`, is in the count this `SELECT` just took, and
            // `IDLE` only reports what changes after it starts: left alone, it
            // would wait for the sync interval. A `UIDNEXT` past what the pass
            // saw is that mail. A new `UIDVALIDITY` is a mailbox whose every
            // uid now means something else, which only the full pass knows how
            // to take back.
            if selected.uidvalidity != target.row.uidvalidity {
                continue 'turn;
            }
            if target.seen_uidnext != 0 && selected.uidnext > target.seen_uidnext {
                if let Err(e) =
                    arrived(&svc, &ctx, &mut session, target, &mut labels, &mut threads).await
                {
                    return handle_session_error(&svc, &vault, &account, account_id, &statuses, e)
                        .await;
                }
                continue 'turn;
            }
            // Anything else that changed in the inbox since the last pass --
            // read or deleted on a phone while this task was draining rather
            // than in `IDLE`, or moved out of it by that drain -- is a pass
            // owed now, not at the sync interval: a turn the outbox woke runs
            // none of its own, and `IDLE` reports only what changes after it
            // starts. Unless only flags or labels moved, which is what each of
            // the app's own actions leaves: those are reconciled here, on the
            // mailbox already selected, and the other mailboxes left to the
            // sync interval. Something that moved again while reconciling is
            // the full pass's, as any change was before reconciling existed.
            let changed = selected.highestmodseq.is_some_and(|m| m != target.row.highest_modseq)
                || selected.exists != target.seen_exists;
            if !changed {
                break;
            }
            if reconciled {
                continue 'turn;
            }
            match passes::reconcile_selected(&ctx, &mut session, target, &selected, &mut labels)
                .await
            {
                Ok(true) => {
                    tell_mailboxes_changed(&svc, &statuses, account_id);
                    tell_changed(&svc, &statuses, account_id);
                    reconciled = true;
                }
                Ok(false) => continue 'turn,
                Err(e) => {
                    return handle_session_error(&svc, &vault, &account, account_id, &statuses, e)
                        .await;
                }
            }
        }

        // `IDLE`, watching a wake channel this loop turn owns for exactly
        // as long as the call lasts. `session.idle` sends `DONE` and hands
        // the session back the moment `wake_rx` changes -- see
        // `MailSession::idle`'s own docs -- so every reason this task has
        // to stop waiting (the supervisor's `stop`, a nudge, an outbox
        // notification, a due op's deadline, or simply the sync interval
        // elapsing) ends the `IDLE` the same clean way, never by dropping
        // the call outright the way racing it in a bare `select!` used to.
        // Racing the call *itself* below is only ever won by `idle`
        // finishing on its own account (real activity, or its own internal
        // re-issue reporting an error) -- every other winner sends on
        // `wake_tx` and then awaits `idle_call` through to completion
        // rather than abandoning it.
        let (outcome, wake) = {
            let (wake_tx, wake_rx) = watch::channel(());
            let idle_call = session.idle(wake_rx);
            tokio::pin!(idle_call);
            let wake = wait_for_wake(&mut stop, &mut nudged, &outbox_notify, next_wake, poll);
            tokio::select! {
                outcome = &mut idle_call => (outcome, None),
                wake = warming(wake, &sender, warm_sender) => {
                    let _ = wake_tx.send(());
                    (idle_call.await, Some(wake))
                }
            }
        };
        match wake {
            Some(Wake::Stop) => return Ok(Outcome::Done),
            Some(Wake::OutboxNotify | Wake::Due) => pass_due = false,
            _ => {}
        }
        match outcome {
            // Something changed in the inbox. New mail is stored and handed on
            // first, here, before the outbox drain and the full pass at the
            // top of the loop -- which take seconds on a big account, and
            // longer behind a backlog -- and the full pass then sees to the
            // flags, the other mailboxes and whatever vanished.
            Ok(IdleEvent::Activity) => {
                pass_due = true;
                if let Err(e) =
                    arrived(&svc, &ctx, &mut session, target, &mut labels, &mut threads).await
                {
                    return handle_session_error(&svc, &vault, &account, account_id, &statuses, e)
                        .await;
                }
                continue;
            }
            Ok(IdleEvent::Stopped) => continue,
            Err(e) => {
                statuses.set_error(account_id, e.to_string());
                return Err(Box::new(e));
            }
        }
    }
}

/// Send whatever mail has come due, in the middle of a pass -- see
/// [`passes::sync_once_with`]. Only sends: see
/// [`crate::mail::outbox::drain_due_sends`].
pub(crate) struct SendDueMail<'a, T> {
    svc: &'a Arc<Service>,
    account_id: AccountId,
    sender: &'a T,
    /// A drain that failed, for the task to end its attempt over once the
    /// pass is done -- see where `run_attempt` reads it. Nothing more is sent
    /// during the pass after one.
    pub(crate) failed: Option<crate::error::CommandError>,
}

impl<'a, T> SendDueMail<'a, T> {
    pub(crate) fn new(svc: &'a Arc<Service>, account_id: AccountId, sender: &'a T) -> Self {
        Self { svc, account_id, sender, failed: None }
    }
}

impl<S: MailSession, T: jatayu_mail::outbox::Sender> passes::BetweenMailboxes<S>
    for SendDueMail<'_, T>
{
    async fn between(&mut self, session: &mut S) {
        if self.failed.is_some() {
            return;
        }
        let drained =
            crate::mail::outbox::drain_due_sends(self.svc, self.account_id, session, self.sender)
                .await;
        if let Err(e) = drained {
            self.failed = Some(e);
        }
    }
}

/// How near a pending op must be to due for the full pass about to start to
/// wait for it first: an undo window running out -- five seconds from the
/// compose window, ten from an accepted proposal. Past this, the pass starts
/// and a send that comes due during it goes between two of its mailboxes.
const HOLD_PASS_FOR: Duration = Duration::from_secs(10);

/// How long a turn that drained nothing waits before answering an op the
/// store says is due already -- see where it is used.
const DUE_BUT_NOT_DRAINED_RETRY: Duration = Duration::from_secs(1);

/// What [`hold_for_imminent_op`] did.
enum Hold {
    /// Nothing was about to come due.
    Nothing,
    /// Something was, and now is: drain before the pass.
    Waited,
    Stop,
}

/// Before a full pass, wait out an op due within [`HOLD_PASS_FOR`]. Nearly
/// always a send just pressed, still in its undo window: retries back off
/// thirty seconds and more, so one lands here only in its last few seconds,
/// and nothing else is queued for later. Without this, the pass a new message
/// or a nudge starts in those seconds held the send for as long as it took.
/// Nothing else is listened to meanwhile, and the drain after it takes
/// whatever came due.
async fn hold_for_imminent_op<T: jatayu_mail::outbox::Sender>(
    vault: &Arc<Vault>,
    account_id: AccountId,
    sender: &T,
    stop: &mut watch::Receiver<bool>,
) -> Hold {
    match next_pending_wake(vault, account_id).await {
        Some(wait) if wait <= HOLD_PASS_FOR => {
            let warm = send_due_within(vault, account_id, wait).await;
            let held = async {
                tokio::select! {
                    _ = stop.changed() => Hold::Stop,
                    () = tokio::time::sleep(wait) => Hold::Waited,
                }
            };
            warming(held, sender, warm).await
        }
        _ => Hold::Nothing,
    }
}

/// `wait`, with `sender`'s connection opened meanwhile when `warm` says a
/// send is about to need it. The wait alone decides when this returns: a
/// connection still opening when it ends is dropped, and the send opens its
/// own as it always did.
async fn warming<W, T: jatayu_mail::outbox::Sender>(
    wait: impl Future<Output = W>,
    sender: &T,
    warm: bool,
) -> W {
    tokio::pin!(wait);
    if !warm {
        return wait.await;
    }
    let opening = sender.warm();
    tokio::pin!(opening);
    let mut opened = false;
    loop {
        tokio::select! {
            woken = &mut wait => return woken,
            () = &mut opening, if !opened => opened = true,
        }
    }
}

/// Whether one of `account_id`'s sends comes due within `within` -- what makes
/// opening its SMTP connection ahead of time worth a handshake, where a flag
/// change or a retry coming due would not be.
async fn send_due_within(vault: &Arc<Vault>, account_id: AccountId, within: Duration) -> bool {
    crate::service::blocking({
        let vault = vault.clone();
        move || {
            let by = jiff::Timestamp::now()
                + jiff::SignedDuration::from_secs(within.as_secs().saturating_add(1) as i64);
            let due = vault.due_unthreaded_ops(account_id, by, 16)?;
            Ok(due.iter().any(|op| matches!(op.kind, jatayu_core::mail::OpKind::Send)))
        }
    })
    .await
    .unwrap_or(false)
}

/// Store what just arrived in the inbox -- see [`passes::quick_pass`] -- and
/// announce it and hand it to the model the moment it is stored, rather than
/// once the full pass after it is over. The session must have `target`
/// selected.
async fn arrived<S: MailSession>(
    svc: &Arc<Service>,
    ctx: &passes::SyncContext<'_>,
    session: &mut S,
    target: &mut SyncedMailbox,
    labels: &mut LabelMailboxes,
    threads: &mut ThreadIndex,
) -> jatayu_mail::session::Result<()> {
    let statuses = ctx.statuses;
    let account_id = ctx.account_id;
    // Announced the moment a batch of headers is stored, as the full pass
    // does, rather than once every body is in: behind a big attachment that
    // was seconds of a banner, and a list row, waiting on a download.
    let passed = {
        let news = statuses.news(account_id);
        let pass =
            passes::quick_pass(ctx, session, target, labels, threads, || svc.warm_decision_model());
        tokio::pin!(pass);
        loop {
            tokio::select! {
                passed = &mut pass => break passed,
                () = news.notified() => announce_new_mail(svc, statuses, account_id),
            }
        }
    };
    // Told even when the pass failed part way: what it stored is in the vault.
    tell_mailboxes_changed(svc, statuses, account_id);
    tell_changed(svc, statuses, account_id);
    passed?;
    announce_new_mail(svc, statuses, account_id);
    sort_arrivals(svc, statuses, account_id);
    Ok(())
}

/// One change for an open list, when anything a pass stored has not been told
/// to it yet -- see [`StatusRegistry::mark_changed`].
///
/// [`StatusRegistry::mark_changed`]: crate::mail::sync::status::StatusRegistry::mark_changed
fn tell_changed(
    svc: &Arc<Service>,
    statuses: &crate::mail::sync::status::StatusRegistry,
    account_id: AccountId,
) {
    if statuses.take_changed(account_id) {
        svc.events().changed(Change::new(Kind::Thread, Op::Updated));
    }
}

/// Tell an open window of a folder or label sync first met since the last
/// time this was asked -- see [`StatusRegistry::mark_mailboxes_changed`]. Apart
/// from [`tell_changed`] because a list reload does not ask for the mailboxes
/// again. Before the thread change, so a window that hears both reads the
/// mailboxes the threads are filed under.
fn tell_mailboxes_changed(svc: &Arc<Service>, statuses: &StatusRegistry, account_id: AccountId) {
    if statuses.take_mailboxes_changed(account_id) {
        svc.events().changed(Change::new(Kind::Mailbox, Op::Updated));
    }
}

/// Hand the threads new inbox mail arrived in to the model's sorting, ahead of
/// anything else it has to do -- see [`Service::sort_new_mail`].
fn sort_arrivals(
    svc: &Arc<Service>,
    statuses: &crate::mail::sync::status::StatusRegistry,
    account_id: AccountId,
) {
    let messages = statuses.take_arrived(account_id);
    if !messages.is_empty() {
        svc.sort_new_mail(account_id, messages);
    }
}

/// Tell somebody about the mail noted since the last time this was asked, one
/// notification for all of it, and tell an open window to draw it -- the
/// notification is no use if clicking it opens a list without the message.
fn announce_new_mail(
    svc: &Arc<Service>,
    statuses: &crate::mail::sync::status::StatusRegistry,
    account_id: AccountId,
) {
    let (new_mail, total) = statuses.take_new_mail(account_id);
    if let Some(notice) =
        crate::arrivals::new_mail_notice(&account_id.to_string(), &new_mail, total)
    {
        if statuses.take_changed(account_id) {
            svc.events().changed(Change::new(Kind::Thread, Op::Updated));
        }
        svc.events().notify(notice);
    }
}

/// The mailbox [`run_account_with`] should `IDLE` on: the inbox, or -- on
/// Gmail, where the inbox is a label rather than a place a message
/// physically lives, see `crate::mail::sync::discovery`'s own module docs --
/// All Mail. `None` when this account has neither (a server this crate
/// could not classify at all), in which case the caller falls back to
/// polling instead.
fn idle_mailbox(mailboxes: &mut [SyncedMailbox]) -> Option<&mut SyncedMailbox> {
    mailboxes.iter_mut().find(|m| {
        matches!(
            m.row.role,
            jatayu_core::mail::MailboxRole::Inbox | jatayu_core::mail::MailboxRole::All
        )
    })
}

/// What every fallible step of this task's live loop -- connecting, one
/// `sync_once`, selecting the inbox before `IDLE` -- already wants done with
/// a [`MailError`]: forget a now-stale cached token and ask the person to
/// sign in again on [`MailError::Auth`], record the server's own text and
/// keep the account's status in step on [`MailError::Server`], and fall
/// through to an ordinary retried [`Err`] for anything else (a network
/// blink, a protocol mismatch this crate's own bug). Written once here
/// rather than three times inline, since all three call sites want exactly
/// this and nothing else.
async fn handle_session_error(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    account: &Account,
    account_id: AccountId,
    statuses: &crate::mail::sync::status::StatusRegistry,
    e: MailError,
) -> TaskResult {
    match e {
        MailError::Auth(reason) => {
            svc.token_cache().forget(&account_id.to_string()).await;
            credential::mark_needs_sign_in(vault, account, &reason, svc.now());
            crate::trouble::sign_in_needed(svc, vault, account_id);
            statuses.set_idle(account_id);
            Ok(Outcome::Done)
        }
        MailError::Server(message) => {
            credential::mark_error(vault, account, &message, svc.now());
            Err(message.into())
        }
        e => {
            statuses.set_error(account_id, e.to_string());
            // Boxed whole, so `run_account_with` can tell a server it never
            // reached from one that refused.
            Err(Box::new(e))
        }
    }
}

/// Every reason this task's own `select!`s stop waiting, named so
/// [`wait_for_wake`]'s callers can tell them apart without repeating the
/// five-armed race themselves.
enum Wake {
    Stop,
    Nudge,
    OutboxNotify,
    Due,
    Poll,
}

/// Race the supervisor's stop signal, a `sync_account` nudge, an outbox
/// notification, a due-but-not-yet op's deadline, and `poll` -- this turn's
/// sync interval, see [`poll_interval`] -- and report whichever fires first.
/// The one place both of this task's `select!`s -- the no-`IDLE` poll sleep
/// and the `IDLE` call's own wake channel -- build their race from, so the
/// five arms are written once.
async fn wait_for_wake(
    stop: &mut watch::Receiver<bool>,
    nudged: &mut watch::Receiver<()>,
    outbox_notify: &tokio::sync::Notify,
    next_wake: Option<Duration>,
    poll: Duration,
) -> Wake {
    tokio::select! {
        _ = stop.changed() => Wake::Stop,
        _ = nudged.changed() => Wake::Nudge,
        () = outbox_notify.notified() => Wake::OutboxNotify,
        () = sleep_until_due(next_wake) => Wake::Due,
        () = tokio::time::sleep(poll) => Wake::Poll,
    }
}

/// How long after one full pass the next is due regardless of what else
/// wakes the task: `account_id`'s own [`Account::sync_interval`], read fresh
/// from the vault
/// -- see its call site in [`run_account_with`] for why fresh rather than
/// from the copy the task started with. Falls back to
/// [`DEFAULT_POLL_INTERVAL`] when the read fails (an account deleted out
/// from under the task, a vault mid-lock) rather than ending the task over
/// it: the wait is the one thing here a read error must not make shorter or
/// longer than an ordinary account's, and the next pass's own reads will
/// notice anything that actually matters.
async fn poll_interval(vault: &Arc<Vault>, account_id: AccountId) -> Duration {
    crate::service::blocking({
        let vault = vault.clone();
        move || Ok(vault.account(account_id)?.sync_interval())
    })
    .await
    .unwrap_or(DEFAULT_POLL_INTERVAL)
}

/// How long until `account_id`'s earliest still-[`OpState::Pending`] op is
/// due, or `None` when the outbox has nothing pending at all --
/// [`jatayu_core::Vault::next_pending_op_at`] read once per loop turn and
/// converted from a wall-clock instant to a duration the same way
/// `crate::token_cache::deadline_from` converts a token's expiry, and
/// clamped at zero for the same reason: a `not_before` that has already
/// passed (the drain just above did not reach it because `DRAIN_BATCH`
/// capped the page) must wake this `select!` at once, not underflow it.
async fn next_pending_wake(vault: &Arc<Vault>, account_id: AccountId) -> Option<Duration> {
    let at = crate::service::blocking({
        let vault = vault.clone();
        move || Ok(vault.next_pending_op_at(account_id)?)
    })
    .await
    .ok()
    .flatten()?;
    let remaining = jiff::Timestamp::now().duration_until(at);
    Some(if remaining.is_negative() { Duration::ZERO } else { remaining.unsigned_abs() })
}

/// The `select!` branch built from [`next_pending_wake`]'s answer: a real
/// sleep when there is a due time to wake for, or a future that never
/// completes when there is none, so omitting this branch's effect entirely
/// needs no `if` around the `select!` itself -- [`std::future::pending`] is
/// exactly as inert as leaving the arm out.
async fn sleep_until_due(remaining: Option<Duration>) {
    match remaining {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending().await,
    }
}

/// What [`drain_until_caught_up`] ran, over all its drains.
#[derive(Default)]
struct Drained {
    attempted: u32,
    relocated: u32,
}

/// Drain `account_id`'s outbox, and keep draining -- on
/// [`OUTBOX_RETRY_INTERVAL`], interruptibly -- for as long as
/// [`crate::mail::outbox::DrainReport::pending`] says there is more due work.
/// Returns once a pass comes back short, or the moment `stop` fires. See the
/// module docs' "where the outbox is drained" for the three moments this is
/// reached from.
///
/// Due sends go first ([`crate::mail::outbox::drain_due_sends`]), ahead of a bulk
/// action's backlog of moves: they wait on nothing those do.
async fn drain_until_caught_up<S: MailSession, T: jatayu_mail::outbox::Sender>(
    svc: &Arc<Service>,
    account_id: AccountId,
    session: &mut S,
    sender: &T,
    stop: &mut watch::Receiver<bool>,
) -> CommandResult<Drained> {
    let sends = crate::mail::outbox::drain_due_sends(svc, account_id, session, sender).await?;
    let mut drained = Drained { attempted: sends.attempted, relocated: 0 };
    loop {
        let report = crate::mail::outbox::drain_outbox(svc, account_id, session, sender).await?;
        drained.attempted += report.attempted;
        drained.relocated += report.relocated;
        if !report.pending || *stop.borrow() {
            return Ok(drained);
        }
        tokio::select! {
            _ = stop.changed() => return Ok(drained),
            () = tokio::time::sleep(OUTBOX_RETRY_INTERVAL) => {}
        }
    }
}

/// How often [`maybe_compact`] is willing to even attempt compaction for
/// one account -- "at most once an hour", per the plan. The last attempt is
/// `None` until the first of this unlock, and [`compaction_due`] treats
/// `None` as due immediately: what gives an account its first attempt, once
/// [`FIRST_COMPACTION_AFTER`] has passed.
const COMPACTION_MIN_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// How long after its task first starts, this unlock, an account first checks
/// whether its packs want compacting -- however often the task reconnects
/// meanwhile. The check walks every pack's frames, which on a vault with
/// gigabytes of mail is seconds of reads from a cold disk -- not something to
/// add to the minutes after an unlock, when every account's first pass, the
/// search index and the windows opening all want the same disk.
const FIRST_COMPACTION_AFTER: Duration = Duration::from_secs(10 * 60);

/// Is it time for [`maybe_compact`] to attempt compaction again, given the
/// last time it did? A free function, tested directly against synthetic
/// [`Instant`]s rather than through a real hour of wall-clock time.
pub(crate) fn compaction_due(last_attempt: Option<Instant>, now: Instant) -> bool {
    last_attempt.is_none_or(|t| now.saturating_duration_since(t) >= COMPACTION_MIN_INTERVAL)
}

/// A one-line, content-free summary of one [`compact_account`] call, for
/// [`maybe_compact`]'s own info-level log line -- bytes reclaimed and packs
/// rewritten, nothing about what was in them.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct CompactionSummary {
    pub(crate) bytes_reclaimed: u64,
    pub(crate) packs_rewritten: usize,
    pub(crate) packs_reclaimed: usize,
}

/// Compact `account_id`'s pack store when [`COMPACTION_MIN_INTERVAL`] has
/// passed since the last attempt and doing so is actually worthwhile --
/// see [`compact_account`] for the sequence this runs, and `packstore`'s
/// own module docs for why nowhere but here, between an account's sync
/// passes, is safe. The attempt is stamped in `statuses` -- see
/// [`StatusRegistry::compaction`], which outlives a reconnect -- every time
/// this runs whether or not it found anything to do, which is what makes the
/// rate limit "at most once an hour" rather than "at most once an hour *that
/// finds work*".
async fn maybe_compact(
    vault: &Arc<Vault>,
    packs: &Arc<dyn jatayu_core::packstore::PackStore>,
    account_id: AccountId,
    stop: &watch::Receiver<bool>,
    statuses: &StatusRegistry,
    now: Instant,
    backup: &Arc<crate::backup::BackupSlot>,
) {
    let clock = statuses.compaction(account_id, now, FIRST_COMPACTION_AFTER);
    if now < clock.not_before || !compaction_due(clock.last_attempt, now) {
        return;
    }
    statuses.note_compaction_attempt(account_id, now);

    match compact_account_while(vault, packs, account_id, stop, backup).await {
        Ok(Some(summary)) => {
            tracing::info!(
                account = %account_id,
                bytes_reclaimed = summary.bytes_reclaimed,
                packs_rewritten = summary.packs_rewritten,
                packs_reclaimed = summary.packs_reclaimed,
                "compacted the mail pack store"
            );
        }
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(account = %account_id, error = %e, "mail pack compaction failed");
        }
    }

    // Keys of expunged messages are kept for threading, but not for ever:
    // see `MailStore::prune_dead_message_keys`. On the same slow clock.
    let pruning = vault.clone();
    match crate::service::blocking(move || {
        Ok(pruning.prune_dead_mail_keys(account_id, DEAD_MESSAGE_KEYS_KEPT)?)
    })
    .await
    {
        Ok(0) => {}
        Ok(pruned) => tracing::info!(account = %account_id, pruned, "dropped dead message keys"),
        Err(e) => {
            tracing::debug!(account = %account_id, error = %e.message, "could not prune dead message keys")
        }
    }
}

/// How many keys of expunged messages an account keeps before
/// [`maybe_compact`] drops them all -- see
/// [`jatayu_core::store::mail::MailStore::prune_dead_message_keys`].
const DEAD_MESSAGE_KEYS_KEPT: u64 = 20_000;

/// The compaction sequence itself, off the account task's own thread:
/// snapshot, `compact`, `remap_packs`, `drop_packs`, in that order -- see
/// [`jatayu_core::packstore::PackStore::compact`]'s own two-step contract
/// for why the order matters and what a crash between any two of these
/// steps recovers into on the *next* call. Returns `Ok(None)` when
/// [`PackStore::compaction_worthwhile`] says there is nothing to do, which
/// is the ordinary case on most wakes -- `jatayu-store-sql`'s
/// `TablePacks` always says so, making this a cheap no-op on Postgres.
///
/// Runs entirely on the blocking pool ([`crate::service::blocking`]) so a
/// large rewrite never stalls this account's async task, and honours
/// `stop` between packs (never mid-rewrite of one) via `compact`'s own
/// `should_continue` callback -- a lock taken away mid-compaction still
/// leaves every message readable, just with fewer packs reclaimed than a
/// full run would have managed; the next attempt picks up the rest.
///
/// Exposed at `pub(crate)` rather than folded into [`maybe_compact`] so a
/// test can call it directly, bypassing the hourly rate limit that
/// function alone enforces.
#[cfg(test)]
pub(crate) async fn compact_account(
    vault: &Arc<Vault>,
    packs: &Arc<dyn jatayu_core::packstore::PackStore>,
    account_id: AccountId,
    stop: &watch::Receiver<bool>,
) -> CommandResult<Option<CompactionSummary>> {
    compact_account_while(
        vault,
        packs,
        account_id,
        stop,
        &Arc::new(crate::backup::BackupSlot::default()),
    )
    .await
}

/// [`compact_account`], asking `backup` -- this person's backup slot -- as
/// well as the staging folders whether a backup is running before it drops
/// anything.
pub(crate) async fn compact_account_while(
    vault: &Arc<Vault>,
    packs: &Arc<dyn jatayu_core::packstore::PackStore>,
    account_id: AccountId,
    stop: &watch::Receiver<bool>,
    backup: &Arc<crate::backup::BackupSlot>,
) -> CommandResult<Option<CompactionSummary>> {
    let backup = backup.clone();
    let vault = vault.clone();
    let packs = packs.clone();
    let stop = stop.clone();
    crate::service::blocking(move || {
        let account = account_id.to_string();
        let snapshot = vault.mail_referenced_snapshot(packs.as_ref(), account_id)?;
        if !packs.compaction_worthwhile(&account, &snapshot)? {
            return Ok(None);
        }
        let should_continue = || !*stop.borrow();
        let outcome = packs.compact(&account, &snapshot, &should_continue)?;
        if outcome.is_empty() {
            return Ok(Some(CompactionSummary::default()));
        }
        // The two-step contract's middle step: durably repoint everything
        // that named an old address before anything old is ever dropped.
        vault.remap_packs(account_id, &outcome.remap)?;
        // Not while a backup of this vault is running, here or in another
        // process (`jatayu backups run` while the app is open): it copied
        // the database before the remap, so the copy still names the old
        // packs, and it may not have read them yet. Left where they are,
        // they are the leftovers the next compaction's orphan sweep reclaims
        // (rule 4 of `jatayu_core::packstore`), so skipping costs disk
        // for an hour and nothing else.
        if backup.running_on(vault.path()) {
            return Ok(Some(CompactionSummary {
                bytes_reclaimed: 0,
                packs_rewritten: outcome.packs_rewritten,
                packs_reclaimed: 0,
            }));
        }
        packs.drop_packs(&account, &outcome.obsolete)?;
        Ok(Some(CompactionSummary {
            bytes_reclaimed: outcome.bytes_reclaimed,
            packs_rewritten: outcome.packs_rewritten,
            packs_reclaimed: outcome.obsolete.len(),
        }))
    })
    .await
}

fn unavailable(message: &str) -> TaskError {
    let error: TaskError = message.to_string().into();
    error
}
