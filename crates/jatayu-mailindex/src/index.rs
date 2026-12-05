//! [`MailIndex`], the [`MailSearch`] tantivy provides.
//!
//! # Ordering and the keyset cursor
//!
//! Newest first: the primary sort key is `date`, descending, matching
//! `docs/plans/mail.md`'s "mail search sorts newest first, with relevance
//! breaking ties among free-text matches". "Breaking ties" names what score
//! is allowed to decide: [`query::build`] is what score comes from, and a
//! document either matches a query or it does not, so score has already
//! done its work by the time a hit reaches this module's own collector.
//! What free-text relevance never gets to decide is a *page's* order:
//! [`MailIndex::search`]'s collector orders strictly by `(date, message_key)`,
//! both descending, matching exactly what [`SearchPage::next`]'s cursor
//! carries and [`query::cursor_filter`] filters on. Score and the page
//! order are two different questions -- "does this match, and how well"
//! against "where does it sit relative to its neighbours" -- and keeping
//! them answered by two different things is what keeps paging correct: an
//! earlier version of this module ordered by `(date, score)` while the
//! cursor filtered on `(date, message_key)`, which agree only when every
//! date in the result set is unique. They are not -- a mailbox with a few
//! hundred messages routinely has several sharing the same microsecond,
//! particularly from bulk imports and providers whose own clock resolution
//! is coarser than that -- so a page boundary landing mid-tie skipped or
//! repeated whichever documents fell on the wrong side of it, deterministically,
//! every time that page was requested. Ordering and filtering on the same
//! key removes the disagreement rather than trying to make the two
//! occasionally-differing orders agree by chance.
//!
//! `message_key` -- compared as raw bytes, which is how the term dictionary
//! already orders `STRING` terms, and how [`query::cursor_filter`]'s own
//! `RangeQuery` compares it -- is not a synthetic tiebreak invented for
//! this: it is what makes the order total. Two messages can share a `date`
//! down to the microsecond; no two ever share a `message_key`. This is the
//! trade `docs/plans/mail.md` describes as "keyset-style cursors on (date,
//! message_key)".
//!
//! # The writer
//!
//! One [`IndexWriter`], held for the life of the [`MailIndex`], with a
//! bounded heap ([`WRITER_HEAP_BYTES`]) and a single indexing thread — mail
//! sync commits in batches already (see `docs/plans/mail.md`'s "how a
//! mailbox arrives"), so there is no call for tantivy's own multithreaded
//! indexing to add scheduling overhead on top of batches an outer loop is
//! already sizing.
//!
//! [`IndexReader`] is built with [`ReloadPolicy::Manual`], and
//! [`MailIndex::commit`] calls [`IndexReader::reload`] itself, synchronously,
//! right after [`IndexWriter::commit`] returns. `docs/plans/mail.md` asks for
//! "a `ReaderReloadPolicy` that picks up commits" — tantivy's own
//! `OnCommitWithDelay` does that too, but through `directory.rs`'s `watch`
//! callback firing on a *separate* thread with no promised timing, which
//! would make "call `commit`, then `search`" race its own reload on every
//! caller in this crate, the one process that ever writes and reads the same
//! `MailIndex` in the same breath. Reloading inline instead makes
//! [`MailSearch::commit`]'s own docs — "make every write visible to new
//! searches" — literally true the instant it returns, at the cost of paying
//! the reload (cheap: swapping in newly-opened segment readers, not
//! re-reading everything) on the writer's thread rather than a background
//! one. A second, read-only process opening the same directory would still
//! want `OnCommitWithDelay`, which is exactly what `watch` remains for.
//!
//! # Self-healing on open
//!
//! A field's tokenizer (`schema.rs`'s `subject` and `body_text` going from
//! tantivy's default analyser to [`crate::tokenizer::CjkAwareTokenizer`] was
//! the change that first exposed this) is part of the schema tantivy
//! persists to `meta.json`, not something this crate's own version can
//! silently migrate: [`Index::open_or_create`] compares the schema handed to
//! it against the one already on disk and refuses to open at all when they
//! differ. Before this section existed, that refusal fell into
//! [`MailIndex::open`]'s existing "swallow it, leave `opened: None`"
//! tolerance -- exactly right for a wrong key or a corrupt segment, both of
//! which a rebuild already answers -- except *nothing ever called that
//! rebuild automatically*. `MailSearch::rebuild_needed` stayed `true`, and
//! stayed `true`, across every restart, for every vault that had ever synced
//! mail before the schema changed: a permanent, silent outage with no path
//! back for a person who does not know `rebuild_mail_index` exists.
//!
//! [`MailIndex::try_open`] closes that gap by treating a failure at
//! [`Index::open_or_create`] itself as a signal that the sealed directory's
//! *contents* cannot be trusted -- a schema mismatch above all, but a
//! decrypt failure or a truncated meta file look identical at this layer,
//! and every one of them is exactly the "derived structure, never the only
//! copy of anything" case [`MailSearch::rebuild_needed`]'s own docs already
//! describe -- and wiping the directory, the same way
//! [`MailIndex::rebuild_empty`] already does, before trying once more
//! against a schema that now matches trivially, because there is nothing
//! left on disk to disagree with it. `open_index` in
//! An index created where there was none is just as empty -- the folder was
//! deleted, left out of a restored backup or an upgraded vault, or this is
//! another device opening a shared vault -- and [`MailIndex::started_empty`]
//! answers `true` for both. `jatayu_service::mail::sync::wiring` reads it
//! right after constructing the result: it drops the stamp that says the
//! index holds everything stored, and a writable process then walks every
//! account back into it (unless the vault has no mail to walk), so the
//! emptiness does not simply become the new permanent outage. See `refill`
//! there.
//!
//! What this must never do is wipe a *healthy* index just because this
//! particular process could not use it a moment ago. A live writer another
//! process already holds the lock for is exactly that: nothing on disk is
//! wrong, and the failure shows up one step later than a schema mismatch
//! does -- at [`Index::writer_with_num_threads`], not
//! [`Index::open_or_create`] -- which is what [`OpenOutcome`] exists to
//! keep separate. Only a failure at the first step ever wipes; a failure at
//! the second or third leaves the directory untouched and answers
//! `rebuild_needed() == true`, precisely as an unopenable index always did
//! before this section existed. Nothing downstream of
//! [`Index::open_or_create`] succeeding is ever treated as reason enough to
//! destroy data this process cannot prove is actually broken.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use jatayu_core::crypto::Cipher;
use jatayu_core::error::{Error, Result};
use jatayu_core::{Hit, MailDoc, MailQuery, MailSearch, MessageKey, SearchCursor, SearchPage};
use jiff::Timestamp;
use tantivy::collector::TopDocs;
use tantivy::collector::sort_key::{SortByStaticFastValue, SortByString};
use tantivy::query::{BooleanQuery, Occur, Query};
use tantivy::schema::{TantivyDocument, Term, Value};
use tantivy::{Index, IndexReader, IndexWriter, Order, ReloadPolicy};

