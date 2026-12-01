//! [`session::MailSession`](crate::session::MailSession), built on
//! [`async-imap`](https://docs.rs/async-imap) over `tokio-rustls`.
//!
//! Three things here are worth explaining before the rest of the file makes
//! sense.
//!
//! # Why `async-imap`, without QRESYNC
//!
//! `async-imap` does not speak RFC 7162's `QRESYNC`, which is the extension
//! that would let [`ImapSession::changes_since`] ask the server for exactly
//! what changed and get `VANISHED` ranges back instead of working them out.
//! It was chosen anyway — see `docs/plans/mail.md`'s "Decisions already
//! made" — because it is mature, it is what Delta Chat ships, and the seam
//! is [`crate::session::MailSession`], not this module: an `io-imap`
//! adapter, when that crate settles, drops in without the sync engine
//! noticing. Until then, [`ImapSession::changes_since`] gets the same
//! answer from cheaper parts: `SELECT (CONDSTORE)` at [`ImapSession::select`]
//! time, `UID FETCH 1:* (FLAGS) (CHANGEDSINCE …)` for what changed, and a
//! `UID SEARCH` diffed against the caller's own known-UID set for what
//! vanished. At the cadence a real mailbox changes — driven by `IDLE`, not
//! polled — the extra round trip this costs over `QRESYNC` is not one this
//! crate's speed budget (`docs/plans/mail.md`, "The speed budget") has ever
//! had to account for.
//!
//! # Getting `X-GM-THRID` out of a library that does not expose it
//!
//! `imap-proto` — the parser `async-imap` is built on — already understands
//! `X-GM-THRID`: it is `AttributeValue::GmailThrId` in
//! `imap_proto::types`. `async-imap`'s typed [`async_imap::types::Fetch`]
//! simply never grew an accessor for it (only `gmail_labels()` and
//! `gmail_msg_id()` did), and `Fetch`'s one constructor is private to that
//! crate, so there is no way to build one from a `X-GM-THRID` line by hand.
//!
//! The way out is that [`async_imap::Session::run_command`] and
//! [`async_imap::Session::read_response`] — the primitives the typed
//! methods are themselves built from — are both public. [`ImapSession::headers`]
//! uses them directly: it sends its own `UID FETCH … (… X-GM-THRID
//! X-GM-MSGID X-GM-LABELS)` and reads each untagged `FETCH` response's
//! `imap_proto::types::Response::Fetch(_, attrs)` itself, pulling
//! `GmailThrId` out of `attrs` along with everything else. [`ImapSession::raw`]
//! and [`ImapSession::append`] use the same pair of primitives for their own
//! reasons — see their docs — so this crate ends up with one small
//! "run a command, read responses until the tagged one" routine
//! ([`run_fetch_command`]) rather than three.
//!
//! # Gmail's doubly-escaped system labels
//!
//! `X-GM-LABELS` names a system label two different ways depending on
//! whether Gmail happens to quote it that round: `\Inbox` as a bare IMAP
//! flag atom, or `"\\Inbox"` as a quoted string -- observed, in practice,
//! for every system label this crate has seen (`\Inbox`, `\Important`,
//! `\Starred`, ...). `imap-proto`'s `quoted` parser
//! (`imap_proto::parser::core::quoted`) is built on `nom::bytes::escaped`,
//! whose own docs say plainly that it *recognises* an escaped span rather
//! than transforming it -- the backslash that escapes the literal one
//! inside the quotes survives into the parsed value unremoved. So the flag
//! form parses to `\Inbox` (one backslash, correct) and the quoted form
//! parses to `\\Inbox` (two, wrong) for what is, on the wire, the exact
//! same label.
//!
//! [`unescape_imap_quoted`] undoes exactly that -- `\\` to `\`, `\"` to
//! `"` -- and [`header_from_attrs`] runs every `X-GM-LABELS` entry through
//! it before anything downstream ever sees it. Safe to run unconditionally
//! over a flag-form label too: a bare `\Inbox` carries one backslash,
//! never a doubled one, so the function has nothing to collapse there and
//! hands it back unchanged. `jatayu_service::mail::sync::discovery` repairs
//! the mailbox rows this bug already minted under the wrong, doubled name
//! -- see that module's own docs for how.
//!
//! # TLS
//!
//! `rustls` 0.23 with the `ring` provider, matching the version this
//! workspace already pins for `jatayu-store-postgres` (see that crate's
//! `Cargo.lock` entry) so there is one `ring` in the binary. Trust is the
//! platform's own store via `rustls-platform-verifier`, the same choice
//! `jatayu-store-postgres` makes and for the same reason: a corporate
//! root already trusted for a work calendar or a work database is trusted
//! for work mail too, rather than a second, bundled root list
//! (`webpki-roots`) with its own update cadence to keep in step with.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use async_imap::Session as ImapLibSession;
use async_imap::error::Error as ImapLibError;
use futures::TryStreamExt;
use futures::stream;
use imap_proto::{
    AttributeValue, MailboxDatum, MessageSection, NameAttribute, Response as ImapResponse,
    ResponseCode, SectionPath, Status, UidSetMember,
};
use jiff::Timestamp;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;
use tokio::sync::watch;

use crate::session::{
    Capabilities, Changes, Credential, Flags, GmailMeta, IdleEvent, MailError, MailSession,
    MailboxState, RawStream, RemoteHeader, RemoteMailbox, Result, Role, SyncCursor, Uid, UidSet,
};

/// The stream type every [`ImapSession`] carries, after TLS: a plain
/// `TcpStream` for [`Security::StartTls`] is only ever seen inside
/// [`connect`], upgraded before an [`ImapSession`] is built, so the rest of
/// this module is written against one concrete type rather than generic
/// over the transport.
type TlsStream = tokio_rustls::client::TlsStream<TcpStream>;

/// How to reach the server: already encrypted, or plaintext upgraded with
/// `STARTTLS` before any credential crosses the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// Connect straight into TLS — port 993 for almost every provider.
    Tls,
    /// Connect in the clear and immediately issue `STARTTLS` — port 143.
    /// [`connect`] never sends a credential before this completes.
    StartTls,
}

/// Which certificate this connection is willing to trust — kept separate
/// from [`Security`], which is only about *when* TLS happens (before or
/// after `STARTTLS`), not which certificate is acceptable once it has.
#[derive(Clone, Copy)]
enum Verifier {
    /// The platform's own trust store, via `rustls-platform-verifier`.
    /// What [`connect`] always uses.
    Platform,
    /// Trust whatever certificate the server presents, without checking its
    /// chain or hostname. What [`connect_insecure_for_tests`] always uses,
    /// and the only place this variant is ever constructed.
    #[cfg(feature = "insecure-test-tls")]
    InsecureTestOnly,
}

/// The batch size for [`ImapSession::raw`]'s `BODY.PEEK[]` fetches.
///
/// Large enough that a hundred-thousand-message backfill is not a hundred
/// thousand round trips; small enough that a batch of full messages —
/// attachments and all — does not hold an unbounded amount of the mailbox
/// in memory at once while the pack-store writer on the other end of the
/// stream catches up.
const RAW_BATCH_SIZE: usize = 20;

/// The most a single raw batch is allowed to hold, by the sizes the server
/// declares. Twenty messages is a fair count and a poor bound: twenty
/// forwarded videos is a gigabyte held at once. A batch is closed as soon
/// as the next message would carry it past this, and a message bigger than
/// it goes alone -- it has to be held whole either way.
const RAW_BATCH_BYTES: u64 = 64 * 1024 * 1024;

/// How many uids [`ImapSession::raw`] asks the sizes of in one go, before
/// splitting them into batches. Sizes are a few bytes each, so this is large
/// enough that the extra question is a small fraction of the round trips.
const RAW_PROBE_SIZE: usize = 200;

/// Group `sizes` -- uids in order with their declared `RFC822.SIZE` -- into
/// batches of at most [`RAW_BATCH_SIZE`] messages and, unless one message is
/// bigger than that on its own, [`RAW_BATCH_BYTES`] in all.
fn plan_raw_batches(sizes: &[(Uid, u32)]) -> Vec<UidSet> {
    let mut out = Vec::new();
    let mut current: Vec<Uid> = Vec::new();
    let mut held = 0u64;
    for &(uid, size) in sizes {
        let size = u64::from(size);
        if !current.is_empty()
            && (current.len() >= RAW_BATCH_SIZE || held.saturating_add(size) > RAW_BATCH_BYTES)
        {
            out.push(current.drain(..).collect());
            held = 0;
        }
        current.push(uid);
        held = held.saturating_add(size);
    }
    if !current.is_empty() {
        out.push(current.into_iter().collect());
    }
    out
}

/// The batch size for [`ImapSession::changes_since`]'s non-`CONDSTORE`
/// flag refetch -- see that branch's own docs for why one `UID FETCH`
/// naming every known uid at once is not safe. A `FLAGS`-only fetch is far
/// smaller per uid than a header, so this could go higher than
/// `jatayu_service::mail::sync::passes::HEADER_BATCH_SIZE`'s own five
/// hundred, but there is no benefit to doing so and a shared order of
/// magnitude is easier to reason about than a bespoke one.
const FLAG_REFETCH_BATCH_SIZE: usize = 500;

/// How long an `IDLE` is allowed to sit before [`ImapSession::idle`] ends it
/// with `DONE` and starts another. RFC 2177 advises re-issuing well inside
/// thirty minutes to avoid a server-side inactivity timeout;
/// `async-imap`'s own advice is twenty-nine, and twenty-five leaves margin
/// for the round trip the re-issue itself takes.
const IDLE_REISSUE: Duration = Duration::from_secs(25 * 60);

/// How long [`connect`] has to reach the server, encrypt, sign in and read
/// `CAPABILITY` before it gives up with [`MailError::Network`] -- retryable,
/// and visible as the account's sync error. A sign-in that stalls instead
/// of failing (a server waiting on a reply this crate never sends) would
/// otherwise hold the account task at "connecting" forever, with the
/// account itself still reading as fine.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a connection may sit with nothing on it before the system asks
/// the server, below IMAP, whether it is still there; how often it asks again;
/// and how many unanswered asks end the connection. A connection holding
/// `IDLE` is silent for up to [`IDLE_REISSUE`] by design, and one whose far
/// end vanished -- a router that dropped its mapping, a server that went away
/// without saying so -- is silent the same way. Without these the system's
/// own defaults wait two hours before asking at all, and the account's mail
/// stops arriving for that long with nothing reading as wrong. With them a
/// dead connection is an error within a couple of minutes, and the account
/// task reconnects.
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_PROBES: u32 = 4;

/// Longest a command this side wrote may go unacknowledged by the server's
/// system before the connection is given up on (Linux's `TCP_USER_TIMEOUT`).
/// Keepalive only speaks for a quiet connection; this is the same promise for
/// one that sent `DONE` or a `FETCH` into a connection that is no longer
/// there, which otherwise retransmits for a quarter of an hour.
#[cfg(target_os = "linux")]
const UNACKNOWLEDGED_LIMIT: Duration = Duration::from_secs(90);

