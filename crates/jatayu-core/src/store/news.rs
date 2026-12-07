//! Storage for the Feed: sources, what the refresher learned about each, the
//! stories they brought, and those stories' bodies.
//!
//! # Why this is its own trait
//!
//! The library's reason: a backend that keeps journals as Markdown files has
//! no opinion about a feed reader, and folding one into
//! [`JournalStore`](super::JournalStore) would oblige it to grow one. So the
//! domain is reached through [`JournalStore::news`](super::JournalStore::news),
//! `None` by default, and the interface reads
//! [`Capabilities::news`](super::Capabilities::news) to know whether to offer
//! the app at all.
//!
//! # The rules an implementation must keep
//!
//! Every one of these is in the conformance suite (`conformance/news.rs`):
//!
//! - **Deleting a source takes everything under it**: its stories (saved ones
//!   too -- unfollowing is the explicit act), their bodies, and its fetch
//!   state.
//! - **Inserting is idempotent by `(source_id, key)`.** A story already
//!   stored under that pair -- tombstone or not -- is left exactly as it is,
//!   and is not in the returned list. That is what makes a refresh safe to
//!   run as often as anybody likes, and what stops a feed that still lists an
//!   old item from bringing it back as new.
//! - **`read`, `saved` and `expired` are clear columns, and the columns win.**
//!   Every read fills those three fields from the columns, never from the
//!   sealed copy, so marking a thousand stories read is one `UPDATE` that
//!   decrypts nothing. [`NewsStore::update_story`] never touches them.
//! - **A mail-backed story's read state is the message's.** For a story with
//!   [`Story::mail_message`] set, `read` is the `SEEN` bit of that
//!   `mail_messages` row's `flags`, read through a join; its own column is
//!   ignored. A story whose message is gone is never listed.
//! - **Expiry leaves a tombstone.** An expired story keeps its row -- id,
//!   source, key, date -- with its sealed content cleared and its body
//!   deleted, and is never listed or counted again. A saved story never
//!   expires. A tombstone older than [`TOMBSTONE_DAYS`] is deleted outright.
//! - **A story's files are written only by [`NewsStore::set_story_files`].**
//!   [`NewsStore::update_story`] keeps whatever [`Story::files`] the stored
//!   copy has, whatever the record passed in says -- a refresh holding a copy
//!   read before a download finished must not unlink the episode. A clear
//!   index of which stories have files follows them (`news_story_files` in
//!   the SQL stores), and a story with a downloaded episode never expires --
//!   the show's keep policy decides when the episode goes -- nor does one in
//!   `keep`, which the caller fills with what is in Up Next. A story's other
//!   files (a transcript, a kept article, audio, a summary) do not keep it:
//!   they stay in Files as the Feed's memory of it when it is cleaned up, and
//!   with a source summarising everything, every story would have one.
//! - **Deleting a story leaves a tombstone** ([`NewsStore::delete_stories`]):
//!   the explicit act, so a saved story goes too, and its key keeps the
//!   article from coming back.
//! - **Up Next holds one entry per thing.** Putting an entry for something
//!   already queued under another id replaces that one. Deleting a source
//!   takes its stories' queue entries and ranks with it, but never a
//!   [`Consumption`]: what was read is remembered after the source is gone.
//! - **One consumption per thing,** keyed by [`ContentRef::key`] in the
//!   clear, as a queue entry and a rank are.
//!
//! [`TOMBSTONE_DAYS`]: crate::news::TOMBSTONE_DAYS

use crate::error::{Error, Result};
use crate::id::{BlobId, ConsumptionId, MailMessageId, NewsSourceId, QueueEntryId, StoryId};
use crate::news::{
    ConsumedQuery, Consumption, ContentRef, ExpireReport, ExpiryRule, FeedSettings, FetchState,
    NewsSource, QueueEntry, Rank, SourceCount, Story, StoryBody, StoryFiles,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Where a page of stories ends: newest first, so the next page is
/// everything strictly older than this `(published_at, id)` pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct StoryCursor {
    pub published_at: Timestamp,
    pub id: StoryId,
}

/// Filter and page for [`NewsStore::list_stories`]. All filters are ANDed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct StoryQuery {
    /// Restrict to these sources. Empty means every source.
    pub sources: Vec<NewsSourceId>,
    /// Only stories not yet read.
    pub unread_only: bool,
    /// Only saved stories.
    pub saved_only: bool,
    /// Only stories published at or after this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// Continue after this cursor.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<StoryCursor>,
    /// At most this many; `0` means [`StoryQuery::DEFAULT_LIMIT`].
    pub limit: u32,
}

impl StoryQuery {
    pub const DEFAULT_LIMIT: u32 = 50;
    pub const MAX_LIMIT: u32 = 500;