use crate::directory::SealedDirectory;
use crate::query;
use crate::schema::{self, Fields};
use crate::tokenizer::{
    ADDRESS_TOKENIZER, AddressTokenizer, CJK_AWARE_TOKENIZER, CjkAwareTokenizer,
};

/// The indexing heap tantivy is given, per the one thread that uses it. Well
/// above tantivy's own minimum (15 MB) and generous enough that a sync
/// pass's batch — a few hundred messages, per `docs/plans/mail.md`'s "how a
/// mailbox arrives" — commits without tantivy forcing an early flush
/// mid-batch, while still being a bounded, known quantity rather than
/// "however much the batch happens to need".
pub const WRITER_HEAP_BYTES: usize = 64 * 1024 * 1024;

/// tantivy's search, sealed. See the module docs.
pub struct MailIndex {
    fields: Fields,
    /// `None` when the index at `dir` could not be opened -- see
    /// [`MailIndex::open`]'s own docs -- or after [`MailIndex::rebuild_empty`]
    /// itself fails to reopen a fresh one. Behind a lock, rather than a
    /// plain field, because [`MailSearch::rebuild_empty`] has to replace it
    /// wholesale from behind `&self`: every [`MailSearch`] method takes
    /// `&self`, not `&mut self`, since callers reach a `MailIndex` through
    /// `Arc<dyn MailSearch>` shared across the session (see
    /// `jatayu_service::Service::mail_index`), not a handle any one
    /// caller owns exclusively.
    opened: RwLock<Option<Opened>>,
    /// Kept so [`MailIndex::rebuild_empty`] can reopen fresh without a
    /// caller having to hand the same three arguments back to it.
    dir: PathBuf,
    cipher: Arc<dyn Cipher>,
    cache_bytes: usize,
    /// Whether the index *this* call to [`MailIndex::open`] produced holds
    /// nothing because the open made it: it had to wipe and recreate `dir`
    /// (see the module docs' "self-healing on open"), or `dir` held no index
    /// at all -- a new vault's first index too, where the walk this asks
    /// for finds nothing to put in it. Set once, at construction, and never
    /// touched again: a
    /// `MailIndex` is opened exactly once per process per vault unlock (see
    /// `jatayu_service::mail::sync::wiring::open`), so there is no later
    /// moment this would need to change for, and no reason to pay for
    /// interior mutability over a plain `bool`.
    ///
    /// `jatayu_service::mail::sync::wiring::open` reads this immediately
    /// after construction to decide whether to queue a one-time
    /// `rebuild_account` walk for every account: either way `self` is
    /// genuinely empty, and nothing else in that crate ever re-populates an
    /// index on its own (see that function's own docs for why the sync
    /// passes cannot).
    started_empty: bool,
}

