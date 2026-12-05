//! Reads every record a [`Vault`] holds, through the public API only, and
//! renders it as one canonical, sorted JSON document.
//!
//! `frozen_vault.rs` is the only caller: it diffs this against a checked-in
//! golden file, so a change to encryption labels, column names, the purpose
//! side table, a record's serde shape or a migration shows up as a reviewed
//! diff on this file rather than as a vault nobody can open again. See
//! `docs/plans/architecture-refactor.md`, Phase 0.3.
//!
//! # What is left out
//!
//! Three fields are stamped with the real wall clock by the write path
//! itself, not by the caller -- see [`crate::support::fixture`]'s doc
//! comment on why [`Vault::save_tracker`], [`Vault::save_reading`] and
//! [`Vault::save_profile`] cannot be made to keep a fixed `updated_at` the
//! way every other `save_*` can. Comparing those three verbatim would make
//! this test fail on every run at a different wall-clock second, which is
//! not a regression; they are redacted to a fixed placeholder instead, so
//! the rest of each record still proves everything a golden diff is for.

#![allow(dead_code)]

use jatayu_core::files::{FileFilter, FileQuery, StatusFilter};
use jatayu_core::money::TxnQuery;
use jatayu_core::news::{ConsumedQuery, ContentRef};
use jatayu_core::store::writing::WritingQuery;
use jatayu_core::{
    BlockQuery, ConversationQuery, EventQuery, GoalQuery, ItemQuery, LogQuery, ProposalQuery,
    ReadingQuery, RecordingQuery, RunQuery, StoryQuery, TaskQuery, ThreadFilter, Vault,
};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;

/// Placeholder standing in for a field the write path stamps with
/// `Timestamp::now()` regardless of what the caller passed in.
const REDACTED: &str = "<stamped at write time, excluded from the fixture>";

/// A generous upper bound on how many rows this fixture could ever hold in
/// one list -- the vault built by `support::fixture::build` has a handful
/// of everything, twice over at most (the frozen generation plus one
/// appended generation), so this is never close to paging.
const PLENTY: u32 = 1000;

/// The far end of the range [`jiff::Timestamp`] can represent -- used as
/// "no upper bound" when listing mail ops, which [`Vault::due_ops`] only
/// otherwise answers up to a given instant.
fn end_of_time() -> Timestamp {
    Timestamp::from_second(253_402_207_200 - 1).unwrap() // the latest jiff::Timestamp allows
}

fn value<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

/// A message's raw copy lives in a pack the store names with a fresh id on
/// every run; the bytes it holds are dumped beside the record instead.
fn redact_pack(mut v: Value) -> Value {
    if v["pack"]["len"].as_u64().is_some_and(|len| len > 0) {
        v["pack"]["pack"] = json!(REDACTED_PACK);
    }
    v
}

const REDACTED_PACK: &str = "<pack id, named at write time>";

fn redact_updated_at(mut v: Value) -> Value {
    if let Some(obj) = v.as_object_mut() {
        obj.insert("updatedAt".to_string(), json!(REDACTED));
    }
    v
}

