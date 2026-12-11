//! Newtype wrappers around UUIDs so that a `JournalId` can never be passed
//! where an `EntryId` is expected.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

macro_rules! typed_id {
    ($name:ident, $kind:literal) => {
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(transparent)]
        pub struct $name(pub Uuid);

        impl $name {
            pub const KIND: &'static str = $kind;

            /// UUIDv7 — time-ordered, so ids sort chronologically and index
            /// well in a B-tree without a separate sort column.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            pub fn as_uuid(&self) -> &Uuid {
                &self.0
            }

            pub fn parse(s: &str) -> Result<Self, uuid::Error> {
                Ok(Self(Uuid::parse_str(s)?))
            }

            /// A short, human-quotable form: the last eight hex digits.
            ///
            /// The *leading* digits of a UUIDv7 are a millisecond timestamp,
            /// so every id minted in the same period shares them -- a prefix
            /// makes a useless label and, worse, a colliding file name. The
            /// trailing digits are random, so they actually distinguish.
            pub fn short(&self) -> String {
                let hex = self.0.simple().to_string();
                hex[hex.len() - 8..].to_string()
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", $kind, self.0)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse(s)
            }
        }

        impl From<Uuid> for $name {
            fn from(u: Uuid) -> Self {
                Self(u)
            }
        }
    };
}

typed_id!(JournalId, "journal");
typed_id!(EntryId, "entry");
// Writing that is not a day. See `crate::note`.
typed_id!(NoteId, "note");

// The assistant's standing work, and its log. See `crate::routine`.
typed_id!(RoutineId, "routine");
typed_id!(RoutineRunId, "run");
// Work the assistant does in the background, started from a conversation.
// See `crate::job`.
typed_id!(JobId, "job");
// Work the assistant prepared and did not do. See `crate::proposal`.
typed_id!(ProposalId, "proposal");
// One use of writing help over text selected anywhere on the desktop. See
// `crate::writing`.
typed_id!(WritingId, "writing");
// Something deleted and kept for a while in Recently deleted. See
// `crate::trash`.
typed_id!(TrashId, "trash");

// Meeting notes. A `RecordingId` names one call being (or once) recorded, a
// `TranscriptId` what was said in it, and a `VoiceprintId` a voice. See
// `crate::meeting`. A `TemplateId` names a shape to start writing from --
// an entry, a note or a meeting's notes -- and lives here because meetings
// were the first to have one. See `crate::template`.
typed_id!(RecordingId, "recording");
typed_id!(TranscriptId, "transcript");
typed_id!(VoiceprintId, "voiceprint");
typed_id!(TemplateId, "template");

// The task domain. Separate newtypes for the same reason as above: a
// `TaskId` and a `ProjectId` are both UUIDs and are never interchangeable,
// and a `BlockId` addresses a span of time rather than a thing to do.
typed_id!(ProjectId, "project");
typed_id!(TaskId, "task");
typed_id!(BlockId, "block");

// The calendar domain. A `CalendarId` names a subscription -- a feed you
// added -- and an `EventId` one occurrence read out of it. Events are minted
// fresh on every sync and are never referred to by anything else, so the id
// is an addressing detail rather than a durable name; the durable name is
// the event's `uid`, which comes from the publisher.
typed_id!(CalendarId, "calendar");
typed_id!(EventId, "event");

// The library domain. A `KindId` names a shelf -- Books, Films, the one you
// invented for wines -- an `ItemId` one thing on it, and a `LogId` one
// occasion on which you did something about that thing. Three newtypes for
// the same reason as everywhere above: they are all UUIDs and none of them
// is interchangeable with another.
typed_id!(KindId, "kind");
typed_id!(ItemId, "item");
typed_id!(LogId, "log");

// The Feed: something followed, and a story it brought. `NewsSourceId`
// rather than `SourceId` because `websearch::Source` already owns the bare
// name at the crate root. See `crate::news`.
typed_id!(NewsSourceId, "news_source");
typed_id!(StoryId, "story");
// Up Next, and the Feed's memory of what was read and heard. See
// `crate::news::listening`.
typed_id!(QueueEntryId, "queue_entry");
typed_id!(ConsumptionId, "consumption");

// Money: one sign-in at a bank, an account it brought (or one kept by hand),
// a transaction in it, and the categories and rules that sort them. `Txn`
// rather than `Transaction`, which the store crates already mean something
// by. See `crate::money`.
typed_id!(BankLinkId, "bank_link");
typed_id!(BankAccountId, "bank_account");
typed_id!(TxnId, "txn");
typed_id!(MoneyCategoryId, "money_category");
typed_id!(MoneyRuleId, "money_rule");