struct Opened {
    index: Index,
    writer: Mutex<IndexWriter>,
    reader: IndexReader,
    /// Whether anything was indexed or deleted since the last commit. Read
    /// and written only with `writer` held. A sync pass commits at its end
    /// whether or not it found anything, and an empty tantivy commit is
    /// not free: it rewrites and fsyncs `meta.json`, and the reload after
    /// it opens every segment again. See [`MailSearch::commit`] below.
    dirty: AtomicBool,
}

/// Where, exactly, [`MailIndex::open_once`] failed to produce an
/// [`Opened`] -- see the module docs' "self-healing on open" for why the
/// two cases below are treated so differently.
enum OpenOutcome {
    /// Boxed because it is the only variant carrying anything: an `Opened`
    /// holds a whole tantivy `Index`, writer and reader, some three hundred
    /// bytes against two empty variants, and an enum is as large as its
    /// largest arm. One allocation on a path taken once per open is not
    /// worth making every `OpenOutcome` that size.
    /// `created`: the directory held no index, so this one was made empty.
    Ready { opened: Box<Opened>, created: bool },
    /// [`Index::open_or_create`] itself refused to hand back an `Index` --
    /// no lock is taken this early, so this can only mean the directory's
    /// own contents (its schema, its meta file, what a wrong key decrypts
    /// to) disagree with what this build of the crate expects. This is the
    /// one case [`MailIndex::try_open`] wipes for.
    SchemaOrDataUnreadable,
    /// `Index::open_or_create` succeeded, but building the writer or the
    /// reader on top of it did not. This is deliberately *not* folded into
    /// [`OpenOutcome::SchemaOrDataUnreadable`]: a live writer another
    /// process already holds the lock for fails here, not above, and
    /// nothing at this layer can tell that apart from a rarer, genuine
    /// problem (a thread the OS refused to spawn, say) -- so, per the
    /// module docs, neither is treated as reason to wipe anything.
    WriterOrReaderUnavailable,
}

fn wrap_tantivy(e: tantivy::TantivyError) -> Error {
    Error::Backend(Box::new(e))
}

fn register_tokenizers(index: &Index) {
    index.tokenizers().register(ADDRESS_TOKENIZER, AddressTokenizer);
    index.tokenizers().register(CJK_AWARE_TOKENIZER, CjkAwareTokenizer);
}