/// A canonical, pretty-printed, sorted dump of every record `vault` holds,
/// read entirely through the public [`Vault`] API.
pub fn dump(vault: &Vault) -> String {
    let mut rows: Vec<(&'static str, String, Value)> = Vec::new();

    for j in vault.journals().unwrap() {
        rows.push(("journal", j.id.to_string(), value(&j)));
    }

    for e in vault.all_entries().unwrap() {
        for att in &e.attachments {
            let bytes = vault.blob(att.blob).unwrap();
            rows.push((
                "blob",
                att.blob.to_hex(),
                json!({ "bytesUtf8": String::from_utf8_lossy(&bytes) }),
            ));
        }
        rows.push(("entry", e.id.to_string(), value(&e)));
    }

    for n in vault.all_notes().unwrap() {
        rows.push(("note", n.id.to_string(), value(&n)));
        if let Ok(Some(t)) = vault.transcript_for_note(n.id) {
            rows.push(("transcript", t.id.to_string(), value(&t)));
        }
    }

    for p in vault.projects().unwrap() {
        rows.push(("project", p.id.to_string(), value(&p)));
    }
    for t in vault.tasks(&TaskQuery::default()).unwrap() {
        rows.push(("task", t.id.to_string(), value(&t)));
    }
    for b in vault.blocks(&BlockQuery::default()).unwrap() {
        rows.push(("block", b.id.to_string(), value(&b)));
    }

    for c in vault.calendars().unwrap() {
        rows.push(("calendar", c.id.to_string(), value(&c)));
    }
    for ev in vault.events(&EventQuery::default()).unwrap() {
        rows.push(("event", ev.id.to_string(), value(&ev)));
    }

    for k in vault.kinds().unwrap() {
        rows.push(("library_kind", k.id.to_string(), value(&k)));
    }
    for it in vault.items(&ItemQuery::default()).unwrap() {
        rows.push(("item", it.id.to_string(), value(&it)));
    }
    for l in vault.logs(&LogQuery::default()).unwrap() {
        rows.push(("log", l.id.to_string(), value(&l)));
    }

    for tr in vault.trackers().unwrap() {
        rows.push(("tracker", tr.id.to_string(), redact_updated_at(value(&tr))));
    }
    for r in vault.readings(&ReadingQuery::default()).unwrap() {
        rows.push(("reading", r.id.to_string(), redact_updated_at(value(&r))));
    }

    for area in vault.areas().unwrap() {
        rows.push(("area", area.id.to_string(), value(&area)));
    }
    for g in vault.goals(&GoalQuery::default()).unwrap() {
        rows.push(("goal", g.id.to_string(), value(&g)));
    }

    for ro in vault.routines().unwrap() {
        rows.push(("routine", ro.id.to_string(), value(&ro)));
    }
    for run in vault.runs(&RunQuery::default()).unwrap() {
        rows.push(("routine_run", run.id.to_string(), value(&run)));
    }
    for job in vault.jobs(&jatayu_core::JobQuery::default()).unwrap() {
        rows.push(("job", job.id.to_string(), value(&job)));
    }

    for pr in vault.proposals(&ProposalQuery::default()).unwrap() {
        rows.push(("proposal", pr.id.to_string(), value(&pr)));
    }

    for conv in vault.conversations(&ConversationQuery::default()).unwrap() {
        rows.push(("conversation", conv.id.to_string(), value(&conv)));
        for m in vault.messages(conv.id).unwrap() {
            rows.push(("message", m.id.to_string(), value(&m)));
        }
    }
    for mem in vault.memories().unwrap() {
        rows.push(("memory", mem.id.to_string(), value(&mem)));
    }

    // A singleton: no id of its own.
    if let Ok(settings) = vault.agent_settings() {
        rows.push((
            "agent_settings",
            "singleton".to_string(),
            json!({ "settings": value(&settings) }),
        ));
    }

    // Another, read after the assistant's: a vault from before the models
    // were application settings carries them over from that record on this
    // first read. Each tier's key is write-only everywhere except here --
    // see `Vault::model_access`'s own docs.
    if let Ok(models) = vault.model_settings() {
        let key = |tier| vault.model_access(tier).ok().and_then(|a| a.key);
        rows.push((
            "model_settings",
            "singleton".to_string(),
            json!({
                "settings": value(&models),
                "keys": {
                    "large": key(jatayu_core::llm::ModelTier::Large),
                    "medium": key(jatayu_core::llm::ModelTier::Medium),
                    "small": key(jatayu_core::llm::ModelTier::Small),
                },
            }),
        ));
    }

    for acc in vault.accounts().unwrap() {
        rows.push(("account", acc.id.to_string(), value(&acc)));
        if let Ok(Some(secret)) = vault.account_secret(acc.id) {
            rows.push(("account_secret", acc.id.to_string(), value(&secret)));
        }

        let mut thread_ids = BTreeSet::new();
        for mb in vault.mailboxes(acc.id).unwrap() {
            rows.push(("mailbox", mb.id.to_string(), value(&mb)));
            let page = vault.list_threads(mb.id, &ThreadFilter::default(), None, PLENTY).unwrap();
            // What each mailbox lists, which is how a thread hidden from one
            // shows: it is in `mail_thread` below, and not here.
            let listed: Vec<String> = page.threads.iter().map(|t| t.id.to_string()).collect();
            rows.push(("mail_listing", mb.id.to_string(), json!({ "threads": listed })));
            thread_ids.extend(page.threads.into_iter().map(|t| t.id));
        }
        for id in thread_ids {
            let (thread, messages) = vault.thread(id).unwrap();
            rows.push(("mail_thread", thread.id.to_string(), value(&thread)));
            for m in messages {
                rows.push(("mail_message", m.id.to_string(), redact_pack(value(&m))));
                // A message with a real raw copy in the pack store: read back
                // through the store, which is what proves the pack opens.
                if m.pack.len > 0 {
                    let raw = vault.with_mail_packs(|p| p.read(&m.pack)).unwrap();
                    rows.push((
                        "mail_raw",
                        m.id.to_string(),
                        json!({ "utf8": String::from_utf8_lossy(&raw) }),
                    ));
                }
                if let Ok(body) = vault.body(m.id) {
                    rows.push(("mail_body", m.id.to_string(), value(&body)));
                }
            }
        }

        for d in vault.drafts(acc.id).unwrap() {
            rows.push(("mail_draft", d.id.to_string(), value(&d)));
        }

        // `due_ops` and `in_flight_ops` between them cover every state an
        // op built by this fixture can be in -- see `support::fixture`,
        // which only ever mints `Pending` ones.
        for op in vault.due_ops(acc.id, end_of_time(), PLENTY).unwrap() {
            rows.push(("mail_op", op.id.to_string(), value(&op)));
        }
        for op in vault.in_flight_ops(acc.id).unwrap() {
            rows.push(("mail_op", op.id.to_string(), value(&op)));
        }
    }

    for rec in vault.recordings(&RecordingQuery::default()).unwrap() {
        rows.push(("recording", rec.id.to_string(), value(&rec)));
    }
    for vp in vault.voiceprints().unwrap() {
        rows.push(("voiceprint", vp.id.to_string(), value(&vp)));
    }

    for summary in vault.news_source_summaries().unwrap() {
        let source = &summary.source;
        rows.push(("news_source", source.id.to_string(), value(source)));
        if let Some(state) = vault.news_fetch_state(source.id).unwrap() {
            rows.push(("news_fetch", source.id.to_string(), value(&state)));
        }
    }
    let all = StoryQuery { limit: StoryQuery::MAX_LIMIT, ..StoryQuery::default() };
    for story in vault.stories(&all).unwrap().stories {
        if let Some(body) = vault.story_body(story.id).unwrap() {
            rows.push(("story_body", story.id.to_string(), value(&body)));
        }
        rows.push(("story", story.id.to_string(), value(&story)));
    }

    if let Ok(profile) = vault.profile() {
        rows.push(("profile", "singleton".to_string(), redact_updated_at(value(&profile))));
    }

    more(vault, &mut rows);

    rows.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));

    let doc: Vec<Value> = rows
        .into_iter()
        .map(|(kind, id, record)| json!({ "kind": kind, "id": id, "record": record }))
        .collect();
    format!("{}\n", serde_json::to_string_pretty(&doc).unwrap())
}

