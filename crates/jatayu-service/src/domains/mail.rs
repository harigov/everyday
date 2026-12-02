//! Mail: mailboxes, threads and the messages in them, and -- from phase 3 --
//! every write a person makes: the actions on a batch of threads, and the
//! whole life of a draft.
//!
//! `list_mailboxes`, `list_threads` and `get_thread` are phase 2's
//! read-only trio and are also the two calls phase 5's `list_threads` and
//! `read_thread` tools will end up wrapping, so their shape was worth
//! getting right before anything else here existed.
//!
//! Everything below them is phase 3, built on exactly two vault entry
//! points per `docs/plans/mail.md`'s "What an action does": one write that
//! changes a thread's local rows *and* enqueues the `Op` telling the account
//! task to make the server agree
//! ([`jatayu_core::Vault::apply_thread_ops`]), and the draft lifecycle's
//! own atomic pairs. Every write here is `Origin::Person` -- the only
//! origin a person's own click or keystroke can ever be -- which is also
//! why [`Service::check_mail_rate_limit`] is a visible no-op on every call
//! site below: `Origin::Person` is never rate limited (see
//! [`jatayu_core::mail::Origin::is_rate_limited`]), and the call is made
//! anyway so that this is the one enqueue path phase 5's `Assistant` and
//! `Mcp` origins step onto later, rather than a second path that has to
//! remember to add the check when they do.
//!
//! Every write that touches an account's outbox also wakes that account's
//! sync task with [`Service::notify_outbox`], so undo send's countdown and
//! an archive's confirmation do not wait for the next poll.

use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Change, Kind};
use crate::service::{Service, blocking};
use jatayu_core::Vault;
use jatayu_core::id::{AccountId, DraftId, MailMessageId, MailboxId, OpId, ThreadId};
use jatayu_core::mail::{
    AttendeeResponse, Body, Category, Draft, DraftAttachment, DraftCalendarPart, DraftServerCopy,
    DraftState, InviteMethod, Mailbox, MailboxRole, Message, Op, OpKind, OpState, OpTarget, Origin,
    Thread, UNDO_SEND_MAX_SECONDS, draft_of_copy, undo_send_delay,
};
use jatayu_core::store::mail::{
    CategoryCount, ThreadFilter, ThreadPage, UnreadBadge, UnreadTarget,
};
use jatayu_mail::{compose, invite, mime};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailboxesQuery {
    pub account: AccountId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListThreads {
    pub mailbox: MailboxId,
    #[serde(default)]
    pub filter: ThreadFilter,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default = "default_page_size")]
    pub limit: u32,
}

/// What a thread list asks for when a caller does not say -- large enough
/// that a virtual list's first paint has plenty to scroll, small enough that
/// decrypting one page is not itself the delay it exists to avoid.
fn default_page_size() -> u32 {
    50
}

/// `list_threads_across`'s arguments: [`ListThreads`] with a list of
/// mailboxes where that has one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListThreadsAcross {
    pub mailboxes: Vec<MailboxId>,
    #[serde(default)]
    pub filter: ThreadFilter,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default = "default_page_size")]
    pub limit: u32,
}

/// `threads_listed`'s arguments -- see [`Vault::threads_listed`](jatayu_core::Vault::threads_listed).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadsListed {
    pub mailboxes: Vec<MailboxId>,
    #[serde(default)]
    pub filter: ThreadFilter,
    pub threads: Vec<ThreadId>,
}

/// The most mailboxes one `list_threads_across` call may name. The unified
/// Inbox asks for one per account, so this is far past anything the
/// interface sends; it is here so that a caller cannot hand the store an
/// `IN (...)` list of thousands, which costs a placeholder each.
const MAX_MAILBOXES_ACROSS: usize = 64;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRef {
    pub id: ThreadId,
}

/// One part of a message, named the way `mail::view::part` addresses it --
/// see [`attachments_for`] for how `index`/`content_id` line up with what
/// `partUrl(messageId, identifier)` on the interface side actually fetches.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailAttachment {
    /// This part's position in [`jatayu_core::mail::Body::parts`] -- the
    /// identifier `mail::view::part`'s `find_part` falls back to when a part
    /// carries no `Content-ID`, and so what a plain attachment's chip links
    /// to via `partUrl`.
    pub index: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    pub mime_type: String,
    pub size: u64,
    /// This part's `Content-ID`, when it has one -- the identifier
    /// `mail::view::part`'s `find_part` prefers, and what an inline `cid:`
    /// image's `<img src>` addresses by instead of its index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_id: Option<String>,
    /// Whether this part has a `Content-ID`, which is what a part meant for
    /// the body carries. Not a reason to leave it off the list: a part the
    /// body really does draw is not listed at all -- see
    /// [`crate::mail::view::is_attachment`].
    pub inline: bool,
    /// `false` when this part is over the account's attachment cap and has
    /// not been fetched yet -- what `fetch_attachment` exists to turn `true`.
    pub available: bool,
    /// How the part can be looked at without saving it, when it can -- see
    /// [`crate::mail::preview::kind_of`]. Absent for one that can only be saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview: Option<crate::mail::preview::PreviewKind>,
    /// For a film or a recording, the type its bytes are played as -- see
    /// [`crate::mail::preview::media_type`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_type: Option<String>,
}

impl MailAttachment {
    fn of(index: usize, part: &jatayu_core::mail::PartRef) -> Self {
        MailAttachment {
            index,
            filename: part.filename.clone(),
            mime_type: part.mime_type.clone(),
            size: part.size,
            inline: part.cid.is_some(),
            content_id: part.cid.clone(),
            available: part.blob.is_some(),
            preview: crate::mail::preview::kind_of(part),
            preview_type: crate::mail::preview::media_type(part),
        }
    }
}

/// One message, plus the attachments its stored [`Body`] names -- parts
/// metadata only, never bytes, so a thread stays cheap to open even when its
/// messages carry large files. See [`attachments_for`].
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    #[serde(flatten)]
    pub message: Message,
    pub attachments: Vec<MailAttachment>,
}

/// One of a thread's own recent ops, for the "recent actions" line under the
/// subject -- "archived by the assistant", "moved by an MCP client",
/// "Couldn't archive: {error}". A plain projection of [`Op`]'s own fields
/// (see [`jatayu_core::mail::outbox`] for the state machine `state` walks),
/// not a narrower type: the interface already knows how to read an `OpKind`,
/// an `Origin` and an `OpState`, so this only adds the one part it does not
/// otherwise get for free -- which of a thread's own ops these are, oldest
/// door first.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentAction {
    pub kind: jatayu_core::mail::OpKind,
    pub origin: Origin,
    /// When this op last changed state -- a failure's own moment, for one
    /// still `Failed`, or when it was enqueued, for one still `Pending`.
    pub at: Timestamp,
    pub state: jatayu_core::mail::OpState,
}

impl From<&Op> for RecentAction {
    fn from(op: &Op) -> Self {
        RecentAction {
            kind: op.kind.clone(),
            origin: op.origin.clone(),
            at: op.updated_at,
            state: op.state.clone(),
        }
    }
}

/// How many of a thread's most recent ops [`get_thread`] hands back -- enough
/// for "archived by the assistant, five minutes after a person starred it"
/// to read as a short history, not so many that a thread with a long outbox
/// past pays for decrypting it all on every open.
const RECENT_ACTIONS_LIMIT: u32 = 5;

/// A thread and every message in it -- what opening one reads. Bodies'
/// *text* is not included; the interface asks for each with `get_body` as it
/// draws them. Each message's `attachments` and the thread's own
/// `recent_actions` *are* included, since both are metadata a thread view
/// wants the instant it opens, not on a second round trip per message.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDetail {
    pub thread: Thread,
    /// Every message but drafts, which are in `drafts`.
    pub messages: Vec<MessageDetail>,
    pub recent_actions: Vec<RecentAction>,
    #[serde(default)]
    pub drafts: Vec<ThreadDraft>,
    /// Replies to this thread sent from here, or on their way, whose sent
    /// copy has not been stored yet: what the thread shows in the meantime,
    /// so a reply appears the moment Send is pressed rather than when the
    /// server's copy next syncs. See [`sending_replies`].
    #[serde(default)]
    pub sending: Vec<Draft>,
}

/// A draft in a thread, drawn as one card rather than as mail: the draft this
/// app keeps, its copies on the server, or both. Each autosave uploads a
/// fresh copy, and another device or mail program saves its own, so a thread
/// can hold several copies of what is one draft to the person writing it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDraft {
    /// What Edit opens, when this app has the draft: one being written here,
    /// whether or not it has reached the server yet. `None` for a draft
    /// another device saved, or old copies nothing here claims.
    pub draft: Option<Draft>,
    /// Its copies on the server, oldest first. With no `draft`, the newest
    /// not flagged `\Deleted` is what the card shows. Deleting the draft
    /// takes all of them off the server.
    pub copies: Vec<MessageDetail>,
    /// Which of `copies` is `draft`'s own last upload. The rest, with a
    /// `draft`, are older copies autosave left behind.
    pub own_copy: Option<MailMessageId>,
}

/// The parts of `body` a person would call attachments
/// ([`crate::mail::view::is_attachment`]), for the chips under a message --
/// `mail::view::part`'s own addressing rules, named rather than
/// re-derived: a part with a `Content-ID` is fetched by it, everything else by
/// its position in [`Body::parts`], which is why `index` is that position and
/// not a count of what is listed here.
///
/// A message whose body has not synced yet (`vault.body` finds no row --
/// still mid first-sync, or a fetch that failed) answers with no attachments
/// rather than an error: [`Message::has_attachments`] may already say `true`
/// from the header pass, and a thread view should still open, just without
/// chips to show yet.
///
/// A message whose [`Message::has_attachments`] says no, and whose body was
/// read under today's rule, has none, so its body is not opened to find that
/// out: the bodies pass sets that flag from these same chips (see
/// [`ATTACHMENT_RULE_SINCE`]). Older mail still opens its body.
fn attachments_for(vault: &jatayu_core::Vault, message: &Message) -> Vec<MailAttachment> {
    if !message.has_attachments && stored_since_rule(message) {
        return Vec::new();
    }
    let Ok(body) = vault.body(message.id) else { return Vec::new() };
    attachments_of(&body)
}

/// Mail stored from here on had its [`Message::has_attachments`] set by the
/// bodies pass as "a part [`crate::mail::view::is_attachment`] lists", which is
/// what the chips are. Before a05728ea (2026-11-03) it meant only a part
/// marked `Content-Disposition: attachment`, and nothing went back over what
/// was stored then, so an older message with a named inline part -- Apple
/// Mail's attachments -- says no and still has a chip. A week after the
/// change rather than the day of it, so that no build still running the old
/// rule could have read a message dated past it.
const ATTACHMENT_RULE_SINCE: jiff::Timestamp = jiff::Timestamp::constant(1_794_268_800, 0);

/// Whether `message` was stored on or after [`ATTACHMENT_RULE_SINCE`], and so
/// had its body read under today's rule. Read from its id, a UUIDv7 minted
/// when sync stored it -- not from its `Date`, which the sender writes and can
/// put anywhere. An id that carries no time (none minted here do) counts as
/// older, so its body is opened as before.
fn stored_since_rule(message: &Message) -> bool {
    message.id.as_uuid().get_timestamp().is_some_and(|stamp| {
        let (seconds, _) = stamp.to_unix();
        i64::try_from(seconds).is_ok_and(|s| s >= ATTACHMENT_RULE_SINCE.as_second())
    })
}

fn attachments_of(body: &Body) -> Vec<MailAttachment> {
    body.parts
        .iter()
        .enumerate()
        .filter(|(_, part)| {
            crate::mail::view::is_attachment(part, &body.html_sanitised, body.message_id)
        })
        .map(|(index, part)| MailAttachment::of(index, part))
        .collect()
}

// ---- batch thread actions ------------------------------------------------

/// What every plain "do this to a batch of threads" command takes --
/// `mark_read`, `mark_unread`, `star`, `unstar`, `archive`, `trash` and
/// `unsnooze`. `move_to_mailbox`, `label`, `unlabel` and `snooze` reuse the
/// same `threads` field inside their own, slightly larger argument structs
/// below.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadIds {
    pub threads: Vec<ThreadId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveThreads {
    pub threads: Vec<ThreadId>,
    pub to: MailboxId,
}

/// `delete_forever`'s arguments: the threads, and the Trash or Spam
/// mailboxes to delete them from -- whichever the list on screen gathers.
/// See [`Vault::delete_forever`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteForever {
    pub threads: Vec<ThreadId>,
    pub from: Vec<MailboxId>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmptyMailbox {
    pub mailbox: MailboxId,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelThreads {
    pub threads: Vec<ThreadId>,
    pub label: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozeThreads {
    pub threads: Vec<ThreadId>,
    pub until: Timestamp,
}

/// Apply `kind`'s local effect to `threads` and enqueue one [`OpKind`] op
/// per thread, all as [`Origin::Person`] -- the one shared body every batch
/// action command below wraps. See the module docs for why
/// [`Service::check_mail_rate_limit`] is called here even though a person's
/// own action never trips it.
async fn batch_op(
    svc: Arc<Service>,
    threads: Vec<ThreadId>,
    kind: OpKind,
) -> CommandResult<Vec<Op>> {
    let origin = Origin::Person;
    svc.check_mail_rate_limit(&origin, "person")?;
    let vault = svc.require()?;
    let ops = blocking(move || Ok(vault.apply_thread_ops(&threads, kind, origin)?)).await?;
    // `Service::notify_mail_write` per account, not a bare `notify_outbox`:
    // see its own doc for why every mutating mail write, this one and the
    // assistant's and MCP's alike, goes through the one place that also
    // invalidates the unread cache, so the two paths cannot drift.
    for account in ops.iter().map(|op| op.account_id).collect::<BTreeSet<_>>() {
        svc.notify_mail_write(account);
    }
    Ok(ops)
}

async fn mark_read(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::MarkRead).await
}

async fn mark_unread(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::MarkUnread).await
}