impl MailIndex {
    /// Open (creating if necessary) the sealed index at `dir`, self-healing
    /// it first if needed -- see the module docs' "self-healing on open".
    ///
    /// This does not fail merely because the index cannot be opened under
    /// `cipher`, nor merely because self-healing itself could not produce a
    /// usable index — either leaves [`MailIndex::rebuild_needed`] `true`
    /// rather than propagating an error, because the index is a derived
    /// structure a caller is expected to recreate from the vault's own
    /// records, not a reason to refuse to construct the object that would
    /// let it do so. See [`MailSearch::rebuild_needed`]'s docs. What this
    /// still propagates is a hard filesystem failure — `dir` itself cannot
    /// be created, or cannot be wiped — since no rebuild fixes that either.
    pub fn open(
        dir: impl Into<PathBuf>,
        cipher: Arc<dyn Cipher>,
        cache_bytes: usize,
    ) -> Result<Self> {
        let dir = dir.into();
        let (fields, opened, started_empty) = Self::try_open(&dir, cipher.clone(), cache_bytes)?;
        Ok(Self { fields, opened: RwLock::new(opened), dir, cipher, cache_bytes, started_empty })
    }

    /// See the doc on the field this answers.
    pub fn started_empty(&self) -> bool {
        self.started_empty
    }

    /// Whether `dir` holds an index already: what [`MailIndex::open`] opens
    /// rather than makes. Asked without opening anything.
    pub fn exists(dir: &Path) -> bool {
        dir.join(crate::directory::META_FILE).is_file()
    }

    /// One open attempt against `dir` as it stands right now, with no
    /// wiping of its own -- [`MailIndex::try_open`] is what decides whether
    /// a [`OpenOutcome::SchemaOrDataUnreadable`] result is worth retrying
    /// after a wipe.
    fn open_once(
        dir: &Path,
        cipher: Arc<dyn Cipher>,
        cache_bytes: usize,
        schema: tantivy::schema::Schema,
    ) -> Result<OpenOutcome> {
        let directory = SealedDirectory::open(dir, cipher, cache_bytes)?;
        let Ok(existed) = Index::exists(&directory) else {
            return Ok(OpenOutcome::SchemaOrDataUnreadable);
        };
        let index = match Index::open_or_create(directory, schema) {
            Ok(index) => index,
            Err(_) => return Ok(OpenOutcome::SchemaOrDataUnreadable),
        };
        register_tokenizers(&index);
        let Ok(writer) = index.writer_with_num_threads(1, WRITER_HEAP_BYTES) else {
            return Ok(OpenOutcome::WriterOrReaderUnavailable);
        };
        let Ok(reader) = index.reader_builder().reload_policy(ReloadPolicy::Manual).try_into()
        else {
            return Ok(OpenOutcome::WriterOrReaderUnavailable);
        };
        Ok(OpenOutcome::Ready {
            opened: Box::new(Opened {
                index,
                writer: Mutex::new(writer),
                reader,
                dirty: AtomicBool::new(false),
            }),
            created: !existed,
        })
    }

    /// The actual open attempt, self-healing included: propagates a hard
    /// filesystem failure (`SealedDirectory::open` cannot even create
    /// `dir`, or [`clear_dir`] cannot wipe it — permissions, a full disk,
    /// not something a rebuild can fix), wipes `dir` and retries exactly
    /// once when the first attempt fails at [`Index::open_or_create`]
    /// itself (see the module docs), and otherwise swallows a failure into
    /// `opened: None` — a busy writer lock, or a wipe-and-retry that still
    /// could not produce a usable index — exactly as [`MailIndex::open`]'s
    /// own docs describe. Shared with [`MailIndex::rebuild_empty`]'s own
    /// reopen after wiping the directory, which propagates the same way: a
    /// fresh, just-created directory failing for the *hard* reason is not
    /// something silently leaving `opened` empty again would help with
    /// either.
    fn try_open(
        dir: &Path,
        cipher: Arc<dyn Cipher>,
        cache_bytes: usize,
    ) -> Result<(Fields, Option<Opened>, bool)> {
        let (schema, fields) = schema::build();
        match Self::open_once(dir, cipher.clone(), cache_bytes, schema.clone())? {
            OpenOutcome::Ready { opened, created } => Ok((fields, Some(*opened), created)),
            // Busy or otherwise indeterminate: leave the directory exactly
            // as it was rather than guess. See `OpenOutcome`'s own docs.
            OpenOutcome::WriterOrReaderUnavailable => Ok((fields, None, false)),
            // The one case worth wiping for: nothing on disk can be trusted
            // to agree with this build's schema, so there is nothing a
            // second attempt against the same bytes could do differently.
            // Wipe once, then try exactly once more against guaranteed-empty
            // ground; a failure even then is treated the same tolerant way
            // `MailIndex::open` always treated an unopenable index, per its
            // own docs, rather than propagated.
            OpenOutcome::SchemaOrDataUnreadable => {
                // Unreadable to *this* build is not proof nobody is using
                // it: an older build still running has a writer on it. The
                // wipe only happens under the writer lock; see `clear_dir`.
                if !clear_dir(dir, cipher.clone(), cache_bytes)? {
                    return Ok((fields, None, false));
                }
                match Self::open_once(dir, cipher, cache_bytes, schema)? {
                    OpenOutcome::Ready { opened, .. } => Ok((fields, Some(*opened), true)),
                    OpenOutcome::SchemaOrDataUnreadable
                    | OpenOutcome::WriterOrReaderUnavailable => Ok((fields, None, false)),
                }
            }
        }
    }

