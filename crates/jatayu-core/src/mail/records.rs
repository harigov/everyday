//! The records a synced mailbox is made of.
//!
//! Seven kinds of row, matching `docs/plans/mail.md`'s data model exactly:
//! [`Mailbox`] (a folder or a Gmail label), [`Message`] (one fetched
//! header, plus a pointer to its raw bytes in the pack store), [`Body`] (the
//! sanitised, threaded-apart text the reader and the assistant both read),
//! [`Thread`] (what a list actually shows), [`Draft`] (a message being
//! written, whoever is writing it), [`Op`] (one entry in the outbox — see
//! [`crate::mail::outbox`]), and [`Origin`] (who asked for an `Op`, which is
//! what lets a thread say "archived by the assistant").

use crate::id::{AccountId, BlobId, DraftId, MailMessageId, MailboxId, OpId, ThreadId};
use crate::packstore::PackRef;
use crate::timestamped::Timestamped;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

// ---- addresses --------------------------------------------------------

/// One name-and-address pair, as it appears in a `From`, `To`, `Cc`, `Bcc`
/// or `Reply-To` header.
///
/// `name` is often empty — a bare `someone@example.com` with no display
/// name is a perfectly ordinary header — so it is not an `Option`: an empty
/// string already says "no name was given" without a second way to spell
/// the same fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Address {
    pub name: String,
    pub email: String,
}

impl Address {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        Self { name: name.into(), email: email.into() }
    }

    /// Bare address, no display name — the common case in a synthetic
    /// fixture and the fallback when a header carries no name at all.
    pub fn bare(email: impl Into<String>) -> Self {
        Self { name: String::new(), email: email.into() }
    }
}

// ---- mailboxes ----------------------------------------------------------

/// What a folder or Gmail label is *for*, so the interface can find "the"
/// inbox, sent folder or trash without matching on a server-supplied name
/// that might be `INBOX`, `Sent Items`, `[Gmail]/Sent Mail`, or anything
/// else a provider chooses to call it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum MailboxRole {
    Inbox,
    Sent,
    Drafts,
    Archive,
    Trash,
    Spam,
    /// Gmail's "All Mail" — every message exactly once, labels aside.
    All,
    Other,
}

impl MailboxRole {
    /// Is this a mailbox whose mail can be deleted for good -- emptied, or
    /// a thread in it deleted forever? Trash and Spam: what is in either is
    /// already on its way out, which is why a provider's own client offers
    /// to empty both and nothing else.
    pub fn empties(self) -> bool {
        matches!(self, MailboxRole::Trash | MailboxRole::Spam)
    }

    pub const ALL: [MailboxRole; 8] = [
        MailboxRole::Inbox,
        MailboxRole::Sent,
        MailboxRole::Drafts,
        MailboxRole::Archive,
        MailboxRole::Trash,
        MailboxRole::Spam,
        MailboxRole::All,
        MailboxRole::Other,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            MailboxRole::Inbox => "inbox",
            MailboxRole::Sent => "sent",
            MailboxRole::Drafts => "drafts",
            MailboxRole::Archive => "archive",
            MailboxRole::Trash => "trash",
            MailboxRole::Spam => "spam",
            MailboxRole::All => "all",
            MailboxRole::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

/// A folder, or a Gmail label, synced from one account.
///
/// The three sync-cursor fields — [`uidvalidity`](Mailbox::uidvalidity),
/// [`uidnext`](Mailbox::uidnext), [`highest_modseq`](Mailbox::highest_modseq)
/// — are exactly the three the plan's schema section names, and they live on
/// the record rather than in a table of their own because a mailbox is
/// already the one row per folder a sync task reads before it opens a
/// connection. `uidvalidity` changing between two syncs is what tells the
/// engine every `uid` it remembers for this mailbox may now point at a
/// different message — see [`crate::store::mail::MailStore::reset_mailbox`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    pub id: MailboxId,
    pub account_id: AccountId,
    /// The name the server gave it — `INBOX`, `[Gmail]/Sent Mail`, a
    /// personal label. Sealed: see the module docs.
    pub remote_name: String,
    pub role: MailboxRole,
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub highest_modseq: u64,
}

impl Mailbox {
    pub fn new(account_id: AccountId, remote_name: impl Into<String>, role: MailboxRole) -> Self {
        Self {
            id: MailboxId::new(),
            account_id,
            remote_name: remote_name.into(),
            role,
            uidvalidity: 0,
            uidnext: 0,
            highest_modseq: 0,
        }
    }
}

// ---- messages -------------------------------------------------------------

/// The IMAP flags this application tracks, plus Gmail's own read/unread
/// notion (`\Seen`), packed as a small set of booleans rather than a
/// `Vec<String>` of keyword strings: these five are the only ones anything
/// here ever reads or writes, and a fixed shape is what lets
/// [`MessageFlags::bits`] pack them into the clear `messages.flags` column
/// the unread count is summed from without decrypting a single row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct MessageFlags {
    pub seen: bool,
    pub answered: bool,
    pub flagged: bool,
    pub draft: bool,
    pub deleted: bool,
}

impl MessageFlags {
    const SEEN: i64 = 1 << 0;
    const ANSWERED: i64 = 1 << 1;
    const FLAGGED: i64 = 1 << 2;
    const DRAFT: i64 = 1 << 3;
    const DELETED: i64 = 1 << 4;

    /// Unread is the absence of `\Seen`, never a field of its own — a
    /// message cannot be both seen and unread, and a second boolean that
    /// could disagree with the first is a bug waiting to happen.
    pub fn unread(&self) -> bool {
        !self.seen
    }

    /// Pack into the integer a store's clear `flags` column holds, so an
    /// unread count is `WHERE flags & 1 = 0` rather than a decrypt of every
    /// row in the mailbox.
    pub fn bits(&self) -> i64 {
        let mut b = 0;
        if self.seen {
            b |= Self::SEEN;
        }
        if self.answered {
            b |= Self::ANSWERED;
        }
        if self.flagged {
            b |= Self::FLAGGED;
        }
        if self.draft {
            b |= Self::DRAFT;
        }
        if self.deleted {
            b |= Self::DELETED;
        }
        b
    }

    pub fn from_bits(b: i64) -> Self {
        Self {
            seen: b & Self::SEEN != 0,
            answered: b & Self::ANSWERED != 0,
            flagged: b & Self::FLAGGED != 0,
            draft: b & Self::DRAFT != 0,
            deleted: b & Self::DELETED != 0,
        }
    }
}