// Screen time: one run of an app or a site having somebody's attention, a
// person's label for an app or a site, and the categories labels file them
// under. See `crate::screentime`.
typed_id!(ScreenSpanId, "screen_span");
typed_id!(ScreenAppId, "screen_app");
typed_id!(ScreenCategoryId, "screen_category");

// Files: one file in the catalog -- a plain file in the files folder or one
// sealed in the vault -- and an album of them. See `crate::files`.
typed_id!(FileId, "file");
typed_id!(AlbumId, "album");
// Health: a connection data arrives through, a workout, a medication and the
// doses taken of it, a condition, a lab result, a clinical document, an
// allergy, a food and a meal. Samples have no id -- see `crate::health`.
typed_id!(HealthSourceId, "health_source");
typed_id!(WorkoutId, "workout");
typed_id!(MedicationId, "medication");
typed_id!(DoseId, "dose");
typed_id!(ConditionId, "condition");
typed_id!(LabResultId, "lab_result");
typed_id!(HealthDocumentId, "health_document");
typed_id!(AllergyId, "allergy");
typed_id!(FoodId, "food");
typed_id!(MealId, "meal");

// The tracking domain. A `TrackerId` names a thing you decided to record --
// a habit, a supplement, a symptom -- and is a vault record in its own right,
// not a setting of any one journal; a `ReadingId` names one recorded value. The split matters more here than
// elsewhere: readings outlive the definition being renamed, re-coloured or
// archived, which is what makes a year of "how much did I sleep" comparable
// with itself.
typed_id!(TrackerId, "tracker");
typed_id!(ReadingId, "reading");

// The purpose domain. An `AreaId` names a part of a life -- family, work,
// yourself -- and a `GoalId` one outcome under one of those. Two newtypes
// rather than one because they are not interchangeable in either direction:
// a goal always belongs to exactly one area, and a record that points
// straight at an area is saying something a goal cannot say.
//
// Its `KIND` is `role`, the word storage spells areas with --
// the same word their AEAD label keeps, pinned in `tests/pinned_strings.rs`.
typed_id!(AreaId, "role");
typed_id!(GoalId, "goal");

// The assistant's domain. A `ConversationId` names a thread, a `MessageId`
// one turn in it, and a `MemoryId` one fact the assistant was asked to keep
// across all of them. The third is separate from the first two for the
// reason readings are separate from trackers: a memory outlives the
// conversation that produced it, and deleting a thread must not quietly
// retract what it taught. A `SkillId` names a process the assistant was
// given for a certain kind of request -- planning a trip, a weekly review --
// kept apart from a memory because it is instructions rather than a fact,
// loaded in full only when `read_skill` asks for it by name. See
// `crate::agent::Skill`.
typed_id!(ConversationId, "conversation");
typed_id!(MessageId, "message");
typed_id!(MemoryId, "memory");
typed_id!(SkillId, "skill");

// What the assistant knows, organised: a `MemoryTopicId` names one topic in
// the tree its memories are filed under ("Tastes › Films", "Work"), and a
// `ChangeId` one change it made on its own while nobody was watching -- a
// memory merged, a task moved -- kept with what it replaced so it can be
// undone. See `crate::agent::topics` and `crate::agent::changes`.
typed_id!(MemoryTopicId, "memory_topic");
typed_id!(ChangeId, "change");

// The mail domain's storage groundwork, laid in phase 0 of the mail plan
// ahead of the domain itself. A `PackId` names one pack -- a file of raw
// messages sealed one at a time, or the row a Postgres vault keeps instead --
// never a message on its own. See `crate::packstore`. `Mailbox`, `Message`
// and `Thread` ids arrive with the rest of the domain in a later phase.
typed_id!(PackId, "pack");

// Phase 1 of the mail plan: accounts. An `AccountId` names one mailbox
// provider you have signed in to -- see `crate::account`. It is a
// vault-level record, minted before mail or the calendar exist to use it,
// which is why it arrives on its own here rather than beside `PackId` above.
typed_id!(AccountId, "account");

// Phase 2 (and the draft/outbox records of phase 3) of the mail plan: the
// records `crate::mail` holds. `MailboxId` names one folder or Gmail label
// synced from an account; `MailMessageId` names one message -- called
// `Mail...` rather than the bare `MessageId` the assistant's own domain
// already uses above, since the two are never interchangeable and the crate
// root re-exports both; `ThreadId` names the conversation a message belongs
// to, by the server's own thread id where one exists and by JWZ threading
// where it does not; `DraftId` names a message being written, whoever is
// writing it; `OpId` names one entry in the outbox -- the one place every
// path to a mail server meets, so that undo, retry and "what did the
// assistant do" all read the same queue.
typed_id!(MailboxId, "mailbox");
typed_id!(MailMessageId, "mail_message");
typed_id!(ThreadId, "thread");
typed_id!(DraftId, "draft");
typed_id!(OpId, "op");