    fn require_opened(&self) -> Result<std::sync::RwLockReadGuard<'_, Option<Opened>>> {
        let guard = self.opened.read().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            return Err(Error::Invalid("the mail search index needs to be rebuilt".into()));
        }
        Ok(guard)
    }

    fn build_document(&self, doc: &MailDoc) -> TantivyDocument {
        let f = &self.fields;
        let mut d = TantivyDocument::default();
        d.add_text(f.message_key, &doc.message_key);
        d.add_text(f.thread_key, &doc.thread_key);
        d.add_text(f.account, doc.account.to_lowercase());
        for mailbox in &doc.mailboxes {
            d.add_text(f.mailboxes, mailbox.to_lowercase());
        }
        for label in &doc.labels {
            d.add_text(f.labels, label.to_lowercase());
        }
        d.add_text(f.from, &doc.from);
        d.add_text(f.to, &doc.to);
        d.add_text(f.cc, &doc.cc);
        d.add_text(f.subject, &doc.subject);
        d.add_text(f.body_text, &doc.body_text);
        d.add_i64(f.date, doc.date.as_microsecond());
        d.add_bool(f.has_attachment, doc.has_attachment);
        d.add_bool(f.unread, doc.unread);
        d.add_bool(f.starred, doc.starred);
        d
    }
}

impl MailSearch for MailIndex {
    fn index(&self, docs: &[MailDoc]) -> Result<()> {
        if docs.is_empty() {
            return Ok(());
        }
        let guard = self.require_opened()?;
        let opened = guard.as_ref().expect("require_opened checked this is Some");
        let writer = opened.writer.lock().unwrap_or_else(|e| e.into_inner());
        // Before the writes rather than after: one that fails halfway has
        // still changed what the next commit would write.
        opened.dirty.store(true, Ordering::Release);
        for doc in docs {
            writer.delete_term(Term::from_field_text(self.fields.message_key, &doc.message_key));
            writer.add_document(self.build_document(doc)).map_err(wrap_tantivy)?;
        }
        Ok(())
    }

    fn delete(&self, message_ids: &[MessageKey]) -> Result<()> {
        if message_ids.is_empty() {
            return Ok(());
        }
        let guard = self.require_opened()?;
        let opened = guard.as_ref().expect("require_opened checked this is Some");
        let writer = opened.writer.lock().unwrap_or_else(|e| e.into_inner());
        opened.dirty.store(true, Ordering::Release);
        for key in message_ids {
            writer.delete_term(Term::from_field_text(self.fields.message_key, key));
        }
        Ok(())
    }

    fn delete_account(&self, account: &str) -> Result<()> {
        let guard = self.require_opened()?;
        let opened = guard.as_ref().expect("require_opened checked this is Some");
        let writer = opened.writer.lock().unwrap_or_else(|e| e.into_inner());
        // `account` is a `STRING` field -- see `schema::build` -- so the
        // whole lowercased value is one term, the same one `build_document`
        // indexed it as, and this single `delete_term` removes every
        // document that account ever had in one call.
        opened.dirty.store(true, Ordering::Release);
        writer.delete_term(Term::from_field_text(self.fields.account, &account.to_lowercase()));
        Ok(())
    }