/// Longest starting or ending an `IDLE` may take: one short line each way.
/// A server that does not answer `DONE` in this long is not going to, and
/// the caller reconnects rather than waiting on it.
const IDLE_ROUND_TRIP: Duration = Duration::from_secs(30);

/// One live, authenticated IMAP connection: the [`crate::session::MailSession`]
/// implementation over `async-imap`.
///
/// `session` is an [`Option`] rather than a plain field because
/// [`async_imap::Session::idle`] takes the session *by value* and hands it
/// back on [`async_imap::extensions::idle::Handle::done`] — see
/// [`ImapSession::idle`]. Every other method takes it out with
/// [`ImapSession::session_mut`] and, in the ordinary run of things, never
/// sees it missing, because nothing else in this type gives it up and
/// [`ImapSession::idle`] itself only ever returns once the session is back
/// — see that method's own docs on why the caller feeding it a wake signal,
/// rather than racing the call outright, is what makes that promise good.
pub struct ImapSession {
    session: Option<ImapLibSession<TlsStream>>,
    capabilities: Capabilities,
    /// `SPECIAL-USE` (RFC 6154), checked once at connect time so
    /// [`ImapSession::mailboxes`] only asks `LIST` to `RETURN (SPECIAL-USE)`
    /// on a server that understands the modifier.
    special_use: bool,
    /// What [`ImapSession::select`] last returned, so
    /// [`ImapSession::changes_since`] can compare its cursor's
    /// `UIDVALIDITY` against the mailbox's current one without a further
    /// round trip.
    selected: Option<MailboxState>,
}

impl ImapSession {
    /// [`MailError::Network`], not [`MailError::Protocol`] — defence in
    /// depth, not the expected path. A caller that always lets
    /// [`ImapSession::idle`] finish before doing anything else should never
    /// actually see this: a missing session here means some future bug
    /// elsewhere gave up on the call early, and the closest honest answer
    /// this crate has for that is "no connection is available right now" —
    /// the same shape a dropped socket already reports — so the drain loop
    /// retries with backoff (see `is_retryable`) rather than permanently
    /// failing an op and reversing a person's own action over what is, from
    /// here, indistinguishable from an ordinary reconnect.
    fn missing_session() -> MailError {
        MailError::Network("no IMAP connection is available right now".into())
    }

    fn session_mut(&mut self) -> Result<&mut ImapLibSession<TlsStream>> {
        self.session.as_mut().ok_or_else(Self::missing_session)
    }

    fn take_session(&mut self) -> Result<ImapLibSession<TlsStream>> {
        self.session.take().ok_or_else(Self::missing_session)
    }

    /// The declared `RFC822.SIZE` of each of `uids` the server still has,
    /// in uid order. Cheap: a size is a number, not a message.
    async fn raw_sizes(&mut self, uids: &UidSet) -> Result<Vec<(Uid, u32)>> {
        let command = format!("UID FETCH {} (UID RFC822.SIZE)", uids.to_imap());
        let mut out = Vec::new();
        let session = self.session_mut()?;
        run_fetch_command(session, &command, |_seq, attrs| {
            let mut uid = None;
            let mut size = None;
            for attr in attrs {
                match attr {
                    AttributeValue::Uid(v) => uid = Some(*v),
                    AttributeValue::Rfc822Size(v) => size = Some(*v),
                    _ => {}
                }
            }
            if let (Some(uid), Some(size)) = (uid, size) {
                out.push((uid, size));
            }
        })
        .await?;
        out.sort_unstable_by_key(|&(uid, _)| uid);
        Ok(out)
    }

    async fn fetch_raw_batch(&mut self, batch: &UidSet) -> Result<Vec<(Uid, Vec<u8>)>> {
        let command = format!("UID FETCH {} (UID BODY.PEEK[])", batch.to_imap());
        let mut out = Vec::new();
        let session = self.session_mut()?;
        run_fetch_command(session, &command, |_seq, attrs| {
            let mut uid = None;
            let mut body = None;
            for attr in attrs {
                match attr {
                    AttributeValue::Uid(v) => uid = Some(*v),
                    AttributeValue::BodySection { section: None, data: Some(bytes), .. } => {
                        body = Some(bytes.as_ref().to_vec());
                    }
                    _ => {}
                }
            }
            if let (Some(uid), Some(body)) = (uid, body) {
                out.push((uid, body));
            }
        })
        .await?;
        Ok(out)
    }

    /// Create a mailbox, treating "it already exists" as success.
    ///
    /// Not part of [`MailSession`]: the sync engine never creates a
    /// mailbox — every one it touches already exists, named by the
    /// account's own [`MailSession::mailboxes`] — so this stays a small
    /// extra on the adapter itself, for account setup and for this crate's
    /// own integration tests (`tests/imap_dovecot.rs`), rather than a
    /// method every future adapter would have to implement for no caller.
    pub async fn create_mailbox(&mut self, name: &str) -> Result<()> {
        let session = self.session_mut()?;
        match session.create(name).await {
            Ok(()) => Ok(()),
            Err(ImapLibError::No(_)) => Ok(()),
            Err(e) => Err(classify(e)),
        }
    }
}

impl MailSession for ImapSession {
    async fn mailboxes(&mut self) -> Result<Vec<RemoteMailbox>> {
        let gmail = self.capabilities.gmail;
        let command = if self.special_use {
            "LIST \"\" \"*\" RETURN (SPECIAL-USE)"
        } else {
            "LIST \"\" \"*\""
        };
        let session = self.session_mut()?;
        let id = session.run_command(command).await.map_err(classify)?;
        let mut out = Vec::new();
        loop {
            let Some(resp) = session.read_response().await.map_err(classify_io)? else {
                return Err(MailError::Network("connection closed while listing mailboxes".into()));
            };
            match resp.parsed() {
                ImapResponse::Done { tag, status, code, information } if *tag == id => {
                    status_result(status, code.as_ref(), information.as_deref())
                        .map_err(classify)?;
                    break;
                }
                ImapResponse::MailboxData(MailboxDatum::List {
                    name_attributes,
                    delimiter,
                    name,
                }) => {
                    let role = role_from_attributes(name_attributes, name, gmail);
                    out.push(RemoteMailbox {
                        name: name.to_string(),
                        display_name: decode_mailbox_name_utf7(name),
                        delimiter: delimiter.as_deref().and_then(|d| d.chars().next()),
                        attributes: name_attributes.iter().map(name_attribute_to_string).collect(),
                        special_use: role,
                    });
                }
                _ => {}
            }
        }
        Ok(out)
    }

    async fn select(&mut self, mailbox: &str) -> Result<MailboxState> {
        let condstore = self.capabilities.condstore;
        let session = self.session_mut()?;
        let mbox = if condstore {
            session.select_condstore(mailbox).await
        } else {
            session.select(mailbox).await
        }
        .map_err(classify)?;
        let state = MailboxState {
            uidvalidity: mbox.uid_validity.unwrap_or(0),
            uidnext: mbox.uid_next.unwrap_or(0),
            highestmodseq: mbox.highest_modseq,
            exists: mbox.exists,
        };
        self.selected = Some(state);
        Ok(state)
    }

    async fn changes_since(&mut self, cursor: &SyncCursor, known_uids: &UidSet) -> Result<Changes> {
        let state = self
            .selected
            .ok_or_else(|| MailError::Protocol("changes_since called before select".into()))?;
        if state.uidvalidity != cursor.uidvalidity {
            return Ok(Changes { uidvalidity_reset: true, ..Changes::default() });
        }

        let condstore = self.capabilities.condstore;
        let session = self.session_mut()?;

        // What is on the server right now, diffed against what the caller
        // already has: this is the "UID SEARCH diff" the module docs
        // promise, standing in for QRESYNC's `VANISHED`.
        let mut present: std::collections::HashSet<Uid> =
            session.uid_search("ALL").await.map_err(classify)?;
        // No uids from a mailbox `SELECT` said holds mail is the server
        // stumbling, not every message gone: taken at its word, everything
        // known here was dropped and fetched again the next pass, stored a
        // second time where another mailbox held the same message (Gmail's
        // Sent beside All Mail). Asked once more, then left to the next pass.
        if listing_stumbled(&present, state.exists, known_uids) {
            present = session.uid_search("ALL").await.map_err(classify)?;
            if listing_stumbled(&present, state.exists, known_uids) {
                return Err(MailError::Network(format!(
                    "the server listed none of the {} messages it says this mailbox holds",
                    state.exists
                )));
            }
        }
        let present: UidSet = present.into_iter().collect();
        let mut new_uids = UidSet::new();
        for uid in present.iter() {
            if !known_uids.contains(uid) {
                new_uids.insert(uid);
            }
        }
        let mut vanished = UidSet::new();
        for uid in known_uids.iter() {
            if !present.contains(uid) {
                vanished.insert(uid);
            }
        }

        let mut flag_changes = Vec::new();
        if condstore {
            // `CHANGEDSINCE` only has something to compare against once a
            // modseq has been seen; on a mailbox's first sync there is
            // nothing to report here yet -- every message is `new_uids`,
            // and its flags arrive with its header.
            if let Some(modseq) = cursor.highestmodseq {
                flag_changes = flags_changed_since(session, modseq).await?;
            }
        } else if !known_uids.is_empty() {
            // No CONDSTORE: there is no cheap "what changed" question to
            // ask, so this asks the expensive one instead -- current flags
            // for every UID the caller already knows -- and the caller
            // reconciles. `modseq` is `None` throughout, as documented on
            // `Changes::flag_changes`.
            //
            // Batched, the same way `headers`/`raw` already are, rather
            // than one `UID FETCH` naming every known uid on a single
            // line: a mailbox with tens of thousands of non-contiguous
            // uids (heavy deletion over time, or a resumed reset re-uses
            // this same fallback while it warms back up) can build a
            // sequence-set literal past a server's own line limit --
            // Dovecot's default is 64 KB -- which comes back as a `BAD`
            // this crate classifies as permanent, stalling the mailbox for
            // good rather than merely being slow.
            for batch in known_uids.chunks(FLAG_REFETCH_BATCH_SIZE) {
                let command = format!("UID FETCH {} (FLAGS)", batch.to_imap());
                run_fetch_command(session, &command, |_seq, attrs| {
                    if let Some((uid, flags, _)) = flags_from_attrs(attrs) {
                        flag_changes.push((uid, flags, None));
                    }
                })
                .await?;
            }
        }

        Ok(Changes { new_uids, flag_changes, vanished, uidvalidity_reset: false })
    }

    /// The `CHANGEDSINCE` half of [`Self::changes_since`] without its `UID
    /// SEARCH ALL`. Without `CONDSTORE`, or a modseq to ask from, there is no
    /// cheaper question, and the whole of `changes_since` answers instead.
    async fn flag_changes_since(
        &mut self,
        cursor: &SyncCursor,
        known_uids: &UidSet,
    ) -> Result<Vec<(Uid, Flags, Option<u64>)>> {
        let (true, Some(modseq)) = (self.capabilities.condstore, cursor.highestmodseq) else {
            return Ok(self.changes_since(cursor, known_uids).await?.flag_changes);
        };
        let state = self
            .selected
            .ok_or_else(|| MailError::Protocol("flag_changes_since called before select".into()))?;
        // As `changes_since` answers a reset: nothing here means anything.
        if state.uidvalidity != cursor.uidvalidity {
            return Ok(Vec::new());
        }
        flags_changed_since(self.session_mut()?, modseq).await
    }