/// Gmail-specific identifiers, carried as plain optional data rather than as
/// a second, Gmail-only record shape. `thread_id` is `X-GM-THRID`: when
/// present it is what threading trusts over JWZ (see
/// `jatayu-mail::threading`); `message_id` is `X-GM-MSGID`, Gmail's own
/// stable id for the message, independent of which mailbox or label it is
/// filed under.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct GmailMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// A closed set of split-inbox categories, small and fixed rather than
/// free text, because [`Message::category`] and [`Thread::category`] are
/// both clear columns — see `crate::store::mail`. A user-named category
/// (phase 7 of the plan: "the ones the user names") cannot be one of these
/// without leaking its name into the clear the way a goal's name is kept out
/// of `purposes` by being a pointer rather than a string; that side table is
/// phase 7's to add, alongside the model rules that assign one. What exists
/// now is the fixed set phase 7's own preview names, so `Option<Category>`
/// has somewhere to live before the rules that fill it do.
///
/// [`Category::Priority`] is the odd one out: first among
/// [`Category::ALL`] and the split inbox's first tab, ahead of `Important`,
/// but nothing [`crate::mail::categorize::categorize`] ever answers on its
/// own -- see that function's own precedence list. A message only ever
/// reaches it through a sealed [`CategoryRules`] correction (a sender
/// marked a standing "VIP", through the existing `set_thread_category`
/// command), through [`crate::vault::Vault::set_thread_priority`] (one
/// thread marked by hand, no sender rule), or through the model-assisted
/// pass that promotes an `Important` thread whose newest message needs the
/// person soon. The first two write [`CategorySource::Person`] alongside
/// it; the third writes [`CategorySource::Model`] — see that type's own
/// docs for what each source is allowed to overwrite later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Priority,
    Important,
    Other,
    // What somebody subscribed to read: newsletters, digests, blog posts,
    // writing from a publication or a person. Read in the Feed. (Plain
    // comments, not docs: a documented variant turns the record schema's
    // plain enum into a `oneOf`.)
    Newsletter,
    // Marketing: a shop's or a brand's sales, offers, discounts and launches,
    // sent to a list as a newsletter is but written to sell. Its own tab, and
    // never in the Feed -- the two used to be one, and every shop that had
    // once taken an address read there as a publication.
    Promotion,
    Notification,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Priority,
        Category::Important,
        Category::Other,
        Category::Newsletter,
        Category::Promotion,
        Category::Notification,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Priority => "priority",
            Category::Important => "important",
            Category::Other => "other",
            Category::Newsletter => "newsletter",
            Category::Promotion => "promotion",
            Category::Notification => "notification",
        }
    }

    /// Mail sent to many, by a list or a machine, rather than written to you:
    /// a newsletter, a promotion or a notification. What follow-ups, deadlines
    /// and replies leave alone.
    pub fn is_bulk(self) -> bool {
        matches!(self, Category::Newsletter | Category::Promotion | Category::Notification)
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

/// Where a message's own [`Message::category`] answer last came from —
/// what tells a full-account backfill which messages are still fair game
/// to re-run the rules engine over, and which are a settled answer nothing
/// should silently replace.
///
/// Three writers, three sources: `jatayu-service`'s sync ingest (and
/// `MailStore::recategorize`'s own backfill sweep) write [`Self::Rules`];
/// the model-assisted second pass, through
/// [`crate::store::mail::MailStore::set_message_category`], writes
/// [`Self::Model`]; and a person's own standing correction, through
/// `MailStore::correct_category`, writes [`Self::Person`]. Ranked in that
/// order for anything that reads them back — a rules answer is the one a
/// fresh backfill may always overwrite, a model's or a person's own is not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum CategorySource {
    /// `crate::mail::categorize::categorize`'s own answer. The default for
    /// a message sealed before this field existed, too: every category any
    /// such row carries was, by construction, a rules answer — neither of
    /// the other two sources existed yet to have written one instead.
    #[default]
    Rules,
    /// The model-assisted second pass's one-off answer.
    Model,
    /// A person's own correction, swept over the sender or domain it named.
    Person,
}

/// One fetched message: its headers, its flags, and a pointer to where its
/// raw bytes live in the pack store. Never the body — see [`Body`], sealed
/// and stored apart, so opening a thread list never has to decrypt the text
/// of every message in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: MailMessageId,
    pub account_id: AccountId,
    pub thread_id: ThreadId,
    /// The `Message-ID` header, used to rematch a message against a fresh
    /// UID after a `UIDVALIDITY` reset — see
    /// [`crate::store::mail::MailStore::message_by_message_id_header`].
    pub message_id_header: String,
    pub date: Timestamp,
    pub from: Address,
    #[serde(default)]
    pub to: Vec<Address>,
    #[serde(default)]
    pub cc: Vec<Address>,
    #[serde(default)]
    pub bcc: Vec<Address>,
    #[serde(default)]
    pub reply_to: Vec<Address>,
    pub subject: String,
    /// A short, plain-text preview computed once at sync — what a list row
    /// shows without opening the body.
    #[serde(default)]
    pub snippet: String,
    pub flags: MessageFlags,
    /// Gmail labels, or IMAP keywords on a server that has them. Distinct
    /// from [`MailboxRole`]: a label is words a person chose, sealed the way
    /// every folder name is.
    #[serde(default)]
    pub labels: Vec<String>,
    pub has_attachments: bool,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    /// Where `category` last came from — `#[serde(default)]` so a message
    /// sealed before this field existed decodes as [`CategorySource::Rules`],
    /// which is exactly what it must have been; see that type's own docs.
    #[serde(default)]
    pub category_source: CategorySource,
    pub pack: PackRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gmail: Option<GmailMeta>,
    /// The calendar invitation `jatayu_mail::invite::parse_invite` read out
    /// of this message's `text/calendar` part, if it carried one — phase 6's
    /// "invitations in mail". `#[serde(default)]` on the same terms every
    /// other field added to this sealed record after the fact is: a message
    /// synced before invitations were parsed still decodes, as `None`, which
    /// is exactly what "this message was never re-parsed for an invite"
    /// already means. Additive, so no schema-version bump is needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invite: Option<Invite>,
    /// What this message's `List-Unsubscribe` header offered (and
    /// `List-Unsubscribe-Post` beside it), read when the headers arrived --
    /// see [`super::unsubscribe`]. One with no `links` means the headers
    /// were looked at and offered no way out. `None` means they never were:
    /// a message synced before headers were kept, whose header
    /// `jatayu-service` reads back from the message's own bytes when it is
    /// wanted. Additive on the same terms as `invite`, so no schema-version
    /// bump.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsubscribe: Option<super::ListUnsubscribe>,
}

// ---- calendar invitations -------------------------------------------------

/// What kind of iTIP message a `text/calendar` part carries — RFC 5546's own
/// four verbs a client is expected to draw something for. `Publish`, `Add`,
/// `Refresh` and `Declinecounter` exist in the RFC too but are not something
/// this application offers a reply banner for, so
/// `jatayu_mail::invite::parse_invite` returns `None` for a message
/// carrying one of those rather than inventing a fifth [`InviteMethod`]
/// variant nothing in the interface would know what to do with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum InviteMethod {
    Request,
    Cancel,
    Reply,
    Counter,
}

/// One attendee's own answer, `PARTSTAT`'s four values this application
/// tracks. iCalendar also defines `DELEGATED`, `COMPLETED`, `IN-PROCESS` and
/// `FAILED` — none of them a state a meeting attendee's own RSVP is ever in
/// practice, so `jatayu_mail::invite::parse_invite` folds all four into
/// [`AttendeeResponse::NeedsAction`] rather than growing this enum for a
/// value the interface has no button for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum AttendeeResponse {
    Accepted,
    Tentative,
    Declined,
    NeedsAction,
}