/// Every kind added after the first fixture, in the order `support::fixture`
/// writes them. One singleton is one row with the id `singleton`; a record
/// that lives under another (an account's rules, a link's secret) takes that
/// owner's id.
fn more(vault: &Vault, rows: &mut Vec<(&'static str, String, Value)>) {
    // ---- notes and settings ------------------------------------------------
    for t in vault.templates().unwrap() {
        rows.push(("template", t.id.to_string(), value(&t)));
    }
    for s in vault.skills().unwrap() {
        rows.push(("skill", s.id.to_string(), value(&s)));
    }
    for a in vault.writing_assists(&WritingQuery::default()).unwrap() {
        rows.push(("writing_assist", a.id.to_string(), value(&a)));
    }
    rows.push(("meeting_settings", "singleton".into(), value(&vault.meeting_settings().unwrap())));

    // ---- files -----------------------------------------------------------------
    rows.push(("files_settings", "singleton".into(), value(&vault.files_settings().unwrap())));
    let everything = FileQuery {
        filter: FileFilter {
            status: StatusFilter::default(),
            include_hidden: true,
            limit: Some(PLENTY),
            ..FileFilter::default()
        },
        ..FileQuery::default()
    };
    let mut every_file = vault.files(&everything).unwrap().files;
    // A status filter that leaves out what is missing or trashed would
    // quietly drop them from the dump; ask the store for every row.
    every_file = vault
        .with_store(|s| {
            s.files().expect("files").query_files(&FileFilter {
                status: StatusFilter::All,
                include_hidden: true,
                limit: Some(PLENTY),
                ..FileFilter::default()
            })
        })
        .unwrap_or(every_file);
    for f in &every_file {
        rows.push(("file", f.id.to_string(), value(f)));
        let refs = vault.with_store(|s| s.files().expect("files").refs_to(f.id)).unwrap();
        let mut refs: Vec<Value> = refs.iter().map(value).collect();
        refs.sort_by_key(|r| r.to_string());
        rows.push(("file_refs", f.id.to_string(), json!({ "owners": refs })));
        if matches!(f.storage, jatayu_core::files::FileStorage::Sealed { .. }) {
            let text = vault.read_file_text(f.id, 1 << 20).unwrap();
            rows.push(("file_bytes", f.id.to_string(), json!({ "utf8": text })));
        }
        if let Some(thumbnail) = vault.file_thumbnail(f.id).unwrap() {
            rows.push((
                "file_thumbnail",
                f.id.to_string(),
                json!({ "bytesUtf8": String::from_utf8_lossy(&thumbnail) }),
            ));
        }
    }
    for album in vault.albums().unwrap() {
        let members =
            vault.with_store(|s| s.files().expect("files").album_files(album.album.id)).unwrap();
        let mut members: Vec<String> = members.iter().map(ToString::to_string).collect();
        members.sort();
        rows.push((
            "album",
            album.album.id.to_string(),
            json!({ "album": value(&album.album), "count": album.count, "files": members }),
        ));
    }

    // ---- every blob the records above point at -----------------------------------
    //
    // `dump` already lists an entry's attachments; the rest are found here, by
    // the records that hold them, so that a vault whose blobs were re-sealed
    // wrongly cannot read back as the same.
    let mut blobs = std::collections::BTreeMap::new();
    for n in vault.all_notes().unwrap() {
        blobs.extend(n.attachments.iter().map(|a| (a.blob.to_hex(), a.blob)));
    }
    for f in &every_file {
        if let jatayu_core::files::FileStorage::Sealed { blob } = &f.storage {
            blobs.insert(blob.to_hex(), *blob);
        }
        if let Some(t) = f.thumbnail {
            blobs.insert(t.to_hex(), t);
        }
    }
    for acc in vault.accounts().unwrap() {
        for d in vault.drafts(acc.id).unwrap() {
            blobs.extend(d.attachments.iter().map(|a| (a.blob.to_hex(), a.blob)));
        }
        for mb in vault.mailboxes(acc.id).unwrap() {
            let page = vault.list_threads(mb.id, &ThreadFilter::default(), None, PLENTY).unwrap();
            for t in page.threads {
                for m in vault.thread(t.id).unwrap().1 {
                    let body = vault.body(m.id).unwrap();
                    blobs.extend(body.parts.iter().filter_map(|p| p.blob).map(|b| (b.to_hex(), b)));
                    blobs.extend(
                        body.remote_images
                            .iter()
                            .filter_map(|i| i.cached_blob)
                            .map(|b| (b.to_hex(), b)),
                    );
                }
            }
        }
    }
    for w in vault
        .with_store(|s| s.health().expect("health").workouts(whole_span().0, whole_span().1))
        .unwrap()
    {
        blobs.extend(w.route.map(|b| (b.to_hex(), b)));
    }
    for d in vault.list_health_documents().unwrap() {
        blobs.extend(d.source.map(|s| (s.blob.to_hex(), s.blob)));
    }
    for (hex, blob) in blobs {
        if rows.iter().any(|(kind, id, _)| *kind == "blob" && *id == hex) {
            continue;
        }
        let bytes = vault.blob(blob).unwrap();
        rows.push(("blob", hex, json!({ "bytesUtf8": String::from_utf8_lossy(&bytes) })));
    }

    // ---- the Feed ------------------------------------------------------------------
    rows.push(("feed_settings", "singleton".into(), value(&vault.feed_settings().unwrap())));
    let mut refs: BTreeSet<ContentRef> = BTreeSet::new();
    for q in vault.queue().unwrap() {
        refs.insert(q.what);
        rows.push(("feed_queue", q.id.to_string(), value(&q)));
    }
    let consumed = ConsumedQuery { limit: PLENTY, ..ConsumedQuery::default() };
    for c in vault.consumptions(&consumed).unwrap() {
        refs.insert(c.what);
        rows.push(("feed_consumed", c.id.to_string(), value(&c)));
    }
    let all = StoryQuery { limit: StoryQuery::MAX_LIMIT, ..StoryQuery::default() };
    for story in vault.stories(&all).unwrap().stories {
        refs.insert(ContentRef::Story(story.id));
    }
    for item in vault.items(&ItemQuery::default()).unwrap() {
        refs.insert(ContentRef::Item(item.id));
    }
    let refs: Vec<ContentRef> = refs.into_iter().collect();
    for rank in vault.ranks(&refs).unwrap() {
        rows.push(("feed_rank", rank.what.key(), value(&rank)));
    }

    // ---- mail's settings ---------------------------------------------------------
    rows.push((
        "mail_remote_images",
        "singleton".into(),
        value(&vault.remote_image_settings().unwrap()),
    ));
    rows.push(("mail_sorting", "singleton".into(), value(&vault.mail_sorting().unwrap())));
    rows.push(("mail_writing", "singleton".into(), value(&vault.mail_writing().unwrap())));
    rows.push(("mail_voice_learning", "singleton".into(), value(&vault.voice_learning().unwrap())));
    rows.push(("mail_contacts", "singleton".into(), value(&vault.mail_contacts().unwrap())));
    for acc in vault.accounts().unwrap() {
        rows.push((
            "mail_category_rules",
            acc.id.to_string(),
            value(&vault.category_rules(acc.id).unwrap()),
        ));
    }

    // ---- what the assistant keeps -----------------------------------------------
    rows.push(("assistant_book", "singleton".into(), value(&vault.assistant_book().unwrap())));
    if let Some(book) = vault.karma_book().unwrap() {
        rows.push(("karma_book", "singleton".into(), value(&book)));
    }
    rows.push(("keep_in_touch", "singleton".into(), value(&vault.keep_in_touch().unwrap())));
    rows.push(("notice_settings", "singleton".into(), value(&vault.notice_settings().unwrap())));
    rows.push(("notice_log", "singleton".into(), value(&vault.notice_log().unwrap())));
    if let Some(progress) = vault.setup_progress().unwrap() {
        rows.push(("setup_progress", "singleton".into(), value(&progress)));
    }
    let chat = vault.chat_settings().unwrap();
    rows.push(("chat_settings", "singleton".into(), value(&chat)));
    for link in &chat.links {
        rows.push((
            "chat_secret",
            link.id.to_string(),
            value(&vault.chat_secret(link.id).unwrap()),
        ));
    }
    for t in vault.proposal_traces().unwrap() {
        rows.push(("proposal_trace", format!("{}-{}", t.made_at, t.kind.as_str()), value(&t)));
    }

    // ---- connections -----------------------------------------------------------------
    let connections = vault.connection_settings().unwrap();
    rows.push(("connection_settings", "singleton".into(), value(&connections)));
    rows.push((
        "connection_states",
        "singleton".into(),
        value(&vault.connection_states().unwrap()),
    ));
    for c in &connections.connections {
        rows.push((
            "connection_secret",
            c.id.to_string(),
            value(&vault.connection_secret(c.id).unwrap()),
        ));
    }

    // ---- backups -------------------------------------------------------------------
    rows.push(("backup_settings", "singleton".into(), value(&vault.backup_settings().unwrap())));
    rows.push(("backup_status", "singleton".into(), value(&vault.backup_status().unwrap())));
    rows.push(("backup_s3_keys", "singleton".into(), value(&vault.backup_s3_keys().unwrap())));

    // ---- Recently deleted -----------------------------------------------------------
    for summary in vault.trashed().unwrap() {
        let entry = vault.trash_entry(summary.id).unwrap();
        rows.push(("trash", summary.id.to_string(), value(&entry)));
    }

    // ---- health ----------------------------------------------------------------------
    let (from, to) = whole_span();
    rows.push(("health_settings", "singleton".into(), value(&vault.health_settings().unwrap())));
    rows.push(("health_keys", "singleton".into(), value(&vault.health_keys_access().unwrap())));
    for s in vault.health_sources().unwrap() {
        rows.push(("health_source", s.id.to_string(), value(&s)));
    }
    for (metric, first, last, days) in vault.health_extents().unwrap() {
        rows.push((
            "health_extent",
            format!("{metric:?}"),
            json!({ "first": first, "last": last, "days": days }),
        ));
        // Raw samples, three days at a time -- the most one read allows.
        let mut day = first;
        let mut samples = Vec::new();
        while day <= last {
            let start = day.at(0, 0, 0, 0).in_tz("UTC").unwrap().timestamp();
            let end = start + jiff::SignedDuration::from_hours(72);
            samples.extend(vault.health_samples(metric, start, end).unwrap());
            day = day.saturating_add(jiff::Span::new().days(3));
        }
        rows.push(("health_samples", format!("{metric:?}"), json!({ "samples": value(&samples) })));
    }
    let health = |f: &dyn Fn(&dyn jatayu_core::HealthStore) -> jatayu_core::Result<Vec<Value>>| {
        vault.with_store(|s| f(s.health().expect("health"))).unwrap()
    };
    for w in health(&|h| Ok(h.workouts(from, to)?.iter().map(value).collect())) {
        rows.push(("health_workout", w["id"].as_str().unwrap().to_string(), w));
    }
    for m in vault.list_medications().unwrap() {
        rows.push(("health_medication", m.id.to_string(), value(&m)));
    }
    for d in health(&|h| Ok(h.doses(from, to, None)?.iter().map(value).collect())) {
        rows.push(("health_dose", d["id"].as_str().unwrap().to_string(), d));
    }
    for a in vault.list_allergies().unwrap() {
        rows.push(("health_allergy", a.id.to_string(), value(&a)));
    }
    for c in vault.list_conditions().unwrap() {
        rows.push(("health_condition", c.id.to_string(), value(&c)));
    }
    for l in vault.list_labs(None).unwrap() {
        rows.push(("health_lab", l.id.to_string(), value(&l)));
    }
    for d in vault.list_health_documents().unwrap() {
        rows.push(("health_document", d.id.to_string(), value(&d)));
    }
    for f in vault.list_foods("").unwrap() {
        rows.push(("health_food", f.id.to_string(), value(&f)));
    }
    for m in vault.list_meals(from, to).unwrap() {
        rows.push(("health_meal", m.id.to_string(), value(&m)));
    }

    // ---- money -------------------------------------------------------------------------
    rows.push(("money_plaid", "singleton".into(), value(&vault.plaid_access().unwrap())));
    for link in vault.bank_links().unwrap() {
        rows.push(("money_link", link.id.to_string(), value(&link)));
        if let Some(state) = vault.bank_link_state(link.id).unwrap() {
            rows.push(("money_link_state", link.id.to_string(), value(&state)));
        }
        rows.push((
            "money_link_token",
            link.id.to_string(),
            json!({ "token": vault.bank_link_access(link.id).unwrap().expose() }),
        ));
    }
    for a in vault.bank_accounts().unwrap() {
        rows.push(("money_account", a.id.to_string(), value(&a)));
    }
    for c in vault.money_categories().unwrap() {
        rows.push(("money_category", c.id.to_string(), value(&c)));
    }
    for r in vault.money_rules().unwrap() {
        rows.push(("money_rule", r.id.to_string(), value(&r)));
    }
    let wide = TxnQuery { limit: PLENTY, ..TxnQuery::default() };
    let hidden_too = vault
        .with_store(|s| {
            let money = s.money().expect("money");
            let mut all = Vec::new();
            for account in money.list_accounts()? {
                all.extend(money.txns(&[account.id], None, None)?);
            }
            Ok(all)
        })
        .unwrap();
    let _ = wide;
    for t in hidden_too {
        rows.push(("money_txn", t.id.to_string(), value(&t)));
    }
    let far = jiff::civil::date(2100, 1, 1);
    let near = jiff::civil::date(2000, 1, 1);
    for b in vault.balance_history(near, far).unwrap() {
        rows.push(("money_balance", format!("{}:{}", b.account_id, b.day), value(&b)));
    }

    // ---- screen time -------------------------------------------------------------------
    rows.push(("screen_settings", "singleton".into(), value(&vault.screen_settings().unwrap())));
    for c in vault.screen_categories().unwrap() {
        rows.push(("screen_category", c.id.to_string(), value(&c)));
    }
    let (apps, spans) = vault
        .with_store(|s| {
            let screen = s.screentime().expect("screen time");
            Ok((screen.list_apps()?, screen.spans(from, to)?))
        })
        .unwrap();
    for a in apps {
        rows.push(("screen_app", a.id.to_string(), value(&a)));
    }
    for sp in spans {
        rows.push(("screen_span", sp.id.to_string(), value(&sp)));
    }
}

/// An instant at each end of the years the fixture's records are dated in.
fn whole_span() -> (Timestamp, Timestamp) {
    (Timestamp::from_second(0).unwrap(), Timestamp::from_second(4_102_444_800).unwrap())
}