    /// The limit to actually use.
    pub fn limit(&self) -> u32 {
        match self.limit {
            0 => Self::DEFAULT_LIMIT,
            n => n.min(Self::MAX_LIMIT),
        }
    }
}

/// One page of stories, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct StoryPage {
    pub stories: Vec<Story>,
    /// Where the next page starts. `None` when this was the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<StoryCursor>,
}

/// The persistence contract for the Feed.
pub trait NewsStore: Send + Sync {
    // ---- sources --------------------------------------------------------

    /// Every source. There are tens of these; ordering is the caller's.
    fn list_sources(&self) -> Result<Vec<NewsSource>>;

    fn get_source(&self, id: NewsSourceId) -> Result<NewsSource>;

    /// Insert or replace. Idempotent.
    fn put_source(&self, source: &NewsSource) -> Result<()>;

    /// Delete the source, every story it brought (saved ones too), their
    /// bodies, and its fetch state.
    fn delete_source(&self, id: NewsSourceId) -> Result<()>;

    // ---- what the refresher learned -------------------------------------

    /// `None` for a source nobody has fetched yet.
    fn fetch_state(&self, source: NewsSourceId) -> Result<Option<FetchState>>;

    /// Insert or replace.
    fn put_fetch_state(&self, state: &FetchState) -> Result<()>;

    /// Every source whose `next_at` is at or before `now`, plus every source
    /// with no fetch state at all, soonest first. Paused sources are the
    /// caller's to skip: `paused` is sealed.
    fn due_sources(&self, now: Timestamp) -> Result<Vec<NewsSourceId>>;

    /// When the soonest fetch is due, across every source with state.
    /// `None` when no source has any. What the refresher sleeps until.
    fn next_due(&self) -> Result<Option<Timestamp>>;

    // ---- stories --------------------------------------------------------

    /// Store what arrived, each with its body if it carried one. Idempotent
    /// by `(source_id, key)`: anything already stored under that pair is left
    /// alone. Returns the ids actually inserted, in input order. A story's
    /// `read`, `saved` and `expired` go into their columns as given.
    fn insert_stories(&self, stories: &[(Story, Option<StoryBody>)]) -> Result<Vec<StoryId>>;

    /// A live (not expired) story stored under `key` by *any* source, if one
    /// is: how the same article arriving from a second source is folded into
    /// the first one's row.
    fn story_by_key(&self, key: &str) -> Result<Option<Story>>;

    /// The `(source_id, key)` pairs already stored for one source, live or
    /// tombstoned -- so a refresh can tell what is new before it does any
    /// work on it.
    fn keys_for_source(&self, source: NewsSourceId) -> Result<Vec<String>>;

    /// Rewrite a stored story's sealed content: the fields a refresh owns
    /// after insert (`score`, `comments`, `also`, `has_body`). Never touches
    /// `read`, `saved` or `expired`, whatever the record passed in says.
    fn update_story(&self, story: &Story) -> Result<()>;

    /// Move stories to the source each is paired with: the clear `source_id`
    /// and the sealed copy's, together, in one transaction. Read, state and
    /// files go with the story, as they are not the source's.
    ///
    /// Left where they are, without failing the rest: a tombstone, a story
    /// already there, one the other source has the key of, and an id that is
    /// not stored. Answers how many moved. For the Newsletters source handing
    /// what it stored to the newsletters it found -- see
    /// `docs/plans/feed-usability.md`.
    fn move_stories(&self, moves: &[(StoryId, NewsSourceId)]) -> Result<u32> {
        let _ = moves;
        Err(unsupported())
    }

    /// Delete these stories: each live one becomes a tombstone -- id, source,
    /// key and date, nothing else -- so a refresh that still lists the article
    /// does not bring it back, and its body, its entry in the files index, its
    /// Up Next entry and its rank go. Saved stories go too (deleting one is
    /// the explicit act, which expiry is not), and the tombstone is not saved.
    /// A story's files stay in Files. A mail-backed story's message is left
    /// alone. Unknown ids and tombstones are skipped. Answers how many
    /// changed.
    fn delete_stories(&self, ids: &[StoryId]) -> Result<u32> {
        let _ = ids;
        Err(unsupported())
    }

    /// The ids of every live story in these sources (every source when
    /// empty), leaving out the saved ones when `keep_saved`. A newsletter
    /// story whose message has left Mail is included: it is not listed, but it
    /// is a row a clear-out should take. Decrypts nothing.
    fn live_story_ids(&self, sources: &[NewsSourceId], keep_saved: bool) -> Result<Vec<StoryId>> {
        let _ = (sources, keep_saved);
        Err(unsupported())
    }

    fn list_stories(&self, query: &StoryQuery) -> Result<StoryPage>;

    fn get_story(&self, id: StoryId) -> Result<Story>;