/// One name on the attendee list, and where their own RSVP currently stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct InviteAttendee {
    pub address: Address,
    pub response: AttendeeResponse,
}

/// The calendar invitation carried in one message's `text/calendar` part —
/// parsed once, at sync, by `jatayu_mail::invite::parse_invite`, so that
/// reading a thread never has to parse iCalendar to draw the "accept,
/// tentative, decline" banner above a message.
///
/// # The all-day convention
///
/// An all-day `VEVENT`'s `DTSTART`/`DTEND` are bare dates, with no time or
/// zone of their own — iCalendar's `VALUE=DATE`. [`Invite::start`] and
/// [`Invite::end`] still need to be instants, because every other timestamp
/// this application shows is one, so an all-day invite's are the date at
/// midnight **UTC**: the day itself, not any reader's local midnight, is the
/// fact an all-day event is actually making, and UTC is the one zone that
/// reads the same instant back as the same calendar date everywhere this
/// value is ever displayed again. `all_day` is what tells the interface to
/// draw a date rather than a time — never a UTC-vs-local guess from the
/// clock reading `00:00`, which a genuine midnight meeting could also
/// produce by coincidence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    /// The `VEVENT`'s own `UID` — stable across `REQUEST`, `REPLY`, `CANCEL`
    /// and `COUNTER` for the same event, which is what
    /// `jatayu_mail::invite::build_reply` echoes back so the organiser's
    /// software can match this reply to the invitation it answers.
    pub uid: String,
    pub method: InviteMethod,
    pub summary: String,
    pub start: Timestamp,
    pub end: Timestamp,
    pub all_day: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub organizer: Address,
    #[serde(default)]
    pub attendees: Vec<InviteAttendee>,
    /// The response of whichever [`InviteAttendee`] matches one of the
    /// account's own identities, kept apart from a lookup into `attendees`
    /// so the interface never has to know which addresses are "ours" to
    /// draw its own RSVP state. `None` for a `CANCEL` (nothing to RSVP to
    /// any more) or when none of the account's identities were invited at
    /// all — the latter can happen on a shared or forwarded invitation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub my_response: Option<AttendeeResponse>,
    /// The `RRULE` value, verbatim (`FREQ=WEEKLY;COUNT=6`, say) rather than
    /// expanded into occurrences — an invitation banner names a recurring
    /// meeting's pattern in passing; expanding it into rows is
    /// `jatayu-service::accountcal`'s job, for the calendar this event
    /// eventually lands in, not this one banner's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<String>,
}

// ---- bodies -----------------------------------------------------------

/// One part of a message's raw bytes: an attachment, or an inline image
/// referenced by `cid:`.
///
/// `blob` starts `None` and is filled in once the attachment pass (the
/// plan's third sync pass) has extracted, deduplicated and stored the bytes
/// — which is also the moment [`crate::store::JournalStore::collect_garbage`]
/// starts to count it as a live reference. See `crate::store`'s blob-walk for
/// why this type, not [`Message`], is what that walk reaches into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct PartRef {
    /// The `Content-ID` a `cid:` URL in the sanitised HTML rewrites to, for
    /// an inline image. `None` for an ordinary attachment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    pub mime_type: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobId>,
    /// The sender marked this `Content-Disposition: attachment`. `false` for a
    /// part stored before this was kept, which says nothing either way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub attached: bool,
}

/// One remote image `jatayu_mail::sanitize::sanitize` proxied rather than
/// fetched, recorded so the protocol handler can decide, later and per
/// request, whether to actually reach the sender's server.
///
/// This is `jatayu-core`'s own copy of the shape
/// `jatayu_mail::sanitize::RemoteImage` computes at sync — deliberately a
/// separate type rather than the sanitiser's own struct stored directly:
/// this crate has no dependency on `jatayu-mail` (see this module's docs
/// on why the split exists at all), and a sealed record's shape belongs to
/// the crate that stores it, not the crate that happened to compute it
/// first. The sync engine converts one into the other on its way into
/// [`Body::remote_images`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemoteImage {
    /// The address the message actually pointed at. Never shown to the
    /// person without them asking, and never reached until
    /// `jatayu-service::mail::view` clears it against the per-sender
    /// allow-list and the SSRF check — see the plan's "Rendering a message".
    pub original_url: String,
    /// `blake3(original_url)`, hex-encoded — what the sanitised HTML's
    /// `jatayu://mail/img/{token}` and this record both use, so an
    /// attacker who reads the sealed row learns nothing the rewritten
    /// markup did not already say.
    pub token: String,
    /// Set once the image has actually been fetched and cached: the blob
    /// holding its bytes, content-addressed like every other attachment.
    /// `None` until the first time someone allows it, which is what lets a
    /// reopened message skip the network entirely once it has been shown
    /// once — see [`crate::store::mail::MailStore::put_body`]'s caller in
    /// `mail::view::remote_image`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_blob: Option<BlobId>,
}

/// The sanitised, threaded-apart text of one message.
///
/// A row of its own, keyed by [`MailMessageId`] rather than a field on
/// [`Message`], so that a thread list — which needs `Message` for its
/// sender, subject and flags — never has to decrypt a single body to draw
/// itself. `text`, once `quoted_ranges` and `signature_range` are cut out of
/// it, is exactly what a tool returns to the assistant: computed once here,
/// at sync, so that no tool ever parses HTML or has to guess where a quote
/// begins.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Body {
    pub message_id: MailMessageId,
    pub html_sanitised: String,
    pub text: String,
    /// Byte ranges of `text` that are quoted from an earlier message in the
    /// thread, for the "show quoted text" toggle.
    #[serde(default)]
    pub quoted_ranges: Vec<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_range: Option<(u32, u32)>,
    #[serde(default)]
    pub parts: Vec<PartRef>,
    /// Every remote image `jatayu_mail::sanitize::sanitize` found and
    /// proxied in `html_sanitised`, for `jatayu-service::mail::view` to
    /// answer an `jatayu://mail/img/{token}` request against — see
    /// `docs/plans/mail.md`'s "Rendering a message".
    ///
    /// `#[serde(default)]` and nothing stronger: `Body` is sealed and shared
    /// between the sync engine that writes it and the service that reads it
    /// back, so a row written before this field existed must still decode —
    /// as an empty list, which is exactly what "this message was synced
    /// before remote images were tracked" should mean. Adding a field is
    /// safe here in a way that renaming or removing one would not be; see
    /// this module's own docs on why every record in it treats a sealed
    /// payload as a thing an older build might still hand back.
    #[serde(default)]
    pub remote_images: Vec<RemoteImage>,
}

