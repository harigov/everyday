//! The tests that are not any one domain's: the confirmation gate, the
//! read-only rule, and an unknown tool name. Each domain's own tools are
//! exercised in the sibling files, in the same grouping
//! `jatayu_core::agent::tools` uses.

#[path = "../support/mod.rs"]
mod support;

mod calendar;
mod documents;
mod drive;
mod growth;
mod health;
mod jobs;
mod journals;
mod library;
mod listening;
mod memory;
mod memory_topics;
mod money;
mod news;
mod notes;
mod over_mcp;
mod partial_patch;
mod proactive;
mod purpose;
mod screentime;
mod tasks;
mod time;
mod time_sensitive;
mod trackers;

use jatayu_core::agent::tools::{self, Effect};
use support::{call, call_err, ctx, vault};

/// An app the person switched off takes its tools with it -- the assistant
/// is never told they exist -- while the library, the journal and the
/// assistant's own tools stay whatever is off. A record that says the
/// journal is off is not believed.
#[test]
fn an_app_switched_off_takes_its_tools_away_and_the_core_stays() {
    use jatayu_core::agent::tools::Domain;
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let offered = |v: &jatayu_core::Vault| -> Vec<Domain> {
        tools::available(v).iter().map(|t| t.domain).collect()
    };
    let before = offered(&v);
    for domain in [Domain::Tasks, Domain::Notes, Domain::Meetings, Domain::Money, Domain::Library] {
        assert!(before.contains(&domain), "{domain:?} is offered to begin with");
    }

    let progress = jatayu_core::setup::SetupProgress {
        apps_off: ["todo", "notes", "money", "library", "journal"].map(String::from).to_vec(),
        ..Default::default()
    };
    v.save_setup_progress(&progress).unwrap();
    assert_eq!(v.apps_off(), ["todo", "notes", "money", "library"], "never the journal");
    let after = offered(&v);
    for gone in [Domain::Tasks, Domain::Notes, Domain::Meetings, Domain::Money] {
        assert!(!after.contains(&gone), "{gone:?} went with its app");
    }
    for kept in [Domain::Journals, Domain::Library, Domain::Trackers, Domain::Agent] {
        assert!(after.contains(&kept), "{kept:?} is the core's and stays");
    }
    assert!(tools::available_for(&v, None, None).iter().all(|t| t.domain != Domain::Money));
}

#[test]
fn a_tool_that_names_a_record_that_does_not_exist_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let err = call_err(
        &vault,
        "update_task",
        serde_json::json!({ "task_id": jatayu_core::TaskId::new().to_string(), "status": "done" }),
    );
    assert!(err.contains("not found") || err.contains("task"), "got {err}");

    // And an invented tool name comes back with the real ones, which is
    // what a model needs in order to recover on the next turn.
    let err = call_err(&vault, "add_task", serde_json::json!({ "title": "x" }));
    assert!(err.contains("no tool called"), "got {err}");
    assert!(err.contains("create_task"), "should list the real names: {err}");
}

