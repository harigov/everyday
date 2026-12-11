//! What the assistant knows about the person by topic, through the tools a
//! model actually has: filing, the rules a judgment must meet, whose words
//! are protected, journals, and what a dream's own changes leave to undo.

use super::support::{call, call_err, ctx};
use jatayu_core::agent::changes::{ChangeArea, ChangeQuery};
use jatayu_core::agent::tools::{self, Drafting};
use jatayu_core::agent::{AgentSettings, Memory, MemoryKind, MemoryOrigin, PredictionTest};
use serde_json::{Value, json};

fn vault(dir: &std::path::Path) -> jatayu_core::Vault {
    super::support::vault(dir)
}

fn remember(v: &jatayu_core::Vault, args: Value) -> Value {
    call(v, "remember", args)
}

/// A dream's context: nobody watching, and `remember` and the destructive
/// memory tools named as direct, as the scheduler names them.
fn dreaming(v: &jatayu_core::Vault) -> tools::ToolContext<'_> {
    ctx(v).with_unattended(true).with_drafting(Some(Drafting {
        direct: vec![
            "remember",
            "retire_memory",
            "remove_memory_topic",
            "file_memories",
            "reject_memory",
        ],
        moves_directly: true,
        ..Default::default()
    }))
}

fn dream(v: &jatayu_core::Vault, tool: &str, args: Value) -> Result<Value, String> {
    tools::dispatch(&dreaming(v), tool, &args).map_err(|e| e.to_string())
}

#[test]
fn a_memory_is_filed_under_a_path_that_is_made_on_the_way() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let out = remember(
        &v,
        json!({ "fact": "Likes Arrival", "kind": "fact", "topic": "Tastes \u{203a} Films" }),
    );
    assert_eq!(out["filed_under"], "Tastes \u{203a} Films", "{out}");
    assert_eq!(out["topics_created"], json!(["Tastes", "Tastes \u{203a} Films"]), "{out}");

    // A second one finds it, and makes nothing.
    let again = remember(&v, json!({ "fact": "Likes Devs", "topic": "tastes \u{203a} films" }));
    assert!(again.get("topics_created").is_none(), "{again}");
    assert_eq!(v.memory_topics().unwrap().len(), 2);

    // Too deep is refused, and makes nothing.
    let err = call_err(
        &v,
        "remember",
        json!({ "fact": "x", "topic": "A \u{203a} B \u{203a} C \u{203a} D" }),
    );
    assert!(err.contains("levels"), "{err}");
    let err = call_err(
        &v,
        "remember",
        json!({ "fact": "x", "topic": "Tastes \u{203a} Films \u{203a} SF \u{203a} Deep" }),
    );
    assert!(err.contains("levels"), "{err}");
    assert_eq!(v.memory_topics().unwrap().len(), 2);

    let listed = call(&v, "list_memories", json!({}));
    assert_eq!(listed[0]["topic"], "Tastes \u{203a} Films");
    assert_eq!(listed[0]["kind"], "fact");
}

#[test]
fn what_is_worked_out_must_show_what_it_rests_on() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());

    let err = call_err(&v, "remember", json!({ "fact": "Runs on Tuesdays", "kind": "pattern" }));
    assert!(err.contains("evidence"), "{err}");
    let ok = remember(
        &v,
        json!({ "fact": "Runs on Tuesdays", "kind": "pattern", "evidence": ["Ran 3, 10 and 17 Nov"] }),
    );
    assert_eq!(ok["memory_kind"], "pattern");

    // In a chat one line is enough for a taste; alone it is two.
    remember(
        &v,
        json!({ "fact": "Likes quiet films", "kind": "taste", "evidence": ["Rated Arrival 5"] }),
    );
    let err = dream(
        &v,
        "remember",
        json!({ "fact": "Likes slow cooking", "kind": "taste", "evidence": ["Cooked a stew twice"] }),
    )
    .unwrap_err();
    assert!(err.contains("two lines"), "{err}");
    let ok = dream(
        &v,
        "remember",
        json!({
            "fact": "Likes slow cooking", "kind": "taste", "prediction": "Would try a cassoulet",
            "evidence": ["Cooked a stew on 1 Nov", "Cooked a braise on 8 Nov"],
        }),
    )
    .unwrap();
    let saved = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == ok["id"]).unwrap();
    assert_eq!(saved.origin, MemoryOrigin::Inferred, "a dream's own is inferred");
    assert_eq!(saved.prediction.as_deref(), Some("Would try a cassoulet"));

    // A value is their words, or it is not kept.
    let err = call_err(&v, "remember", json!({ "fact": "Values family time", "kind": "value" }));
    assert!(err.contains("own words"), "{err}");
    remember(
        &v,
        json!({ "fact": "Values family time", "kind": "value", "evidence": ["Said \"the kids come first\" on 9 Nov"] }),
    );

    // A line too long to be a line is refused, not cut.
    let err = call_err(
        &v,
        "remember",
        json!({ "fact": "x", "kind": "pattern", "evidence": ["y".repeat(201)] }),
    );
    assert!(err.contains("200"), "{err}");
}