impl Body {
    /// `text`, with everything in [`Body::quoted_ranges`] and
    /// [`Body::signature_range`] cut out — what a tool actually reads.
    /// Ranges are byte offsets into `text` and are clamped to its length, so
    /// a range computed against a slightly different encoding does not
    /// panic on a body it is handed against.
    pub fn model_text(&self) -> String {
        let len = self.text.len();
        let mut cuts: Vec<(usize, usize)> = self
            .quoted_ranges
            .iter()
            .map(|&(a, b)| (a as usize, b as usize))
            .chain(self.signature_range.map(|(a, b)| (a as usize, b as usize)))
            .map(|(a, b)| (a.min(len), b.min(len)))
            .filter(|(a, b)| a < b)
            .collect();
        cuts.sort_unstable();

        let mut out = String::with_capacity(len);
        let mut pos = 0usize;
        for (start, end) in cuts {
            let start = start.max(pos);
            if start > pos {
                out.push_str(safe_slice(&self.text, pos, start));
            }
            pos = pos.max(end);
        }
        if pos < len {
            out.push_str(safe_slice(&self.text, pos, len));
        }
        out
    }
}

/// `s[start..end]`, nudged inward to the nearest character boundary rather
/// than panicking — a cut range came from sync-time byte offsets, and a
/// multibyte character sitting on one must not crash a tool call reading it
/// back out.
fn safe_slice(s: &str, start: usize, end: usize) -> &str {
    let start = (start..=end).find(|&i| s.is_char_boundary(i)).unwrap_or(end);
    let end = (start..=end).rev().find(|&i| s.is_char_boundary(i)).unwrap_or(start);
    &s[start..end]
}

// ---- threads ------------------------------------------------------------

/// What a thread list actually shows: never a message body.
///
/// `last_date`, `message_count` and `unread_count` are aggregates over every
/// message in the thread, in every mailbox it happens to be filed under —
/// see `crate::store::mail` for how `thread_mailboxes` keeps a *per-mailbox*
/// view of the same thread for the inbox's own ordering, which can
/// legitimately differ (a message that landed only in Archive should not
/// move a thread up the Inbox). A thread read from a list has that per-mailbox
/// date as its `last_date`: the date it is listed by.
///
/// `snippet`, `starred` and `has_attachments` are aggregates on the same
/// terms: `snippet` is the newest message's own `Message::snippet`, and
/// `starred`/`has_attachments` are true when *any* message in the thread is
/// flagged, or carries an attachment. `#[serde(default)]` on all three: a
/// `Thread` sealed before these existed still decodes, as an empty snippet
/// and both flags false, which is exactly what "recompute has not run
/// against this row since these aggregates were added" already means -- the
/// next write that touches the thread fills them in for real, since
/// `jatayu_store_sql::mail::write::recompute_thread` is the one place all
/// three are actually computed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    pub id: ThreadId,
    pub account_id: AccountId,
    pub subject: String,
    #[serde(default)]
    pub participants: Vec<Address>,
    pub last_date: Timestamp,
    pub message_count: u32,
    pub unread_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<Timestamp>,
    /// The newest message's `Message::snippet` -- what a thread row shows
    /// under the subject without opening it.
    #[serde(default)]
    pub snippet: String,
    /// True when any message in the thread carries `\Flagged`.
    #[serde(default)]
    pub starred: bool,
    /// True when any message in the thread has at least one attachment.
    #[serde(default)]
    pub has_attachments: bool,
    /// `message_count` the last time `jatayu_service::mail::ai`'s
    /// categorisation pass sent this thread's newest message to the model,
    /// whatever label came back -- including "still other". `None` means
    /// never asked.
    ///
    /// What stops the bug the field exists to fix: without a marker, a
    /// thread the model reads and still calls "other" is exactly as
    /// eligible next tick as one it has never seen, so every `Other` thread
    /// past the newest page is asked again, forever, for no new
    /// information. Comparing this to the thread's *current*
    /// `message_count` is the whole rule -- equal means "asked, and nothing
    /// has arrived since", so `jatayu_service::mail::ai::categorize_account`
    /// skips it; a new message moves `message_count` past this value, which
    /// is what makes the thread eligible again without this field ever
    /// needing to be cleared.
    ///
    /// Sealed, not a clear column: it is read only after
    /// `MailStore::threads_in_category` has already fetched the page (the
    /// filter is applied in `jatayu_service::mail::ai`, not in SQL), so it
    /// costs nothing to keep beside `participants` and `snippet` rather
    /// than in a column of its own. `#[serde(default)]` so a `Thread` sealed
    /// before this field existed still decodes, as `None` -- exactly what
    /// "never asked under this scheme" already means.
    ///
    /// A storage-layer `category_source: Rules | Model | Person` on
    /// `Message` (once merged) would let this same question be answered
    /// from the newest message's own record instead -- "already `Model`"
    /// meaning the same thing this field means today. Until then, this is
    /// the fallback the finding that added it names explicitly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_categorize_asked_at_count: Option<u32>,
    /// As [`Thread::ai_categorize_asked_at_count`], for
    /// `jatayu_service::mail::ai`'s auto-draft pass -- "reply: false" is
    /// its own answer, on the same terms "still other" is categorisation's,
    /// and gets the same treatment: recorded once asked, re-asked only once
    /// a new message moves `message_count` past it.
    ///
    /// Kept apart from `ai_categorize_asked_at_count` rather than shared
    /// with it, even though the two passes never race each other today
    /// (categorisation only reads `Category::Other` threads, auto-draft
    /// only `Category::Important` ones, and a `Thread` carries one
    /// `category` at a time): the moment categorisation itself promotes a
    /// thread from `Other` to `Important`, a shared marker written by that
    /// same call would make auto-draft believe it had already asked about
    /// a thread it has never actually seen, and skip the one thread most
    /// worth asking about -- the one that had just been decided
    /// interesting. Two independent fields cost one more `Option<u32>` and
    /// remove that coupling entirely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_auto_draft_asked_at_count: Option<u32>,
    /// As [`Thread::ai_categorize_asked_at_count`], for the model-assisted
    /// pass that promotes an `Important` thread to [`Category::Priority`]
    /// -- "needs the person soon" is its own answer, on the same terms
    /// "still other" is categorisation's and "reply: false" is
    /// auto-draft's, and gets the same treatment: recorded once asked,
    /// re-asked only once a new message moves `message_count` past it.
    ///
    /// Kept apart from `ai_categorize_asked_at_count` and
    /// `ai_auto_draft_asked_at_count` for the same reason those two are
    /// kept apart from each other: this pass reads `Important` threads,
    /// the other two read `Other` and `Important` ones respectively for a
    /// different question each, and a shared marker written by one would
    /// make another believe it had already asked about a thread it has
    /// never actually seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_priority_asked_at_count: Option<u32>,
    /// Which of the person's own categories (Settings → Mail sorting) a
    /// decision model sorted this thread into -- see [`super::SortedAs`],
    /// including why it names the message it was decided for. `None` for a
    /// thread no decision model has sorted, or one that has moved on since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sorted_as: Option<super::SortedAs>,
    /// When a decision model was last asked about this thread, whatever it
    /// answered -- see [`super::SortMark`]. `None`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_sorted: Option<super::SortMark>,
    /// Somebody waiting on the person, or the person waiting on somebody --
    /// see [`super::follow_up`]. `None` for a thread that is not, has not been
    /// asked about, has moved on since, or was dismissed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up: Option<super::FollowUp>,
    /// When the follow-up pass last asked about this thread -- see
    /// [`super::FollowUpMark`]. `None`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_up_asked: Option<super::FollowUpMark>,
    /// When the deadline pass (`jatayu_service::mail::deadlines`) last asked
    /// whether this thread's newest message wants something done by a date,
    /// and about which message -- the same mark the follow-ups keep, on the
    /// same terms. `None`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline_asked: Option<super::FollowUpMark>,
}