    /// Many stories at once, in no particular order; ids that do not exist
    /// are skipped rather than failing the whole call.
    fn get_stories(&self, ids: &[StoryId]) -> Result<Vec<Story>> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match self.get_story(*id) {
                Ok(s) => out.push(s),
                Err(crate::error::Error::NotFound { .. }) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(out)
    }

    /// Every live story pointing at one of these mail messages, as
    /// `(message, story)` pairs. How newsletter ingest avoids a second story
    /// for a message it already turned into one.
    fn stories_for_mail(&self, messages: &[MailMessageId])
    -> Result<Vec<(MailMessageId, StoryId)>>;

    // ---- bodies ---------------------------------------------------------

    fn get_body(&self, story: StoryId) -> Result<Option<StoryBody>>;

    /// Insert or replace, and set the story's `has_body`.
    fn put_body(&self, body: &StoryBody) -> Result<()>;

    // ---- state ----------------------------------------------------------

    /// One `UPDATE` over the clear column. Unknown ids are ignored.
    fn set_read(&self, ids: &[StoryId], read: bool) -> Result<()>;

    /// Mark every live, unread story read in these sources (every source
    /// when empty) published at or before `up_to`. Returns the ids that
    /// changed. Mail-backed stories are left out: their read state is the
    /// message's, and only mail can change it.
    fn mark_all_read(&self, sources: &[NewsSourceId], up_to: Timestamp) -> Result<Vec<StoryId>>;

    fn set_saved(&self, ids: &[StoryId], saved: bool) -> Result<()>;

    /// Unread and total live stories per source, as one `GROUP BY` that
    /// decrypts nothing. Sources with no stories may be absent.
    fn counts(&self) -> Result<Vec<SourceCount>>;

    /// Turn stories older than their source's retention into tombstones, and
    /// delete tombstones older than [`crate::news::TOMBSTONE_DAYS`]. A source
    /// with no rule in `rules` gets [`crate::news::Retention::default`].
    /// Saved stories are never expired.
    fn expire(&self, rules: &[ExpiryRule], now: Timestamp) -> Result<ExpireReport>;

    /// [`NewsStore::expire`], except that nothing in `keep` is expired --
    /// what is in Up Next -- and neither is a story with a downloaded episode.
    fn expire_except(
        &self,
        rules: &[ExpiryRule],
        keep: &[StoryId],
        now: Timestamp,
    ) -> Result<ExpireReport> {
        let _ = keep;
        self.expire(rules, now)
    }

    /// Every blob a source or a body holds -- source icons and cached
    /// pictures -- for [`JournalStore::collect_garbage`](super::JournalStore::collect_garbage).
    fn blob_refs(&self) -> Result<Vec<BlobId>>;

    // ---- a story's files ------------------------------------------------

    /// Replace a story's [`Story::files`], leaving the rest of it as stored,
    /// and keep the clear index of stories with files in step. In one
    /// transaction: read, change, seal.
    fn set_story_files(&self, id: StoryId, files: &StoryFiles) -> Result<()> {
        let _ = (id, files);
        Err(unsupported())
    }

    /// Change a story's [`Story::files`] with `change`, inside the
    /// transaction that reads and reseals it, so two writers linking
    /// different files to one story cannot undo each other. Answers the story
    /// as it now is.
    fn change_story_files(
        &self,
        id: StoryId,
        change: &mut dyn FnMut(&mut StoryFiles),
    ) -> Result<Story> {
        let _ = (id, change);
        Err(unsupported())
    }

    /// Change a story's [`Story::topics`] with `change`, inside the
    /// transaction that reads and reseals it, as [`Self::change_story_files`]
    /// does for its files. Answers the story as it now is.
    ///
    /// Refuses ([`Error::Invalid`]) to give topics to a story with no files:
    /// topics are kept only while files are, which is what lets
    /// [`Self::update_story`] carry them over from the stored copy exactly
    /// when it carries the files. [`Self::change_story_files`] drops them when
    /// the last file goes.
    fn change_story_topics(
        &self,
        id: StoryId,
        change: &mut dyn FnMut(&mut Option<crate::news::EpisodeTopics>),
    ) -> Result<Story> {
        let _ = (id, change);
        Err(unsupported())
    }

    /// Every live story with files, for the references table.
    fn stories_with_files(&self) -> Result<Vec<Story>> {
        Err(unsupported())
    }

    /// Every live story whose files include a downloaded episode
    /// ([`StoryFiles::media`]), for clean-up -- which never needs to read the
    /// many that keep only a transcript or an article.
    fn stories_with_media(&self) -> Result<Vec<Story>> {
        Err(unsupported())
    }

    // ---- the Feed's settings ----------------------------------------------

    /// `None` until they are first saved.
    fn feed_settings(&self) -> Result<Option<FeedSettings>> {
        Err(unsupported())
    }