#[test]
fn a_journal_is_a_source_only_when_it_is_open_and_a_closed_one_is_marked() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let mut journal = jatayu_core::Journal::new("Evenings");
    v.save_journal(&journal).unwrap();
    let args = json!({
        "fact": "Winds down with a walk", "kind": "pattern", "evidence": ["Three entries in Nov"],
        "journal_id": journal.id.to_string(), "journal_day": "2026-09-01",
    });
    let err = call_err(&v, "remember", args.clone());
    assert!(err.contains("not open to you"), "{err}");

    journal.assistant_learns = true;
    v.save_journal(&journal).unwrap();
    v.save_agent_settings(&AgentSettings { learn_from_journals: true, ..Default::default() })
        .unwrap();
    let out = remember(&v, args);
    let id = out["id"].as_str().unwrap().to_string();

    // Only half of a source is refused.
    let err =
        call_err(&v, "remember", json!({ "fact": "x", "journal_id": journal.id.to_string() }));
    assert!(err.contains("go together"), "{err}");

    let read = call(&v, "read_memory_topic", json!({}));
    let row = read["memories"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap();
    assert_eq!(row["journal"]["name"], "Evenings");
    assert_eq!(row["journal"]["day"], "2026-09-01");
    assert_eq!(row["journal"]["open_to_you"], true);

    // Closed since: it still shows, marked.
    v.save_agent_settings(&AgentSettings { learn_from_journals: false, ..Default::default() })
        .unwrap();
    let read = call(&v, "read_memory_topic", json!({}));
    let row = read["memories"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap();
    assert_eq!(row["journal"]["open_to_you"], false);
    assert!(row["journal"]["note"].as_str().unwrap().contains("closed"), "{row}");
}

#[test]
fn reading_a_topic_gives_its_memories_with_their_evidence_and_its_subtopics() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    remember(
        &v,
        json!({
            "fact": "Likes cerebral science fiction", "kind": "taste", "topic": "Tastes \u{203a} Films",
            "evidence": ["Loved The Matrix", "Rewatched Terminator 2"],
            "prediction": "Would pick Arrival over an action sequel",
        }),
    );
    call(&v, "write_memory_topic", json!({ "topic": "Tastes", "summary": "Films and books." }));

    let top = call(&v, "read_memory_topic", json!({ "topic": "Tastes" }));
    assert_eq!(top["topic"], "Tastes");
    assert_eq!(top["summary"], "Films and books.");
    assert_eq!(top["theirs"], false);
    assert_eq!(top["subtopics"][0]["path"], "Tastes \u{203a} Films");
    assert_eq!(top["subtopics"][0]["memories"], 1);

    let films = call(&v, "read_memory_topic", json!({ "topic": "Tastes \u{203a} Films" }));
    let row = &films["memories"][0];
    assert_eq!(row["kind"], "taste");
    assert_eq!(row["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(row["prediction"], "Would pick Arrival over an action sequel");

    let err = call_err(&v, "read_memory_topic", json!({ "topic": "Nope" }));
    assert!(err.contains("Topics: Tastes"), "{err}");
}

#[test]
fn what_they_told_you_can_be_filed_but_never_merged_retired_or_made_a_judgment() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let told = remember(&v, json!({ "fact": "Never call before nine" }))["id"]
        .as_str()
        .unwrap()
        .to_string();
    let guess = dream(&v, "remember", json!({ "fact": "Prefers mornings" })).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let other = dream(&v, "remember", json!({ "fact": "Likes mornings" })).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Filing is allowed.
    let out = call(
        &v,
        "file_memories",
        json!({ "memory_ids": [told.clone()], "topic": "How to help them" }),
    );
    assert_eq!(out["filed_under"], "How to help them");
    let kept = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == told).unwrap();
    assert!(kept.topic_id.is_some());

    // Making it a judgment is not.
    let err = call_err(
        &v,
        "file_memories",
        json!({ "memory_ids": [told.clone()], "topic": "How to help them", "kind": "judgment" }),
    );
    assert!(err.contains("is theirs"), "{err}");

    // Neither is merging or retiring it, and the refusal names it.
    let err = call_err(
        &v,
        "merge_memories",
        json!({ "memory_ids": [told.clone(), guess.clone()], "text": "x" }),
    );
    assert!(err.contains("Never call before nine"), "{err}");
    let err = call_err(&v, "retire_memory", json!({ "memory_id": told }));
    assert!(err.contains("is theirs"), "{err}");

    // What a dream inferred is the dream's to merge and retire.
    let merged = call(
        &v,
        "merge_memories",
        json!({ "memory_ids": [guess.clone(), other], "text": "Prefers mornings for work" }),
    );
    assert_eq!(merged["replaced"], 2);
    let id = merged["id"].as_str().unwrap().to_string();
    let saved = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == id).unwrap();
    assert_eq!(saved.origin, MemoryOrigin::Inferred);
    assert!(!v.memories().unwrap().iter().any(|m| m.id.to_string() == guess));
    call(&v, "retire_memory", json!({ "memory_id": id }));
    assert_eq!(v.memories().unwrap().len(), 1);

    // Merging needs two.
    let err = call_err(&v, "merge_memories", json!({ "memory_ids": [told_id(&v)], "text": "x" }));
    assert!(err.contains("two or more"), "{err}");
}