async fn star(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Star).await
}

async fn unstar(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Unstar).await
}

async fn archive(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Archive).await
}

async fn trash(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Trash).await
}

async fn move_to_mailbox(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MoveThreads,
) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Move { to: args.to }).await
}

/// Delete for good what `threads` have in the mailboxes `from` names -- the
/// list's "Delete forever", and the Delete key inside Trash. Answers the ops
/// queued, which leave out any thread with nothing there.
async fn delete_forever(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: DeleteForever,
) -> CommandResult<Vec<Op>> {
    let origin = Origin::Person;
    svc.check_mail_rate_limit(&origin, "person")?;
    let vault = svc.require()?;
    let ops =
        blocking(move || Ok(vault.delete_forever(&args.threads, &args.from, origin)?)).await?;
    for account in ops.iter().map(|op| op.account_id).collect::<BTreeSet<_>>() {
        svc.notify_mail_write(account);
    }
    Ok(ops)
}

/// Delete for good everything in one Trash or Spam -- "Empty Trash". Answers
/// how many conversations went, rather than an op for each: a Trash can hold
/// thousands, and nothing on the other side reads them.
async fn empty_mailbox(svc: Arc<Service>, _ctx: Ctx, args: EmptyMailbox) -> CommandResult<u32> {
    let origin = Origin::Person;
    svc.check_mail_rate_limit(&origin, "person")?;
    let vault = svc.require()?;
    let ops = blocking(move || Ok(vault.empty_mailbox(args.mailbox, origin)?)).await?;
    if let Some(op) = ops.first() {
        svc.notify_mail_write(op.account_id);
    }
    Ok(u32::try_from(ops.len()).unwrap_or(u32::MAX))
}

/// Refuse a label that is empty or carries a control character, before
/// any thread is changed or any op queued -- see
/// [`jatayu_core::mail::label_problem`].
fn check_label(label: &str) -> CommandResult<()> {
    match jatayu_core::mail::label_problem(label) {
        Some(problem) => Err(CommandError::new(codes::INVALID, problem)),
        None => Ok(()),
    }
}

async fn label(svc: Arc<Service>, _ctx: Ctx, args: LabelThreads) -> CommandResult<Vec<Op>> {
    check_label(&args.label)?;
    batch_op(svc, args.threads, OpKind::Label { label: args.label }).await
}

async fn unlabel(svc: Arc<Service>, _ctx: Ctx, args: LabelThreads) -> CommandResult<Vec<Op>> {
    check_label(&args.label)?;
    batch_op(svc, args.threads, OpKind::Unlabel { label: args.label }).await
}

async fn snooze(svc: Arc<Service>, _ctx: Ctx, args: SnoozeThreads) -> CommandResult<Vec<Op>> {
    batch_op(svc, args.threads, OpKind::Snooze { until: args.until }).await
}

/// Bring a thread back from snooze early. No outbox op -- see
/// [`jatayu_core::Vault::release_snooze`]'s own docs for why: snooze never
/// told the server anything, so there is nothing to tell it is over either.
async fn unsnooze(svc: Arc<Service>, _ctx: Ctx, args: ThreadIds) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        for thread in &args.threads {
            vault.release_snooze(*thread)?;
        }
        Ok(())
    })
    .await
}

// ---- drafts --------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDraft {
    pub account: AccountId,
    #[serde(default)]
    pub in_reply_to: Option<MailMessageId>,
    #[serde(default)]
    pub forward_of: Option<MailMessageId>,
    #[serde(default)]
    pub reply_all: bool,
}

/// A [`ParsedMessage`](mime::ParsedMessage) carrying only what
/// [`compose::quote_html`] actually reads (`from` and
/// `date`), built from the already-decrypted [`Message`] row rather than a
/// second parse of the raw bytes -- the local record already has both
/// fields, in the clear the moment the vault has decrypted it, and asking
/// for the parent's raw bytes here would mean touching the pack store for
/// something `quote_html` was never going to look at.
fn quote_source(parent: &Message) -> mime::ParsedMessage {
    mime::ParsedMessage {
        from: vec![mime::Address {
            name: if parent.from.name.is_empty() { None } else { Some(parent.from.name.clone()) },
            email: Some(parent.from.email.clone()),
        }],
        date: Some(parent.date),
        ..mime::ParsedMessage::default()
    }
}