    async fn uids_from(&mut self, from: Uid) -> Result<UidSet> {
        let session = self.session_mut()?;
        let found: std::collections::HashSet<Uid> =
            session.uid_search(format!("UID {from}:*")).await.map_err(classify)?;
        // `from:*` with nothing at or above `from` still names the newest
        // message, since `*` is the highest uid there is: RFC 3501's "a range
        // in either order".
        Ok(found.into_iter().filter(|uid| *uid >= from).collect())
    }

    async fn headers(&mut self, uids: &UidSet) -> Result<Vec<RemoteHeader>> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let items = if self.capabilities.gmail {
            "UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER] X-GM-THRID X-GM-MSGID X-GM-LABELS"
        } else {
            "UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER]"
        };
        let command = format!("UID FETCH {} ({items})", uids.to_imap());
        let mut out = Vec::new();
        let session = self.session_mut()?;
        run_fetch_command(session, &command, |_seq, attrs| {
            if let Some(header) = header_from_attrs(attrs) {
                out.push(header);
            }
        })
        .await?;
        Ok(out)
    }

    /// The labels alone, about a hundred bytes a message: `UID`,
    /// `INTERNALDATE` (which [`header_from_attrs`] needs to accept a line)
    /// and the three `X-GM-` items, read through the same parse as
    /// [`Self::headers`], unescaping included, with no header section.
    async fn gmail_labels(&mut self, uids: &UidSet) -> Result<Vec<RemoteHeader>> {
        if !self.capabilities.gmail {
            return self.headers(uids).await;
        }
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let command = format!(
            "UID FETCH {} (UID INTERNALDATE X-GM-THRID X-GM-MSGID X-GM-LABELS)",
            uids.to_imap()
        );
        let mut out = Vec::new();
        let session = self.session_mut()?;
        run_fetch_command(session, &command, |_seq, attrs| {
            if let Some(header) = header_from_attrs(attrs) {
                out.push(header);
            }
        })
        .await?;
        Ok(out)
    }

    async fn raw(&mut self, uids: &UidSet) -> Result<RawStream<'_>> {
        // Sized before fetched, a group of uids at a time: how many messages
        // make a batch is the easy part; how big they are decides whether
        // twenty of them fit in memory at once. A server that says nothing
        // about sizes gets the plain count-sized batches it always did.
        let groups: VecDeque<UidSet> = uids.chunks(RAW_PROBE_SIZE).into_iter().collect();
        let state = (self, groups, VecDeque::<UidSet>::new(), VecDeque::<(Uid, Vec<u8>)>::new());
        let stream =
            stream::unfold(state, |(session, mut groups, mut batches, mut buffer)| async move {
                loop {
                    if let Some(item) = buffer.pop_front() {
                        return Some((Ok(item), (session, groups, batches, buffer)));
                    }
                    if let Some(batch) = batches.pop_front() {
                        match session.fetch_raw_batch(&batch).await {
                            Ok(items) => buffer.extend(items),
                            Err(e) => return Some((Err(e), (session, groups, batches, buffer))),
                        }
                        continue;
                    }
                    let group = groups.pop_front()?;
                    match session.raw_sizes(&group).await {
                        Ok(sizes) if !sizes.is_empty() => batches.extend(plan_raw_batches(&sizes)),
                        Ok(_) => batches.extend(group.chunks(RAW_BATCH_SIZE)),
                        Err(e) => return Some((Err(e), (session, groups, batches, buffer))),
                    }
                }
            });
        Ok(Box::pin(stream))
    }

    async fn store_flags(&mut self, uids: &UidSet, add: Flags, remove: Flags) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.to_imap();
        let session = self.session_mut()?;
        if let Some(list) = add.to_imap_list() {
            let command = format!("UID STORE {set} +FLAGS.SILENT {list}");
            run_fetch_command(session, &command, |_, _| {}).await?;
        }
        if let Some(list) = remove.to_imap_list() {
            let command = format!("UID STORE {set} -FLAGS.SILENT {list}");
            run_fetch_command(session, &command, |_, _| {}).await?;
        }
        Ok(())
    }

    async fn store_gmail_labels(
        &mut self,
        uids: &UidSet,
        add: &[String],
        remove: &[String],
    ) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.to_imap();
        // Both lists are quoted before either command goes out, so a refused
        // label in `remove` cannot leave `add` half applied.
        let add = if add.is_empty() { None } else { Some(gmail_label_list(add)?) };
        let remove = if remove.is_empty() { None } else { Some(gmail_label_list(remove)?) };
        let session = self.session_mut()?;
        if let Some(list) = add {
            let command = format!("UID STORE {set} +X-GM-LABELS.SILENT {list}");
            run_fetch_command(session, &command, |_, _| {}).await?;
        }
        if let Some(list) = remove {
            let command = format!("UID STORE {set} -X-GM-LABELS.SILENT {list}");
            run_fetch_command(session, &command, |_, _| {}).await?;
        }
        Ok(())
    }

    async fn move_to(&mut self, uids: &UidSet, mailbox: &str) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.to_imap();
        if self.capabilities.move_ {
            let session = self.session_mut()?;
            session.uid_mv(&set, mailbox).await.map_err(classify)?;
            return Ok(());
        }

        // No MOVE: copy, then delete the originals -- see `Self::delete`'s
        // own docs for exactly how that leaves a server without UIDPLUS.
        let session = self.session_mut()?;
        session.uid_copy(&set, mailbox).await.map_err(classify)?;
        self.delete(uids).await
    }

    async fn delete(&mut self, uids: &UidSet) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = uids.to_imap();
        let uidplus = self.capabilities.uidplus;
        let session = self.session_mut()?;
        run_fetch_command(
            session,
            &format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)"),
            |_, _| {},
        )
        .await?;
        if uidplus {
            session
                .uid_expunge(&set)
                .await
                .map_err(classify)?
                .try_collect::<Vec<_>>()
                .await
                .map_err(classify)?;
        }
        Ok(())
    }

    async fn expunge(&mut self) -> Result<()> {
        let session = self.session_mut()?;
        session
            .expunge()
            .await
            .map_err(classify)?
            .try_collect::<Vec<_>>()
            .await
            .map_err(classify)?;
        Ok(())
    }

    async fn append(&mut self, mailbox: &str, raw: &[u8], flags: Flags) -> Result<Option<Uid>> {
        let flags_part = flags.to_imap_list().map(|f| format!(" {f}")).unwrap_or_default();
        let command =
            format!("APPEND {}{flags_part} {{{}}}", quote_imap_string(mailbox)?, raw.len());
        let session = self.session_mut()?;

        let id = session.run_command(&command).await.map_err(classify)?;

        // RFC 3501 section 7.5: the server must ask for the literal with a
        // `+` continuation before this crate may write the message bytes.
        // async-imap's own typed `append` does the same wait but is not
        // used here — it does not read the tagged response's `code`, so it
        // cannot hand back the `APPENDUID` this method exists to return.
        //
        // Looped, like `run_fetch_command`, rather than reading exactly one
        // response: a legal untagged line can arrive before the
        // continuation (`* 4 EXISTS` from another client's own concurrent
        // append, `* OK [ALERT ...]`), and treating that as "not a
        // continuation" turned an ordinary interleaving into a permanent
        // `Protocol` error that reversed whatever the person was doing.
        loop {
            let Some(resp) = session.read_response().await.map_err(classify_io)? else {
                return Err(MailError::Network("connection closed during APPEND".into()));
            };
            match resp.parsed() {
                ImapResponse::Continue { .. } => break,
                ImapResponse::Done { tag, status, code, information } if *tag == id => {
                    status_result(status, code.as_ref(), information.as_deref())
                        .map_err(classify)?;
                    return Err(MailError::Protocol(
                        "the server accepted APPEND without asking for the message".into(),
                    ));
                }
                // An untagged line unrelated to this command's own
                // continuation -- safe to ignore, same as
                // `run_fetch_command`.
                _ => {}
            }
        }

        {
            let stream = session.get_mut();
            stream.write_all(raw).await.map_err(classify_io)?;
            stream.write_all(b"\r\n").await.map_err(classify_io)?;
            stream.flush().await.map_err(classify_io)?;
        }

        loop {
            let Some(resp) = session.read_response().await.map_err(classify_io)? else {
                return Err(MailError::Network("connection closed during APPEND".into()));
            };
            if let ImapResponse::Done { tag, status, code, information } = resp.parsed()
                && *tag == id
            {
                status_result(status, code.as_ref(), information.as_deref()).map_err(classify)?;
                return Ok(append_uid(code.as_ref()));
            }
        }
    }

    /// `UID SEARCH HEADER Message-ID "<message_id>"` in `mailbox` --
    /// `SELECT`ed first, since `SEARCH` acts on whatever mailbox is
    /// current. `HEADER` search is a substring match per RFC 3501, and
    /// [`crate::compose::build`]'s minted ids are random enough that a
    /// substring match against the bare id (no angle brackets -- those are
    /// the wire encoding, not part of the id this crate compares against)
    /// is as exact as a full match would be. The first hit is returned when
    /// more than one somehow matches; recovering from a stranded `Send` --
    /// the one caller of this method -- only ever needs to know "is it
    /// there at all".
    async fn search_message_id(&mut self, mailbox: &str, message_id: &str) -> Result<Option<Uid>> {
        self.select(mailbox).await?;
        let session = self.session_mut()?;
        // Escaped the same way `quote_imap_string` escapes a mailbox name --
        // `message_id` is this crate's own minted id (see
        // `crate::compose::build`) today, so there is no live exploit, but
        // an unescaped interpolation into a quoted IMAP string is exactly
        // the shape that stops being safe the moment anything else ever
        // calls this with a value it did not mint itself.
        let query = format!("HEADER Message-ID {}", quote_imap_string(message_id)?);
        let found: std::collections::HashSet<Uid> =
            session.uid_search(&query).await.map_err(classify)?;
        Ok(found.into_iter().next())
    }

    async fn idle(&mut self, mut stop: watch::Receiver<()>) -> Result<IdleEvent> {
        if !self.capabilities.idle {
            return Err(MailError::Unsupported("IDLE"));
        }
        loop {
            let session = self.take_session()?;
            let mut handle = session.idle();
            within_idle_round_trip("start", handle.init()).await?;
            // `_interrupt` (async-imap's own `stop_token::StopSource`) is
            // kept alive, unused otherwise, for exactly as long as `wait`
            // is polled below; this method's own stop signal is the `stop`
            // channel, raced against `wait` with `select!`, not this token.
            let (wait, _interrupt) = handle.wait_with_timeout(IDLE_REISSUE);
            tokio::select! {
                res = wait => {
                    // `handle.done()` runs -- and, on success, is stored
                    // back into `self.session` -- *before* `res`'s own
                    // error (if any) is allowed to return early. The
                    // previous order asked `?` on `res` first, which on an
                    // errored `wait` returned straight out of this
                    // `select!` arm with `handle` still holding the only
                    // copy of the connection; dropping it there closed the
                    // socket and left `self.session` `None`, leaking one
                    // connection per idle failure and forcing the next
                    // call to reconnect from scratch. See this method's
                    // own regression test.
                    let done = within_idle_round_trip("end", handle.done()).await;
                    match done {
                        Ok(session) => self.session = Some(session),
                        Err(e) => return Err(e),
                    }
                    let outcome = res.map_err(classify)?;
                    use async_imap::extensions::idle::IdleResponse;
                    match outcome {
                        IdleResponse::Timeout | IdleResponse::ManualInterrupt => continue,
                        IdleResponse::NewData(_) => return Ok(IdleEvent::Activity),
                    }
                }
                _ = stop.changed() => {
                    self.session = Some(within_idle_round_trip("end", handle.done()).await?);
                    return Ok(IdleEvent::Stopped);
                }
            }
        }
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }
}