// ---- drafts ---------------------------------------------------------------

/// Where a [`Draft`] is in its life. `Queued` carries the [`OpId`] of the
/// outbox entry sending it, so the compose window can show "sending…" and
/// still be the same record if the send fails and reverts to `Editing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DraftState {
    Editing,
    Queued { op: OpId },
    Sent,
    Discarded,
}

impl DraftState {
    /// The discriminant a clear `drafts.state` column holds — never the
    /// `OpId` inside `Queued`, which stays inside the sealed payload.
    pub fn as_str(&self) -> &'static str {
        match self {
            DraftState::Editing => "editing",
            DraftState::Queued { .. } => "queued",
            DraftState::Sent => "sent",
            DraftState::Discarded => "discarded",
        }
    }
}

/// One file attached to a [`Draft`]: the blob holding its bytes, and the
/// name and MIME type [`jatayu_mail::outbox::execute`]'s `Send` and
/// `AppendDraft` arms need to build a real MIME part from it, rather than
/// the placeholder `"attachment"` / `application/octet-stream` a bare
/// [`BlobId`] would leave them guessing at. Filled in wherever a draft's
/// attachment is first uploaded — the compose window's own attach command —
/// so the outbox executor never has to invent either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachment {
    pub blob: BlobId,
    pub filename: String,
    pub mime_type: String,
}

/// Where this crate's own last `APPEND` of a [`Draft`] to the account's
/// Drafts mailbox landed — `mailbox`, the server's own folder name, and
/// `uid`, `APPENDUID`'s answer for it. Persisted on the draft itself, rather
/// than kept in memory on the service that ran the append, so that
/// [`jatayu_mail::outbox::execute`]'s `AppendDraft` arm still finds the
/// stale copy to delete after a restart — see that function's own module
/// docs for the trade a memory-only version used to make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DraftServerCopy {
    pub mailbox: String,
    pub uid: u32,
    /// That copy's own `Message-ID`, which finds it again in Gmail's Trash
    /// once it has been replaced. `None` for a copy recorded before this was
    /// kept, or one this app did not upload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

impl DraftServerCopy {
    /// This copy's own `Message-ID`, when it has a real one: not the `uid:N`
    /// stand-in sync gives a message without one -- which `edit_thread_draft`
    /// takes over along with the rest, and which names nothing outside the
    /// mailbox it came from (see `Vault::mail_message_by_header`).
    pub fn real_message_id(&self) -> Option<&str> {
        self.message_id.as_deref().filter(|id| !id.is_empty() && !id.starts_with("uid:"))
    }

    /// Is `message` -- stored by sync, filed at `filed` -- this copy?
    ///
    /// By `Message-ID` when the copy has a real one: each upload mints its
    /// own, and it is the one thing that survives Gmail, which files a draft
    /// under its Drafts label at All Mail's uid, never the Drafts uid
    /// `APPENDUID` gave the upload -- so by uid, every copy there was
    /// nobody's, and showed in its thread as somebody else's draft while it
    /// was still being written. And then by that alone, since a uid there can
    /// as easily name another draft. By mailbox and uid only for a copy with
    /// no real `Message-ID` to go by.
    pub fn is<'a>(
        &self,
        message: &Message,
        filed: impl IntoIterator<Item = (&'a str, u32)>,
    ) -> bool {
        fn bare(id: &str) -> &str {
            id.trim().trim_start_matches('<').trim_end_matches('>')
        }
        match self.real_message_id() {
            Some(id) => bare(id) == bare(&message.message_id_header),
            None => {
                filed.into_iter().any(|(mailbox, uid)| mailbox == self.mailbox && uid == self.uid)
            }
        }
    }
}

/// What every copy of a draft this app uploads carries in its `Message-ID`
/// before the `@`: random hex unique to the upload, then this, then the
/// draft's id -- `3f…9a.draft-0190…@example.com` ([`draft_copy_mark`]).
///
/// So a copy names its draft by itself. A thread used to know a copy as its
/// draft's only while it was that draft's last upload
/// ([`Draft::server_copy`], [`DraftServerCopy::is`]): one that synced before
/// the draft heard where its upload had landed, or that outlived the upload
/// that replaced it -- left filed under a Gmail label when the copy was
/// forgotten from Drafts and All Mail -- showed in its thread as somebody
/// else's draft, under the reply still being written, there after one sync
/// and gone after the next, with every autosave.
const DRAFT_COPY_MARK: &str = ".draft-";

/// The part of an uploaded copy's `Message-ID` that names `draft`: what goes
/// after the upload's own random hex and before the `@`. See
/// [`DRAFT_COPY_MARK`].
pub fn draft_copy_mark(draft: DraftId) -> String {
    format!("{DRAFT_COPY_MARK}{}", draft.as_uuid().simple())
}

/// The draft a copy is an upload of, read from its `Message-ID` -- with or
/// without its angle brackets -- when this app uploaded it ([`draft_copy_mark`]).
/// `None` for every other message.
pub fn draft_of_copy(message_id_header: &str) -> Option<DraftId> {
    let bare = message_id_header.trim().trim_start_matches('<').trim_end_matches('>');
    let (local, _) = bare.rsplit_once('@')?;
    let (upload, id) = local.rsplit_once(DRAFT_COPY_MARK)?;
    if upload.is_empty() || id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    uuid::Uuid::try_parse(id).ok().map(DraftId)
}

/// A `text/calendar` part to attach when this draft is sent — today, always
/// an iTIP `REPLY` built by `jatayu_mail::invite::build_reply` for
/// `respond_to_invite`, kept on the draft rather than passed alongside it so
/// that a queued send surviving a restart still knows to attach it.
/// `#[serde(default)]` on the same forward-compatibility terms as
/// [`Draft::server_copy`]: a draft sealed before this field existed decodes
/// as `None`, exactly "no calendar part", which is what it always meant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct DraftCalendarPart {
    /// The iTIP method this part carries, upper-case (`"REPLY"`) — a plain
    /// `String` rather than [`InviteMethod`], because a `DraftCalendarPart`
    /// is never anything this application reads back as an invitation; it is
    /// only ever built once, for `mail-builder`'s `Content-Type: text/calendar;
    /// method=…` parameter, and `InviteMethod` deliberately does not name
    /// every method iTIP defines (see that enum's own docs).
    pub method: String,
    /// The `.ics` bytes themselves, verbatim — what
    /// `jatayu_mail::compose::build` writes as the calendar part's body.
    pub ics: Vec<u8>,
}