#[test]
fn a_confirmation_names_what_it_will_destroy_rather_than_its_id() {
    // The gate exists so somebody can catch a misreading, and it can only
    // do that if the card says what the thing is. Every destructive tool
    // takes an id and nothing else, so the name has to be read back out
    // of the vault before the question is asked -- the tools themselves
    // read it, but a moment too late to be asked about.
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    vault.seed_library().unwrap();

    let project = call(&vault, "create_project", serde_json::json!({ "name": "The deck" }));
    let task = call(
        &vault,
        "create_task",
        serde_json::json!({ "title": "Order the timber", "project_id": project["id"] }),
    );
    let shelf = call(&vault, "list_shelves", serde_json::json!({}))[0]["id"].clone();
    let item =
        call(&vault, "create_item", serde_json::json!({ "shelf_id": shelf, "title": "Piranesi" }));
    let journal = jatayu_core::Journal::new("Daily");
    vault.save_journal(&journal).unwrap();
    let entry = call(
        &vault,
        "create_entry",
        serde_json::json!({ "journal_id": journal.id.to_string(), "body": "Cut the joists." }),
    );
    let memory = call(&vault, "remember", serde_json::json!({ "fact": "Plans on Sundays" }));
    call(
        &vault,
        "create_time_block",
        serde_json::json!({
            "date": "2026-09-09",
            "start_time": "09:00",
            "end_time": "10:00",
            "task_id": task["id"],
        }),
    );
    let block = call(
        &vault,
        "list_time_blocks",
        serde_json::json!({ "from": "2026-09-09", "to": "2026-09-09" }),
    )["blocks"][0]["id"]
        .clone();

    let log = call(
        &vault,
        "log_item",
        serde_json::json!({ "item_id": item["id"], "event": "finished", "date": "2026-09-08" }),
    );
    let skill = call(
        &vault,
        "create_skill",
        serde_json::json!({
            "name": "Plan a trip",
            "description": "Use when asked to plan travel.",
            "instructions": "Check the calendar first.",
        }),
    );

    let cases = [
        ("delete_project", "project_id", project["id"].clone(), "The deck"),
        (
            "delete_log",
            "log_id",
            log["id"].clone(),
            "the finished entry for Piranesi on 2026-09-08",
        ),
        ("delete_skill", "skill_id", skill["id"].clone(), "Plan a trip"),
        ("delete_task", "task_id", task["id"].clone(), "Order the timber"),
        ("delete_item", "item_id", item["id"].clone(), "Piranesi"),
        ("delete_entry", "entry_id", entry["id"].clone(), "Cut the joists."),
        ("forget", "memory_id", memory["id"].clone(), "Plans on Sundays"),
        ("delete_time_block", "block_id", block, "Order the timber on 2026-09-09"),
    ];

    for (tool, key, id, expected) in cases {
        let args = serde_json::json!({ key: id });
        let described = tools::describe(&ctx(&vault), tool, &args)
            .unwrap_or_else(|| panic!("{tool} described nothing"));
        assert_eq!(described, expected, "{tool} should name what it will destroy");
        assert!(
            !described.contains('-')
                || !described.chars().any(|c| c.is_ascii_hexdigit())
                || described == expected,
            "{tool} must not fall back to an id: {described}"
        );
    }
}

#[test]
fn a_confirmation_for_something_that_is_gone_says_nothing_rather_than_guessing() {
    // A card with no subject asks somebody to think about the tool name.
    // One holding a stale id asks them to believe it.
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let args = serde_json::json!({ "task_id": jatayu_core::TaskId::new().to_string() });
    assert_eq!(tools::describe(&ctx(&vault), "delete_task", &args), None);

    // And a tool that destroys nothing has nothing to describe.
    assert_eq!(tools::describe(&ctx(&vault), "list_tasks", &serde_json::json!({})), None);
}

#[test]
fn the_catalogue_marks_exactly_the_tools_the_confirmation_gate_must_catch() {
    // The gate reads `Effect`, so this is the list that decides what a
    // person gets asked about. Worth asserting by name rather than by
    // count, so adding a destructive tool is a deliberate edit here.
    let destructive: Vec<&str> = tools::catalog()
        .iter()
        .filter(|t| t.effect == Effect::Destructive)
        .map(|t| t.name)
        .collect();
    assert_eq!(
        destructive,
        vec![
            "delete_entry",
            "delete_note",
            "delete_project",
            "delete_task",
            "delete_time_block",
            "delete_event",
            "delete_item",
            "delete_log",
            "delete_reading",
            "delete_goal",
            "delete_routine",
            "forget",
            "retire_memory",
            "remove_memory_topic",
            "delete_skill",
            "unfollow_source",
            "trash_files",
        ]
    );
}

#[test]
fn a_read_only_vault_refuses_every_write_and_allows_every_read() {
    // Two processes on one vault: the second opens read-only. The
    // assistant must say so rather than failing somewhere deeper with a
    // message about lock files.
    let dir = tempfile::tempdir().unwrap();
    let first = vault(dir.path());
    first.save_journal(&jatayu_core::Journal::new("Daily")).unwrap();

    let second = jatayu_vault::open(dir.path()).unwrap();
    second.unlock(None).unwrap();
    assert!(!second.is_writable(), "the second open should be read-only");

    // Reads still work.
    assert_eq!(call(&second, "list_journals", serde_json::json!({}))[0]["name"], "Daily");

    let err = call_err(&second, "create_task", serde_json::json!({ "title": "x" }));
    assert!(err.contains("read-only"), "got {err}");
}