/// Start or end an `IDLE` within [`IDLE_ROUND_TRIP`], or say the connection is
/// gone. A connection whose `DONE` was never answered is dropped with the
/// call, which leaves the session empty -- read as [`MailError::Network`] by
/// the next command, and reconnected from.
async fn within_idle_round_trip<T>(
    which: &str,
    step: impl Future<Output = std::result::Result<T, ImapLibError>>,
) -> Result<T> {
    tokio::time::timeout(IDLE_ROUND_TRIP, step)
        .await
        .map_err(|_| {
            MailError::Network(format!(
                "the server did not answer the {which} of IDLE within {} seconds",
                IDLE_ROUND_TRIP.as_secs()
            ))
        })?
        .map_err(classify)
}

/// Turn on the system's checks for a connection whose far end has gone --
/// see [`KEEPALIVE_IDLE`] and [`UNACKNOWLEDGED_LIMIT`]. A system that refuses
/// them leaves the connection as it would have been without them, so a
/// refusal is logged and nothing more.
fn notice_when_dead(tcp: &TcpStream) {
    let socket = socket2::SockRef::from(tcp);
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(KEEPALIVE_IDLE)
        .with_interval(KEEPALIVE_INTERVAL)
        .with_retries(KEEPALIVE_PROBES);
    if let Err(e) = socket.set_tcp_keepalive(&keepalive) {
        tracing::debug!(error = %e, "could not turn on keepalive for a mail connection");
    }
    #[cfg(target_os = "linux")]
    if let Err(e) = socket.set_tcp_user_timeout(Some(UNACKNOWLEDGED_LIMIT)) {
        tracing::debug!(error = %e, "could not limit unacknowledged writes on a mail connection");
    }
}

/// Open a connection, authenticate, and read `CAPABILITY`.
///
/// Never sends `credential` before the connection is encrypted: for
/// [`Security::StartTls`] the `STARTTLS` command completes and the stream
/// is rewrapped before `LOGIN` or `AUTHENTICATE` is written.
///
/// Trusts the platform's own certificate store — see the module docs. For
/// a server whose certificate nothing has been told to trust, such as
/// `make test-imap`'s throwaway Dovecot, see [`connect_insecure_for_tests`].
pub async fn connect(
    host: &str,
    port: u16,
    security: Security,
    credential: Credential,
) -> Result<ImapSession> {
    connect_with(host, port, security, credential, Verifier::Platform).await
}

/// Did `UID SEARCH ALL` answer with nothing for a mailbox that `SELECT` said
/// holds `exists` messages, some of which this client already knows? That is
/// the server stumbling, not every message gone -- see `changes_since`.
fn listing_stumbled(present: &std::collections::HashSet<Uid>, exists: u32, known: &UidSet) -> bool {
    present.is_empty() && exists > 0 && !known.is_empty()
}

/// As [`connect`], but trusts whatever certificate the server presents,
/// without checking its chain or hostname.
///
/// Exists for exactly one caller: `make test-imap`'s throwaway Dovecot
/// container (see `crates/jatayu-mail/tests/imap_dovecot.rs`), which
/// presents a self-signed certificate nothing on a test machine has been
/// told to trust. Behind a Cargo feature that defaults off and that no
/// normal build enables, so this function does not exist in a binary that
/// was not deliberately built for it.
#[cfg(feature = "insecure-test-tls")]
pub async fn connect_insecure_for_tests(
    host: &str,
    port: u16,
    security: Security,
    credential: Credential,
) -> Result<ImapSession> {
    connect_with(host, port, security, credential, Verifier::InsecureTestOnly).await
}

async fn connect_with(
    host: &str,
    port: u16,
    security: Security,
    credential: Credential,
    verifier: Verifier,
) -> Result<ImapSession> {
    tokio::time::timeout(CONNECT_TIMEOUT, open(host, port, security, credential, verifier))
        .await
        .map_err(|_| {
            MailError::Network(format!(
                "{host} did not finish signing in within {} seconds",
                CONNECT_TIMEOUT.as_secs()
            ))
        })?
}

/// Whether `ip` is on this computer or a private network: loopback,
/// unspecified, private, link-local, shared (CGNAT, which holds a tailnet's
/// `100.64.0.0/10`) and unique-local addresses, and an IPv4 address carried
/// inside an IPv6 one. The address-side half of the check the service makes
/// on what a person typed; see [`reach_public_only`].
fn is_inward(ip: std::net::IpAddr) -> bool {
    // An IPv4 address written inside an IPv6 one -- `::ffff:a.b.c.d`, the
    // old `::a.b.c.d`, NAT64's `64:ff9b::/96` and 6to4's `2002::/16` -- is
    // judged as the IPv4 address it names.
    if let std::net::IpAddr::V6(v6) = ip {
        let s = v6.segments();
        let low = |a: u16, b: u16| {
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(
                (a >> 8) as u8,
                (a & 0xff) as u8,
                (b >> 8) as u8,
                (b & 0xff) as u8,
            ))
        };
        if s[..5] == [0; 5] && s[5] == 0xffff {
            return is_inward(low(s[6], s[7]));
        }
        if s[..6] == [0; 6] && s[6..] != [0, 0] && s[6..] != [0, 1] {
            return is_inward(low(s[6], s[7]));
        }
        if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0; 4] {
            return is_inward(low(s[6], s[7]));
        }
        if s[0] == 0x2002 {
            return is_inward(low(s[1], s[2]));
        }
    }
    // The same ranges as `jatayu_service::http::is_forbidden_address` (this
    // crate cannot depend on the service): 0.0.0.0/8, 192.0.0.0/24,
    // 198.18.0.0/15 and 224.0.0.0/3 beyond what the standard predicates and
    // the app's "says it is home" list cover.
    let reserved = match ip {
        std::net::IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 0
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (18..=19).contains(&o[1]))
                || o[0] >= 224
        }
        std::net::IpAddr::V6(v6) => {
            let s0 = v6.segments()[0];
            s0 & 0xff00 == 0xff00 || (s0 == 0x0064 && v6.segments()[1] == 0xff9b)
        }
    };
    reserved
        || ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        // Same list the app uses for "a name that says it is home".
        || jatayu_core::chat::is_private_network_host(&ip.to_string())
}

/// Resolve `host`, and on a server holding several people refuse it if any
/// answer is on the server's own network; hand back the addresses to connect
/// to, which are the ones that were checked.
///
/// The service refuses a typed host that *says* it is private, but a public
/// name can resolve inward, and a person's mail server is reached from the
/// server's own network. Done here, in the connector, so that the address
/// that was checked is the address connected to (no second lookup for a
/// rebinding answer to change). A personal installation connects as it
/// always did.
pub(crate) async fn reach_public_only(host: &str, port: u16) -> Result<Vec<std::net::SocketAddr>> {
    let found: Vec<std::net::SocketAddr> =
        tokio::net::lookup_host((host, port)).await.map_err(classify_io)?.collect();
    if jatayu_core::host::is_multi_user() && found.iter().any(|a| is_inward(a.ip())) {
        return Err(MailError::Protocol(
            "this server is shared, so it cannot connect to an address on its own network; \
             use a server on the internet"
                .into(),
        ));
    }
    Ok(found)
}

async fn open(
    host: &str,
    port: u16,
    security: Security,
    credential: Credential,
    verifier: Verifier,
) -> Result<ImapSession> {
    let tcp = if jatayu_core::host::is_multi_user() {
        let addrs = reach_public_only(host, port).await?;
        TcpStream::connect(&addrs[..]).await.map_err(classify_io)?
    } else {
        TcpStream::connect((host, port)).await.map_err(classify_io)?
    };
    notice_when_dead(&tcp);

    let mut session = match security {
        Security::Tls => {
            let tls = tls_connect(host, tcp, verifier).await?;
            let mut client = async_imap::Client::new(tls);
            read_greeting(&mut client).await?;
            authenticate(client, credential).await?
        }
        Security::StartTls => {
            let mut client = async_imap::Client::new(tcp);
            read_greeting(&mut client).await?;
            client.run_command_and_check_ok("STARTTLS", None).await.map_err(classify)?;
            let tcp = client.into_inner();
            let tls = tls_connect(host, tcp, verifier).await?;
            let client = async_imap::Client::new(tls);
            authenticate(client, credential).await?
        }
    };

    let raw_caps = session.capabilities().await.map_err(classify)?;
    let capabilities = capabilities_from(&raw_caps);
    let special_use = raw_caps.has_str("SPECIAL-USE");
    let enable = raw_caps.has_str("ENABLE");
    drop(raw_caps);

    if wants_enable_condstore(capabilities.condstore, enable) {
        // A `BAD`/`NO` answer here is not fatal: `CONDSTORE` itself was
        // already advertised in `CAPABILITY`, and RFC 7162 §4 lets a client
        // reach the same state through `SELECT (CONDSTORE)` (already what
        // `ImapSession::select` sends when `capabilities.condstore` is set)
        // without `ENABLE` ever having succeeded. A server that lets
        // `CONDSTORE` slip into its capability list without also honouring
        // `ENABLE` for it -- the bug this guards against -- would otherwise
        // fail every connection outright over a command this crate never
        // strictly needed to send.
        if let Err(e) = session.run_command_and_check_ok("ENABLE CONDSTORE").await {
            tracing::warn!(
                error = %classify(e),
                "the server refused ENABLE CONDSTORE; continuing without it"
            );
        }
    }

    Ok(ImapSession { session: Some(session), capabilities, special_use, selected: None })
}

async fn tls_connect(host: &str, tcp: TcpStream, verifier: Verifier) -> Result<TlsStream> {
    let config = tls_config(verifier);
    let connector = tokio_rustls::TlsConnector::from(config);
    let server_name = rustls::pki_types::ServerName::try_from(host.to_string())
        .map_err(|_| MailError::Protocol(format!("{host:?} is not a valid TLS server name")))?;
    connector.connect(server_name, tcp).await.map_err(classify_io)
}