/// A message being written — by the person, by the assistant asked to, or
/// by the auto-draft pass phase 7 adds. See the plan's data model for why
/// this is a record with three possible writers rather than compose-box
/// state: whoever writes it, it is edited in the same editor and sent by
/// the same [`Op`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: DraftId,
    pub account_id: AccountId,
    /// Which of the account's identities this is sent as — an address from
    /// `Account::identities`, or the account's own.
    pub identity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_reply_to: Option<MailMessageId>,
    #[serde(default)]
    pub to: Vec<Address>,
    #[serde(default)]
    pub cc: Vec<Address>,
    #[serde(default)]
    pub bcc: Vec<Address>,
    pub subject: String,
    /// The body as the compose editor holds it: a `<p>` is a line, Enter's
    /// next one straight under it, and an empty `<p></p>` a blank line -- what
    /// `jatayu_mail::compose::line_spaced` sends as unspaced lines. Whatever
    /// writes one in paragraphs instead goes through
    /// [`compose::paragraphs_as_lines`](crate::mail::compose::paragraphs_as_lines).
    pub body_html: String,
    #[serde(default)]
    pub attachments: Vec<DraftAttachment>,
    /// Where this draft's last `AppendDraft` landed on the server, if it has
    /// ever had one. `#[serde(default)]` so a draft sealed before this field
    /// existed still decodes — as `None`, exactly what "never appended yet"
    /// already means — the same forward-compatibility every field added to
    /// a sealed record here keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_copy: Option<DraftServerCopy>,
    /// See [`DraftCalendarPart`]. `#[serde(default)]` for the same
    /// forward-compatibility reason `server_copy` already has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_part: Option<DraftCalendarPart>,
    /// The `Message-ID` minted for this draft's first send attempt, kept
    /// stable across every retry -- see
    /// `jatayu_mail::outbox::Outgoing::message_id`'s own docs for why a
    /// stable id is what lets a `Send` op recovered from `InFlight` ask the
    /// server whether it already arrived rather than risking a duplicate.
    /// `None` until a `Send` op has actually built this draft once;
    /// `#[serde(default)]` so a draft sealed before this field existed
    /// still decodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub origin: Origin,
    pub state: DraftState,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Who last changed `to`, `cc` or `bcc` on this draft *without* the
    /// person seeing it happen through compose -- set by `update_draft`
    /// (`jatayu_core::agent::tools::mail`) when the caller is
    /// `Assistant` or `Mcp` and the call actually touched one of the three,
    /// cleared by `jatayu_service::domains::mail::save_draft` only when
    /// that save itself changes one of the three.
    ///
    /// Clearing on *every* save, which this once did, emptied the field
    /// before anything could read it: compose autosaves while a person
    /// types and flushes once more immediately before sending, so a single
    /// keystroke anywhere in the message erased the record of an address
    /// somebody else had put on it. A person changing the recipients is
    /// the event that genuinely retires the mark, because by then they
    /// have looked at the addresses and said what they should be.
    ///
    /// What lets `send_draft`'s own confirmation card say "recipients
    /// changed by the assistant" for a draft whose `to`/`cc`/`bcc` an
    /// injected instruction inside some other tool's result talked a model
    /// into widening -- see `describe_send_draft`'s own docs for the
    /// finding this answers. `#[serde(default)]` so a draft sealed before
    /// this field existed still decodes, as `None` -- exactly what "the
    /// person's own recipients, unchanged since they last looked" already
    /// means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipients_changed_by: Option<Origin>,
    /// Why the last attempt to send this draft did not go out, in the
    /// server's (or this app's) own words: set when a `Send` failed for good
    /// and the draft came back to [`DraftState::Editing`], and while a
    /// queued one is still being retried; cleared when it is queued again or
    /// sent. Without it a send that failed only looked like a draft
    /// reappearing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_error: Option<String>,
    /// The message whose list this draft asks to be taken off: set on the
    /// email an unsubscribe queues (`jatayu-service`'s `mail::unsubscribe`),
    /// so a send that fails for good can take back the "asked" that message
    /// was marked with ([`super::ListUnsubscribe::asked_at`]) -- the thread
    /// must not go on saying "Unsubscribed" about an email nobody received.
    /// `None` on every other draft.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unsubscribes: Option<MailMessageId>,
}

impl Draft {
    pub fn new(account_id: AccountId, identity: impl Into<String>, origin: Origin) -> Self {
        let now = Timestamp::now();
        Self {
            id: DraftId::new(),
            account_id,
            identity: identity.into(),
            in_reply_to: None,
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: String::new(),
            body_html: String::new(),
            attachments: Vec::new(),
            server_copy: None,
            calendar_part: None,
            message_id: None,
            origin,
            state: DraftState::Editing,
            created_at: now,
            updated_at: now,
            recipients_changed_by: None,
            send_error: None,
            unsubscribes: None,
        }
    }
}

impl Timestamped for Draft {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

// ---- the outbox -----------------------------------------------------------

/// Who asked for an [`Op`]. The one place every path to a mail server meets
/// — see the plan's "What an action does" — which is what lets a thread say
/// "archived by the assistant" and lets an unattended run's report list
/// exactly what it touched.
///
/// Only the variant's own name is ever a clear column (`ops.origin`,
/// `drafts.origin`); `conversation`, `run` and `client` stay inside the
/// sealed payload, the same trade every other pointer in this crate makes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Origin {
    Person,
    Assistant { conversation: String },
    Routine { run: String },
    Mcp { client: String },
}

impl Origin {
    /// The clear-column discriminant. Stable, and never containing the
    /// conversation id, run id or client name that make the full variant
    /// identifying.
    pub fn kind(&self) -> &'static str {
        match self {
            Origin::Person => "person",
            Origin::Assistant { .. } => "assistant",
            Origin::Routine { .. } => "routine",
            Origin::Mcp { .. } => "mcp",
        }
    }

    /// Is this a caller [`crate::mail::rate_limit`] applies to?
    ///
    /// Exactly `Assistant` and `Mcp`, per the plan's own words ("ops from
    /// `Assistant` and `Mcp` are rate-limited per turn and per minute") —
    /// deliberately *not* `Routine`, which is unattended in a different
    /// sense (phase 5's "unattended runs never send") but is not the flood
    /// risk a model turn or a chatty external client is: a routine enqueues
    /// at most the handful of ops its own trigger fires, never in a tight
    /// loop a person is driving.
    pub fn is_rate_limited(&self) -> bool {
        matches!(self, Origin::Assistant { .. } | Origin::Mcp { .. })
    }
}