#[test]
fn merging_keeps_how_a_kept_prediction_has_done() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let day = |d: i8| jiff::civil::date(2026, 9, d);
    let mut tested = Memory::inferred("Likes quiet science fiction", day(1));
    tested.prediction = Some("Would pick Arrival".into());
    tested.raised_on = Some(day(3));
    tested.tests = (1..=2)
        .map(|d| PredictionTest { on: day(d), held: d == 2, note: format!("night {d}") })
        .collect();
    let other = Memory::inferred("Rewatches Blade Runner", day(1));
    v.save_memory(&tested).unwrap();
    v.save_memory(&other).unwrap();

    let ids = json!([other.id.to_string(), tested.id.to_string()]);
    let merged = merge(&v, json!({ "memory_ids": ids, "text": "Likes slow films" }));
    assert_eq!(merged.prediction.as_deref(), Some("Would pick Arrival"));
    assert_eq!(merged.tests.iter().map(|t| t.on).collect::<Vec<_>>(), [day(1), day(2)]);
    assert_eq!(merged.raised_on, Some(day(3)));

    // A new prediction starts with no record of its own.
    let third = Memory::inferred("Loved Moon", day(1));
    v.save_memory(&third).unwrap();
    let merged = merge(
        &v,
        json!({
            "memory_ids": [merged.id.to_string(), third.id.to_string()],
            "text": "Likes slow films about being alone",
            "prediction": "Would pick Solaris"
        }),
    );
    assert!(merged.tests.is_empty(), "{:?}", merged.tests);
    assert_eq!(merged.raised_on, Some(day(3)));
}

/// Merges in a conversation, and the memory it made.
fn merge(v: &jatayu_core::Vault, args: Value) -> Memory {
    let out = call(v, "merge_memories", args);
    let id = out["id"].as_str().unwrap().to_string();
    v.memories().unwrap().into_iter().find(|m| m.id.to_string() == id).unwrap()
}

fn told_id(v: &jatayu_core::Vault) -> String {
    v.memories().unwrap()[0].id.to_string()
}