    fn commit(&self) -> Result<()> {
        let guard = self.require_opened()?;
        let opened = guard.as_ref().expect("require_opened checked this is Some");
        let mut writer = opened.writer.lock().unwrap_or_else(|e| e.into_inner());
        // Nothing indexed or deleted since the last commit: every earlier
        // write is already visible, so there is nothing to make visible. A
        // background merge that finished since then shows up at the next
        // real commit instead; the reader still holds the old segments'
        // bytes, so nothing it can see has gone away.
        if !opened.dirty.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        let committed = writer.commit().map_err(wrap_tantivy).and_then(|_| {
            // See the module docs: reloading inline, rather than trusting
            // the async `OnCommitWithDelay` machinery, is what makes this
            // method's own promise -- visible to new searches -- true by
            // the time it returns.
            opened.reader.reload().map_err(wrap_tantivy)
        });
        if committed.is_err() {
            // Try again at the next commit rather than report the writes
            // visible when they may not be.
            opened.dirty.store(true, Ordering::Release);
        }
        committed
    }

    fn search(
        &self,
        query: &MailQuery,
        limit: usize,
        cursor: Option<SearchCursor>,
    ) -> Result<SearchPage> {
        let limit = limit.max(1);
        let guard = self.require_opened()?;
        let opened = guard.as_ref().expect("require_opened checked this is Some");
        let now = Timestamp::now();
        let base = query::build(&opened.index, &self.fields, query, now);
        let full: Box<dyn Query> = match &cursor {
            Some(c) => Box::new(BooleanQuery::new(vec![
                (Occur::Must, base),
                (Occur::Must, query::cursor_filter(&self.fields, c)),
            ])),
            None => base,
        };

        let searcher = opened.reader.searcher();
        let schema = opened.index.schema();
        // `(date, message_key)`, both descending -- see the module docs'
        // "ordering and the keyset cursor". Both are fast fields, so tantivy
        // computes no relevance score at all, and within a segment
        // `message_key` is compared by its term ordinal, which follows the
        // same byte order the cursor filters on. Only the documents a
        // segment keeps for the page have their ordinal turned into a
        // string; resolving it for every match decompressed a dictionary
        // block per candidate, which on a common word was most of the
        // search.
        let collector = TopDocs::with_limit(limit).order_by((
            (
                SortByStaticFastValue::<i64>::for_field(schema_field_name(
                    &schema,
                    self.fields.date,
                )),
                Order::Desc,
            ),
            (
                SortByString::for_field(schema_field_name(&schema, self.fields.message_key)),
                Order::Desc,
            ),
        ));

        let results = searcher.search(full.as_ref(), &collector).map_err(wrap_tantivy)?;

        let mut hits = Vec::with_capacity(results.len());
        for ((date, message_key), addr) in results {
            let doc: TantivyDocument = searcher.doc(addr).map_err(wrap_tantivy)?;
            let thread_key = text_value(&doc, self.fields.thread_key)?;
            let date = Timestamp::from_microsecond(date.unwrap_or(i64::MIN))
                .map_err(|e| Error::Invalid(format!("indexed date out of range: {e}")))?;
            hits.push(Hit {
                message_key: message_key.unwrap_or_default(),
                thread_key,
                // Not computed: nothing orders or filters by it, and see
                // the collector above for what computing it cost.
                score: 0.0,
                date,
            });
        }

        let next = if hits.len() >= limit {
            hits.last().map(|h| SearchCursor { date: h.date, message_key: h.message_key.clone() })
        } else {
            None
        };
        Ok(SearchPage { hits, next })
    }

    fn rebuild_needed(&self) -> bool {
        self.opened.read().unwrap_or_else(|e| e.into_inner()).is_none()
    }