/// Build the `rustls::ClientConfig` for `verifier`.
///
/// An explicit `ring` crypto provider, not the process default -- this
/// process may already carry another rustls user, and two providers in one
/// binary makes "the default" ambiguous enough to panic at connect time.
/// Naming one here cannot be ambiguous. Mirrors
/// `jatayu_store_postgres::tls`, which makes the same choice for the same
/// reason.
fn tls_config(verifier: Verifier) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .expect("the ring provider supports rustls's default protocol versions");

    match verifier {
        Verifier::Platform => Arc::new(
            builder
                .with_platform_verifier()
                .expect("the platform verifier accepts the ring provider")
                .with_no_client_auth(),
        ),
        #[cfg(feature = "insecure-test-tls")]
        Verifier::InsecureTestOnly => Arc::new(
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(
                    insecure_test_tls::NoServerVerification(provider),
                ))
                .with_no_client_auth(),
        ),
    }
}

/// A certificate verifier that accepts anything, for `Security::InsecureTestTls`.
///
/// Kept in its own module, gated by the same `insecure-test-tls` feature as
/// the variant that uses it, so a `grep` for the feature name finds the
/// whole blast radius in one place.
#[cfg(feature = "insecure-test-tls")]
mod insecure_test_tls {
    use std::sync::Arc;

    use rustls::DigitallySignedStruct;
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::CryptoProvider;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

    #[derive(Debug)]
    pub(super) struct NoServerVerification(pub(super) Arc<CryptoProvider>);

    impl ServerCertVerifier for NoServerVerification {
        fn verify_server_cert(
            &self,
            _end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> std::result::Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(
                message,
                cert,
                dss,
                &self.0.signature_verification_algorithms,
            )
        }

        fn verify_tls13_signature(
            &self,
            message: &[u8],
            cert: &CertificateDer<'_>,
            dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(
                message,
                cert,
                dss,
                &self.0.signature_verification_algorithms,
            )
        }

        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            self.0.signature_verification_algorithms.supported_schemes()
        }
    }
}

/// Read the server's untagged greeting, which `async_imap::Client::new` leaves
/// unread.
///
/// `LOGIN` never noticed: it reads past untagged lines to its own tagged
/// reply. `AUTHENTICATE` does not. Its handshake takes the first line it
/// reads as the server's answer, so with the greeting still waiting it takes
/// the greeting, then waits for a tagged reply while the server waits for
/// the `XOAUTH2` response to its `+` -- and neither side ever speaks again.
/// That is how every Google and Microsoft account stalled at "connecting".
async fn read_greeting<T>(client: &mut async_imap::Client<T>) -> Result<()>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match client.read_response().await.map_err(classify_io)? {
        Some(_) => Ok(()),
        None => Err(MailError::Network("the server closed the connection before greeting".into())),
    }
}

/// Log in with `credential`, consuming `client` either way — on failure the
/// `Client` `async-imap` hands back for a retry is dropped, because nothing
/// in this crate retries a login with the same credential.
async fn authenticate<T>(
    client: async_imap::Client<T>,
    credential: Credential,
) -> Result<ImapLibSession<T>>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + std::fmt::Debug + Send,
{
    match credential {
        Credential::Password { user, pass } => {
            client.login(&user, pass.as_str()).await.map_err(|(e, _)| classify_auth(e))
        }
        Credential::XOAuth2 { user, access_token } => {
            let authenticator =
                XOAuth2Authenticator { user, access_token: access_token.to_string(), sent: false };
            client.authenticate("XOAUTH2", authenticator).await.map_err(|(e, _)| classify_auth(e))
        }
    }
}

/// SASL `XOAUTH2` (Google's and Microsoft's OAuth bridge for IMAP): one
/// challenge-response round trip, base64-encoded by `async-imap` itself —
/// see [`async_imap::Authenticator`].
///
/// `sent` matters: on a rejected token the server does not just say `NO`,
/// it sends a *second* challenge (a JSON error payload) and RFC 7628
/// requires the client to answer it with an empty response before the
/// exchange can end in failure. Answering it with the credential again, as
/// a naïve `process` would, leaves the exchange stuck.
struct XOAuth2Authenticator {
    user: String,
    access_token: String,
    sent: bool,
}

impl async_imap::Authenticator for XOAuth2Authenticator {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> String {
        if self.sent {
            String::new()
        } else {
            self.sent = true;
            format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.access_token)
        }
    }
}