#[test]
fn a_gist_they_wrote_is_left_alone_and_a_topic_can_be_renamed_moved_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    remember(&v, json!({ "fact": "Ships on Thursdays", "topic": "Work" }));
    remember(&v, json!({ "fact": "Hates stand-ups", "topic": "Work \u{203a} Habits" }));
    let mut work = v.memory_topics().unwrap().into_iter().find(|t| t.name == "Work").unwrap();
    work.pinned = true;
    work.summary = "Their words.".into();
    v.save_memory_topic(&work).unwrap();

    let err = call_err(&v, "write_memory_topic", json!({ "topic": "Work", "summary": "Mine" }));
    assert!(err.contains("Work") && err.contains("theirs"), "{err}");
    assert_eq!(
        v.memory_topics().unwrap().into_iter().find(|t| t.name == "Work").unwrap().summary,
        "Their words."
    );
    let err = call_err(&v, "write_memory_topic", json!({ "topic": "Work" }));
    assert!(err.contains("give a"), "{err}");

    // Writing makes no topic.
    let err = call_err(&v, "write_memory_topic", json!({ "topic": "Nowhere", "summary": "x" }));
    assert!(err.contains("no topic"), "{err}");
    assert_eq!(v.memory_topics().unwrap().len(), 2);

    call(
        &v,
        "write_memory_topic",
        json!({ "topic": "Work \u{203a} Habits", "summary": "Dislikes\n\n\n\nmeetings\u{200b}.", "name": "Ways" }),
    );
    let ways = v.memory_topics().unwrap().into_iter().find(|t| t.name == "Ways").unwrap();
    assert_eq!(ways.summary, "Dislikes\n\nmeetings.");
    assert!(!ways.pinned, "the assistant's writing is never theirs");

    let out =
        call(&v, "remove_memory_topic", json!({ "topic": "Work \u{203a} Ways", "into": "Work" }));
    assert_eq!(out["memories_moved"], 1, "{out}");
    assert_eq!(v.memory_topics().unwrap().len(), 1);
    let work_id = v.memory_topics().unwrap()[0].id;
    assert!(v.memories().unwrap().iter().all(|m| m.topic_id == Some(work_id)));
}

#[test]
fn predictions_are_tested_a_judgment_is_raised_and_only_a_person_rejects() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let id = remember(
        &v,
        json!({
            "fact": "Overcommits on Mondays", "kind": "judgment", "prediction": "Will move a task on Monday",
            "evidence": ["Moved tasks on 2 and 9 Nov"],
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_string();
    let plain =
        remember(&v, json!({ "fact": "Plans on Sundays" }))["id"].as_str().unwrap().to_string();

    let out = call(
        &v,
        "test_prediction",
        json!({ "memory_id": id, "held": false, "note": "Kept a clear Monday on 16 Nov" }),
    );
    assert_eq!(out["tests_missed"], 1, "{out}");
    let m = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == id).unwrap();
    assert_eq!(m.tests.len(), 1);
    let err =
        call_err(&v, "test_prediction", json!({ "memory_id": plain, "held": true, "note": "x" }));
    assert!(err.contains("predicts nothing"), "{err}");

    call(&v, "mark_raised", json!({ "memory_id": id }));
    let m = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == id).unwrap();
    assert_eq!(m.raised_on, Some(super::support::TODAY));
    assert_eq!(m.kind, MemoryKind::Judgment);

    // Only in a conversation.
    let err = dream(&v, "reject_memory", json!({ "memory_id": id })).unwrap_err();
    assert!(err.contains("person's own act"), "{err}");
    call(&v, "reject_memory", json!({ "memory_id": id }));
    let m = v.memories().unwrap().into_iter().find(|m| m.id.to_string() == id).unwrap();
    assert_eq!(m.origin, MemoryOrigin::Rejected);
    let err = call_err(&v, "reject_memory", json!({ "memory_id": id }));
    assert!(err.contains("already"), "{err}");
}

#[test]
fn a_dreams_own_changes_are_logged_with_what_they_made_and_a_chats_are_not() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());

    remember(&v, json!({ "fact": "Told in a chat", "topic": "Chat topic" }));
    assert!(
        v.changes(&ChangeQuery::default()).unwrap().is_empty(),
        "nobody is owed an undo for what they watched"
    );

    let out = tools::dispatch(
        &dreaming(&v),
        "remember",
        &json!({ "fact": "Noticed at night", "topic": "Night \u{203a} Notes", "why": "Seen on 3 days" }),
    )
    .unwrap();
    let changes = v.changes(&ChangeQuery::default()).unwrap();
    assert_eq!(changes.len(), 1, "{changes:?}");
    let c = &changes[0];
    assert_eq!(c.tool, "remember");
    assert_eq!(c.area, ChangeArea::Memory);
    assert_eq!(c.why, "Seen on 3 days");
    // The memory and the two topics it made.
    assert_eq!(c.created.len(), 3, "{c:?}");
    assert_eq!(out["topics_created"].as_array().unwrap().len(), 2);

    // A destructive tool says why when nobody is watching, and records what it took.
    let id = out["id"].as_str().unwrap();
    let err = dream(&v, "retire_memory", json!({ "memory_id": id })).unwrap_err();
    assert!(err.contains("why"), "{err}");
    dream(&v, "retire_memory", json!({ "memory_id": id, "why": "It has not held" })).unwrap();
    let changes = v.changes(&ChangeQuery::default()).unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!(changes[0].before.len(), 1);
}