/// What an [`Op`] asks the account task to do. Named exactly after the
/// plan's list, with data only where the action needs it: a destination
/// mailbox to move to, a label's name, a time to wake a snoozed thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OpKind {
    MarkRead,
    MarkUnread,
    Star,
    Unstar,
    Archive,
    Trash,
    Move {
        to: MailboxId,
    },
    Label {
        label: String,
    },
    Unlabel {
        label: String,
    },
    Snooze {
        until: Timestamp,
    },
    Send,
    AppendDraft,
    /// Remove a discarded draft's own last `AppendDraft` copy from the
    /// server's Drafts mailbox -- [`Vault::discard_draft`] enqueues this
    /// only when [`Draft::server_copy`] is `Some`, since a draft discarded
    /// before its first autosave ever reached the server has nothing to
    /// delete. See `jatayu_service::mail::outbox`'s "a draft's server copy"
    /// module docs for why this is its own op rather than folded into the
    /// local-only write [`Vault::discard_draft`] already makes.
    ///
    /// [`Vault::discard_draft`]: crate::vault::Vault::discard_draft
    DiscardDraft,
    /// Delete, for good, `messages`' copies in `from` -- a Trash or Spam,
    /// and never anywhere else: see [`MailboxRole::empties`]. What "Delete
    /// forever" and emptying a mailbox both queue, one op per thread.
    ///
    /// `messages` is what the thread had in `from` when the person said yes,
    /// so a reply filed there afterwards is not deleted unseen by an op that
    /// waited to run. Only `from`'s copies go: a conversation with one
    /// message in Trash and the rest in the Inbox keeps the rest.
    DeleteForever {
        from: MailboxId,
        messages: Vec<MailMessageId>,
    },
}

impl OpKind {
    /// Does this op change [`Message::flags`] or [`Message::labels`] the
    /// moment it is enqueued, ahead of the server confirming it? Read by
    /// [`crate::mail::outbox::apply_optimistic`] — see its docs for why a
    /// `Move`, `Snooze`, `Send` or `AppendDraft` is deliberately not one of
    /// these: each changes something [`apply_optimistic`] does not reach
    /// (mailbox membership, a thread's own state, a draft's state), which is
    /// the sync engine's job once it exists, not this pure function's.
    ///
    /// [`apply_optimistic`]: crate::mail::outbox::apply_optimistic
    pub fn is_flag_change(&self) -> bool {
        matches!(
            self,
            OpKind::MarkRead
                | OpKind::MarkUnread
                | OpKind::Star
                | OpKind::Unstar
                | OpKind::Label { .. }
                | OpKind::Unlabel { .. }
        )
    }
}

/// What a target of an [`Op`] is — a whole thread, one message within it, or
/// a draft being sent or appended.
// Adjacently tagged (`tag`/`content`), not internally tagged like the
// other enums in this module: an internal tag needs to inject its `"type"`
// key into a JSON *object*, and a newtype variant holding an id -- these are
// all typed ids, which serialise as a bare string -- has no object to inject
// it into. `OpKind` and the rest are all struct-shaped variants, where an
// internal tag works fine; this is the one enum in the module whose
// variants are newtypes over a single scalar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", content = "id", rename_all = "camelCase")]
pub enum OpTarget {
    Thread(ThreadId),
    Message(MailMessageId),
    Draft(DraftId),
}

/// Where one [`Op`] is in its life. See [`crate::mail::outbox`] for the
/// legal transitions between these.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum OpState {
    Pending,
    InFlight,
    Done,
    /// `permanent` is what tells the drain loop to stop retrying and, per
    /// the plan, reverse the local change rather than leave it disagreeing
    /// with the server forever. A transient failure (the network is down)
    /// is `permanent: false` and goes back to `Pending` with a longer
    /// backoff instead of landing here.
    Failed {
        permanent: bool,
        message: String,
    },
    Cancelled,
}

impl OpState {
    pub fn as_str(&self) -> &'static str {
        match self {
            OpState::Pending => "pending",
            OpState::InFlight => "in_flight",
            OpState::Done => "done",
            OpState::Failed { .. } => "failed",
            OpState::Cancelled => "cancelled",
        }
    }
}

/// One entry in the outbox: the local write already happened; this is what
/// still has to reach the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Op {
    pub id: OpId,
    pub account_id: AccountId,
    pub kind: OpKind,
    pub target: OpTarget,
    /// Not before this instant. Undo-send and send-later are both this
    /// field, set further out — see [`crate::mail::outbox::undo_send_delay`].
    pub not_before: Timestamp,
    pub attempts: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    pub state: OpState,
    pub origin: Origin,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Op {
    pub fn new(account_id: AccountId, kind: OpKind, target: OpTarget, origin: Origin) -> Self {
        let now = Timestamp::now();
        Self {
            id: OpId::new(),
            account_id,
            kind,
            target,
            not_before: now,
            attempts: 0,
            last_error: None,
            state: OpState::Pending,
            origin,
            created_at: now,
            updated_at: now,
        }
    }

    /// The same op, waking no earlier than `not_before` — what queuing a
    /// send builds on top of [`Op::new`].
    pub fn not_before(mut self, not_before: Timestamp) -> Self {
        self.not_before = not_before;
        self
    }
}

impl Timestamped for Op {
    fn touch(&mut self) {
        self.updated_at = Timestamp::now();
    }
}

// ---- remote-image permissions ----------------------------------------------

/// The standing allow-list a remote image is checked against: senders and
/// domains someone has said yes to for good, kept sealed in the vault
/// exactly the way `AgentSettings` is (`crate::store::agent`) — see
/// `jatayu-service::mail::view` for the per-message *one-off* allowance,
/// which is deliberately not part of this record at all, because it does
/// not outlive the session that granted it.
///
/// One vault-wide list rather than one per account: a person who trusts
/// `newsletter@example.com` on one mailbox trusts the same address on
/// another, and a second copy of the same list per account would only be
/// somewhere for the two to quietly disagree.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RemoteImageSettings {
    /// Exact sender addresses, lower-cased for comparison — see
    /// [`RemoteImageSettings::allows`].
    #[serde(default)]
    pub senders: Vec<String>,
    /// Domains a sender's address may end in — `example.com` allows
    /// `anyone@example.com` and `anyone@mail.example.com`.
    #[serde(default)]
    pub domains: Vec<String>,
}

impl RemoteImageSettings {
    /// Does this settled allow-list clear `sender` to load its images?
    ///
    /// Case-insensitive on both sides — mail headers are not consistent
    /// about casing, and a person typing an address into the settings pane
    /// should not have to match it exactly. A domain matches the sender's
    /// address by suffix on a label boundary (`example.com` matches
    /// `mail.example.com` but not `evilexample.com`), never by a bare
    /// substring.
    pub fn allows(&self, sender: &str) -> bool {
        let sender = sender.trim().to_ascii_lowercase();
        if self.senders.iter().any(|s| s.eq_ignore_ascii_case(&sender)) {
            return true;
        }
        let Some((_, host)) = sender.rsplit_once('@') else {
            return false;
        };
        self.domains.iter().any(|d| {
            let d = d.trim().to_ascii_lowercase();
            !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
        })
    }