/// Send `command`, call `on_fetch` for every untagged `FETCH` response, and
/// return once the tagged completion arrives. See the module docs for why
/// this exists instead of [`async_imap::Session::uid_fetch`].
async fn run_fetch_command(
    session: &mut ImapLibSession<TlsStream>,
    command: &str,
    mut on_fetch: impl FnMut(u32, &[AttributeValue<'_>]),
) -> Result<()> {
    let id = session.run_command(command).await.map_err(classify)?;
    loop {
        let Some(resp) = session.read_response().await.map_err(classify_io)? else {
            return Err(MailError::Network("connection closed mid-command".into()));
        };
        match resp.parsed() {
            ImapResponse::Done { tag, status, code, information } if *tag == id => {
                status_result(status, code.as_ref(), information.as_deref()).map_err(classify)?;
                return Ok(());
            }
            ImapResponse::Fetch(seq, attrs) => on_fetch(*seq, attrs),
            // Anything else -- EXISTS, EXPUNGE, an unrelated unsolicited
            // line -- is safe to ignore here: the next `changes_since`
            // picks up whatever it implied.
            _ => {}
        }
    }
}

/// `UID FETCH 1:* (FLAGS) (CHANGEDSINCE modseq)`: every message in the
/// selected mailbox whose flags (or, on Gmail, labels) moved past `modseq`,
/// with its flags as they are now.
async fn flags_changed_since(
    session: &mut ImapLibSession<TlsStream>,
    modseq: u64,
) -> Result<Vec<(Uid, Flags, Option<u64>)>> {
    let command = format!("UID FETCH 1:* (FLAGS) (CHANGEDSINCE {modseq})");
    let mut flag_changes = Vec::new();
    run_fetch_command(session, &command, |_seq, attrs| {
        if let Some(change) = flags_from_attrs(attrs) {
            flag_changes.push(change);
        }
    })
    .await?;
    Ok(flag_changes)
}

/// Undo IMAP quoted-string escaping (RFC 3501 §9's `quoted` production):
/// `\\` to `\`, `\"` to `"`. See the module docs' "Gmail's doubly-escaped
/// system labels" for why this exists — `imap-proto`'s own `quoted` parser
/// hands back the raw bytes between the quotes, escape sequences intact,
/// rather than performing this itself.
///
/// Only a doubled backslash or an escaped quote is ever collapsed; a lone
/// backslash with no `\` or `"` immediately after it is left exactly as it
/// stands. That is what makes this safe to call on *every* Gmail label
/// unconditionally, including one that arrived as a bare flag atom
/// (`\Inbox`, never quoted, never escaped in the first place) rather than
/// a quoted string: a flag-form label's one leading backslash is never
/// followed by a second `\` or a `"`, so it falls straight through
/// unchanged.
pub fn unescape_imap_quoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('\\') | Some('"')) {
            // Safe to `unwrap`: `peek` just proved the next char exists.
            out.push(chars.next().unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

fn header_from_attrs(attrs: &[AttributeValue<'_>]) -> Option<RemoteHeader> {
    let mut uid = None;
    let mut flags = Flags::NONE;
    let mut internal_date = None;
    let mut size = None;
    let mut header = None;
    let mut thrid = None;
    let mut msgid = None;
    let mut labels = None;

    for attr in attrs {
        match attr {
            AttributeValue::Uid(v) => uid = Some(*v),
            AttributeValue::Flags(v) => flags = Flags::from_imap(v.iter().map(|s| s.as_ref())),
            AttributeValue::InternalDate(v) => internal_date = parse_internal_date(v),
            AttributeValue::Rfc822Size(v) => size = Some(*v),
            AttributeValue::BodySection {
                section: Some(SectionPath::Full(MessageSection::Header)),
                data: Some(bytes),
                ..
            } => header = Some(bytes.as_ref().to_vec()),
            AttributeValue::GmailThrId(v) => thrid = Some(*v),
            AttributeValue::GmailMsgId(v) => msgid = Some(*v),
            AttributeValue::GmailLabels(v) => {
                labels = Some(v.iter().map(|s| unescape_imap_quoted(s)).collect())
            }
            _ => {}
        }
    }

    let gmail = match (thrid, msgid) {
        (Some(thrid), Some(msgid)) => {
            Some(GmailMeta { thrid, msgid, labels: labels.unwrap_or_default() })
        }
        _ => None,
    };

    Some(RemoteHeader {
        uid: uid?,
        flags,
        internal_date: internal_date?,
        size: size.unwrap_or(0),
        gmail,
        header: header.unwrap_or_default(),
    })
}

fn flags_from_attrs(attrs: &[AttributeValue<'_>]) -> Option<(Uid, Flags, Option<u64>)> {
    let mut uid = None;
    let mut flags = Flags::NONE;
    let mut modseq = None;
    for attr in attrs {
        match attr {
            AttributeValue::Uid(v) => uid = Some(*v),
            AttributeValue::Flags(v) => flags = Flags::from_imap(v.iter().map(|s| s.as_ref())),
            AttributeValue::ModSeq(v) => modseq = Some(*v),
            _ => {}
        }
    }
    uid.map(|uid| (uid, flags, modseq))
}

/// `INTERNALDATE`'s wire format, RFC 3501 section 9: `"14-Sep-2026
/// 09:30:00 +0000"`.
fn parse_internal_date(raw: &str) -> Option<Timestamp> {
    jiff::fmt::strtime::parse("%d-%b-%Y %H:%M:%S %z", raw).ok()?.to_timestamp().ok()
}

fn append_uid(code: Option<&ResponseCode<'_>>) -> Option<Uid> {
    match code {
        Some(ResponseCode::AppendUid(_uidvalidity, members)) => members.first().map(|m| match m {
            UidSetMember::Uid(u) => *u,
            UidSetMember::UidRange(r) => *r.start(),
        }),
        _ => None,
    }
}

/// Whether connect-time setup should send `ENABLE CONDSTORE` at all --
/// only when the server both offers `CONDSTORE` (RFC 7162) and advertises
/// `ENABLE` (RFC 5161) to send it through. A server that has one without
/// the other is not asked for a command it never offered: a `CONDSTORE`
/// server with no `ENABLE` still works, since `ImapSession::select` reaches
/// the same state with `SELECT (CONDSTORE)` regardless of whether `ENABLE`
/// ever ran.
fn wants_enable_condstore(condstore: bool, enable: bool) -> bool {
    condstore && enable
}

fn capabilities_from(raw: &async_imap::types::Capabilities) -> Capabilities {
    Capabilities {
        condstore: raw.has_str("CONDSTORE"),
        qresync: raw.has_str("QRESYNC"),
        idle: raw.has_str("IDLE"),
        move_: raw.has_str("MOVE"),
        uidplus: raw.has_str("UIDPLUS"),
        gmail: raw.has_str("X-GM-EXT-1"),
        compress: raw.has_str("COMPRESS=DEFLATE"),
    }
}

/// What a mailbox is for: `SPECIAL-USE` first, then a name-based fallback
/// when the attribute was somehow missing -- Gmail's own English folder
/// names for a Gmail account, or, for any other server, the common English
/// names a server that predates RFC 6154 (`SPECIAL-USE`) still tends to
/// use.
///
/// Gmail folder rule (`docs/plans/mail.md`, "What the open questions were
/// settled as"): the sync engine that will be built on this trait fetches
/// `\All` instead of every labelled mailbox, so `Role::All` is the one this
/// function most needs to get right.
///
/// The non-Gmail fallback matters for the same reason `Role::Sent` matters
/// anywhere: [`crate::outbox`]'s own `append_sent_copy` reads a mailbox's
/// role to know where to file a sent copy, and a server with no
/// `SPECIAL-USE` and no attribute match at all would otherwise leave every
/// folder `Role::Other` -- silently never filing anything in Sent, on a
/// server old enough that this is exactly the kind of server most likely to
/// need it.
fn role_from_attributes(attrs: &[NameAttribute<'_>], name: &str, gmail: bool) -> Option<Role> {
    if name.eq_ignore_ascii_case("INBOX") {
        return Some(Role::Inbox);
    }
    for attr in attrs {
        let role = match attr {
            NameAttribute::Sent => Some(Role::Sent),
            NameAttribute::Drafts => Some(Role::Drafts),
            NameAttribute::Archive => Some(Role::Archive),
            NameAttribute::Trash => Some(Role::Trash),
            NameAttribute::Junk => Some(Role::Spam),
            NameAttribute::All => Some(Role::All),
            _ => None,
        };
        if role.is_some() {
            return role;
        }
    }
    if gmail { gmail_role_from_name(name) } else { role_from_common_name(name) }
}

/// A folder's role guessed from its own name alone, for a server that
/// advertises neither `SPECIAL-USE` (RFC 6154) nor `X-GM-EXT-1` -- checked
/// only once `SPECIAL-USE` itself found nothing, so a server that *does*
/// advertise it, and spells a folder differently from its own English
/// default, is never second-guessed. Case insensitive: a server spelling
/// `sent` is exactly as common as one spelling `Sent`.
fn role_from_common_name(name: &str) -> Option<Role> {
    const SENT: [&str; 3] = ["Sent", "Sent Items", "Sent Messages"];
    const DRAFTS: [&str; 1] = ["Drafts"];
    const TRASH: [&str; 3] = ["Trash", "Deleted Items", "Deleted Messages"];
    const SPAM: [&str; 2] = ["Junk", "Spam"];
    const ARCHIVE: [&str; 1] = ["Archive"];
    let one_of = |names: &[&str]| names.iter().any(|n| name.eq_ignore_ascii_case(n));
    if one_of(&SENT) {
        Some(Role::Sent)
    } else if one_of(&DRAFTS) {
        Some(Role::Drafts)
    } else if one_of(&TRASH) {
        Some(Role::Trash)
    } else if one_of(&SPAM) {
        Some(Role::Spam)
    } else if one_of(&ARCHIVE) {
        Some(Role::Archive)
    } else {
        None
    }
}

fn gmail_role_from_name(name: &str) -> Option<Role> {
    match name {
        "[Gmail]/All Mail" => Some(Role::All),
        "[Gmail]/Sent Mail" => Some(Role::Sent),
        "[Gmail]/Drafts" => Some(Role::Drafts),
        "[Gmail]/Spam" => Some(Role::Spam),
        "[Gmail]/Trash" => Some(Role::Trash),
        _ => None,
    }
}

fn name_attribute_to_string(attr: &NameAttribute<'_>) -> String {
    match attr {
        NameAttribute::NoInferiors => "\\Noinferiors".to_string(),
        NameAttribute::NoSelect => "\\Noselect".to_string(),
        NameAttribute::Marked => "\\Marked".to_string(),
        NameAttribute::Unmarked => "\\Unmarked".to_string(),
        NameAttribute::All => "\\All".to_string(),
        NameAttribute::Archive => "\\Archive".to_string(),
        NameAttribute::Drafts => "\\Drafts".to_string(),
        NameAttribute::Flagged => "\\Flagged".to_string(),
        NameAttribute::Junk => "\\Junk".to_string(),
        NameAttribute::Sent => "\\Sent".to_string(),
        NameAttribute::Trash => "\\Trash".to_string(),
        NameAttribute::Extension(s) => format!("\\{s}"),
        // `NameAttribute` is `#[non_exhaustive]`: imap-proto may add a name
        // attribute IANA registers after this was written. Render it rather
        // than fail to compile against a later 0.16.x.
        other => format!("{other:?}"),
    }
}

/// Decode a mailbox name out of RFC 3501 §5.1.3's modified UTF-7 -- what
/// `LIST` sends, and what neither `async-imap` nor `imap-proto` decodes on
/// this crate's behalf, so a German or Japanese folder would otherwise show
/// as `Gel&APY-schte Objekte` rather than `Gelöschte Objekte`. For display
/// only -- see [`RemoteMailbox::display_name`]'s own docs for why `name`
/// itself must stay the server's raw spelling for `SELECT`/`APPEND`.
///
/// Plain ASCII (everything outside a `&...-` run) decodes to itself
/// unchanged, so calling this on a name that never needed encoding at all
/// is always safe and always a no-op.
pub fn decode_mailbox_name_utf7(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'&' {
            // Every byte outside a shifted run is one of the printable
            // ASCII characters RFC 3501's mailbox-name grammar allows, so
            // this is exactly as safe as it looks even though `raw` was
            // read as UTF-8.
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        // `&-` is modified UTF-7's own escape for a literal `&`.
        if bytes.get(i + 1) == Some(&b'-') {
            out.push('&');
            i += 2;
            continue;
        }
        // A shifted run: modified base64 up to the first byte outside its
        // alphabet, which -- for a well-formed name -- is the `-`
        // terminator RFC 3501 asks for, consumed below rather than
        // rendered.
        let start = i + 1;
        let mut end = start;
        while end < bytes.len() && modified_base64_value(bytes[end]).is_some() {
            end += 1;
        }
        let units = decode_modified_base64(&bytes[start..end]);
        out.push_str(&String::from_utf16_lossy(&units));
        i = end;
        if bytes.get(i) == Some(&b'-') {
            i += 1;
        }
    }
    out
}

/// One character of modified UTF-7's own base64 alphabet (RFC 3501
/// §5.1.3): the standard alphabet with `,` in place of `/`, and no padding
/// character at all.
fn modified_base64_value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b',' => Some(63),
        _ => None,
    }
}

/// Modified base64 to UTF-16BE code units -- a hand-rolled 6-bit
/// accumulator rather than reaching for a `base64` dependency: nothing else
/// in this crate needs general base64, and the modified alphabet (`,` for
/// `/`, never padded) does not fit any alphabet a crate would already offer
/// unmodified. Trailing bits short of a full byte (there are at most four,
/// padding's whole job when it exists) are simply dropped, matching what
/// padding would have discarded anyway.
fn decode_modified_base64(chars: &[u8]) -> Vec<u16> {
    let mut bits: u32 = 0;
    let mut nbits: u32 = 0;
    let mut bytes = Vec::new();
    for &c in chars {
        let Some(v) = modified_base64_value(c) else { continue };
        bits = (bits << 6) | u32::from(v);
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            bytes.push(((bits >> nbits) & 0xFF) as u8);
        }
    }
    bytes.as_chunks::<2>().0.iter().map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect()
}

/// IMAP string-literal quoting, matching `async-imap`'s own private `quote!`
/// macro (backslash and double-quote escaped, wrapped in quotes), needed
/// everywhere a command is built by hand rather than through a typed
/// method: [`ImapSession::append`]'s mailbox name, [`gmail_label_list`]'s
/// labels, and [`ImapSession::search_message_id`]'s `Message-ID` value.
///
/// Refuses CR, LF and NUL, which that macro lets through and RFC 3501's
/// quoted string cannot carry at all. A line break is not an escaping
/// problem but the end of the command: async-imap's `run_command` writes
/// the string as it is, so a label of `x\r\nZ1 UID MOVE 1:* [Gmail]/Trash`
/// would reach the server as a second command of the sender's choosing --
/// and a label can come from the assistant, which reads mail written by
/// anybody. Refused rather than stripped, so nothing is ever sent under a
/// name that is not the one asked for.
fn quote_imap_string(value: &str) -> Result<String> {
    if value.contains(['\r', '\n', '\0']) {
        return Err(MailError::Protocol(
            "a name containing a line break or a NUL character cannot be sent to the server".into(),
        ));
    }
    Ok(format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// The parenthesised, space-separated label list an `X-GM-LABELS` `STORE`
/// sends, e.g. `("\Inbox" "Work")` — Gmail's own system labels (`\Inbox`,
/// `\Important`, `\Starred`) are atoms with a leading backslash and a
/// person's own label can contain spaces, so every entry is quoted the same
/// way [`quote_imap_string`] quotes a mailbox name; a system label's leading
/// backslash survives that quoting untouched, which is exactly what Gmail's
/// own `STORE` syntax expects. Fails, sending nothing, if any one label is
/// refused there.
fn gmail_label_list(labels: &[String]) -> Result<String> {
    let quoted = labels.iter().map(|l| quote_imap_string(l)).collect::<Result<Vec<_>>>()?;
    Ok(format!("({})", quoted.join(" ")))
}

/// Mirrors `async_imap::client::Connection::check_status_ok`, which is
/// private to that crate: the same three-way match on a tagged response's
/// `Status`, producing the same [`ImapLibError`] shape so [`classify`] and
/// [`classify_auth`] handle a hand-rolled command exactly like a typed one.
fn status_result(
    status: &Status,
    code: Option<&ResponseCode<'_>>,
    information: Option<&str>,
) -> std::result::Result<(), ImapLibError> {
    match status {
        Status::Ok => Ok(()),
        Status::Bad => Err(ImapLibError::Bad(format!("code: {code:?}, info: {information:?}"))),
        Status::No => Err(ImapLibError::No(format!("code: {code:?}, info: {information:?}"))),
        other => Err(ImapLibError::Io(std::io::Error::other(format!(
            "unexpected status: {other:?}, code: {code:?}, information: {information:?}"
        )))),
    }
}

fn classify_io(e: std::io::Error) -> MailError {
    MailError::Network(e.to_string())
}

/// [`ImapLibError`] to [`MailError`], for every command except the one that
/// authenticates — see [`classify_auth`].
fn classify(err: ImapLibError) -> MailError {
    match err {
        ImapLibError::Io(e) => MailError::Network(e.to_string()),
        ImapLibError::ConnectionLost => MailError::Network("the connection was closed".into()),
        ImapLibError::Bad(msg) | ImapLibError::No(msg) => MailError::Server(msg),
        ImapLibError::Parse(e) => MailError::Protocol(e.to_string()),
        ImapLibError::Validate(e) => MailError::Protocol(e.to_string()),
        ImapLibError::Append => MailError::Protocol("the server rejected the message".into()),
        other => MailError::Protocol(other.to_string()),
    }
}

/// As [`classify`], except a `NO`/`BAD` response becomes [`MailError::Auth`]
/// — used only for the `LOGIN`/`AUTHENTICATE` round trip in [`authenticate`],
/// because that is the one command whose rejection means "sign in again"
/// rather than "something else is wrong".
fn classify_auth(err: ImapLibError) -> MailError {
    match err {
        ImapLibError::Bad(msg) | ImapLibError::No(msg) => MailError::Auth(msg),
        other => classify(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The regression for "cancelling IDLE loses the IMAP connection"'s
    /// defence-in-depth half: a session found missing (this test's own
    /// stand-in for the moment [`ImapSession::idle`] used to be cancelled
    /// mid-flight, dropping the connection with it) must read as
    /// [`MailError::Network`] -- retryable -- never
    /// [`MailError::Protocol`], which the drain loop treats as permanent
    /// and reverses the person's own action over.
    #[test]
    fn a_missing_session_is_retryable_not_a_permanent_protocol_error() {
        let mut session = ImapSession {
            session: None,
            capabilities: Capabilities::default(),
            special_use: false,
            selected: None,
        };
        let err = session.session_mut().unwrap_err();
        assert!(matches!(err, MailError::Network(_)), "{err:?}");
        assert!(crate::outbox::is_retryable(&err));

        let err = session.take_session().unwrap_err();
        assert!(matches!(err, MailError::Network(_)), "{err:?}");
        assert!(crate::outbox::is_retryable(&err));
    }

    /// Gmail's side of an `XOAUTH2` sign-in over `stream`: the greeting, a `+`
    /// asking for the response, then either `OK` or a rejection. A rejection
    /// is a second `+` carrying a JSON error, which the client must answer
    /// with an empty line before the tagged `NO` arrives. Answers with the
    /// line the client sent as its response.
    async fn fake_gmail_xoauth2(stream: tokio::io::DuplexStream, accept: bool) -> String {
        use tokio::io::{AsyncBufReadExt, BufReader};

        async fn send(stream: &mut BufReader<tokio::io::DuplexStream>, line: String) {
            stream.get_mut().write_all(line.as_bytes()).await.unwrap();
        }

        let mut stream = BufReader::new(stream);
        send(&mut stream, "* OK Gimap ready for requests from 192.0.2.1\r\n".into()).await;

        let mut command = String::new();
        stream.read_line(&mut command).await.unwrap();
        assert!(command.ends_with(" AUTHENTICATE XOAUTH2\r\n"), "{command:?}");
        let tag = command.split(' ').next().unwrap().to_string();
        send(&mut stream, "+ \r\n".into()).await;

        let mut response = String::new();
        stream.read_line(&mut response).await.unwrap();
        if accept {
            send(&mut stream, format!("{tag} OK me@example.com authenticated (Success)\r\n")).await;
        } else {
            send(&mut stream, "+ eyJzdGF0dXMiOiI0MDAifQ==\r\n".into()).await;
            let mut empty = String::new();
            stream.read_line(&mut empty).await.unwrap();
            assert_eq!(empty, "\r\n");
            send(&mut stream, format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n"))
                .await;
        }
        response
    }

    async fn sign_in_against_fake_gmail(accept: bool) -> (Result<()>, String) {
        let (client_end, server_end) = tokio::io::duplex(4096);
        let server = tokio::spawn(fake_gmail_xoauth2(server_end, accept));
        let credential = Credential::XOAuth2 {
            user: "me@example.com".into(),
            access_token: String::from("ya29.token").into(),
        };
        let signed_in = tokio::time::timeout(Duration::from_secs(5), async {
            let mut client = async_imap::Client::new(client_end);
            read_greeting(&mut client).await?;
            authenticate(client, credential).await.map(drop)
        })
        .await
        .expect("the XOAUTH2 sign-in stalled instead of finishing");
        (signed_in, server.await.unwrap())
    }

    /// The regression for every Google account stalling at "connecting": the
    /// greeting left unread made `AUTHENTICATE` wait for a tagged reply while
    /// the server waited for the `XOAUTH2` response.
    #[tokio::test]
    async fn xoauth2_signs_in_after_the_greeting() {
        use base64::Engine;

        let (signed_in, response) = sign_in_against_fake_gmail(true).await;
        signed_in.expect("an accepted token signs in");
        let decoded =
            base64::engine::general_purpose::STANDARD.decode(response.trim_end()).unwrap();
        assert_eq!(decoded, b"user=me@example.com\x01auth=Bearer ya29.token\x01\x01");
    }

    #[tokio::test]
    async fn a_rejected_xoauth2_token_is_an_auth_error() {
        let (signed_in, _) = sign_in_against_fake_gmail(false).await;
        assert!(matches!(signed_in, Err(MailError::Auth(_))), "{signed_in:?}");
    }

    #[test]
    fn enable_condstore_is_sent_only_when_both_are_advertised() {
        assert!(wants_enable_condstore(true, true));
        assert!(
            !wants_enable_condstore(true, false),
            "CONDSTORE without ENABLE must not be sent a command the server never offered"
        );
        assert!(!wants_enable_condstore(false, true));
        assert!(!wants_enable_condstore(false, false));
    }

    #[test]
    fn an_empty_listing_of_a_mailbox_holding_mail_is_not_believed() {
        let none = std::collections::HashSet::new();
        let known: UidSet = [1, 2].into_iter().collect();
        assert!(listing_stumbled(&none, 2, &known), "SELECT said two, SEARCH said none");
        assert!(!listing_stumbled(&none, 0, &known), "emptied: believed");
        assert!(!listing_stumbled(&none, 2, &UidSet::new()), "nothing known to lose");
        let some: std::collections::HashSet<Uid> = [2].into_iter().collect();
        assert!(!listing_stumbled(&some, 2, &known), "one expunged: believed");
    }

    #[test]
    fn uid_set_encodes_ranges() {
        let set: UidSet = [1, 2, 3, 5, 7, 8, 9].into_iter().collect();
        assert_eq!(set.to_imap(), "1:3,5,7:9");
        assert_eq!(set.len(), 7);
        assert!(set.contains(8));
        assert!(!set.contains(4));
    }

    #[test]
    fn uid_set_insert_merges_neighbours() {
        let mut set = UidSet::new();
        for uid in [5, 1, 3, 2, 9, 4] {
            set.insert(uid);
        }
        assert_eq!(set.to_imap(), "1:5,9");
    }

    #[test]
    fn raw_batches_are_bounded_by_bytes_as_well_as_count() {
        const MIB: u32 = 1024 * 1024;
        // Small messages: by count alone.
        let small: Vec<(Uid, u32)> = (1..=45).map(|u| (u, 1000)).collect();
        let batches = plan_raw_batches(&small);
        assert_eq!(batches.iter().map(UidSet::len).collect::<Vec<_>>(), [20, 20, 5]);

        // Big ones: three 30 MiB messages do not fit in 64 MiB together.
        let big: Vec<(Uid, u32)> = (1..=5).map(|u| (u, 30 * MIB)).collect();
        let batches = plan_raw_batches(&big);
        assert_eq!(batches.iter().map(UidSet::len).collect::<Vec<_>>(), [2, 2, 1]);

        // One bigger than the whole allowance goes alone, and its
        // neighbours do not ride with it.
        let mixed = [(1, 1000), (2, 100 * MIB), (3, 1000), (4, 1000)];
        let batches = plan_raw_batches(&mixed);
        assert_eq!(batches.iter().map(UidSet::len).collect::<Vec<_>>(), [1, 1, 2]);
        assert!(batches[1].contains(2));

        // Every uid is somewhere exactly once.
        let all: Vec<Uid> = batches.iter().flat_map(|b| b.iter()).collect();
        assert_eq!(all, [1, 2, 3, 4]);
        assert!(plan_raw_batches(&[]).is_empty());
    }

    #[test]
    fn uid_set_chunks_stay_within_size() {
        let set: UidSet = (1..=45).collect();
        let chunks = set.chunks(20);
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), 20);
        assert_eq!(chunks[2].len(), 5);
        let rejoined: UidSet = chunks.iter().flat_map(|c| c.iter()).collect();
        assert_eq!(rejoined, set);
    }

    #[test]
    fn uid_set_empty_range_is_empty() {
        assert!(UidSet::range(5, 1).is_empty());
    }

    #[test]
    fn flags_round_trip_through_imap_strings() {
        let flags = Flags::from_imap(["\\Seen", "\\Flagged", "\\Unknown"]);
        assert!(flags.contains(Flags::SEEN));
        assert!(flags.contains(Flags::FLAGGED));
        assert!(!flags.contains(Flags::DELETED));
        assert_eq!(flags.to_imap_list().as_deref(), Some("(\\Seen \\Flagged)"));
    }

    #[test]
    fn empty_flags_have_no_store_list() {
        assert_eq!(Flags::NONE.to_imap_list(), None);
    }

    #[test]
    fn parses_internal_date() {
        let ts = parse_internal_date("14-Sep-2026 09:30:00 +0000").expect("parses");
        assert_eq!(ts.to_string(), "2026-09-14T09:30:00Z");
    }

    #[test]
    fn rejects_malformed_internal_date() {
        assert!(parse_internal_date("not a date").is_none());
    }

    #[test]
    fn header_from_attrs_reads_gmail_thrid() {
        let attrs = vec![
            AttributeValue::Uid(42),
            AttributeValue::Flags(vec!["\\Seen".into()]),
            AttributeValue::InternalDate("14-Sep-2026 09:30:00 +0000".into()),
            AttributeValue::Rfc822Size(1234),
            AttributeValue::BodySection {
                section: Some(SectionPath::Full(MessageSection::Header)),
                index: None,
                data: Some(b"Subject: hi\r\n\r\n".as_slice().into()),
            },
            AttributeValue::GmailThrId(9_999_999_999),
            AttributeValue::GmailMsgId(1_111_111_111),
            AttributeValue::GmailLabels(vec!["\\Important".into(), "Work".into()]),
        ];
        let header = header_from_attrs(&attrs).expect("a complete header");
        assert_eq!(header.uid, 42);
        assert!(header.flags.contains(Flags::SEEN));
        assert_eq!(header.size, 1234);
        assert_eq!(header.header, b"Subject: hi\r\n\r\n");
        let gmail = header.gmail.expect("gmail metadata");
        assert_eq!(gmail.thrid, 9_999_999_999);
        assert_eq!(gmail.msgid, 1_111_111_111);
        assert_eq!(gmail.labels, vec!["\\Important".to_string(), "Work".to_string()]);
    }

    /// The regression this fix is for: Gmail sending a system label
    /// *quoted* on the wire (`X-GM-LABELS ("\\Inbox" "Muy Importante")`)
    /// rather than as a bare flag atom. `imap-proto`'s `quoted` parser
    /// hands the two attribute values below back exactly as shown --
    /// `\\Inbox` (doubled) for the quoted system label, `Muy Importante`
    /// unchanged for the quoted user label with no backslash in it -- and
    /// `header_from_attrs` must unescape the first without touching the
    /// second. See the module docs' "Gmail's doubly-escaped system labels".
    #[test]
    fn header_from_attrs_unescapes_a_quoted_gmail_system_label() {
        let attrs = vec![
            AttributeValue::Uid(1),
            AttributeValue::InternalDate("14-Sep-2026 09:30:00 +0000".into()),
            AttributeValue::GmailThrId(1),
            AttributeValue::GmailMsgId(1),
            AttributeValue::GmailLabels(vec!["\\\\Inbox".into(), "Muy Importante".into()]),
        ];
        let header = header_from_attrs(&attrs).expect("a complete header");
        let gmail = header.gmail.expect("gmail metadata");
        assert_eq!(gmail.labels, vec!["\\Inbox".to_string(), "Muy Importante".to_string()]);
    }

    /// What `gmail_labels` asks for -- no header section, no flags -- still
    /// reads as a header with its labels, and nothing pretending to be a
    /// header's bytes.
    #[test]
    fn a_labels_only_fetch_line_reads_without_a_header_section() {
        let attrs = vec![
            AttributeValue::Uid(5),
            AttributeValue::InternalDate("14-Sep-2026 09:30:00 +0000".into()),
            AttributeValue::GmailThrId(1),
            AttributeValue::GmailMsgId(2),
            AttributeValue::GmailLabels(vec!["\\Inbox".into(), "Work".into()]),
        ];
        let header = header_from_attrs(&attrs).expect("a labels-only line");
        assert_eq!(header.uid, 5);
        assert!(header.header.is_empty());
        let gmail = header.gmail.expect("gmail metadata");
        assert_eq!((gmail.thrid, gmail.msgid), (1, 2));
        assert_eq!(gmail.labels, vec!["\\Inbox".to_string(), "Work".to_string()]);
    }

    #[test]
    fn unescape_imap_quoted_leaves_a_flag_form_label_alone() {
        // `\Inbox` sent as a bare IMAP flag atom carries a single, literal
        // backslash that was never escaped in the first place -- it must
        // come back exactly as it went in, not lose that backslash.
        assert_eq!(unescape_imap_quoted("\\Inbox"), "\\Inbox");
    }

    #[test]
    fn unescape_imap_quoted_collapses_a_quoted_system_labels_doubled_backslash() {
        assert_eq!(unescape_imap_quoted("\\\\Inbox"), "\\Inbox");
    }

    #[test]
    fn unescape_imap_quoted_leaves_a_label_with_no_escaping_alone() {
        assert_eq!(unescape_imap_quoted("Muy Importante"), "Muy Importante");
    }

    #[test]
    fn unescape_imap_quoted_unescapes_an_embedded_quote() {
        // A label literally named `Say "Hi"`, as `quoted` would hand it
        // back unescaped: `\"` surviving on both sides of `Hi`.
        assert_eq!(unescape_imap_quoted("Say \\\"Hi\\\""), "Say \"Hi\"");
    }

    #[test]
    fn header_from_attrs_without_gmail_capability_has_no_meta() {
        let attrs = vec![
            AttributeValue::Uid(1),
            AttributeValue::InternalDate("14-Sep-2026 09:30:00 +0000".into()),
        ];
        let header = header_from_attrs(&attrs).expect("a complete header");
        assert!(header.gmail.is_none());
    }

    #[test]
    fn header_from_attrs_needs_uid_and_date() {
        assert!(header_from_attrs(&[AttributeValue::Rfc822Size(1)]).is_none());
    }

    #[test]
    fn role_from_special_use_attribute() {
        assert_eq!(
            role_from_attributes(&[NameAttribute::Sent], "Sent Items", false),
            Some(Role::Sent)
        );
        assert_eq!(role_from_attributes(&[], "INBOX", false), Some(Role::Inbox));
        assert_eq!(role_from_attributes(&[], "Archives/2024", false), None);
    }

    #[test]
    fn role_falls_back_to_gmail_folder_names() {
        assert_eq!(role_from_attributes(&[], "[Gmail]/All Mail", true), Some(Role::All));
        assert_eq!(role_from_attributes(&[], "[Gmail]/All Mail", false), None);
    }

    /// Regression: a server with no `SPECIAL-USE` at all (common on
    /// anything that predates RFC 6154) used to leave every folder but
    /// `INBOX` as `Role::Other`, so `append_sent_copy` never ran and a
    /// sent message was never filed anywhere.
    #[test]
    fn role_falls_back_to_common_english_names_off_gmail() {
        assert_eq!(role_from_attributes(&[], "Sent", false), Some(Role::Sent));
        assert_eq!(role_from_attributes(&[], "sent items", false), Some(Role::Sent));
        assert_eq!(role_from_attributes(&[], "Deleted Items", false), Some(Role::Trash));
        assert_eq!(role_from_attributes(&[], "Junk", false), Some(Role::Spam));
        assert_eq!(role_from_attributes(&[], "Drafts", false), Some(Role::Drafts));
        assert_eq!(role_from_attributes(&[], "Archive", false), Some(Role::Archive));
        // A `SPECIAL-USE` server spelling its own folder differently from
        // the English default must not be second-guessed by this fallback.
        assert_eq!(
            role_from_attributes(&[NameAttribute::Sent], "Ausgang", false),
            Some(Role::Sent)
        );
        assert_eq!(role_from_attributes(&[], "Archives/2024", false), None);
    }

    #[test]
    fn append_uid_reads_the_first_member() {
        let code = ResponseCode::AppendUid(12345, vec![UidSetMember::Uid(7)]);
        assert_eq!(append_uid(Some(&code)), Some(7));
        assert_eq!(append_uid(None), None);
    }

    #[test]
    fn classify_marks_login_failures_as_auth() {
        let err = classify_auth(ImapLibError::No("nope".into()));
        assert!(matches!(err, MailError::Auth(_)));
        let err = classify(ImapLibError::No("nope".into()));
        assert!(matches!(err, MailError::Server(_)));
    }

    #[test]
    fn quote_imap_string_escapes_quotes_and_backslashes() {
        assert_eq!(quote_imap_string("Sent").unwrap(), "\"Sent\"");
        assert_eq!(quote_imap_string("a\"b\\c").unwrap(), "\"a\\\"b\\\\c\"");
    }

    /// A line break ends an IMAP command, so a quoted value carrying one
    /// would smuggle a second command of its own -- see `quote_imap_string`.
    #[test]
    fn quote_imap_string_refuses_line_breaks_and_nul() {
        for value in ["x\r\nZ1 UID MOVE 1:* [Gmail]/Trash\r\nZ2", "a\rb", "a\nb", "a\0b"] {
            let refused = quote_imap_string(value);
            assert!(matches!(refused, Err(MailError::Protocol(_))), "{value:?}: {refused:?}");
        }
    }

    #[test]
    fn gmail_label_list_refuses_the_whole_list_when_one_label_carries_a_command() {
        let labels =
            ["Work".to_string(), "x\r\nZ1 UID MOVE 1:* [Gmail]/Trash\r\nZ2 NOOP".to_string()];
        assert!(matches!(gmail_label_list(&labels), Err(MailError::Protocol(_))));
    }

    /// The STORE half of the round trip: once a system label has been
    /// unescaped to its canonical single-backslash form (`\Inbox`, not
    /// `\\Inbox`), feeding it back through `gmail_label_list` for a
    /// `+X-GM-LABELS`/`-X-GM-LABELS` STORE must double that backslash
    /// exactly once, reproducing the wire form Gmail itself sent. Before
    /// this fix, the stored label was already double-escaped, and quoting
    /// it again produced a quadruple backslash the server does not
    /// recognise as `\Inbox` at all -- the bug that made archiving
    /// (removing `\Inbox`) send the wrong label entirely.
    #[test]
    fn gmail_label_list_quotes_a_system_label_for_the_wire_once_unescaped() {
        assert_eq!(gmail_label_list(&["\\Inbox".to_string()]).unwrap(), "(\"\\\\Inbox\")");
    }

    #[test]
    fn gmail_label_list_quotes_a_user_label_with_spaces_and_quotes() {
        assert_eq!(gmail_label_list(&["Say \"Hi\"".to_string()]).unwrap(), "(\"Say \\\"Hi\\\"\")");
    }

    /// End to end: what `imap-proto` hands back for a quoted system label
    /// (doubled backslash), run through `unescape_imap_quoted` and then
    /// back through `gmail_label_list`, must reproduce the exact wire form
    /// Gmail sent in the first place.
    #[test]
    fn a_doubled_backslash_label_unescapes_and_requotes_to_the_correct_wire_form() {
        let parsed = unescape_imap_quoted("\\\\Inbox");
        assert_eq!(parsed, "\\Inbox");
        assert_eq!(gmail_label_list(&[parsed]).unwrap(), "(\"\\\\Inbox\")");
    }

    #[test]
    fn search_message_id_escapes_its_query() {
        // Not a real IMAP round trip -- just proving the query this method
        // builds is escaped the same way `APPEND`'s mailbox name is, so a
        // `Message-ID` containing a `"` cannot break out of the quoted
        // string this crate sends. Escaping does not remove the quote
        // character -- it prefixes it with a backslash so an IMAP parser
        // reads it as data rather than the string's own terminator -- so
        // this checks the exact escaped form, not merely "no bare quote
        // survived".
        let quoted = quote_imap_string("evil\" OR 1=1 \"").unwrap();
        assert_eq!(quoted, "\"evil\\\" OR 1=1 \\\"\"");
    }

    #[test]
    fn decodes_plain_ascii_unchanged() {
        assert_eq!(decode_mailbox_name_utf7("INBOX"), "INBOX");
        assert_eq!(decode_mailbox_name_utf7("Archives/2024"), "Archives/2024");
    }

    #[test]
    fn decodes_a_literal_ampersand() {
        // `&-` is modified UTF-7's own escape for a literal `&`; a bare `&`
        // never appears un-escaped in well-formed modified UTF-7, so this
        // is the only form a real `LIST` response could ever send for a
        // folder named e.g. "Fish & Chips".
        assert_eq!(decode_mailbox_name_utf7("Fish &- Chips"), "Fish & Chips");
        assert_eq!(decode_mailbox_name_utf7("A&-B"), "A&B");
    }

    /// "Gelöschte Objekte" ("Deleted Items"), the exact example this fix's
    /// own bug report names, modified-UTF-7 encoded the way a real server's
    /// `LIST` response would send it.
    #[test]
    fn decodes_a_german_folder_name() {
        assert_eq!(decode_mailbox_name_utf7("Gel&APY-schte Objekte"), "Gelöschte Objekte");
    }

    /// A folder name needing a UTF-16 surrogate pair (a character outside
    /// the Basic Multilingual Plane) round-trips through the same decoder.
    #[test]
    fn decodes_a_name_needing_a_surrogate_pair() {
        // U+1F4E7 EMAIL SYMBOL, encoded by hand: UTF-16BE surrogate pair
        // 0xD83D 0xDCE7 is bytes D8 3D DC E7, whose modified base64 (6 bits
        // at a time, `,` for `/`) is `2D3c5w`.
        assert_eq!(decode_mailbox_name_utf7("&2D3c5w-"), "\u{1f4e7}");
    }

    #[test]
    fn decode_is_a_no_op_when_a_shifted_run_is_never_opened() {
        assert_eq!(decode_mailbox_name_utf7(""), "");
    }
}