// A `ChatLinkId` names one bot account on a chat service through which its
// owner reaches the assistant from another device. See `crate::chat`.
typed_id!(ChatLinkId, "chat_link");

// A `ConnectionId` names one MCP server the assistant may use, signed in as
// one account. See `crate::connection`.
typed_id!(ConnectionId, "connection");

// A `NoticeId` names one thing the assistant told the person, or holds to
// tell them -- from any source, through the one router. See `crate::notice`.
typed_id!(NoticeId, "notice");

// A `UserId` names one person on a server that holds several people's
// vaults. Never inside a vault's records: it is the server's directory key
// (`jatayu_vault::users`), carried in a request's `Ctx` so a call reaches
// the right person's service. A personal installation has exactly one
// person and never mints one.
typed_id!(UserId, "user");

/// Content address of an attachment payload.
///
/// Blobs are content-addressed with BLAKE3 so that the same photo dropped into
/// two entries is stored once, and so that a corrupted blob is detectable.
///
/// In an encrypted vault the address is BLAKE3 *keyed* by a subkey of the
/// vault's own key -- see [`BlobId::keyed`] and `blobstore::address` -- not
/// the bare hash. The address is the one thing about a blob that is never
/// sealed: it is a file's name on disk and a column on a Postgres server.
/// A bare hash of the plaintext would let anybody holding a copy check it
/// against files they already have -- a site's favicon, a book's cover, a
/// newsletter's picture -- and so learn which sites are followed, which books
/// are on a shelf and which stories were opened, which is exactly what the
/// encryption is there to keep. Keyed, the same bytes still get the same
/// address within one vault, and a different one in every other.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(transparent)]
pub struct BlobId(
    #[serde(with = "hex32")]
    #[cfg_attr(feature = "schema", schemars(with = "String"))]
    pub [u8; 32],
);

impl BlobId {
    /// The unkeyed address: an unencrypted vault's, which hides nothing
    /// anyway, and a test's.
    pub fn of(bytes: &[u8]) -> Self {
        Self(*blake3::hash(bytes).as_bytes())
    }

    /// The address under `key`. See the type's doc.
    pub fn keyed(key: &[u8; 32], bytes: &[u8]) -> Self {
        Self(*blake3::keyed_hash(key, bytes).as_bytes())
    }

    pub fn to_hex(self) -> String {
        crate::hex::encode(&self.0)
    }

    pub fn parse(s: &str) -> Result<Self, crate::Error> {
        let s = s.trim();
        if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(crate::Error::Invalid(format!("{s:?} is not a blob id")));
        }
        let mut out = [0u8; 32];
        for (i, chunk) in s.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            let hi = (chunk[0] as char).to_digit(16).unwrap() as u8;
            let lo = (chunk[1] as char).to_digit(16).unwrap() as u8;
            out[i] = hi << 4 | lo;
        }
        Ok(Self(out))
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl fmt::Debug for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "blob({})", &self.to_hex()[..12])
    }
}

impl FromStr for BlobId {
    type Err = crate::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

mod hex32 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::BlobId(*v).to_hex())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let s = String::deserialize(d)?;
        super::BlobId::parse(&s).map(|b| b.0).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blob_id_round_trips_through_hex() {
        let id = BlobId::of(b"a photo of a cat");
        assert_eq!(BlobId::parse(&id.to_hex()).unwrap(), id);
        assert_eq!(id.to_hex().len(), 64);
    }

    #[test]
    fn blob_id_rejects_malformed_hex() {
        assert!(BlobId::parse("nope").is_err());
        assert!(BlobId::parse(&"z".repeat(64)).is_err());
    }

    #[test]
    fn short_ids_distinguish_ids_minted_together() {
        // The whole point: `id.to_string()[..8]` would be identical here.
        let ids: Vec<EntryId> = (0..64).map(|_| EntryId::new()).collect();
        let shorts: std::collections::BTreeSet<String> = ids.iter().map(EntryId::short).collect();
        assert_eq!(shorts.len(), ids.len(), "short ids collided");
        assert!(shorts.iter().all(|s| s.len() == 8));

        let prefixes: std::collections::BTreeSet<String> =
            ids.iter().map(|i| i.to_string()[..8].to_string()).collect();
        assert!(prefixes.len() < ids.len(), "prefixes were expected to collide");
    }

    #[test]
    fn typed_ids_are_time_ordered() {
        let a = EntryId::new();
        let b = EntryId::new();
        assert!(a < b, "uuidv7 ids should sort by creation time");
    }
}