    fn put_feed_settings(&self, settings: &FeedSettings) -> Result<()> {
        let _ = settings;
        Err(unsupported())
    }

    // ---- Up Next ----------------------------------------------------------

    /// Every entry, by `sort_order` then `added_at`.
    fn queue(&self) -> Result<Vec<QueueEntry>> {
        Err(unsupported())
    }

    /// Insert or replace by id; an entry for the same thing under another id
    /// is replaced.
    fn put_queue_entry(&self, entry: &QueueEntry) -> Result<()> {
        let _ = entry;
        Err(unsupported())
    }

    /// Unknown ids are ignored.
    fn delete_queue_entries(&self, ids: &[QueueEntryId]) -> Result<()> {
        let _ = ids;
        Err(unsupported())
    }

    /// Take these things out of Up Next, whatever their entries' ids.
    fn delete_queue_for(&self, what: &[ContentRef]) -> Result<()> {
        let _ = what;
        Err(unsupported())
    }

    // ---- what was read, heard and watched ----------------------------------

    fn consumption(&self, what: &ContentRef) -> Result<Option<Consumption>> {
        let _ = what;
        Err(unsupported())
    }

    /// Many at once, in no particular order; what has none is skipped.
    fn consumptions_for(&self, what: &[ContentRef]) -> Result<Vec<Consumption>> {
        let _ = what;
        Err(unsupported())
    }

    /// Newest `last_at` first.
    fn consumptions(&self, query: &ConsumedQuery) -> Result<Vec<Consumption>> {
        let _ = query;
        Err(unsupported())
    }

    /// Insert or replace by id; one for the same thing under another id is
    /// replaced.
    fn put_consumption(&self, consumption: &Consumption) -> Result<()> {
        let _ = consumption;
        Err(unsupported())
    }

    fn delete_consumption(&self, id: ConsumptionId) -> Result<()> {
        let _ = id;
        Err(unsupported())
    }

    // ---- ranks --------------------------------------------------------------

    /// The ranks held for these things, in no particular order.
    fn ranks(&self, what: &[ContentRef]) -> Result<Vec<Rank>> {
        let _ = what;
        Err(unsupported())
    }

    /// Insert or replace, by thing.
    fn put_ranks(&self, ranks: &[Rank]) -> Result<()> {
        let _ = ranks;
        Err(unsupported())
    }

    /// Delete ranks worked out before `before` (every one when `None`).
    /// Returns how many went.
    fn clear_ranks(&self, before: Option<Timestamp>) -> Result<u32> {
        let _ = before;
        Err(unsupported())
    }
}

fn unsupported() -> Error {
    Error::Unsupported("this backend keeps no podcasts, Up Next or reading history")
}

/// Associated data bound into a record's ciphertext. See
/// [`entry_aad`](super::entry_aad) for why records are bound to their id.
pub fn source_aad(id: NewsSourceId) -> Vec<u8> {
    format!("jatayu.news_source.v1:{id}").into_bytes()
}

pub fn story_aad(id: StoryId) -> Vec<u8> {
    format!("jatayu.story.v1:{id}").into_bytes()
}

/// A body is bound to its story's id under a label of its own, so a body row
/// can never be passed off as the story row it belongs to, or the reverse.
pub fn story_body_aad(id: StoryId) -> Vec<u8> {
    format!("jatayu.story_body.v1:{id}").into_bytes()
}

/// Fetch state is keyed by its source's id, under a label of its own.
pub fn fetch_state_aad(id: NewsSourceId) -> Vec<u8> {
    format!("jatayu.news_fetch.v1:{id}").into_bytes()
}

/// The Feed's settings: one row, one label.
pub fn feed_settings_aad() -> Vec<u8> {
    b"jatayu.feed_settings.v1".to_vec()
}

pub fn queue_entry_aad(id: QueueEntryId) -> Vec<u8> {
    format!("jatayu.queue_entry.v1:{id}").into_bytes()
}

pub fn consumption_aad(id: ConsumptionId) -> Vec<u8> {
    format!("jatayu.consumption.v1:{id}").into_bytes()
}

/// A rank is keyed by the thing it ranks ([`ContentRef::key`]).
pub fn rank_aad(what: &ContentRef) -> Vec<u8> {
    format!("jatayu.rank.v1:{}", what.key()).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_limit_is_the_default_and_a_huge_one_is_capped() {
        assert_eq!(StoryQuery::default().limit(), StoryQuery::DEFAULT_LIMIT);
        assert_eq!(
            StoryQuery { limit: 10_000, ..Default::default() }.limit(),
            StoryQuery::MAX_LIMIT
        );
        assert_eq!(StoryQuery { limit: 7, ..Default::default() }.limit(), 7);
    }
}