    fn rebuild_empty(&self) -> Result<()> {
        // Close whatever is open right now before touching anything on
        // disk: dropping `Opened` drops its `IndexWriter` and `IndexReader`,
        // which is what releases tantivy's own writer lock file (see
        // `directory.rs`'s own docs on how a *stale* one, left by a crash
        // rather than a clean drop, still recovers) -- if this were left
        // open while the directory underneath it was deleted, a
        // half-active writer could re-create files a fresh
        // `Index::open_or_create` would then have to fight with.
        *self.opened.write().unwrap_or_else(|e| e.into_inner()) = None;

        // Wipe every file the sealed directory holds -- corrupt segments,
        // a stale lock, a key that no longer opens it, or nothing wrong at
        // all -- so the fresh index below starts from nothing rather than
        // layering a new index over whatever was already there. This is
        // the step `rebuild_mail_index` needs and did not have before this
        // fix: re-indexing into a `MailIndex` whose `opened` was `None`
        // could never succeed, no matter how many messages were pushed
        // through `index`, because nothing ever created a fresh index on
        // disk for them to land in.
        //
        // Only under the writer lock, though. `rebuild_needed()` is also
        // true when another process simply has the index open, and wiping
        // then deletes a live writer's files and its lock out from under it
        // -- after which this process locks a fresh lock file without
        // trouble and two writers share one directory.
        if !clear_dir(&self.dir, self.cipher.clone(), self.cache_bytes)? {
            return Err(Error::Invalid(
                "the mail search index is open in another Jatayu process; \
                 close that one and try again"
                    .into(),
            ));
        }

        // `try_open`'s own `started_empty` is not read here: `self.dir` was
        // just wiped by this same call a few lines up, so `Index::exists`
        // is false and `open_once` takes tantivy's `create` path rather
        // than ever reaching `Index::open_or_create`'s mismatch check --
        // there is nothing for `try_open`'s own wipe-and-retry to trigger
        // on top of the wipe this method already did, and the caller asking
        // for this rebuild fills the new index itself.
        let (_, opened, _) = Self::try_open(&self.dir, self.cipher.clone(), self.cache_bytes)?;
        let reopened = opened.is_some();
        *self.opened.write().unwrap_or_else(|e| e.into_inner()) = opened;
        if !reopened {
            // The directory was just wiped and recreated -- if opening a
            // brand new index still fails, that is not "needs a rebuild"
            // any more, it is something actually wrong with this machine
            // (disk full, permissions), and the caller needs to hear about
            // it rather than see `rebuild_mail_index` report success into
            // an index that is still silently dead.
            return Err(Error::Invalid(
                "rebuilding the mail search index failed to reopen a fresh index".into(),
            ));
        }
        Ok(())
    }
}

/// Remove everything [`SealedDirectory::open`] put at `dir` and leave it
/// empty -- the on-disk half of [`MailIndex::rebuild_empty`] and of
/// self-healing on open. `dir` not existing at all is not an error: it is
/// created, so the reopen right after this has somewhere to write to.
///
/// Returns `false`, having touched nothing, when another handle holds
/// tantivy's writer lock. The lock is taken *through* the sealed directory,
/// exactly as a writer takes it, and held for the whole wipe; the lock file
/// itself is the one entry left in place, because deleting a file somebody
/// is locking is how a second writer comes to lock a different file of the
/// same name and believe it is alone.
fn clear_dir(dir: &Path, cipher: Arc<dyn Cipher>, cache_bytes: usize) -> Result<bool> {
    use tantivy::Directory;
    use tantivy::directory::INDEX_WRITER_LOCK;
    use tantivy::directory::error::LockError;

    let directory = SealedDirectory::open(dir, cipher, cache_bytes)?;
    let _writer = match directory.acquire_lock(&INDEX_WRITER_LOCK) {
        Ok(lock) => lock,
        Err(LockError::LockBusy) => return Ok(false),
        Err(LockError::IoError(e)) => {
            return Err(Error::io(dir, std::io::Error::new(e.kind(), e.to_string())));
        }
    };
    let entries = std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))?;
    for entry in entries {
        let entry = entry.map_err(|e| Error::io(dir, e))?;
        if entry.file_name() == INDEX_WRITER_LOCK.filepath.as_os_str() {
            continue;
        }
        let path = entry.path();
        let removed = if entry.file_type().map_err(|e| Error::io(&path, e))?.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match removed {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&path, e)),
        }
    }
    Ok(true)
}

fn schema_field_name(schema: &tantivy::schema::Schema, field: tantivy::schema::Field) -> &str {
    schema.get_field_name(field)
}

fn text_value(doc: &TantivyDocument, field: tantivy::schema::Field) -> Result<String> {
    doc.get_first(field)
        .and_then(|v| Value::as_str(&v).map(str::to_string))
        .ok_or_else(|| Error::Invalid("indexed document is missing a required stored field".into()))
}