    /// `sender` added if it is not already there. Case preserved for
    /// display, matched case-insensitively by [`RemoteImageSettings::allows`].
    pub fn allow_sender(&mut self, sender: &str) {
        let sender = sender.trim();
        if !sender.is_empty() && !self.senders.iter().any(|s| s.eq_ignore_ascii_case(sender)) {
            self.senders.push(sender.to_string());
        }
    }

    pub fn allow_domain(&mut self, domain: &str) {
        let domain = domain.trim();
        if !domain.is_empty() && !self.domains.iter().any(|d| d.eq_ignore_ascii_case(domain)) {
            self.domains.push(domain.to_string());
        }
    }

    /// Remove a sender or a domain, whichever was passed. A no-op if neither
    /// was on the list, which `mail::view::revoke_remote_image_allowance`
    /// relies on rather than treating as an error — revoking something
    /// already gone is not a mistake worth failing a command over.
    pub fn revoke(&mut self, sender: Option<&str>, domain: Option<&str>) {
        if let Some(sender) = sender {
            self.senders.retain(|s| !s.eq_ignore_ascii_case(sender));
        }
        if let Some(domain) = domain {
            self.domains.retain(|d| !d.eq_ignore_ascii_case(domain));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uploaded_copy_names_its_draft_and_nothing_else_does() {
        let draft = DraftId::new();
        let id = format!("3f2a9c{}@example.com", draft_copy_mark(draft));
        assert_eq!(draft_of_copy(&id), Some(draft));
        assert_eq!(draft_of_copy(&format!("<{id}>")), Some(draft), "with its brackets");
        assert_eq!(draft_of_copy(&format!("  <{id}>  ")), Some(draft));
        // Mail that is not one of this app's uploads names no draft.
        for other in [
            "3f2a9c@example.com",
            "uid:42",
            "",
            "draft-0190@example.com",
            &format!("{}@example.com", draft_copy_mark(draft)),
            &format!("3f{}", draft_copy_mark(draft)),
            "3f.draft-not-a-uuid@example.com",
            "3f.draft-0190abcd@example.com",
        ] {
            assert_eq!(draft_of_copy(other), None, "{other:?}");
        }
    }

    #[test]
    fn message_flags_round_trip_through_their_bit_packing() {
        let f = MessageFlags {
            seen: true,
            answered: false,
            flagged: true,
            draft: false,
            deleted: true,
        };
        assert_eq!(MessageFlags::from_bits(f.bits()), f);
        assert!(!f.unread());
        assert!(MessageFlags::default().unread(), "a fresh message starts unread");
    }

    #[test]
    fn every_bit_is_independent() {
        for seen in [false, true] {
            for answered in [false, true] {
                for flagged in [false, true] {
                    for draft in [false, true] {
                        for deleted in [false, true] {
                            let f = MessageFlags { seen, answered, flagged, draft, deleted };
                            assert_eq!(MessageFlags::from_bits(f.bits()), f);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn category_round_trips_through_its_wire_name() {
        for c in Category::ALL {
            assert_eq!(Category::parse(c.as_str()), Some(c));
        }
        assert_eq!(Category::parse("nonsense"), None);
    }

    #[test]
    fn mailbox_role_round_trips_through_its_wire_name() {
        for r in MailboxRole::ALL {
            assert_eq!(MailboxRole::parse(r.as_str()), Some(r));
        }
    }

    #[test]
    fn origin_kind_never_carries_the_identifying_field() {
        assert_eq!(Origin::Person.kind(), "person");
        assert_eq!(Origin::Assistant { conversation: "secret-thread".into() }.kind(), "assistant");
        assert_eq!(Origin::Routine { run: "secret-run".into() }.kind(), "routine");
        assert_eq!(Origin::Mcp { client: "secret-client".into() }.kind(), "mcp");
    }

    #[test]
    fn only_the_assistant_and_mcp_are_rate_limited() {
        assert!(!Origin::Person.is_rate_limited());
        assert!(Origin::Assistant { conversation: "x".into() }.is_rate_limited());
        assert!(!Origin::Routine { run: "x".into() }.is_rate_limited(), "a routine fires rarely");
        assert!(Origin::Mcp { client: "x".into() }.is_rate_limited());
    }

    #[test]
    fn draft_state_as_str_never_carries_the_op_id() {
        let op = OpId::new();
        let s = DraftState::Queued { op }.as_str();
        assert_eq!(s, "queued");
        assert!(!s.contains(&op.to_string()));
    }

    #[test]
    fn model_text_removes_quotes_and_the_signature() {
        let body = Body {
            message_id: MailMessageId::new(),
            html_sanitised: String::new(),
            text: "Sure, sounds good.\n\nOn Tue, wrote:\n> the original\n\n--\nSent from my phone"
                .into(),
            quoted_ranges: vec![(21, 49)],
            signature_range: Some((51, 74)),
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        let text = body.model_text();
        assert!(text.contains("Sure, sounds good."));
        assert!(!text.contains("the original"), "{text}");
        assert!(!text.contains("Sent from my phone"), "{text}");
    }

    #[test]
    fn model_text_with_no_cuts_is_the_whole_body() {
        let body = Body {
            message_id: MailMessageId::new(),
            html_sanitised: String::new(),
            text: "just this".into(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        assert_eq!(body.model_text(), "just this");
    }

    #[test]
    fn model_text_clamps_ranges_past_the_end_rather_than_panicking() {
        let body = Body {
            message_id: MailMessageId::new(),
            html_sanitised: String::new(),
            text: "short".into(),
            quoted_ranges: vec![(2, 9_999)],
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        assert_eq!(body.model_text(), "sh");
    }

    #[test]
    fn model_text_never_panics_on_a_cut_landing_inside_a_multibyte_character() {
        // "café" -- the 'é' is two bytes, so a range ending at byte 4 (its
        // first byte) must not split it.
        let body = Body {
            message_id: MailMessageId::new(),
            html_sanitised: String::new(),
            text: "café shop".into(),
            quoted_ranges: vec![(4, 6)],
            signature_range: None,
            parts: Vec::new(),
            remote_images: Vec::new(),
        };
        // Nudged to a boundary rather than panicking; the exact split is
        // less important than surviving it.
        let _ = body.model_text();
    }

    #[test]
    fn is_flag_change_covers_exactly_the_ops_that_touch_a_message_in_place() {
        let flag_changes = [
            OpKind::MarkRead,
            OpKind::MarkUnread,
            OpKind::Star,
            OpKind::Unstar,
            OpKind::Label { label: "x".into() },
            OpKind::Unlabel { label: "x".into() },
        ];
        for kind in &flag_changes {
            assert!(kind.is_flag_change(), "{kind:?}");
        }
        let not_flag_changes = [
            OpKind::Archive,
            OpKind::Trash,
            OpKind::Move { to: MailboxId::new() },
            OpKind::Snooze { until: Timestamp::now() },
            OpKind::Send,
            OpKind::AppendDraft,
            OpKind::DiscardDraft,
            OpKind::DeleteForever { from: MailboxId::new(), messages: Vec::new() },
        ];
        for kind in &not_flag_changes {
            assert!(!kind.is_flag_change(), "{kind:?}");
        }
    }
}