async fn new_draft(svc: Arc<Service>, _ctx: Ctx, args: NewDraft) -> CommandResult<Draft> {
    let vault = svc.require()?;
    blocking(move || {
        let account = vault.account(args.account)?;
        let mut draft = Draft::new(args.account, account.address.clone(), Origin::Person);
        // Above any quote, and an ordinary part of what is written: the person
        // can change it or delete it there, for this message alone.
        draft.body_html = jatayu_core::mail::compose::blank_with_signature(
            account.signature_for(&account.address),
        );

        let own: std::collections::HashSet<String> = std::iter::once(&account.address)
            .chain(account.identities.iter().map(|i| &i.address))
            .map(|a| a.to_lowercase())
            .collect();

        let parent_id = args.in_reply_to.or(args.forward_of);
        if let Some(parent_id) = parent_id {
            let parent = vault.mail_message(parent_id)?;
            let body = vault.body(parent_id)?;
            let quoted = compose::quote_html(&quote_source(&parent), &body.html_sanitised);

            if args.in_reply_to.is_some() {
                draft.in_reply_to = Some(parent_id);
                draft.subject = compose::reply_subject(&parent.subject);
                let (to, cc) =
                    jatayu_core::mail::compose::reply_recipients(&parent, &own, args.reply_all);
                draft.to = to;
                draft.cc = cc;
            } else {
                draft.subject = compose::forward_subject(&parent.subject);
            }
            draft.body_html.push_str(&quoted);
        }

        Ok(draft)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveDraft {
    pub draft: Draft,
}

/// Save `draft` locally, and enqueue an `AppendDraft` op when this draft has
/// not appended to the server in the last thirty seconds -- the coalescing
/// [`Service::draft_append_due`] decides, since that timer is session
/// state, not a fact the vault write itself can answer.
///
/// Only the fields a person can actually edit in the composer come from
/// `draft` as the client sent it; everything else -- [`Draft::server_copy`],
/// [`Draft::message_id`], [`Draft::state`] and [`Draft::origin`] -- is this
/// crate's own bookkeeping, merged in from whatever the vault's own row
/// already says. The client never learns a fresh `AppendDraft`'s uid (there
/// is no round trip for it today), so its own copy of `server_copy` is
/// almost always stale by the time an autosave fires; trusting it wholesale
/// is what let one autosave silently erase the very uid the last
/// `AppendDraft` just recorded, orphaning that copy on the server for good
/// -- see `jatayu_mail::outbox`'s "draft server copies leak" docs. A
/// draft with no existing row yet (its very first save) has nothing to
/// preserve, so `draft` is used as given.
///
/// Clears [`Draft::recipients_changed_by`] only when *this* save actually
/// changes `to`, `cc` or `bcc` from what the row already held -- not on
/// every save from compose, which is what this used to do (see that
/// field's own doc, now stale on this point). The compose sheet autosaves
/// on every keystroke and flushes once more right before a send, so
/// "always clear it" meant the marker a person was supposed to be warned
/// by was gone by the time they ever saw a confirmation card: typing one
/// more line of the body, with the recipients an assistant or MCP call
/// widened still sitting there untouched, silently cleared the very
/// warning that widening was supposed to raise. Comparing `to`/`cc`/`bcc`
/// against the row this call is about to overwrite is what tells "the
/// person looked at these recipients and kept typing" apart from "the
/// person looked at these recipients and changed them" -- only the second
/// is the person actually having seen and dealt with whatever an agent
/// changed.
async fn save_draft(svc: Arc<Service>, _ctx: Ctx, args: SaveDraft) -> CommandResult<()> {
    let incoming = args.draft;
    let now = svc.now();
    // Asked only once a copy would be uploaded: asking takes this draft's
    // turn for the next thirty seconds.
    let svc_for_append = svc.clone();
    let append_due = move |id| svc_for_append.draft_append_due(id, now);
    let vault = svc.require()?;
    let draft_id = incoming.id;
    // `incoming` is cloned once, rather than moved into the merge closure
    // below, so it is still ours to fall back on if that closure never
    // runs at all -- see the `NotFound` arm.
    let merge_from = incoming.clone();
    let op = blocking(move || {
        // `Vault::with_draft` reads, mutates and writes this row under one
        // `Vault::write` guard -- not `vault.draft(id)` followed by a
        // separate `save_draft_and_append` -- because those two used to be
        // two different moments the outbox's own account task could land
        // between. This command reads what a compose window had open,
        // possibly seconds ago; if the outbox minted this draft's
        // `message_id` (or moved its `state`, or updated `server_copy`) in
        // that gap, this call used to overwrite the whole row with its own
        // stale copy of those fields, silently reverting a mint a retry
        // would then have to redo -- skipping the "already delivered"
        // check that id exists to make and sending the message twice. The
        // closure below mutates the *current*, just-locked row in place,
        // leaving every field it does not name -- `server_copy`,
        // `message_id`, `state`, `origin` -- exactly as the outbox last
        // left it.
        let existing = vault.with_draft(draft_id, move |existing| {
            // Compared before any of the three fields below are
            // overwritten -- see this function's own doc for why "this
            // save touched the recipients" is the question, not "this is
            // a save at all".
            let person_changed_recipients = existing.to != merge_from.to
                || existing.cc != merge_from.cc
                || existing.bcc != merge_from.bcc;
            existing.identity = merge_from.identity;
            existing.in_reply_to = merge_from.in_reply_to;
            existing.to = merge_from.to;
            existing.cc = merge_from.cc;
            existing.bcc = merge_from.bcc;
            existing.subject = merge_from.subject;
            existing.body_html = merge_from.body_html;
            existing.attachments = merge_from.attachments;
            existing.calendar_part = merge_from.calendar_part;
            if person_changed_recipients {
                existing.recipients_changed_by = None;
            }
            existing.updated_at = now;
            true
        });
        let draft = match existing {
            Ok(draft) => draft,
            // A draft with no row yet (its very first save) has nothing a
            // concurrent outbox write could be racing -- the outbox only
            // ever touches a draft it already knows about -- so there is
            // no atomicity to preserve here, and `save_draft_and_append`
            // below both creates the row and enqueues its first
            // `AppendDraft` in the one write it already makes.
            Err(jatayu_core::error::Error::NotFound { .. }) => {
                let mut fresh = incoming;
                fresh.recipients_changed_by = None;
                fresh.updated_at = now;
                let append = append_due(fresh.id);
                return Ok(vault.save_draft_and_append(&fresh, append, Origin::Person)?);
            }
            Err(e) => return Err(e.into()),
        };
        // The merge above already wrote the draft itself; enqueuing
        // `AppendDraft` is a second, independent write (a new row in the
        // outbox's own table) that cannot clobber anything on the draft
        // record, so doing it as a separate step after the guard above has
        // released reopens no race the guard was protecting against.
        //
        // Not for a draft sent or thrown away: an upload after the send would
        // sit in Drafts for good. See `jatayu_mail::outbox`'s
        // `append_draft`, which skips one already waiting.
        let open = matches!(draft.state, DraftState::Editing | DraftState::Queued { .. });
        if !open || !append_due(draft.id) {
            return Ok(None);
        }
        let op = Op::new(
            draft.account_id,
            OpKind::AppendDraft,
            OpTarget::Draft(draft.id),
            Origin::Person,
        );
        vault.enqueue_op(&op)?;
        Ok(Some(op))
    })
    .await?;
    if let Some(op) = op {
        svc.notify_mail_write(op.account_id);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftRef {
    pub id: DraftId,
}

/// Bring back a draft just discarded -- see
/// [`jatayu_core::Vault::restore_draft`]. One thrown away before its first
/// save has no row to bring back, and the save that follows this makes one.
async fn restore_draft(svc: Arc<Service>, _ctx: Ctx, args: DraftRef) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || match vault.restore_draft(args.id) {
        Ok(_) => Ok(()),
        Err(e) if no_such_draft(&e) => Ok(()),
        Err(e) => Err(e.into()),
    })
    .await
}

/// Is this the draft itself missing, as one nobody has saved yet is? Not any
/// record missing: a queued draft's op having gone is damage, not a draft with
/// nothing to do, and answering success for it would leave the draft queued.
fn no_such_draft(error: &jatayu_core::error::Error) -> bool {
    matches!(error, jatayu_core::error::Error::NotFound { kind, .. }
        if *kind == jatayu_core::record::RecordKind::Draft.not_found_noun())
}

/// Discard a draft, and wake the account task when doing so left an
/// [`jatayu_core::mail::OpKind::DiscardDraft`] op to drain -- see
/// [`jatayu_core::Vault::discard_draft`]'s own docs for when that is.
///
/// A draft nobody has typed in has no row: [`new_draft`] only hands one to
/// the composer, and [`save_draft`] is what first stores it. There is nothing
/// to discard then, which is what was asked for, not a failure -- it used to
/// answer "Draft <id> not found" for every empty draft thrown away.
async fn discard_draft(svc: Arc<Service>, _ctx: Ctx, args: DraftRef) -> CommandResult<()> {
    let vault = svc.require()?;
    let op = blocking(move || match vault.discard_draft(args.id) {
        Ok((_, op)) => Ok(op),
        Err(e) if no_such_draft(&e) => Ok(None),
        Err(e) => Err(e.into()),
    })
    .await?;
    if let Some(op) = op {
        svc.notify_outbox(op.account_id);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDraftCopies {
    /// A [`ThreadDraft`]'s copies, as `get_thread` listed them.
    pub copies: Vec<MailMessageId>,
}

/// Open a draft another device saved to carry on writing it: the newest copy
/// not flagged `\Deleted` becomes a draft of this app's, which its next
/// autosave replaces on the server. The card's other copies go too, but only
/// those flagged `\Deleted` already -- old autosaves on their way out. A copy
/// nobody flagged is somebody's draft, and is never deleted for this.
///
/// Everything the next autosave uploads in place of the copy has to be here
/// first, or the copy that had it is replaced by one without it:
///
/// - the words, from the HTML, or from the plain text of a draft that has no
///   HTML (never the snippet, which is the first lines only);
/// - its attachments, and the pictures pasted into it, which become
///   attachments, from what sync already stored;
/// - remote pictures, pointed back at where they came from, since the
///   addresses sync gave them name the copy about to be deleted.
///
/// So a copy whose body, or any of whose parts, has not synced yet is
/// refused, to be tried again in a moment.
async fn edit_thread_draft(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ThreadDraftCopies,
) -> CommandResult<Draft> {
    let vault = svc.require()?;
    let now = svc.now();
    let (draft, ops) = blocking(move || {
        let mut copies = args
            .copies
            .iter()
            .map(|&id| vault.mail_message(id))
            .collect::<jatayu_core::Result<Vec<_>>>()?;
        copies.sort_by_key(|m| m.date);
        let Some(pos) = copies.iter().rposition(|m| !m.flags.deleted) else {
            return Err(CommandError::new(codes::NOT_FOUND, "that draft has been deleted"));
        };
        let newest = copies.remove(pos);
        let account = vault.account(newest.account_id)?;
        let mailboxes = vault.mailboxes(account.id)?;
        let server_copy = filed_in(&vault, &mailboxes, newest.id)?
            .into_iter()
            .find(|(m, _)| m.role == MailboxRole::Drafts)
            .map(|(m, uid)| DraftServerCopy {
                mailbox: m.remote_name.clone(),
                uid,
                message_id: Some(newest.message_id_header.clone()),
            });

        let still_syncing = || {
            CommandError::new(codes::CONFLICT, "this draft is still syncing: try again in a moment")
        };
        if crate::mail::sync::ingest::is_pending(&newest.pack) {
            return Err(still_syncing());
        }
        let body = vault.body(newest.id).map_err(|_| still_syncing())?;
        let mut attachments = Vec::new();
        let mut pasted_pictures = Vec::new();
        for (index, part) in body.parts.iter().enumerate() {
            let attached =
                crate::mail::view::is_attachment(part, &body.html_sanitised, body.message_id);
            let pasted = part.cid.is_some() && part.mime_type.starts_with("image/");
            if !attached && !pasted {
                continue;
            }
            let Some(blob) = part.blob else { return Err(still_syncing()) };
            let filename = part.filename.clone().unwrap_or_else(|| format!("attachment-{index}"));
            if let (true, Some(cid)) = (pasted, part.cid.as_deref()) {
                pasted_pictures.push(compose::PastedPicture {
                    content_id: cid,
                    blob: blob.to_string(),
                    mime_type: &part.mime_type,
                    filename: part.filename.as_deref().unwrap_or("picture"),
                });
            }
            attachments.push(DraftAttachment { blob, filename, mime_type: part.mime_type.clone() });
        }
        let html = if body.html_sanitised.trim().is_empty() {
            jatayu_core::mail::voice::text_to_html(&body.text)
        } else {
            // A picture pasted into the words stays in them, as the editor's
            // own -- see `compose::adopt_pictures`. Written elsewhere, it is
            // made the editor's lines once, here, so that the editor never
            // has to guess whose HTML it was given -- see `compose::editor_lines`.
            compose::editor_lines(&compose::adopt_pictures(
                &body.html_sanitised,
                &body.message_id.to_string(),
                &pasted_pictures,
            ))
        };
        // A pasted picture this could not put back goes (it is attached now);
        // a remote one points where it came from again.
        let html = compose::externalize_local_refs(&html, |message, token| {
            let message: MailMessageId = message.parse().ok()?;
            let body = vault.body(message).ok()?;
            body.remote_images.into_iter().find(|r| r.token == token).map(|r| r.original_url)
        });

        let mine = std::iter::once(&account.address)
            .chain(account.identities.iter().map(|i| &i.address))
            .any(|a| a.eq_ignore_ascii_case(&newest.from.email));
        let identity = if mine { newest.from.email.clone() } else { account.address.clone() };
        let mut draft = Draft::new(account.id, identity, Origin::Person);
        // Answers the newest message before it: the message's own
        // `In-Reply-To` is not kept, and a draft is written to the last word.
        let (_, messages) = vault.thread(newest.thread_id)?;
        draft.in_reply_to = messages
            .iter()
            .filter(|m| !m.flags.draft && m.date <= newest.date && !args.copies.contains(&m.id))
            .max_by_key(|m| m.date)
            .map(|m| m.id);
        draft.to = newest.to.clone();
        draft.cc = newest.cc.clone();
        draft.bcc = newest.bcc.clone();
        draft.subject = newest.subject.clone();
        draft.body_html = html;
        draft.attachments = attachments;
        draft.server_copy = server_copy;
        draft.created_at = newest.date;
        draft.updated_at = now;
        vault.save_draft(&draft)?;
        let older: Vec<MailMessageId> =
            copies.iter().filter(|m| m.flags.deleted).map(|m| m.id).collect();
        let ops = vault.delete_draft_copies(&older, Origin::Person)?;
        Ok((draft, ops))
    })
    .await?;
    for op in &ops {
        svc.notify_outbox(op.account_id);
    }
    Ok(draft)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteThreadDraft {
    /// The draft this app keeps, when the card has one.
    #[serde(default)]
    pub draft: Option<DraftId>,
    /// Every copy the card listed, older autosaves included.
    pub copies: Vec<MailMessageId>,
}

/// Delete a draft from its thread: the draft this app keeps, as Discard does
/// in the composer, and every copy of it on the server -- see
/// [`jatayu_core::Vault::delete_draft_copies`]. Only `copies` without a
/// `draft` takes old copies away and leaves the draft being written.
async fn delete_thread_draft(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: DeleteThreadDraft,
) -> CommandResult<()> {
    let vault = svc.require()?;
    let ops = blocking(move || {
        let mut ops = Vec::new();
        let mut copies = args.copies;
        if let Some(id) = args.draft {
            match vault.discard_draft(id) {
                Ok((draft, op)) => {
                    ops.extend(op);
                    // Its own last upload is the discard's to delete.
                    if let Some(own) = draft.server_copy {
                        let mailboxes = vault.mailboxes(draft.account_id)?;
                        copies.retain(|&c| {
                            let Ok(message) = vault.mail_message(c) else { return true };
                            !filed_in(&vault, &mailboxes, c).is_ok_and(|filed| {
                                let at =
                                    filed.iter().map(|(m, uid)| (m.remote_name.as_str(), *uid));
                                own.is(&message, at)
                            })
                        });
                    }
                }
                Err(e) if no_such_draft(&e) => {}
                Err(e) => return Err(e.into()),
            }
        }
        ops.extend(vault.delete_draft_copies(&copies, Origin::Person)?);
        Ok(ops)
    })
    .await?;
    for op in &ops {
        svc.notify_outbox(op.account_id);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendDraft {
    pub id: DraftId,
    /// Undo send's window, five to thirty seconds, clamped by
    /// [`undo_send_delay`]. Ignored when `send_at` is given.
    #[serde(default)]
    pub delay_seconds: Option<u32>,
    /// Send later: queue for a specific, possibly distant, moment instead
    /// of the undo-send window.
    #[serde(default)]
    pub send_at: Option<Timestamp>,
}

async fn send_draft(svc: Arc<Service>, _ctx: Ctx, args: SendDraft) -> CommandResult<Draft> {
    queue_send(&svc, args.id, args.delay_seconds, args.send_at).await
}

/// Queue a draft to send: the shared tail of a person's own "send" in the
/// composer above, and of a `SendMail` proposal's accept
/// (`jatayu_service::domains::proposals::accept_proposal`) -- both are a
/// person saying "yes, send this", so both go through the one check of the
/// rate limit and of there being somewhere to send it, then the same call
/// into the outbox. [`jatayu_core::Vault::queue_draft_send`] is what
/// refuses a draft that is not [`jatayu_core::mail::DraftState::Editing`]
/// -- already sent, already queued, or discarded -- with the same message
/// either caller reports.
pub(crate) async fn queue_send(
    svc: &Arc<Service>,
    id: DraftId,
    delay_seconds: Option<u32>,
    send_at: Option<Timestamp>,
) -> CommandResult<Draft> {
    let origin = Origin::Person;
    svc.check_mail_rate_limit(&origin, "person")?;
    let vault = svc.require()?;
    let now = svc.now();
    let (draft, op) = blocking(move || {
        let draft = vault.draft(id)?;
        if draft.to.is_empty() && draft.cc.is_empty() && draft.bcc.is_empty() {
            return Err(CommandError::new(
                codes::INVALID,
                "a message needs at least one recipient",
            ));
        }
        let not_before = send_at.unwrap_or_else(|| now + undo_send_delay(delay_seconds));
        Ok(vault.queue_draft_send(id, not_before, origin)?)
    })
    .await?;
    svc.notify_mail_write(op.account_id);
    Ok(draft)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveDraft {
    /// The draft as the compose window has it -- what was written goes with it.
    pub draft: Draft,
    pub account: AccountId,
    pub identity: String,
}

/// Send a draft from another account: see [`jatayu_core::Vault::move_draft`].
/// Answers with the new draft, which the compose window carries on with.
async fn move_draft(svc: Arc<Service>, _ctx: Ctx, args: MoveDraft) -> CommandResult<Draft> {
    let vault = svc.require()?;
    let (draft, op) =
        blocking(move || Ok(vault.move_draft(&args.draft, args.account, &args.identity)?)).await?;
    if let Some(op) = op {
        svc.notify_outbox(op.account_id);
    }
    Ok(draft)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UndoSend {
    pub draft_id: DraftId,
}

/// Cancel a queued send, provided its undo window has not closed -- see
/// [`jatayu_core::Vault::undo_send`] for exactly when it refuses.
async fn undo_send(svc: Arc<Service>, _ctx: Ctx, args: UndoSend) -> CommandResult<Draft> {
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || Ok(vault.undo_send(args.draft_id, now)?)).await
}

/// Stop retrying a send that keeps failing -- see
/// [`jatayu_core::Vault::stop_send`].
async fn stop_send(svc: Arc<Service>, _ctx: Ctx, args: UndoSend) -> CommandResult<Draft> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.stop_send(args.draft_id)?)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftsQuery {
    pub account: AccountId,
}

async fn list_drafts(svc: Arc<Service>, _ctx: Ctx, args: DraftsQuery) -> CommandResult<Vec<Draft>> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.drafts(args.account)?)).await
}

/// One draft still waiting on its send-later moment -- what
/// [`scheduled_sends`] lists.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledSend {
    pub draft: Draft,
    pub send_at: Timestamp,
}

/// One message in the Outbox: asked to be sent and not gone, because the
/// server would not take it. See [`outbox`].
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxItem {
    /// [`Draft::send_error`] says why.
    pub draft: Draft,
    /// When it is tried again -- `None` once it has failed for good and is
    /// back to being written, waiting for the person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_attempt: Option<Timestamp>,
    /// Failed attempts so far, for one still being retried; `0` for one that
    /// failed for good.
    pub attempts: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledSendsQuery {
    /// One account, or every mail-enabled account when omitted.
    #[serde(default)]
    pub account: Option<AccountId>,
}

/// Every draft still queued for a send-later moment, soonest first -- what
/// the UI reads to show a scheduled send, and to let a person cancel it
/// (the existing [`undo_send`]) or reschedule it (discard and queue again).
///
/// A draft counts once its op is still [`OpState::Pending`] *and* its
/// `not_before` sits more than [`UNDO_SEND_MAX_SECONDS`] beyond now --
/// which is what keeps an ordinary send's five-to-thirty-second undo-send
/// grace period, queued by [`queue_send`] on every plain "send", from ever
/// showing up here as "scheduled". A `Queued` draft whose op has moved past
/// `Pending` (in flight, done, failed, cancelled) is not listed either: it
/// is no longer something a person could still cancel or reschedule, which
/// is the only reason this list exists.
async fn scheduled_sends(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ScheduledSendsQuery,
) -> CommandResult<Vec<ScheduledSend>> {
    let vault = svc.require()?;
    let now = svc.now();
    blocking(move || {
        let accounts = match args.account {
            Some(id) => vec![vault.account(id)?],
            None => vault.accounts()?,
        };
        let mut out = Vec::new();
        for account in accounts.into_iter().filter(|a| a.services.mail) {
            for draft in vault.drafts(account.id)? {
                let DraftState::Queued { op } = draft.state else { continue };
                let op = vault.op(op)?;
                if waits_for_its_moment(&op, now) {
                    out.push(ScheduledSend { send_at: op.not_before, draft });
                }
            }
        }
        out.sort_by_key(|s| s.send_at);
        Ok(out)
    })
    .await
}

/// Every message asked to be sent that has not gone because the server would
/// not take it, newest first: a send failing and waiting to be tried again,
/// and one that failed for good and came back to be written, with its
/// [`Draft::send_error`]. What a mail client calls its Outbox. A send in its
/// undo window, or being sent right now, is not stuck and is not listed.
async fn outbox(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ScheduledSendsQuery,
) -> CommandResult<Vec<OutboxItem>> {
    let vault = svc.require()?;
    blocking(move || {
        let accounts = match args.account {
            Some(id) => vec![vault.account(id)?],
            None => vault.accounts()?,
        };
        let mut out = Vec::new();
        for account in accounts.into_iter().filter(|a| a.services.mail) {
            for draft in vault.open_drafts(account.id)? {
                match draft.state {
                    DraftState::Queued { op } => {
                        let op = vault.op(op)?;
                        if op.state == OpState::Pending && op.attempts > 0 {
                            out.push(OutboxItem {
                                next_attempt: Some(op.not_before),
                                attempts: op.attempts,
                                draft,
                            });
                        }
                    }
                    DraftState::Editing if draft.send_error.is_some() => {
                        out.push(OutboxItem { draft, next_attempt: None, attempts: 0 });
                    }
                    _ => {}
                }
            }
        }
        out.sort_by_key(|item| std::cmp::Reverse(item.draft.updated_at));
        Ok(out)
    })
    .await
}

// ---- responding to a calendar invitation ----------------------------------

/// The three RSVPs `respond_to_invite`'s own client can ask for. A smaller
/// type than [`AttendeeResponse`] on purpose: `needsAction` is a state an
/// attendee's own answer *starts* in, never one a person clicks their way
/// back into, so it is not a legal value on the wire here at all rather than
/// something this handler would have to notice and reject at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum InviteResponse {
    Accepted,
    Tentative,
    Declined,
}

impl InviteResponse {
    fn as_attendee_response(self) -> AttendeeResponse {
        match self {
            InviteResponse::Accepted => AttendeeResponse::Accepted,
            InviteResponse::Tentative => AttendeeResponse::Tentative,
            InviteResponse::Declined => AttendeeResponse::Declined,
        }
    }

    /// The subject line's own verb, capitalised -- "Accepted: Standup".
    fn subject_prefix(self) -> &'static str {
        match self {
            InviteResponse::Accepted => "Accepted",
            InviteResponse::Tentative => "Tentative",
            InviteResponse::Declined => "Declined",
        }
    }

    /// The body line's own verb -- "Hari has accepted: Standup".
    fn verb(self) -> &'static str {
        match self {
            InviteResponse::Accepted => "accepted",
            InviteResponse::Tentative => "tentatively accepted",
            InviteResponse::Declined => "declined",
        }
    }
}

/// The bridge from the `respond_to_invite` *tool*'s own answer --
/// [`AttendeeResponse`], the only spelling `jatayu-core` can name, since
/// it cannot depend on this crate to borrow [`InviteResponse`] -- onto the
/// one this file's shared body actually wants. Infallible in practice: the
/// tool's own schema offers only `accepted`, `tentative` and `declined`
/// (see `agent::tools::mail::parse_response`), so `NeedsAction` reaching
/// here would mean that schema was bypassed, which this refuses rather than
/// silently answering an invitation nobody asked to answer.
impl TryFrom<AttendeeResponse> for InviteResponse {
    type Error = CommandError;

    fn try_from(response: AttendeeResponse) -> Result<Self, Self::Error> {
        match response {
            AttendeeResponse::Accepted => Ok(InviteResponse::Accepted),
            AttendeeResponse::Tentative => Ok(InviteResponse::Tentative),
            AttendeeResponse::Declined => Ok(InviteResponse::Declined),
            AttendeeResponse::NeedsAction => {
                Err(CommandError::new(codes::INVALID, "needsAction is not an answer"))
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RespondToInvite {
    pub message_id: MailMessageId,
    pub response: InviteResponse,
    #[serde(default)]
    pub comment: Option<String>,
}

/// "Tue 10:00" for a timed event, "Tue, 12 Aug" for an all-day one -- the
/// clause the reply's own human-readable body line ends with. Read in the
/// replying person's own zone: the text is generated once, now, and baked
/// into the message body exactly the way `compose::quote_html`'s "On {date}
/// wrote:" line already is, so there is no one zone that would stay correct
/// for every later reader of the thread either.
fn format_when(invite: &jatayu_core::mail::Invite, zone: &jiff::tz::TimeZone) -> String {
    let zoned = invite.start.to_zoned(zone.clone());
    let fmt = if invite.all_day { "%a, %-d %b" } else { "%a %H:%M" };
    jiff::fmt::strtime::format(fmt, &zoned).unwrap_or_else(|_| invite.start.to_string())
}

/// Escapes the five characters that matter inside an HTML text node -- the
/// same small rule `jatayu_mail::compose::escape_html` and
/// `jatayu_core::mail::compose::escape_html` each keep their own copy of,
/// for a string that is, once again, untrusted: an invitation's own
/// `SUMMARY` and a comment a person typed.
fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Whether `domain` is a provider anyone can open an address at, so that two
/// addresses on it say nothing about each other. Lower-case in. `gmx.` and
/// `yandex.` are matched as a name with any country ending, as they are sold
/// per country (`gmx.de`, `gmx.net`, `yandex.ru`).
fn is_shared_mailbox_domain(domain: &str) -> bool {
    const SHARED: [&str; 17] = [
        "gmail.com",
        "googlemail.com",
        "outlook.com",
        "hotmail.com",
        "live.com",
        "msn.com",
        "yahoo.com",
        "ymail.com",
        "icloud.com",
        "me.com",
        "mac.com",
        "aol.com",
        "proton.me",
        "protonmail.com",
        "pm.me",
        "mail.com",
        "zoho.com",
    ];
    SHARED.contains(&domain) || domain.starts_with("gmx.") || domain.starts_with("yandex.")
}

/// Whether an invitation's `ORGANIZER` is somebody the message plausibly
/// came from, and an error saying so when it is not.
///
/// The organiser is a line in the calendar file; the sender is who the
/// message says it is from. Nothing ties the two, so a stranger can send a
/// plain invitation naming a third party as organiser, and a click on
/// "Accept" would then have this account send that person a mail they
/// never expected, from the person's own address -- a reflector, with the
/// reply's subject and body written by the stranger's event title. An
/// invitation sent on someone's behalf is real (a secretary, a booking
/// tool), and the file's `SENT-BY` is how it says so, but the invite
/// reader does not keep that parameter, so the test is the plainer one: the
/// same address, or the same domain -- not a domain anyone can have an
/// address at ([`is_shared_mailbox_domain`]): "somebody at gmail.com" is
/// nobody in particular, and a stranger writing from a free address could
/// otherwise name any other Gmail user as the organiser.
///
/// Asked only of the assistant, a routine and an MCP client -- callers that
/// may be answering on the word of the invitation itself. The person's own
/// click is theirs to make: the invitation card shows who it is from and
/// who organised it, and an iCloud or booking-tool invitation, sent from a
/// service's address on the organiser's behalf, is an everyday thing to
/// accept. The two addresses are named in the error so the assistant can
/// say what it would not do and why.
fn refuse_a_reply_to_a_stranger(
    from: &jatayu_core::mail::Address,
    organizer: &jatayu_core::mail::Address,
) -> CommandResult<()> {
    let domain = |a: &str| a.rsplit_once('@').map(|(_, d)| d.trim().to_lowercase());
    let sender = from.email.trim().to_lowercase();
    let organiser = organizer.email.trim().to_lowercase();
    let same_address = !organiser.is_empty() && sender == organiser;
    let same_domain = match (domain(&sender), domain(&organiser)) {
        (Some(a), Some(b)) => !a.is_empty() && a == b && !is_shared_mailbox_domain(&a),
        _ => false,
    };
    if same_address || same_domain {
        return Ok(());
    }
    Err(CommandError::new(
        codes::INVALID,
        format!(
            "this invitation names {} as its organiser but was sent by {}, so a reply is not \
             sent automatically; reply to the organiser by hand if you know them",
            if organiser.is_empty() { "nobody" } else { organiser.as_str() },
            if sender.is_empty() { "an unknown sender" } else { sender.as_str() },
        ),
    ))
}

/// Build and queue an iTIP `REPLY` to the invitation carried by `message_id`,
/// and update that message's own
/// [`jatayu_core::mail::Invite::my_response`] so the thread reflects the
/// answer before the reply has gone anywhere.
///
/// Refuses when the message carries no invitation, when its method is
/// `CANCEL` or `REPLY` (nothing to answer), or when none of the account's
/// own addresses were ever invited.
///
/// The shared body behind the `respond_to_invite` command below (a person's
/// own click) and the `respond_to_invite` tool's own
/// [`invite_responder`](jatayu_core::agent::tools::ToolContext::invite_responder)
/// hook, wired up in [`respond_to_invite_for_tool`] -- `jatayu-core`
/// cannot depend on `jatayu-mail` or `calcard`, the crates that actually
/// read a `text/calendar` part and build an iTIP reply, so the tool calls
/// back into this function through a closure rather than duplicating any of
/// it. Synchronous rather than `async` so that both callers can run it
/// directly on whichever blocking context they are already on: the command
/// wraps it in [`blocking`], and the tool's own hook is invoked from inside
/// `tools::dispatch`, which is already running on the blocking pool by the
/// time it reaches here (see `agent::run_tool` and `domains::meta::run_tool`).
///
/// Returns the account and thread this touched rather than notifying the
/// outbox or raising a `Change` itself, because the two callers differ in
/// what `Change::origin` -- the *device* that gets to skip its own reload --
/// should be, which is a property of the caller, not of this write.
fn respond_to_invite_inner(
    vault: &Vault,
    packs: &dyn jatayu_core::packstore::PackStore,
    message_id: MailMessageId,
    response: InviteResponse,
    comment: Option<String>,
    origin: Origin,
    now: Timestamp,
) -> CommandResult<(AccountId, ThreadId)> {
    let message = vault.mail_message(message_id)?;
    let mut inv = message.invite.clone().ok_or_else(|| {
        CommandError::new(codes::INVALID, "this message carries no calendar invitation")
    })?;
    if matches!(inv.method, InviteMethod::Cancel | InviteMethod::Reply) {
        return Err(CommandError::new(
            codes::INVALID,
            "a cancelled invitation, or another reply, cannot be responded to",
        ));
    }

    if origin != Origin::Person {
        refuse_a_reply_to_a_stranger(&message.from, &inv.organizer)?;
    }

    let account = vault.account(message.account_id)?;
    let own: BTreeSet<String> = std::iter::once(account.address.clone())
        .chain(account.identities.iter().map(|i| i.address.clone()))
        .map(|a| a.to_lowercase())
        .collect();
    let Some(attendee) =
        inv.attendees.iter().find(|a| own.contains(&a.address.email.to_lowercase()))
    else {
        return Err(CommandError::new(
            codes::INVALID,
            "none of this account's addresses were invited to this event",
        ));
    };
    let responder = attendee.address.clone();

    let raw = packs.read(&message.pack)?;
    let calendar_bytes = mime::parse(&raw).ok().and_then(|p| p.calendar).ok_or_else(|| {
        CommandError::new(codes::INVALID, "this message's calendar part could not be read")
    })?;

    let attendee_response = response.as_attendee_response();
    let ics =
        invite::build_reply(&calendar_bytes, &responder, attendee_response, comment.as_deref())
            .ok_or_else(|| {
                CommandError::new(codes::INVALID, "could not build a reply to this invitation")
            })?;

    let mut draft = Draft::new(message.account_id, account.address.clone(), origin.clone());
    // Without this, `Vault::revert_invite_response` -- what undoes the
    // optimistic `my_response` write below once this RSVP's own send fails
    // for good, so the thread stops claiming an answer the organiser was
    // never actually told -- has nothing to key its lookup on: it is found
    // by walking from the failed op back to the draft it sent and from
    // there to `in_reply_to`, the one field that names the original
    // invitation message again. Left unset, a permanently failed RSVP would
    // leave `my_response` reading "Accepted" forever.
    draft.in_reply_to = Some(message.id);
    draft.to = vec![inv.organizer.clone()];
    draft.subject = format!("{}: {}", response.subject_prefix(), inv.summary);
    let who = if responder.name.is_empty() { &responder.email } else { &responder.name };
    draft.body_html = format!(
        "<p>{} has {}: {}, {}</p>",
        escape_html(who),
        response.verb(),
        escape_html(&inv.summary),
        escape_html(&format_when(&inv, &vault.zone())),
    );
    draft.calendar_part = Some(DraftCalendarPart { method: "REPLY".to_string(), ics });

    vault.save_draft(&draft)?;
    let not_before = now + undo_send_delay(None);
    vault.queue_draft_send(draft.id, not_before, origin)?;

    inv.my_response = Some(attendee_response);
    vault.set_message_invite(message.id, Some(inv))?;

    Ok((message.account_id, message.thread_id))
}

async fn respond_to_invite(
    svc: Arc<Service>,
    ctx: Ctx,
    args: RespondToInvite,
) -> CommandResult<()> {
    let origin = Origin::Person;
    svc.check_mail_rate_limit(&origin, "person")?;
    let vault = svc.require()?;
    let Some(packs) = svc.packs() else {
        return Err(CommandError::new(codes::INTERNAL, "the mail pack store is not open"));
    };

    let now = svc.now();
    let (account_id, thread_id) = blocking(move || {
        respond_to_invite_inner(
            &vault,
            packs.as_ref(),
            args.message_id,
            args.response,
            args.comment,
            origin,
            now,
        )
    })
    .await?;

    svc.notify_outbox(account_id);
    svc.events().changed(Change {
        kind: Kind::Thread,
        op: crate::events::Op::Updated,
        id: Some(thread_id.to_string()),
        ids: Vec::new(),
        origin: ctx.origin(),
    });
    Ok(())
}

/// Builds [`invite_responder`](jatayu_core::agent::tools::ToolContext::invite_responder)'s
/// closure: the same [`respond_to_invite_inner`] the command above wraps,
/// called directly rather than through [`blocking`] because the tool
/// catalogue's own caller (`agent::run_tool`, `domains::meta::run_tool`)
/// has already dispatched onto the blocking pool by the time a tool body
/// runs. `Change::origin` is `None` here, not a device id: a tool call has
/// no `Ctx` of its own to read one from, and `None` reads as "no device to
/// spare a reload for", which is exactly right for a write nobody's own
/// open window issued.
///
/// Converts `jatayu-core`'s own [`AttendeeResponse`] into this file's
/// [`InviteResponse`] and every error into [`jatayu_core::error::Error`],
/// since a hook called from inside the core has to answer in the core's own
/// error type, not this crate's.
pub(crate) fn respond_to_invite_for_tool(
    svc: &Service,
    message_id: MailMessageId,
    response: AttendeeResponse,
    comment: Option<String>,
    origin: Origin,
) -> jatayu_core::error::Result<()> {
    fn to_core_error(e: CommandError) -> jatayu_core::error::Error {
        jatayu_core::error::Error::Invalid(e.message)
    }

    let response: InviteResponse = response.try_into().map_err(to_core_error)?;
    let vault = svc.require().map_err(to_core_error)?;
    let packs = svc
        .packs()
        .ok_or(jatayu_core::error::Error::Unsupported("the mail pack store is not open"))?;
    let (account_id, thread_id) = respond_to_invite_inner(
        &vault,
        packs.as_ref(),
        message_id,
        response,
        comment,
        origin,
        svc.now(),
    )
    .map_err(to_core_error)?;

    svc.notify_outbox(account_id);
    svc.events().changed(Change {
        kind: Kind::Thread,
        op: crate::events::Op::Updated,
        id: Some(thread_id.to_string()),
        ids: Vec::new(),
        origin: None,
    });
    Ok(())
}

// ---- what an agent did with mail -------------------------------------------

/// The three kinds of caller `mail_actions_by_origin` can be asked about --
/// deliberately not `Origin::Person`, which is not "an agent" and has no row
/// in Settings → Sharing or the assistant's own settings to be listed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentOriginKind {
    Mcp,
    Assistant,
    Routine,
}

impl AgentOriginKind {
    /// The clear `ops.origin` column's own spelling -- see
    /// [`jatayu_core::mail::Origin::kind`].
    fn as_str(self) -> &'static str {
        match self {
            AgentOriginKind::Mcp => "mcp",
            AgentOriginKind::Assistant => "assistant",
            AgentOriginKind::Routine => "routine",
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MailActionsByOrigin {
    pub kind: AgentOriginKind,
    #[serde(default = "default_actions_limit")]
    pub limit: u32,
    /// The last page's own final `opId` -- rows strictly after it, in the
    /// same newest-first order. `None` reads as the first page.
    #[serde(default)]
    pub cursor: Option<OpId>,
}

fn default_actions_limit() -> u32 {
    50
}

/// Most rows a page ever hands back.
const MAX_ACTIONS_LIMIT: u32 = 200;

/// The most ops [`MailStore::ops_by_origin`](jatayu_core::store::mail::MailStore::ops_by_origin)
/// is ever asked to read for one call to `mail_actions_by_origin`, cursor or
/// not.
///
/// That trait method takes no cursor of its own -- it is one op table shared
/// by every origin kind, ordered newest first, and a keyset cursor over it
/// is exactly the "Changes with ids" groundwork `docs/plans/mail.md`'s
/// phase 0 already generalised for the *thread* list
/// ([`crate::domains::mail::ListThreads::cursor`]), not for this smaller,
/// rarely-paged one. So the cursor is applied here instead: fetch a page
/// generous enough that a settings panel's list almost never needs a
/// second round trip, and find `cursor`'s own row in it by a linear scan.
/// A vault with more than this many pending or recent ops from one kind of
/// caller in flight at once has a problem this list is not the fix for.
const ACTIONS_FETCH_CAP: u32 = 500;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailActionByOrigin {
    pub op_id: OpId,
    pub kind: String,
    pub state: String,
    pub at: Timestamp,
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<ThreadId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// The MCP client this op's own sealed [`Origin`] names -- `Some` only
    /// for `kind: "mcp"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// The conversation this op's own sealed `Origin` names -- `Some` only
    /// for `kind: "assistant"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The routine run this op's own sealed `Origin` names -- `Some` only
    /// for `kind: "routine"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

/// What thread, and what to call it, `op` was actually about -- read off
/// whichever record its own [`OpTarget`] names. `None` for either half when
/// the record it would explain has since been deleted; a settings list
/// draws that as a plain, subjectless row rather than failing the whole
/// page over one stale op.
fn subject_of(vault: &Vault, op: &Op) -> (Option<ThreadId>, Option<String>) {
    match op.target {
        OpTarget::Thread(id) => match vault.thread(id) {
            Ok((thread, _)) => (Some(id), Some(thread.subject)),
            Err(_) => (Some(id), None),
        },
        OpTarget::Message(id) => match vault.mail_message(id) {
            Ok(message) => (Some(message.thread_id), Some(message.subject)),
            Err(_) => (None, None),
        },
        OpTarget::Draft(id) => match vault.draft(id) {
            Ok(draft) => {
                let thread_id =
                    draft.in_reply_to.and_then(|m| vault.mail_message(m).ok()).map(|m| m.thread_id);
                let subject = (!draft.subject.trim().is_empty()).then_some(draft.subject);
                (thread_id, subject)
            }
            Err(_) => (None, None),
        },
    }
}

/// What each connected MCP client, or the assistant, has done with mail --
/// `docs/plans/mail.md`'s risk table: "Settings → Sharing lists what each
/// MCP client did through `origin`." Reads
/// [`MailStore::ops_by_origin`](jatayu_core::store::mail::MailStore::ops_by_origin)
/// for the one `kind` asked about, newest first, and resolves each op's own
/// thread or draft into a subject a person recognises rather than an id
/// they would have to look up.
async fn mail_actions_by_origin(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MailActionsByOrigin,
) -> CommandResult<Vec<MailActionByOrigin>> {
    let vault = svc.require()?;
    let limit = args.limit.clamp(1, MAX_ACTIONS_LIMIT) as usize;
    blocking(move || {
        let ops = vault.ops_by_origin(args.kind.as_str(), ACTIONS_FETCH_CAP)?;
        let after_cursor = match args.cursor {
            None => 0,
            // A cursor naming a row no longer in the window (it fell off
            // the fetch cap, or was cleaned up) reads as "nothing more" --
            // the same "cannot page past a gone id" the keyset cursors
            // elsewhere in this crate already accept, rather than a hard
            // error over a settings panel scrolling a little further.
            Some(cursor) => match ops.iter().position(|op| op.id == cursor) {
                Some(idx) => idx + 1,
                None => ops.len(),
            },
        };

        let mut out = Vec::with_capacity(limit.min(ops.len()));
        for op in ops.into_iter().skip(after_cursor).take(limit) {
            let account = vault.account(op.account_id).map(|a| a.address).unwrap_or_default();
            let (thread_id, subject) = subject_of(&vault, &op);
            let (client, conversation, run) = match &op.origin {
                Origin::Person => (None, None, None),
                Origin::Assistant { conversation } => (None, Some(conversation.clone()), None),
                Origin::Routine { run } => (None, None, Some(run.clone())),
                Origin::Mcp { client } => (Some(client.clone()), None, None),
            };
            out.push(MailActionByOrigin {
                op_id: op.id,
                kind: op.origin.kind().to_string(),
                state: op.state.as_str().to_string(),
                at: op.updated_at,
                account,
                thread_id,
                subject,
                client,
                conversation,
                run,
                last_error: op.last_error,
            });
        }
        Ok(out)
    })
    .await
}

// ---- categorisation --------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetThreadCategory {
    pub threads: Vec<ThreadId>,
    pub category: Category,
}

/// Set `category` on every thread named, and record it as a standing
/// correction for the sender each one is from -- see
/// [`Vault::correct_mail_categories`] for what "record" actually does,
/// including the sweep across that sender's other threads the plan asks for
/// ("as a batch, to that sender's existing threads"), made once per account
/// however many senders the threads name between them.
///
/// # Which sender
///
/// The plan's contract takes only a category, not a sender, so the sender a
/// person meant is read off each thread: its newest message that is neither
/// a draft nor from one of the account's own addresses -- see
/// [`thread_sender`]. It used to be simply the newest message, which is as
/// often as not the person's own reply or a draft of one: a rule was then
/// recorded for their own address, and every message they had ever sent was
/// swept into the category.
///
/// # Every thread named moves
///
/// A thread shows its newest message's category, so the sweep alone moves
/// only the threads whose newest message that sender wrote. Each thread
/// named is then settled by [`Vault::set_thread_category_by_hand`], which
/// stamps its newest message itself -- the person's own reply, a draft, or
/// the newest of a thread holding nothing but their own mail, whose sender
/// is left alone -- without recording a rule for anybody.
async fn set_thread_category(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SetThreadCategory,
) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        // Each account's own addresses, read once however many of its
        // threads were named.
        let mut own_by_account = std::collections::HashMap::new();
        let mut senders: std::collections::BTreeMap<AccountId, BTreeSet<String>> =
            std::collections::BTreeMap::new();
        for &thread_id in &args.threads {
            let (thread, messages) = vault.thread(thread_id)?;
            let account_id = thread.account_id;
            let own = match own_by_account.entry(account_id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(crate::mail::address::own_mailboxes(&vault.account(account_id)?))
                }
            };
            if let Some(sender) = thread_sender(&messages, own) {
                senders.entry(account_id).or_default().insert(sender);
            }
        }
        for (account_id, addresses) in senders {
            let corrections: Vec<(String, Category)> =
                addresses.into_iter().map(|address| (address, args.category)).collect();
            vault.correct_mail_categories(account_id, &corrections)?;
        }
        for &thread_id in &args.threads {
            vault.set_thread_category_by_hand(thread_id, args.category)?;
        }
        Ok(())
    })
    .await
}

/// The sender a person means when they move the thread `messages` make up:
/// the newest message that is neither a draft (flagged `\Draft`, or carrying
/// Gmail's `\Draft` label) nor from one of `own`
/// ([`crate::mail::address::own_mailboxes`]), its address trimmed and
/// lower-cased. A message with no usable address is passed over for the one
/// before it. `None` when nothing is left -- a thread of the person's own
/// mail and drafts. `messages` oldest first, as [`Vault::thread`] returns
/// them (by date, then id), so the newest is the last one that qualifies.
fn thread_sender(messages: &[Message], own: &std::collections::HashSet<String>) -> Option<String> {
    messages
        .iter()
        .rev()
        .filter(|m| !m.flags.draft && !m.labels.iter().any(|l| l == "\\Draft"))
        .map(|m| m.from.email.trim().to_lowercase())
        .find(|email| email.contains('@') && !crate::mail::address::is_own(email, own))
}

/// One sender of one account -- what Quick Cleanup's rows name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SenderRef {
    pub account: AccountId,
    pub email: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetSenderCategory {
    pub senders: Vec<SenderRef>,
    pub category: Category,
}

/// The most senders one [`set_sender_category`] call takes. Quick Cleanup
/// lists a few hundred at the very most; a longer list is not one somebody
/// picked by hand, and every one of them is a rule kept for good.
const MAX_SENDERS: usize = 2000;

/// File every message from each of `senders` under `category`, and keep
/// their future mail there: [`set_thread_category`] for senders named
/// outright rather than read off a thread, with one sweep per account
/// however many senders an account has among them. Returns how many
/// messages moved.
///
/// Each address is trimmed and lower-cased, and one with no `@` in it is
/// dropped rather than refused, as a blank row would be; the same sender
/// named twice for one account counts once. More than [`MAX_SENDERS`] is
/// refused. An account that does not exist is refused with `not_found`
/// before anything is written -- a rule kept for an account that is gone
/// would never be deleted with it -- and one with mail turned off is passed
/// over, since nothing arrives there to keep filed.
///
/// The declared change is `Thread/Updated` with no ids: the sweep can reach
/// any number of threads, which no list of ids could name, and an open list
/// reloads on a bare `Thread/Updated` -- what `set_thread_category`'s own
/// sweep beyond the threads it names already relies on.
async fn set_sender_category(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SetSenderCategory,
) -> CommandResult<u32> {
    if args.senders.len() > MAX_SENDERS {
        return Err(CommandError::new(
            codes::INVALID,
            format!("move at most {MAX_SENDERS} senders at a time"),
        ));
    }
    let category = args.category;
    let mut by_account: std::collections::BTreeMap<AccountId, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for sender in args.senders {
        let email = sender.email.trim().to_lowercase();
        if email.contains('@') {
            by_account.entry(sender.account).or_default().insert(email);
        }
    }
    let vault = svc.require()?;
    blocking(move || {
        // Every account checked before any is written to, so a request
        // naming one that is gone moves nothing rather than half.
        let mut wanted = Vec::with_capacity(by_account.len());
        for (account_id, emails) in by_account {
            if vault.account(account_id)?.services.mail {
                wanted.push((account_id, emails));
            }
        }
        let mut moved = 0u32;
        for (account_id, emails) in wanted {
            let corrections: Vec<(String, Category)> =
                emails.into_iter().map(|email| (email, category)).collect();
            moved += vault.correct_mail_categories(account_id, &corrections)?;
        }
        Ok(moved)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetThreadPriority {
    pub threads: Vec<ThreadId>,
    pub priority: bool,
}

/// Mark (or, with `priority: false`, unmark) a batch of threads
/// [`jatayu_core::mail::Category::Priority`] by hand -- one thread at a
/// time, never a sender rule. [`SetThreadCategory`] naming
/// `category: "priority"`, just above, is the other door into the same
/// category -- a standing VIP correction on the sender -- and the two are
/// deliberately kept apart: see
/// [`jatayu_core::Vault::set_thread_priority`]'s own docs for what "one
/// thread, no sender rule" buys that a correction cannot.
async fn set_thread_priority(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SetThreadPriority,
) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        for &thread_id in &args.threads {
            vault.set_thread_priority(thread_id, args.priority)?;
        }
        Ok(())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecategorizeMail {
    /// One account, or every mail-enabled account when omitted.
    #[serde(default)]
    pub account: Option<AccountId>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecategorizeResult {
    /// How many messages' category actually changed.
    pub changed: u32,
}

/// The one-off backfill: re-run the rules (and any correction already on
/// file) over mail that was ingested before those rules, or that correction,
/// existed. No `change:` on the command entry below — a backfill can touch
/// thousands of threads across every mailbox, and naming every one of them
/// on the wire would cost more than the refresh a person can ask for by hand
/// is worth.
async fn recategorize_mail(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: RecategorizeMail,
) -> CommandResult<RecategorizeResult> {
    let vault = svc.require()?;
    let changed = blocking(move || {
        let accounts = match args.account {
            Some(id) => vec![vault.account(id)?],
            None => vault.accounts()?,
        };
        let mut total = 0u32;
        for account in accounts.into_iter().filter(|a| a.services.mail) {
            total += vault.recategorize_mail(account.id)?;
        }
        Ok(total)
    })
    .await?;
    Ok(RecategorizeResult { changed })
}

// ---- summaries --------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SummarizeThreadArgs {
    pub id: ThreadId,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub summary: String,
}

/// `summarize_thread`'s whole body is `jatayu_service::mail::ai::summarize_thread`
/// — the gate, the cache and the model call all live there, beside the other
/// two model-assisted features, rather than here with the plain reads and
/// writes this file is otherwise made of.
async fn summarize_thread(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SummarizeThreadArgs,
) -> CommandResult<ThreadSummary> {
    let summary = crate::mail::ai::summarize_thread(&svc, args.id).await?;
    Ok(ThreadSummary { summary })
}

async fn list_mailboxes(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: MailboxesQuery,
) -> CommandResult<Vec<Mailbox>> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.mailboxes(args.account)?)).await
}

async fn list_threads(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ListThreads,
) -> CommandResult<ThreadPage> {
    let vault = svc.require()?;
    blocking(move || {
        Ok(vault.list_threads(args.mailbox, &args.filter, args.cursor.as_deref(), args.limit)?)
    })
    .await
}

/// Several mailboxes as one list, newest first -- the unified Inbox, which
/// names the inbox of every account with mail on. Gated exactly as
/// [`list_threads`] is, by the command's `Mail` scope and nothing finer: a
/// caller allowed one mailbox's list is allowed any, and this is that same
/// read, merged. See [`jatayu_core::Vault::list_threads_across`] for the
/// one thing a caller paging this has to do itself -- drop a thread a
/// previous page already returned, which only a thread filed in two of the
/// listed mailboxes can produce.
async fn threads_listed(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ThreadsListed,
) -> CommandResult<Vec<ThreadId>> {
    if args.mailboxes.len() > MAX_MAILBOXES_ACROSS {
        return Err(CommandError::new(
            codes::INVALID,
            format!("list at most {MAX_MAILBOXES_ACROSS} mailboxes at once"),
        ));
    }
    let vault = svc.require()?;
    blocking(move || Ok(vault.threads_listed(&args.mailboxes, &args.filter, &args.threads)?)).await
}

async fn list_threads_across(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ListThreadsAcross,
) -> CommandResult<ThreadPage> {
    if args.mailboxes.len() > MAX_MAILBOXES_ACROSS {
        return Err(CommandError::new(
            codes::INVALID,
            format!("list at most {MAX_MAILBOXES_ACROSS} mailboxes at once"),
        ));
    }
    let vault = svc.require()?;
    blocking(move || {
        Ok(vault.list_threads_across(
            &args.mailboxes,
            &args.filter,
            args.cursor.as_deref(),
            args.limit,
        )?)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryCountsQuery {
    pub mailbox: MailboxId,
}

/// `mailbox`'s threads counted by category -- the numbers the inbox's tabs
/// show beside each name. See [`jatayu_core::Vault::mail_category_counts`].
async fn category_counts(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: CategoryCountsQuery,
) -> CommandResult<Vec<CategoryCount>> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.mail_category_counts(args.mailbox)?)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnreadBadgesQuery {
    pub targets: Vec<UnreadTarget>,
}

/// Every unread badge the mail sidebar shows, in one call -- see
/// [`jatayu_core::Vault::mail_unread_badges`].
async fn unread_badges(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: UnreadBadgesQuery,
) -> CommandResult<Vec<UnreadBadge>> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.mail_unread_badges(&args.targets)?)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchAttachment {
    pub message_id: MailMessageId,
    pub index: usize,
}

/// Fetch one part of `args.message_id` that [`attachments_for`] answered
/// `available: false` for -- a part over the account's attachment cap, which
/// `process_body` (`jatayu_service::mail::sync::passes`) left with no blob at
/// sync time.
///
/// Re-reads the message's raw bytes from the pack store, the same door
/// [`respond_to_invite`] already opens for a calendar part, re-parses them
/// with [`mime::parse`] to find the part at `args.index`, and extracts its
/// bytes with [`mime::part_bytes`] -- exactly the attachment pass the plan
/// describes, run once, on demand, for the one part somebody actually asked
/// to see, rather than for every oversized part in the mailbox. The bytes
/// become a blob, `Body::parts[index].blob` is set to name it, and the
/// updated [`MailAttachment`] is handed back so the interface can enable the
/// chip immediately rather than reloading the whole thread.
///
/// Refused, honestly, when there is nothing to fetch from: a message whose
/// raw bytes have not synced yet (`Message::pack` is still
/// [`crate::mail::sync::ingest::pending_pack_ref`]'s sentinel) has no raw
/// message this command could read a part out of at all -- the gap the
/// module docs above ask to be named rather than silently retried forever.
async fn fetch_attachment(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: FetchAttachment,
) -> CommandResult<MailAttachment> {
    let vault = svc.require()?;
    let Some(packs) = svc.packs() else {
        return Err(CommandError::new(codes::INTERNAL, "the mail pack store is not open"));
    };
    blocking(move || {
        let message = vault.mail_message(args.message_id)?;
        if crate::mail::sync::ingest::is_pending(&message.pack) {
            return Err(CommandError::new(
                codes::NOT_FOUND,
                "this message has not finished syncing yet, so its raw bytes are not stored",
            ));
        }
        let mut body = vault.body(args.message_id)?;
        if args.index >= body.parts.len() {
            return Err(CommandError::new(codes::NOT_FOUND, "no such part of this message"));
        }

        let raw = packs.read(&message.pack)?;
        let parsed = mime::parse(&raw).map_err(|e| {
            CommandError::new(
                codes::INVALID,
                format!("this message's raw bytes could not be read: {e}"),
            )
        })?;
        let part = parsed.parts.get(args.index).ok_or_else(|| {
            CommandError::new(codes::NOT_FOUND, "no such part in this message's raw bytes")
        })?;
        let bytes = mime::part_bytes(&raw, &part.part_id).map_err(|e| {
            CommandError::new(codes::INVALID, format!("that part could not be extracted: {e}"))
        })?;

        let blob = vault.put_blob(&bytes)?;
        body.parts[args.index].blob = Some(blob);
        vault.save_body(&body)?;

        Ok(MailAttachment::of(args.index, &body.parts[args.index]))
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewAttachment {
    pub message_id: MailMessageId,
    pub index: usize,
}

/// An attachment drawn as a page, for the viewer's sandboxed frame.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentPreview {
    /// A complete document, under the same CSP as a rendered message.
    pub html: String,
}

/// Part `args.index` of `args.message_id` as a page -- a web page, Markdown, a
/// CSV, a forwarded message, text -- for one whose `preview` says
/// [`crate::mail::preview::PreviewKind::Page`]. A picture, a film or a PDF is
/// never asked for here: the window draws those from the part's own bytes.
async fn preview_attachment(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: PreviewAttachment,
) -> CommandResult<AttachmentPreview> {
    let vault = svc.require()?;
    blocking(move || {
        let html = crate::mail::preview::page(&vault, args.message_id, args.index)?;
        Ok(AttachmentPreview { html })
    })
    .await
}

async fn get_thread(svc: Arc<Service>, _ctx: Ctx, args: ThreadRef) -> CommandResult<ThreadDetail> {
    let vault = svc.require()?;
    blocking(move || {
        let (thread, messages) = vault.thread(args.id)?;
        let mailboxes = vault.mailboxes(thread.account_id)?;
        // Every message's filings in one read, not one per message.
        let mut filings: std::collections::HashMap<MailMessageId, Vec<(&Mailbox, u32)>> =
            std::collections::HashMap::new();
        for (_, message, mailbox, uid) in vault.mail_thread_filings(&[args.id])? {
            if let Some(m) = mailboxes.iter().find(|m| m.id == mailbox) {
                filings.entry(message).or_default().push((m, uid));
            }
        }
        let mut mail = Vec::with_capacity(messages.len());
        let mut copies = Vec::new();
        for message in messages {
            let filed = filings.remove(&message.id).unwrap_or_default();
            if message.flags.draft || filed.iter().any(|(m, _)| m.role == MailboxRole::Drafts) {
                copies.push((message, filed));
            } else {
                mail.push(message);
            }
        }
        // Every draft of the account's only when a copy on the server may be
        // one of them: a sent or discarded draft still claims its copies.
        // Otherwise what a thread shows comes from the drafts still open and
        // those sent in the last `SENDING_SHOWN_FOR` -- not the sent and
        // discarded ones, which pile up for good.
        let now = svc.now();
        let own = if copies.is_empty() {
            vault.live_drafts(thread.account_id, now - SENDING_SHOWN_FOR)?
        } else {
            vault.drafts(thread.account_id)?
        };
        let sending = sending_replies(&vault, &own, &mail, now)?;
        let drafts = thread_drafts(&vault, &thread, &mail, copies, &own)?;
        let messages = mail
            .into_iter()
            .map(|message| {
                let attachments = attachments_for(&vault, &message);
                MessageDetail { message, attachments }
            })
            .collect();
        let recent_actions = vault
            .ops_for_thread(args.id, RECENT_ACTIONS_LIMIT)?
            .iter()
            .map(RecentAction::from)
            .collect();
        Ok(ThreadDetail { thread, messages, recent_actions, drafts, sending })
    })
    .await
}

/// Is this send waiting for a moment somebody chose -- a send later -- rather
/// than in its undo window, being sent, or failing? One already tried is not
/// waiting but failing: it is in the Outbox.
fn waits_for_its_moment(op: &Op, now: jiff::Timestamp) -> bool {
    let cutoff = now + jiff::SignedDuration::from_secs(i64::from(UNDO_SEND_MAX_SECONDS));
    op.state == OpState::Pending && op.attempts == 0 && op.not_before > cutoff
}

/// [`waits_for_its_moment`], by the op's id. An op that is gone counts as
/// waiting, so nothing claims to be on its way that is not.
fn scheduled(vault: &Vault, op: OpId, now: jiff::Timestamp) -> jatayu_core::Result<bool> {
    match vault.op(op) {
        Ok(op) => Ok(waits_for_its_moment(&op, now)),
        Err(jatayu_core::Error::NotFound { .. }) => Ok(true),
        Err(e) => Err(e),
    }
}

/// How long a sent reply is shown in its thread while its copy has not come
/// back from the server. Longer than any sync takes; short enough that a
/// copy that never arrives -- filed somewhere this app does not read -- does
/// not stay forever.
const SENDING_SHOWN_FOR: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// The account's drafts that answer a message in `mail` and are queued or
/// sent, but whose sent copy is not stored yet -- found by the `Message-ID`
/// the send gave it ([`Draft::message_id`]). Oldest first.
///
/// Only the thread's own account: a reply sent from another one arrives
/// there, and is shown once it has.
fn sending_replies(
    vault: &Vault,
    own: &[Draft],
    mail: &[Message],
    now: jiff::Timestamp,
) -> jatayu_core::Result<Vec<Draft>> {
    let answered: std::collections::HashSet<MailMessageId> = mail.iter().map(|m| m.id).collect();
    let mut sending = Vec::new();
    for draft in own {
        let here = draft.in_reply_to.is_some_and(|m| answered.contains(&m));
        let shown = match draft.state {
            // Not one sent later: that is waiting for its moment, in
            // Scheduled, not going out now.
            DraftState::Queued { op } => !scheduled(vault, op, now)?,
            DraftState::Sent => now.duration_since(draft.updated_at) < SENDING_SHOWN_FOR,
            _ => false,
        };
        if !here || !shown {
            continue;
        }
        if let Some(id) = &draft.message_id
            && vault.mail_message_by_header(draft.account_id, id)?.is_some()
        {
            continue;
        }
        sending.push(draft.clone());
    }
    sending.sort_by_key(|d| d.updated_at);
    Ok(sending)
}

/// Where `message` is filed, as `(mailbox, uid)`.
fn filed_in<'a>(
    vault: &Vault,
    mailboxes: &'a [Mailbox],
    message: MailMessageId,
) -> jatayu_core::Result<Vec<(&'a Mailbox, u32)>> {
    Ok(vault
        .mail_message_locations(message)?
        .into_iter()
        .filter_map(|(id, uid)| mailboxes.iter().find(|m| m.id == id).map(|m| (m, uid)))
        .collect())
}

/// `copies` -- a thread's drafts on the server -- and the account's own
/// drafts, as the cards [`ThreadDraft`] describes.
///
/// A copy belongs to the draft whose last upload it is
/// ([`Draft::server_copy`], found by [`DraftServerCopy::is`]), or whose upload
/// its `Message-ID` says it is ([`draft_of_copy`]): one synced before the
/// draft heard where it landed, or left behind by the upload that replaced it,
/// is that draft's too -- one of its older copies, never a card of its own,
/// which used to come and go under a reply while it was being written. A
/// draft being
/// written gets a card when it answers a message here or has a copy here; one
/// sent, queued or thrown away does not, and neither do its copies, which are
/// on their way off the server. A copy left only in Trash or Spam is a draft
/// thrown away.
///
/// A copy no draft claims is another device's draft, or an old autosave this
/// app's earlier builds left behind. Nothing tells the two apart for certain,
/// so each such copy is a card of its own, and nothing deletes it but that
/// card. Only a copy flagged `\Deleted` -- an old autosave on its way out --
/// joins the thread's one card, if it has exactly one, to go with it.
fn thread_drafts(
    vault: &Vault,
    thread: &Thread,
    mail: &[Message],
    copies: Vec<(Message, Vec<(&Mailbox, u32)>)>,
    own: &[Draft],
) -> jatayu_core::Result<Vec<ThreadDraft>> {
    let answered: std::collections::HashSet<MailMessageId> = mail.iter().map(|m| m.id).collect();
    let mut cards: Vec<ThreadDraft> = Vec::new();
    let mut unclaimed = Vec::new();
    for (message, filed) in copies {
        if !filed.is_empty() && filed.iter().all(|(m, _)| m.role.empties()) {
            continue;
        }
        let last_upload = own.iter().find(|d| {
            d.server_copy.as_ref().is_some_and(|c| {
                c.is(&message, filed.iter().map(|(m, uid)| (m.remote_name.as_str(), *uid)))
            })
        });
        let owner = match last_upload {
            Some(d) => Some((d, true)),
            None => draft_of_copy(&message.message_id_header)
                .and_then(|id| own.iter().find(|d| d.id == id))
                .map(|d| (d, false)),
        };
        let detail = MessageDetail { attachments: attachments_for(vault, &message), message };
        match owner {
            // The last upload of a draft sent, queued or thrown away: on its
            // way off the server.
            Some((d, true)) if !matches!(d.state, DraftState::Editing) => {}
            // An older one, which the upload after it could not take off the
            // server: still there, and only a card of its own deletes it.
            Some((d, false)) if !matches!(d.state, DraftState::Editing) => unclaimed.push(detail),
            Some((d, last)) => {
                let own_copy = last.then_some(detail.message.id);
                match cards.iter_mut().find(|c| c.draft.as_ref().is_some_and(|x| x.id == d.id)) {
                    Some(card) => {
                        card.copies.push(detail);
                        if own_copy.is_some() {
                            card.own_copy = own_copy;
                        }
                    }
                    None => cards.push(ThreadDraft {
                        draft: Some(d.clone()),
                        copies: vec![detail],
                        own_copy,
                    }),
                }
            }
            None => unclaimed.push(detail),
        }
    }
    // A draft whose last upload is not stored here -- not synced yet, or one
    // the server named no uid for -- has its newest copy as its own: that is
    // the one it last uploaded, as far as anything here knows, and the rest
    // are what "older copies" offers to remove. Never the copy being edited.
    for card in cards.iter_mut().filter(|c| c.draft.is_some() && c.own_copy.is_none()) {
        card.own_copy =
            card.copies.iter().max_by_key(|c| (c.message.date, c.message.id)).map(|c| c.message.id);
    }
    // A reply moved to another account to be sent from there is still this
    // thread's to show. Only drafts still open: the sent and discarded ones
    // pile up and never get a card.
    let mut elsewhere = Vec::new();
    if !answered.is_empty() {
        for account in vault.accounts()? {
            if account.id != thread.account_id && account.services.mail {
                elsewhere.extend(vault.open_drafts(account.id)?);
            }
        }
    }
    for draft in own.iter().chain(&elsewhere) {
        let here = draft.in_reply_to.is_some_and(|m| answered.contains(&m));
        let carded = cards.iter().any(|c| c.draft.as_ref().is_some_and(|x| x.id == draft.id));
        if here && !carded && matches!(draft.state, DraftState::Editing) {
            cards.push(ThreadDraft {
                draft: Some(draft.clone()),
                copies: Vec::new(),
                own_copy: None,
            });
        }
    }
    let (flagged, live): (Vec<_>, Vec<_>) =
        unclaimed.into_iter().partition(|c| c.message.flags.deleted);
    for copy in live {
        cards.push(ThreadDraft { draft: None, copies: vec![copy], own_copy: None });
    }
    if let [only] = cards.as_mut_slice() {
        only.copies.extend(flagged);
    }
    for card in &mut cards {
        card.copies.sort_by_key(|c| c.message.date);
    }
    cards.sort_by_key(|c| {
        c.draft.as_ref().map(|d| d.updated_at).or_else(|| c.copies.last().map(|c| c.message.date))
    });
    Ok(cards)
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "list_mailboxes", scope: Mail, effect: Read,
        args: MailboxesQuery, returns: "Mailbox[]",
        signature: &[("account", "AccountId", true)],
        run: list_mailboxes,
    },
    command! {
        name: "list_threads", scope: Mail, effect: Read,
        args: ListThreads, returns: "ThreadPage",
        signature: &[
            ("mailbox", "MailboxId", true),
            ("filter", "ThreadFilter", false),
            ("cursor", "string | null", false),
            ("limit", "number | null", false),
        ],
        run: list_threads,
    },
    command! {
        name: "category_counts", scope: Mail, effect: Read,
        args: CategoryCountsQuery, returns: "CategoryCount[]",
        signature: &[("mailbox", "MailboxId", true)],
        run: category_counts,
    },
    command! {
        name: "mail_unread_badges", scope: Mail, effect: Read,
        args: UnreadBadgesQuery, returns: "UnreadBadge[]",
        signature: &[("targets", "UnreadTarget[]", true)],
        run: unread_badges,
    },
    command! {
        name: "list_threads_across", scope: Mail, effect: Read,
        args: ListThreadsAcross, returns: "ThreadPage",
        signature: &[
            ("mailboxes", "MailboxId[]", true),
            ("filter", "ThreadFilter", false),
            ("cursor", "string | null", false),
            ("limit", "number | null", false),
        ],
        run: list_threads_across,
    },
    command! {
        name: "threads_listed", scope: Mail, effect: Read,
        args: ThreadsListed, returns: "ThreadId[]",
        signature: &[
            ("mailboxes", "MailboxId[]", true),
            ("filter", "ThreadFilter", false),
            ("threads", "ThreadId[]", true),
        ],
        run: threads_listed,
    },
    command! {
        name: "get_thread", scope: Mail, effect: Read,
        args: ThreadRef, returns: "ThreadDetail",
        signature: &[("id", "ThreadId", true)],
        run: get_thread,
    },
    command! {
        name: "fetch_attachment", scope: Mail, effect: Write,
        args: FetchAttachment, returns: "MailAttachment",
        signature: &[("messageId", "MailMessageId", true), ("index", "number", true)],
        run: fetch_attachment,
    },
    command! {
        name: "preview_attachment", scope: Mail, effect: Read,
        args: PreviewAttachment, returns: "AttachmentPreview",
        signature: &[("messageId", "MailMessageId", true), ("index", "number", true)],
        run: preview_attachment,
    },
    // ---- batch thread actions --------------------------------------------
    command! {
        name: "mark_read", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: mark_read,
    },
    command! {
        name: "mark_unread", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: mark_unread,
    },
    command! {
        name: "star", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: star,
    },
    command! {
        name: "unstar", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: unstar,
    },
    command! {
        name: "archive", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: archive,
    },
    command! {
        name: "trash", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true)],
        run: trash,
    },
    command! {
        name: "delete_forever", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &DeleteForever| a.threads.iter().map(|t| t.to_string()).collect(),
        args: DeleteForever, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true), ("from", "MailboxId[]", true)],
        run: delete_forever,
    },
    // Every thread in a mailbox: one change with no ids, which the interface
    // reads as "reload the list and the counts", rather than thousands of ids.
    command! {
        name: "empty_mailbox", scope: Mail, effect: Write,
        change: Thread/Updated,
        args: EmptyMailbox, returns: "number",
        signature: &[("mailbox", "MailboxId", true)],
        run: empty_mailbox,
    },
    command! {
        name: "move_to_mailbox", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &MoveThreads| a.threads.iter().map(|t| t.to_string()).collect(),
        args: MoveThreads, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true), ("to", "MailboxId", true)],
        run: move_to_mailbox,
    },
    command! {
        name: "label", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &LabelThreads| a.threads.iter().map(|t| t.to_string()).collect(),
        args: LabelThreads, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true), ("label", "string", true)],
        run: label,
    },
    command! {
        name: "unlabel", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &LabelThreads| a.threads.iter().map(|t| t.to_string()).collect(),
        args: LabelThreads, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true), ("label", "string", true)],
        run: unlabel,
    },
    command! {
        name: "snooze", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &SnoozeThreads| a.threads.iter().map(|t| t.to_string()).collect(),
        args: SnoozeThreads, returns: "Op[]",
        signature: &[("threads", "ThreadId[]", true), ("until", "string", true)],
        run: snooze,
    },
    command! {
        name: "unsnooze", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &ThreadIds| a.threads.iter().map(|t| t.to_string()).collect(),
        args: ThreadIds, returns: "void",
        signature: &[("threads", "ThreadId[]", true)],
        run: unsnooze,
    },
    // ---- drafts -----------------------------------------------------------
    command! {
        name: "new_draft", scope: Mail, effect: Write,
        change: Draft/Created,
        args: NewDraft, returns: "Draft",
        signature: &[
            ("account", "AccountId", true),
            ("inReplyTo", "MailMessageId | null", false),
            ("forwardOf", "MailMessageId | null", false),
            ("replyAll", "boolean | null", false),
        ],
        run: new_draft,
    },
    command! {
        name: "save_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &SaveDraft| Some(a.draft.id.to_string()),
        args: SaveDraft, returns: "void",
        signature: &[("draft", "Draft", true)],
        run: save_draft,
    },
    command! {
        name: "discard_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &DraftRef| Some(a.id.to_string()),
        args: DraftRef, returns: "void",
        signature: &[("id", "DraftId", true)],
        run: discard_draft,
    },
    command! {
        name: "restore_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &DraftRef| Some(a.id.to_string()),
        args: DraftRef, returns: "void",
        signature: &[("id", "DraftId", true)],
        run: restore_draft,
    },
    command! {
        name: "edit_thread_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        args: ThreadDraftCopies, returns: "Draft",
        signature: &[("copies", "MailMessageId[]", true)],
        run: edit_thread_draft,
    },
    command! {
        name: "delete_thread_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &DeleteThreadDraft| a.draft.map(|d| d.to_string()),
        args: DeleteThreadDraft, returns: "void",
        signature: &[("draft", "DraftId", false), ("copies", "MailMessageId[]", true)],
        run: delete_thread_draft,
    },
    command! {
        name: "move_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &MoveDraft| Some(a.draft.id.to_string()),
        args: MoveDraft, returns: "Draft",
        signature: &[("draft", "Draft", true), ("account", "AccountId", true), ("identity", "string", true)],
        run: move_draft,
    },
    command! {
        name: "send_draft", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &SendDraft| Some(a.id.to_string()),
        args: SendDraft, returns: "Draft",
        signature: &[
            ("id", "DraftId", true),
            ("delaySeconds", "number | null", false),
            ("sendAt", "string | null", false),
        ],
        run: send_draft,
    },
    command! {
        name: "stop_send", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &UndoSend| Some(a.draft_id.to_string()),
        args: UndoSend, returns: "Draft",
        signature: &[("draftId", "DraftId", true)],
        run: stop_send,
    },
    command! {
        name: "undo_send", scope: Mail, effect: Write,
        change: Draft/Updated,
        id: |a: &UndoSend| Some(a.draft_id.to_string()),
        args: UndoSend, returns: "Draft",
        signature: &[("draftId", "DraftId", true)],
        run: undo_send,
    },
    command! {
        name: "list_drafts", scope: Mail, effect: Read,
        args: DraftsQuery, returns: "Draft[]",
        signature: &[("account", "AccountId", true)],
        run: list_drafts,
    },
    command! {
        name: "scheduled_sends", scope: Mail, effect: Read,
        args: ScheduledSendsQuery, returns: "ScheduledSend[]",
        signature: &[("account", "AccountId | null", false)],
        run: scheduled_sends,
    },
    command! {
        name: "outbox", scope: Mail, effect: Read,
        args: ScheduledSendsQuery, returns: "OutboxItem[]",
        signature: &[("account", "AccountId | null", false)],
        run: outbox,
    },
    // ---- calendar invitations ---------------------------------------------
    command! {
        name: "respond_to_invite", scope: Mail, effect: Write,
        args: RespondToInvite, returns: "void",
        // `response` is really `'accepted' | 'tentative' | 'declined'` on the
        // wire -- see `InviteResponse`'s own `Deserialize` -- but `gen-api.mjs`
        // resolves every identifier a signature string names against
        // `ui/src/lib/types.ts`, which this crate does not write to (see
        // `docs/plans/mail.md`'s phase 6 split of labour). `string` here is
        // what keeps codegen working without a named union type only the UI
        // side can add; nothing about validation changes; a bad value is
        // still refused by serde before this command's body ever runs.
        signature: &[
            ("messageId", "MailMessageId", true),
            ("response", "string", true),
            ("comment", "string | null", false),
        ],
        run: respond_to_invite,
    },
    // ---- categorisation and summaries --------------------------------------
    command! {
        name: "set_thread_category", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &SetThreadCategory| a.threads.iter().map(|t| t.to_string()).collect(),
        args: SetThreadCategory, returns: "void",
        signature: &[("threads", "ThreadId[]", true), ("category", "MailCategory", true)],
        run: set_thread_category,
    },
    command! {
        name: "set_sender_category", scope: Mail, effect: Write,
        change: Thread/Updated,
        args: SetSenderCategory, returns: "number",
        signature: &[("senders", "SenderRef[]", true), ("category", "MailCategory", true)],
        run: set_sender_category,
    },
    command! {
        name: "set_thread_priority", scope: Mail, effect: Write,
        change: Thread/Updated,
        ids: |a: &SetThreadPriority| a.threads.iter().map(|t| t.to_string()).collect(),
        args: SetThreadPriority, returns: "void",
        signature: &[("threads", "ThreadId[]", true), ("priority", "boolean", true)],
        run: set_thread_priority,
    },
    command! {
        name: "recategorize_mail", scope: Mail, effect: Write,
        args: RecategorizeMail, returns: "RecategorizeResult",
        signature: &[("account", "AccountId | null", false)],
        run: recategorize_mail,
    },
    command! {
        name: "summarize_thread", scope: Mail, effect: Read,
        args: SummarizeThreadArgs, returns: "ThreadSummary",
        signature: &[("id", "ThreadId", true)],
        run: summarize_thread,
    },
    // ---- what an agent did with mail ---------------------------------------
    command! {
        name: "mail_actions_by_origin", scope: Mail, effect: Read,
        args: MailActionsByOrigin, returns: "MailActionByOrigin[]",
        // `kind` is really `'mcp' | 'assistant' | 'routine'` on the wire --
        // see `AgentOriginKind`'s own `Deserialize` -- kept as `string` here
        // for the same `gen-api.mjs` reason `respond_to_invite`'s own
        // `response` field is above.
        signature: &[
            ("kind", "string", true),
            ("limit", "number | null", false),
            ("cursor", "string | null", false),
        ],
        run: mail_actions_by_origin,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::mail::{Address, PartRef};

    #[test]
    fn a_reply_goes_only_to_an_organiser_the_message_came_from() {
        let from = Address::new("Priya", "Priya@Example.com");
        // The same address, in another case, and a colleague on the same domain.
        assert!(
            refuse_a_reply_to_a_stranger(&from, &Address::new("", "priya@example.com")).is_ok()
        );
        assert!(refuse_a_reply_to_a_stranger(&from, &Address::new("", "room@example.com")).is_ok());
        // A free-mail domain is nobody's own: two Gmail users are strangers.
        let gmail = Address::new("", "someone@gmail.com");
        assert!(
            refuse_a_reply_to_a_stranger(&gmail, &Address::new("", "victim@gmail.com")).is_err()
        );
        assert!(
            refuse_a_reply_to_a_stranger(&gmail, &Address::new("", "SOMEONE@gmail.com")).is_ok()
        );
        let gmx = Address::new("", "a@gmx.de");
        assert!(refuse_a_reply_to_a_stranger(&gmx, &Address::new("", "b@gmx.net")).is_err());
        // A third party: refused, and both addresses are named.
        let err = refuse_a_reply_to_a_stranger(&from, &Address::new("", "victim@elsewhere.org"))
            .unwrap_err();
        let said = err.to_string();
        assert!(
            said.contains("victim@elsewhere.org") && said.contains("priya@example.com"),
            "{said}"
        );
        // No organiser at all is not a recipient.
        assert!(refuse_a_reply_to_a_stranger(&from, &Address::new("", "")).is_err());
        assert!(
            refuse_a_reply_to_a_stranger(&Address::new("", ""), &Address::new("", "a@b.c"))
                .is_err()
        );
    }

    fn part(filename: Option<&str>, mime: &str, cid: Option<&str>) -> PartRef {
        PartRef {
            cid: cid.map(str::to_string),
            filename: filename.map(str::to_string),
            mime_type: mime.to_string(),
            size: 4_100,
            blob: None,
            attached: false,
        }
    }

    fn listed(html: &str, parts: Vec<PartRef>) -> Vec<(usize, Option<String>)> {
        let message_id = jatayu_core::id::MailMessageId::new();
        let body = Body {
            message_id,
            html_sanitised: html.replace("MSG", &message_id.to_string()),
            text: String::new(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts,
            remote_images: Vec::new(),
        };
        attachments_of(&body).into_iter().map(|a| (a.index, a.filename)).collect()
    }

    /// Two chips reading "attachment", 4.1 KB and 17.5 KB, on an ordinary reply
    /// with a signature, was how this was found: its own two alternatives.
    #[test]
    fn a_messages_own_text_is_not_an_attachment() {
        let parts = vec![part(None, "text/plain", None), part(None, "text/html", None)];
        assert_eq!(listed("<p>Hi</p>", parts), vec![]);
    }

    #[test]
    fn a_picture_the_body_draws_is_not_an_attachment() {
        let html = r#"<img src="jatayu://mail/part/MSG/image001.png@a.b%3Cc">"#;
        // The same id as it is written into an address, and one that merely
        // starts alike.
        let cid = "image001.png@a.b<c";
        assert_eq!(listed(html, vec![part(Some("image001.png"), "image/png", Some(cid))]), vec![]);
        assert_eq!(
            listed(html, vec![part(Some("image.png"), "image/png", Some("image001.png@a.b"))]),
            vec![(0, Some("image.png".to_string()))],
        );
    }

    #[test]
    fn the_id_turning_up_in_the_words_is_not_a_reference() {
        let cid = Some("image001.png@x");
        for html in [
            "<p>see /part/somewhere image001.png@x and /image001.png@x</p>",
            // Another message's picture, quoted from it.
            r#"<img src="jatayu://mail/part/other-message/image001.png@x">"#,
        ] {
            assert_eq!(
                listed(html, vec![part(Some("logo.png"), "image/png", cid)]),
                vec![(0, Some("logo.png".to_string()))],
                "{html}",
            );
        }
    }

    /// Text that is not the body is a file, however it was sent. This was hidden,
    /// and flagged as an attachment with no way to reach it.
    #[test]
    fn nameless_text_that_is_not_the_body_is_an_attachment() {
        assert_eq!(listed("<p>Hi</p>", vec![part(None, "text/csv", None)]), vec![(0, None)]);
        let marked = PartRef { attached: true, ..part(None, "text/plain", None) };
        assert_eq!(listed("<p>Hi</p>", vec![marked]), vec![(0, None)], "marked as one");
    }

    #[test]
    fn a_nameless_picture_meant_for_the_body_is_not_an_attachment() {
        assert_eq!(listed("<p>Hi</p>", vec![part(None, "image/gif", Some("pixel@x"))]), vec![]);
    }

    #[test]
    fn a_signature_is_not_an_attachment() {
        let parts = vec![
            part(Some("signature.asc"), "application/pgp-signature", None),
            // Sent marked as an attachment, as every S/MIME message's is.
            PartRef {
                attached: true,
                ..part(Some("smime.p7s"), "application/pkcs7-signature", None)
            },
        ];
        assert_eq!(listed("<p>Hi</p>", parts), vec![]);
    }

    /// Their positions, not a count of what is listed: `mail::view::part` and
    /// `fetch_attachment` both look a part up by where it is in `Body::parts`.
    #[test]
    fn real_attachments_keep_their_place_in_the_parts() {
        let parts = vec![
            part(None, "text/plain", None),
            part(None, "text/html", None),
            part(Some("invoice.pdf"), "application/pdf", None),
            // Apple Mail gives an ordinary attachment a Content-ID.
            part(Some("photo.jpg"), "image/jpeg", Some("photo@x")),
            part(None, "application/octet-stream", None),
            part(Some("notes.txt"), "text/plain", None),
        ];
        assert_eq!(
            listed("<p>Hi</p>", parts),
            vec![
                (2, Some("invoice.pdf".to_string())),
                (3, Some("photo.jpg".to_string())),
                (4, None),
                (5, Some("notes.txt".to_string())),
            ],
        );
    }

    /// [`attachments_for`] trusts a message's own flag only for mail stored a
    /// week after the rule it records came in -- by when sync stored it (its
    /// id), not by its `Date`: a named inline part stored before then, which
    /// the flag never counted, still gets its chip however its sender dated
    /// it, and a message stored after it that says it has none is not opened.
    #[test]
    fn attachment_chips_trust_the_flag_only_for_mail_read_under_todays_rule() {
        use jatayu_core::packstore::PackRef;

        assert_eq!(ATTACHMENT_RULE_SINCE.to_string(), "2026-11-10T00:00:00Z");
        let (_dir, vault) = crate::mail::sync::wiring::tests::test_vault();
        let account = AccountId::new();
        let inbox = Mailbox::new(account, "INBOX", MailboxRole::Inbox);
        vault.save_mailbox(&inbox).unwrap();
        let stored = |date: &str, stored_at: &str, uid: u32| {
            let at: jiff::Timestamp = stored_at.parse().unwrap();
            let minted = uuid::Timestamp::from_unix(
                uuid::NoContext,
                u64::try_from(at.as_second()).unwrap(),
                0,
            );
            let id = MailMessageId(uuid::Uuid::new_v7(minted));
            let message = Message {
                id,
                account_id: account,
                thread_id: ThreadId::new(),
                message_id_header: format!("<{id}@chips.example>"),
                date: date.parse().unwrap(),
                from: Address::bare("sender@example.com"),
                to: Vec::new(),
                cc: Vec::new(),
                bcc: Vec::new(),
                reply_to: Vec::new(),
                subject: "photo".into(),
                snippet: String::new(),
                flags: Default::default(),
                labels: Vec::new(),
                has_attachments: false,
                size: 0,
                category: None,
                category_source: jatayu_core::mail::CategorySource::Rules,
                pack: PackRef {
                    account: account.to_string(),
                    pack: jatayu_core::id::PackId::new(),
                    offset: 0,
                    len: 0,
                },
                gmail: None,
                invite: None,
                unsubscribe: None,
            };
            let ingest = jatayu_core::store::mail::IngestMessage {
                message: message.clone(),
                mailbox: inbox.id,
                uid,
            };
            vault.ingest_mail(account, vec![ingest]).unwrap();
            // Apple Mail's way with an attachment: inline, named, with a
            // `Content-ID` nothing in the text refers to.
            vault
                .save_body(&Body {
                    message_id: id,
                    html_sanitised: String::new(),
                    text: String::new(),
                    quoted_ranges: Vec::new(),
                    signature_range: None,
                    parts: vec![PartRef {
                        cid: Some("photo-1".into()),
                        filename: Some("photo.jpg".into()),
                        mime_type: "image/jpeg".into(),
                        size: 10,
                        blob: None,
                        attached: false,
                    }],
                    remote_images: Vec::new(),
                })
                .unwrap();
            message
        };
        let older = stored("2026-10-01T09:00:00Z", "2026-10-01T09:05:00Z", 1);
        let newer = stored("2026-11-20T09:00:00Z", "2026-11-20T09:05:00Z", 2);
        // Stored before the rule, dated by its sender after it.
        let misdated = stored("2027-01-01T09:00:00Z", "2026-10-02T09:05:00Z", 3);
        assert_eq!(attachments_for(&vault, &older).len(), 1, "read from its body");
        assert!(attachments_for(&vault, &newer).is_empty(), "its flag is believed");
        assert_eq!(attachments_for(&vault, &misdated).len(), 1, "a Date is not when it was read");
    }

    #[test]
    fn check_label_refuses_line_breaks_and_other_control_characters() {
        assert!(check_label("Work").is_ok());
        assert!(check_label("Say \"Hi\" \\ to Bob").is_ok());
        for bad in ["x\r\nZ1 UID MOVE 1:* [Gmail]/Trash\r\nZ2", "a\nb", "a\rb", "a\0b", "", " "] {
            let refused = check_label(bad).unwrap_err();
            assert_eq!(refused.code, codes::INVALID, "{bad:?}");
        }
    }
}
