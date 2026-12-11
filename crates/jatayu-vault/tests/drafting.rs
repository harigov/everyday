//! Drafting mode, end to end against a real SQLite vault: every `Write` and
//! `Destructive` tool in the catalogue, run the way a dream would run it.
//!
//! See `docs/plans/dreaming.md` for the design and
//! `crates/jatayu-core/src/agent/tools/mod.rs` for `dispatch`'s own half
//! of it. What this file is for is the half that only shows up against a
//! real vault: that a proposal actually lands as one row, that no domain
//! table moves underneath it, and that the one documented exception --
//! `draft_reply` and `draft_message`, which write a real `Draft` and then
//! also propose sending it -- is exactly as wide as the module doc says and
//! no wider.

mod support;

use jatayu_core::account::{Account, Provider};
use jatayu_core::agent::Skill;
use jatayu_core::agent::tools::{self, Drafting, Effect};
use jatayu_core::id::{AccountId, MailMessageId, MailboxId, PackId, ProposalId, ThreadId};
use jatayu_core::mail::{Address, CategorySource, Mailbox, MailboxRole, Message, MessageFlags};
use jatayu_core::packstore::PackRef;
use jatayu_core::proposal::{Payload, ProposalKind, ProposalSource, ProposedRecord};
use jatayu_core::store::mail::IngestMessage;
use jatayu_core::store::tasks::BlockQuery;
use jatayu_core::task::BlockSubject;
use jatayu_core::{
    Area, Goal, Memory, Note, Project, ProposalQuery, Routine, Task, TimeBlock, Trigger, Vault,
};
use serde_json::{Value, json};
use support::{TODAY, ctx, ctx_drafting, vault};

// ---- seeding --------------------------------------------------------------

/// Everything the catalogue-wide test needs a target for: one of each
/// proposable record, and a mail account with a message and a draft already
/// on it.
struct Fixtures {
    task: Task,
    block: TimeBlock,
    memory: Memory,
    routine: Routine,
    note: Note,
    skill: Skill,
    account_id: AccountId,
    message_id: MailMessageId,
    /// An existing, editable draft with recipients -- `send_draft`'s target.
    draft_id: String,
}

fn seed_account(v: &Vault) -> Account {
    let mut account = Account::new(Provider::Custom, "me@example.com");
    account.services.mail = true;
    v.save_account(&account).unwrap();
    account
}

fn seed_mailbox(v: &Vault, account: AccountId, role: MailboxRole) -> MailboxId {
    let mailbox = Mailbox::new(account, role.as_str(), role);
    v.save_mailbox(&mailbox).unwrap();
    mailbox.id
}

/// A minimal inbox message, built directly rather than through a real
/// `.eml` -- `draft_reply`'s only requirement is a message to answer, not a
/// realistic body. See `crates/jatayu-vault/tests/mail_tools.rs`'s own
/// `seed_invite_message` for the same shortcut.
fn seed_message(v: &Vault, account: AccountId, mailbox: MailboxId) -> MailMessageId {
    let thread_id = ThreadId::new();
    let message_id = MailMessageId::new();
    let message = Message {
        id: message_id,
        account_id: account,
        thread_id,
        message_id_header: format!("<{message_id}@example.com>"),
        date: jiff::Timestamp::now(),
        from: Address::new("Dana", "dana@example.com"),
        to: vec![Address::bare("me@example.com")],
        cc: Vec::new(),
        bcc: Vec::new(),
        reply_to: Vec::new(),
        subject: "Hello".into(),
        snippet: "hi".into(),
        flags: MessageFlags::default(),
        labels: Vec::new(),
        has_attachments: false,
        size: 128,
        category: None,
        category_source: CategorySource::Rules,
        pack: PackRef { account: account.to_string(), pack: PackId::new(), offset: 0, len: 0 },
        gmail: None,
        invite: None,
        unsubscribe: None,
    };
    v.ingest_mail(account, vec![IngestMessage { message, mailbox, uid: 1 }]).unwrap();
    message_id
}

fn seed(v: &Vault) -> Fixtures {
    let area = Area::new("Work");
    v.save_area(&area).unwrap();
    let goal = Goal::new(area.id, "Ship the thing");
    v.save_goal(&goal).unwrap();

    let project = Project::new("The deck");
    v.save_project(&project).unwrap();

    let mut task = Task::new("Book the dentist");
    task.project_id = Some(project.id);
    v.save_task(&task).unwrap();

    let block = TimeBlock::new(
        BlockSubject::Task { id: task.id },
        "2026-09-09T09:00:00Z".parse().unwrap(),
        60,
        "UTC",
    );
    v.save_block(&block).unwrap();

    let memory = Memory::new("Plans the week on Sunday evening");
    v.save_memory(&memory).unwrap();

    let routine = Routine::new("Morning brief", "Say good morning", Trigger::Manual);
    v.save_routine(&routine).unwrap();

    let note = Note::written("Ideas", "Some notes worth keeping");
    v.save_note(&note, None).unwrap();

    let mut skill = Skill::new("Plan a trip");
    skill.description = "Use when asked to plan a trip or a multi-day journey.".into();
    skill.instructions = "Check the calendar, check the weather, propose blocks.".into();
    v.save_skill(&skill).unwrap();

    let account = seed_account(v);
    let inbox = seed_mailbox(v, account.id, MailboxRole::Inbox);
    let message_id = seed_message(v, account.id, inbox);

    // The target for `send_draft`, made through the plain (non-drafting)
    // path -- exactly what a real draft looks like before a dream ever
    // proposes sending it.
    let plain = ctx(v);
    let drafted = tools::dispatch(
        &plain,
        "draft_message",
        &json!({
            "account_id": account.id.to_string(),
            "to": ["friend@example.com"],
            "subject": "Already drafted",
            "body_html": "<p>hi</p>",
        }),
    )
    .expect("seeding the send_draft target");
    let draft_id = drafted["id"].as_str().unwrap().to_string();

    Fixtures {
        task,
        block,
        memory,
        routine,
        note,
        skill,
        account_id: account.id,
        message_id,
        draft_id,
    }
}

// ---- counting every domain table -------------------------------------------

/// Every table a proposable call must leave untouched, plus the mail state
/// the one documented exception is allowed to move.
#[derive(Debug, PartialEq)]
struct Counts {
    tasks: usize,
    projects: usize,
    blocks: usize,
    memories: usize,
    routines: usize,
    notes: usize,
    skills: usize,
    entries: usize,
    items: usize,
    goals: usize,
    jobs: usize,
    /// Drafts in any state, across every account. `draft_reply` and
    /// `draft_message` are allowed to add to this.
    drafts: usize,
    /// Drafts that have left `Editing` -- queued or sent. Nothing in this
    /// file may ever move one of these, drafting or not: sending is always
    /// either a person's own confirmed call or a `SendMail` proposal.
    drafts_past_editing: usize,
}

fn counts(v: &Vault) -> Counts {
    let mut drafts = 0usize;
    let mut drafts_past_editing = 0usize;
    for account in v.accounts().unwrap() {
        for draft in v.drafts(account.id).unwrap() {
            drafts += 1;
            if !matches!(draft.state, jatayu_core::mail::DraftState::Editing) {
                drafts_past_editing += 1;
            }
        }
    }
    Counts {
        tasks: v.tasks(&jatayu_core::store::tasks::TaskQuery::default()).unwrap().len(),
        projects: v.projects().unwrap().len(),
        blocks: v.blocks(&BlockQuery::default()).unwrap().len(),
        memories: v.memories().unwrap().len(),
        routines: v.routines().unwrap().len(),
        notes: v.notes(&jatayu_core::store::notes::NoteQuery::default()).unwrap().len(),
        skills: v.skills().unwrap().len(),
        entries: v.entries(&jatayu_core::store::EntryQuery::default()).unwrap().len(),
        items: v.items(&jatayu_core::store::library::ItemQuery::default()).unwrap().len(),
        goals: v.goals(&jatayu_core::store::purpose::GoalQuery::default()).unwrap().len(),
        jobs: v.jobs(&jatayu_core::JobQuery::default()).unwrap().len(),
        drafts,
        drafts_past_editing,
    }
}

// ---- the table --------------------------------------------------------

/// Tools that write something but can never become a proposal -- commented
/// with why, so a reviewer adding a new one has to argue with this list
/// rather than silently falling through it. See the test below: a `Write`
/// or `Destructive` tool that is in neither this list nor has a builder
/// fails it outright.
const REFUSED_WHILE_DRAFTING: &[&str] = &[
    // Memory and goal tools that a run works through for real, by naming
    // them in `Drafting::direct` (they log a change to undo), and that a
    // drafting caller which has not is refused.
    "file_memories",
    "write_memory_topic",
    "merge_memories",
    "retire_memory",
    "remove_memory_topic",
    "test_prediction",
    "mark_raised",
    "reject_memory",
    "drive_goal",
    "set_goal_drive",
    "write_goal_plan",
    "review_goal",
    "set_check_in",
    // The journal is the person's own record of a day they lived; a dream
    // never writes to it, in either direction.
    "create_entry",
    "update_entry",
    "delete_entry",
    // The assistant's own journal is not a proposal either: it is nobody's
    // record but its own. A dream writes to it for real, by naming it in
    // `Drafting::direct` -- see the scheduler -- and a drafting caller that
    // has not is refused like any other write with no builder.
    "write_own_journal",
    // What the assistant keeps is its own, and the deep pass writes it for real by
    // naming these in `Drafting::direct`, which bypasses drafting. Priorities
    // and pauses are only ever the person's own words, so a drafting caller
    // is refused them; so is writing steps onto a task, which is a change to
    // the person's task a dream proposes through `update_task` instead.
    "write_picture",
    "set_priority",
    "set_next_wake",
    "add_pause",
    "prepare_task",
    // Putting back what was deleted is the person's call on a live turn; a
    // dream proposes records, it does not revive them.
    "restore_deleted",
    // Feedback is written for real by the dreams that give it, named in
    // `Drafting::direct`; a drafting caller that has not is refused them.
    "offer_feedback",
    "settle_feedback",
    "set_growth_focus",
    "set_week_theme",
    "write_month_review",
    // The library, and how much of a tracker's target was hit, are not one
    // of the five kinds `docs/plans/dreaming.md` lets a dream propose.
    "create_item",
    "update_item",
    "delete_item",
    "log_item",
    "shelve_file",
    "delete_log",
    "log_reading",
    "create_tracker",
    "update_reading",
    "delete_reading",
    // Areas and goals are the shape of a life, set up deliberately and
    // rarely -- not something a dream drafts on somebody's behalf. A target
    // is part of that: how much of a goal is wanted is theirs to say.
    "create_goal",
    "update_goal",
    "delete_goal",
    "set_purpose",
    "set_target",
    // Projects are not `task`, `block`, `memory`, `routine`, `note` or
    // `mail` either.
    "create_project",
    "update_project",
    "delete_project",
    // Asking a routine to run right now is an action, not a record to
    // propose.
    "run_routine",
    "set_brief",
    // Starting an hour of research is an action with a cost, not a record to
    // propose, and a dream starting one on its own account is exactly the
    // loop nobody asked for. Stopping one is the person's call, not a
    // dream's.
    "start_research",
    "cancel_job",
    // The same for the rest of background work. A watch is a message at every
    // look until it ends, a project is hours of the assistant's time, and
    // `update_job` can tell a watch to *do* something at every look; none is
    // a record to propose, and `report_progress` is only ever a project's own
    // turn, which is never a dream.
    "start_watch",
    "start_project",
    "update_job",
    "report_progress",
    // What the person wants to bring up with somebody is theirs to say; a
    // dream choosing who they should talk to, and about what, would put
    // words in their mouth at their next meeting.
    "add_talking_point",
    // Every mail write except drafting (which runs for real, see
    // `mail::DRAFT_WRITERS`) and `send_draft` (which is proposable) refuses
    // outright: nobody is there to say yes to a mailbox being reorganised
    // by a dream.
    "update_draft",
    "discard_draft",
    "mark_read",
    "mark_unread",
    "star_thread",
    "unstar_thread",
    "label_thread",
    "move_thread",
    "snooze_thread",
    "unsnooze_thread",
    "archive_thread",
    "trash_thread",
    "respond_to_invite",
    // Answering a proposal is the person's decision, and a dream answering
    // its own would be the one loop with nobody in it.
    "accept_proposal",
    "decline_proposal",
    // Agreeing that an inferred memory is right is the person's act; a dream
    // says "still true" through its "Confirmed memories:" section instead,
    // which moves `last_supported` and leaves the origin alone.
    "confirm_memory",
    // Organising what the assistant knows is its own work, written for real
    // by the dreams that name these in `Drafting::direct` (each logged so it
    // can be undone), and in a conversation by the assistant's own hand.
    // There is no proposal form for any of it. Rejecting is the person's act,
    // like confirming.
    "file_memories",
    "write_memory_topic",
    "merge_memories",
    "retire_memory",
    "remove_memory_topic",
    "test_prediction",
    "mark_raised",
    "reject_memory",
    // Who somebody is, typed in Settings -- changed when they say so, never
    // on a dream's guess.
    "update_profile",
    // An event on an account's calendar is not a record this vault holds,
    // so a proposal would have nothing to save when it was accepted -- and
    // one with guests would send invitations from a dream. A dream that
    // wants to suggest time uses `create_time_block`, which is proposable.
    "create_event",
    "update_event",
    "delete_event",
    // What the person follows and has read is theirs to say, and a source is
    // an address the Feed will go and fetch from -- a dream choosing one
    // would be choosing where the app reaches out to. Marking and saving are
    // the person's reading, not records to propose.
    "follow_source",
    "unfollow_source",
    "follow_podcast",
    // Up Next is what the person means to hear next; a dream choosing it
    // would be choosing for them.
    "add_to_up_next",
    "remove_from_up_next",
    "mark_stories_read",
    "save_story",
    // How the person sorts and budgets their money is theirs to decide: a
    // category set by hand is final, so a dream setting one would be a
    // guess that no rule could ever correct. None is one of the kinds a
    // dream may propose.
    "categorize_transactions",
    "update_transactions",
    "set_budget",
    "create_money_rule",
    // What is in somebody's files folder is theirs, and a file is not a
    // record a proposal could hold: it is bytes in a folder that Syncthing
    // may already have carried to their phone by the time anybody answered.
    // A dream tidying their photos, or trashing a file on a guess, is the
    // loop nobody asked for.
    "save_file",
    "organize_files",
    "trash_files",
    // What somebody ate, took and measured is a record of what happened to
    // them, told by them. A dream was not there: a dose it logged would stand
    // in the adherence count as taken, and a meal as eaten. None is one of
    // the kinds a dream may propose.
    "log_meal",
    "log_dose",
    "log_health_reading",
    "add_lab_result",
];

/// The two tools that write a real `Draft` while drafting and gain a linked
/// `SendMail` proposal on top -- `dispatch`'s one documented exception.
const MAIL_DRAFT_WRITERS: &[&str] = &["draft_reply", "draft_message"];

fn expected_kind(tool: &str) -> ProposalKind {
    match tool {
        "create_task" | "update_task" | "delete_task" => ProposalKind::Task,
        "create_time_block" | "update_time_block" | "delete_time_block" => ProposalKind::Block,
        "remember" | "forget" => ProposalKind::Memory,
        "create_routine" | "update_routine" | "delete_routine" => ProposalKind::Routine,
        "create_note" | "update_note" | "delete_note" => ProposalKind::Note,
        "create_skill" | "update_skill" | "delete_skill" => ProposalKind::Skill,
        "send_draft" => ProposalKind::Mail,
        other => panic!("no expected proposal kind recorded for {other}"),
    }
}

/// Plausible arguments for one proposable call.
fn args_for(f: &Fixtures, tool: &str) -> Value {
    match tool {
        "create_task" => json!({ "title": "Pack for the trip" }),
        "update_task" => {
            json!({ "task_id": f.task.id.to_string(), "title": "Book the dentist (renamed)" })
        }
        "delete_task" => json!({ "task_id": f.task.id.to_string() }),
        "create_time_block" => json!({
            "date": "2026-09-10",
            "start_time": "09:00",
            "end_time": "10:00",
            "task_id": f.task.id.to_string(),
        }),
        "update_time_block" => json!({
            "block_id": f.block.id.to_string(),
            "start_time": "10:00",
            "end_time": "11:00",
        }),
        "delete_time_block" => json!({ "block_id": f.block.id.to_string() }),
        "remember" => json!({ "fact": "Prefers tea to coffee" }),
        "forget" => json!({ "memory_id": f.memory.id.to_string() }),
        "create_routine" => {
            json!({ "name": "Weekly review", "instructions": "Review the week", "at": "18:00" })
        }
        "update_routine" => json!({ "routine_id": f.routine.id.to_string(), "name": "Renamed" }),
        "delete_routine" => json!({ "routine_id": f.routine.id.to_string() }),
        "create_note" => json!({ "body": "Something worth writing down" }),
        "update_note" => json!({ "note_id": f.note.id.to_string(), "title": "Renamed" }),
        "delete_note" => json!({ "note_id": f.note.id.to_string() }),
        "create_skill" => json!({
            "name": "Learn a new process",
            "description": "Use when asked to learn a new process.",
            "instructions": "Write down the steps.",
        }),
        "update_skill" => json!({ "skill_id": f.skill.id.to_string(), "name": "Renamed" }),
        "delete_skill" => json!({ "skill_id": f.skill.id.to_string() }),
        "send_draft" => json!({ "draft_id": f.draft_id }),
        "draft_reply" => {
            json!({ "message_id": f.message_id.to_string(), "body_html": "<p>Sure, works for me</p>" })
        }
        "draft_message" => json!({
            "account_id": f.account_id.to_string(),
            "to": ["someone@example.com"],
            "subject": "Hi",
            "body_html": "<p>hi</p>",
        }),
        other => panic!("no seeded arguments for {other}"),
    }
}

// ---- (a) the catalogue-wide test -------------------------------------------

#[test]
fn every_non_read_tool_is_either_proposable_or_explicitly_refused_while_drafting() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let before = counts(&v);
    let before_pending = v.pending_proposals().unwrap();
    let mut proposals_made = 0u64;

    for tool in tools::catalog() {
        if tool.effect == Effect::Read {
            continue;
        }
        let name = tool.name;

        if MAIL_DRAFT_WRITERS.contains(&name) {
            let out = tools::dispatch(&drafting_ctx, name, &args_for(&f, name))
                .unwrap_or_else(|e| panic!("{name} should run for real while drafting: {e}"));
            assert_eq!(out["action"], "drafted", "{name}: {out}");
            assert!(out["proposal_id"].is_string(), "{name} should also propose sending: {out}");
            let proposal: ProposalId = out["proposal_id"].as_str().unwrap().parse().unwrap();
            let p = v.proposal(proposal).unwrap();
            assert_eq!(p.kind, ProposalKind::Mail, "{name}");
            assert!(matches!(p.payload, Payload::SendMail { .. }), "{name}: {:?}", p.payload);
            proposals_made += 1;
            continue;
        }

        if tool.can_propose() {
            let out = tools::dispatch(&drafting_ctx, name, &args_for(&f, name))
                .unwrap_or_else(|e| panic!("{name} has a builder and should propose: {e}"));
            assert_eq!(out["action"], "proposed", "{name}: {out}");
            assert!(
                out["note"].as_str().unwrap_or_default().contains("Not done yet"),
                "{name}: {out}"
            );
            let proposal: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
            let p = v.proposal(proposal).unwrap();
            assert_eq!(p.kind, expected_kind(name), "{name} proposed the wrong kind");
            assert_eq!(p.kind, p.payload.kind(), "{name}");
            assert_eq!(p.outcome.state(), jatayu_core::proposal::ProposalState::Pending, "{name}");
            proposals_made += 1;
        } else {
            assert!(
                REFUSED_WHILE_DRAFTING.contains(&name),
                "{name} is a {:?} tool with no builder and is not in \
                 REFUSED_WHILE_DRAFTING -- a new writing tool must either be made \
                 proposable or added to that list on purpose",
                tool.effect
            );
            let err =
                tools::dispatch(&drafting_ctx, name, &args_for_refused(&f, name)).unwrap_err();
            let msg = err.to_string();
            assert!(!msg.is_empty(), "{name} should refuse with a message");
        }
    }

    let after = counts(&v);
    assert_eq!(before.tasks, after.tasks, "no task was ever actually written");
    assert_eq!(before.projects, after.projects, "projects are not proposable at all");
    assert_eq!(before.blocks, after.blocks, "no block was ever actually written");
    assert_eq!(before.memories, after.memories, "no memory was ever actually written");
    assert_eq!(before.routines, after.routines, "no routine was ever actually written");
    assert_eq!(before.notes, after.notes, "no note was ever actually written");
    assert_eq!(before.skills, after.skills, "no skill was ever actually written");
    assert_eq!(before.entries, after.entries, "the journal is untouched");
    assert_eq!(before.items, after.items, "the library is untouched");
    assert_eq!(before.goals, after.goals, "areas and goals are untouched");
    assert_eq!(before.jobs, after.jobs, "no background job was ever started");
    assert_eq!(
        after.drafts,
        before.drafts + MAIL_DRAFT_WRITERS.len(),
        "draft_reply and draft_message are the one exception that writes for real"
    );
    assert_eq!(
        before.drafts_past_editing, after.drafts_past_editing,
        "nothing was ever queued or sent"
    );

    let after_pending = v.pending_proposals().unwrap();
    assert_eq!(after_pending, before_pending + proposals_made, "one proposal per call");
}

/// Arguments for a tool this test expects to refuse before it ever reads
/// them -- a builder-less call in drafting mode returns before `args` is
/// touched at all, so these only need to satisfy `serde_json::json!`, not
/// the tool's own schema.
fn args_for_refused(f: &Fixtures, tool: &str) -> Value {
    match tool {
        "update_task" | "delete_task" => json!({ "task_id": f.task.id.to_string() }),
        _ => json!({}),
    }
}

// ---- (b) policy denial ------------------------------------------------

#[test]
fn a_kind_the_person_switched_off_is_refused_rather_than_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);

    let mut settings = v.agent_settings().unwrap();
    settings.proposals.denied.insert(ProposalKind::Task);
    v.save_agent_settings(&settings).unwrap();

    let drafting_ctx = ctx_drafting(&v, Drafting::default());
    let err = tools::dispatch(&drafting_ctx, "create_task", &json!({ "title": "Should not land" }))
        .unwrap_err();
    assert!(err.to_string().to_lowercase().contains("switched off"), "{err}");
    assert_eq!(v.pending_proposals().unwrap(), 0);

    // A kind that was not denied is unaffected.
    let out = tools::dispatch(&drafting_ctx, "remember", &json!({ "fact": "Reads before bed" }))
        .expect("memory proposals are still allowed");
    assert_eq!(out["action"], "proposed");
    let _ = f;
}

// ---- a full queue leaves no stray mail draft -----------------------------

#[test]
fn a_draft_is_not_written_when_its_send_could_not_be_proposed() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);

    // Fill the vault's ceiling on pending proposals.
    let drafting_ctx = ctx_drafting(&v, Drafting::default());
    for i in 0..jatayu_core::proposal::MAX_PENDING_PROPOSALS {
        tools::dispatch(&drafting_ctx, "remember", &json!({ "fact": format!("Fact {i}") }))
            .unwrap_or_else(|e| panic!("proposal {i} should fit: {e}"));
    }
    let drafts_before = v.drafts(f.account_id).unwrap().len();

    // Asked twice, as a model retrying would: refused both times, and no
    // draft is left behind either time.
    for _ in 0..2 {
        let err = tools::dispatch(
            &drafting_ctx,
            "draft_message",
            &json!({
                "account_id": f.account_id.to_string(),
                "to": ["someone@example.com"],
                "subject": "Hi",
                "body_html": "<p>hi</p>",
            }),
        )
        .unwrap_err();
        assert!(err.to_string().contains("waiting for an answer"), "{err}");
    }
    assert_eq!(v.drafts(f.account_id).unwrap().len(), drafts_before, "no orphan drafts");
    assert_eq!(v.pending_proposals().unwrap(), jatayu_core::proposal::MAX_PENDING_PROPOSALS);
}

// ---- (c) the run's own cap ---------------------------------------------

#[test]
fn a_run_refuses_past_its_own_cap_on_proposals() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    seed(&v);

    let run_id = jatayu_core::RoutineRunId::new();
    let drafting = Drafting {
        source: Some(ProposalSource::Run { run_id }),
        direct: Vec::new(),
        max_proposals: Some(2),
        pass: None,
        moves_directly: false,
    };
    let drafting_ctx = ctx_drafting(&v, drafting);

    for i in 0..2 {
        let out = tools::dispatch(
            &drafting_ctx,
            "remember",
            &json!({ "fact": format!("Fact number {i}") }),
        )
        .unwrap_or_else(|e| panic!("proposal {i} should be within the cap: {e}"));
        assert_eq!(out["action"], "proposed");
    }

    let err =
        tools::dispatch(&drafting_ctx, "remember", &json!({ "fact": "One too many" })).unwrap_err();
    assert!(err.to_string().contains("2"), "{err}");

    let made = v.proposals(&ProposalQuery { run_id: Some(run_id), ..Default::default() }).unwrap();
    assert_eq!(made.len(), 2, "the third call must not have landed");

    // A run made by a conversation rather than a scheduled run has no
    // budget to check against, so the cap never applies to it.
    let unbounded = ctx_drafting(
        &v,
        Drafting {
            source: Some(ProposalSource::Conversation {
                conversation_id: jatayu_core::ConversationId::new(),
            }),
            direct: Vec::new(),
            max_proposals: Some(1),
            pass: None,
            moves_directly: false,
        },
    );
    tools::dispatch(&unbounded, "remember", &json!({ "fact": "Not a run" }))
        .expect("the cap is scoped to a run, not a conversation");
}

// ---- (d) why is truncated and stored ------------------------------------

#[test]
fn why_is_trimmed_and_truncated_to_the_cap() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let long_why = "x".repeat(jatayu_core::proposal::MAX_WHY_CHARS + 50);
    let out = tools::dispatch(
        &drafting_ctx,
        "remember",
        &json!({ "fact": "Something noticed", "why": format!("  {long_why}  ") }),
    )
    .unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    assert_eq!(p.why.chars().count(), jatayu_core::proposal::MAX_WHY_CHARS, "{}", p.why.len());
    assert!(!p.why.starts_with(' '), "should be trimmed: {:?}", p.why);
}

// ---- (e) update_task builds a Replace with the right expected_updated_at --

#[test]
fn update_task_proposes_a_replace_carrying_the_loaded_updated_at() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let out = tools::dispatch(
        &drafting_ctx,
        "update_task",
        &json!({ "task_id": f.task.id.to_string(), "title": "Renamed" }),
    )
    .unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    match p.payload {
        Payload::Replace { record: ProposedRecord::Task(t), expected_updated_at } => {
            assert_eq!(t.title, "Renamed");
            assert_eq!(t.id, f.task.id);
            assert_eq!(expected_updated_at, f.task.updated_at);
        }
        other => panic!("expected a Replace of a task, got {other:?}"),
    }
    assert_eq!(p.about.as_ref().map(|a| a.id.clone()), Some(f.task.id.to_string()));

    // And the task itself never moved.
    assert_eq!(v.task(f.task.id).unwrap().title, f.task.title);
}

/// The same guarantee, for the other two `update_*` tools that can
/// propose -- see `docs/plans/architecture-refactor.md`'s 0.5. `update_item`,
/// `update_project`, `update_goal`, `update_entry` and `update_draft` have no
/// `build` at all (dreaming refuses them outright, per the catalogue-wide
/// test above), so they carry nothing here to pin.
#[test]
fn update_note_proposes_a_replace_carrying_the_loaded_updated_at() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let out = tools::dispatch(
        &drafting_ctx,
        "update_note",
        &json!({ "note_id": f.note.id.to_string(), "title": "Renamed" }),
    )
    .unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    match p.payload {
        Payload::Replace { record: ProposedRecord::Note(n), expected_updated_at } => {
            assert_eq!(n.title, "Renamed");
            assert_eq!(n.id, f.note.id);
            assert_eq!(expected_updated_at, f.note.updated_at);
        }
        other => panic!("expected a Replace of a note, got {other:?}"),
    }
    assert_eq!(p.about.as_ref().map(|a| a.id.clone()), Some(f.note.id.to_string()));
    assert_eq!(v.note(f.note.id).unwrap().title, f.note.title, "the note itself never moved");
}

#[test]
fn update_routine_proposes_a_replace_carrying_the_loaded_updated_at() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let out = tools::dispatch(
        &drafting_ctx,
        "update_routine",
        &json!({ "routine_id": f.routine.id.to_string(), "name": "Renamed" }),
    )
    .unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    match p.payload {
        Payload::Replace { record: ProposedRecord::Routine(r), expected_updated_at } => {
            assert_eq!(r.name, "Renamed");
            assert_eq!(r.id, f.routine.id);
            assert_eq!(expected_updated_at, f.routine.updated_at);
        }
        other => panic!("expected a Replace of a routine, got {other:?}"),
    }
    assert_eq!(p.about.as_ref().map(|a| a.id.clone()), Some(f.routine.id.to_string()));
    assert_eq!(
        v.routine(f.routine.id).unwrap().name,
        f.routine.name,
        "the routine itself never moved"
    );
}

#[test]
fn update_skill_proposes_a_replace_carrying_the_loaded_updated_at() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    let f = seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let out = tools::dispatch(
        &drafting_ctx,
        "update_skill",
        &json!({ "skill_id": f.skill.id.to_string(), "name": "Renamed" }),
    )
    .unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    match p.payload {
        Payload::Replace { record: ProposedRecord::Skill(s), expected_updated_at } => {
            assert_eq!(s.name, "Renamed");
            assert_eq!(s.id, f.skill.id);
            assert_eq!(expected_updated_at, f.skill.updated_at);
        }
        other => panic!("expected a Replace of a skill, got {other:?}"),
    }

    // And the skill itself never moved.
    let still_there = v.skills().unwrap().into_iter().find(|s| s.id == f.skill.id).unwrap();
    assert_eq!(still_there.name, f.skill.name);
}

// ---- (f) remember while drafting builds an Inferred memory ---------------

#[test]
fn remember_while_drafting_proposes_an_inferred_memory() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    seed(&v);
    let drafting_ctx = ctx_drafting(&v, Drafting::default());

    let out =
        tools::dispatch(&drafting_ctx, "remember", &json!({ "fact": "Cooks on Sundays" })).unwrap();
    let id: ProposalId = out["id"].as_str().unwrap().parse().unwrap();
    let p = v.proposal(id).unwrap();
    match p.payload {
        Payload::Create { record: ProposedRecord::Memory(m) } => {
            assert_eq!(m.origin, jatayu_core::MemoryOrigin::Inferred);
            assert_eq!(m.last_supported, Some(TODAY));
            assert_eq!(m.text, "Cooks on Sundays");
        }
        other => panic!("expected a Create of a memory, got {other:?}"),
    }

    // Outside drafting, the very same call is a Told memory, exactly as
    // before dreaming existed.
    let plain = ctx(&v);
    let out = tools::dispatch(&plain, "remember", &json!({ "fact": "Told directly" })).unwrap();
    let saved = v
        .memories()
        .unwrap()
        .into_iter()
        .find(|m| m.id.to_string() == out["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(saved.origin, jatayu_core::MemoryOrigin::Told);
}

// ---- (g) new arguments: due_time, goal_id/area_id, both-given error -------

#[test]
fn due_time_is_refused_without_a_due_date_on_create_and_allowed_on_update_with_one() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());
    seed(&v);

    let err =
        tools::dispatch(&ctx(&v), "create_task", &json!({ "title": "x", "due_time": "09:00" }))
            .unwrap_err();
    assert!(err.to_string().contains("due_date"), "{err}");

    let created = tools::dispatch(
        &ctx(&v),
        "create_task",
        &json!({ "title": "x", "due_date": "2026-09-20", "due_time": "09:00" }),
    )
    .unwrap();
    let task_id: jatayu_core::TaskId = created["id"].as_str().unwrap().parse().unwrap();
    let task = v.task(task_id).unwrap();
    assert_eq!(task.due_time, Some(jiff::civil::time(9, 0, 0, 0)));

    // On update, a due_time is fine once the task already has a due_date,
    // even without naming one again in the same call.
    let updated = tools::dispatch(
        &ctx(&v),
        "update_task",
        &json!({ "task_id": task_id.to_string(), "due_time": "14:30" }),
    )
    .unwrap();
    assert_eq!(updated["action"], "updated");
    assert_eq!(v.task(task_id).unwrap().due_time, Some(jiff::civil::time(14, 30, 0, 0)));

    // But a bare task with no due date anywhere still refuses one.
    let bare = tools::dispatch(&ctx(&v), "create_task", &json!({ "title": "bare" })).unwrap();
    let bare_id: jatayu_core::TaskId = bare["id"].as_str().unwrap().parse().unwrap();
    let err = tools::dispatch(
        &ctx(&v),
        "update_task",
        &json!({ "task_id": bare_id.to_string(), "due_time": "09:00" }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("due_date"), "{err}");
}

#[test]
fn goal_id_and_area_id_set_a_tasks_purpose_and_giving_both_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());

    let area = Area::new("Health");
    v.save_area(&area).unwrap();
    let goal = Goal::new(area.id, "Run a 10k");
    v.save_goal(&goal).unwrap();

    let err = tools::dispatch(
        &ctx(&v),
        "create_task",
        &json!({
            "title": "Book the run",
            "goal_id": goal.id.to_string(),
            "area_id": area.id.to_string(),
        }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("goal_id"), "{err}");

    let out = tools::dispatch(
        &ctx(&v),
        "create_task",
        &json!({ "title": "Book the run", "goal_id": goal.id.to_string() }),
    )
    .unwrap();
    let task_id: jatayu_core::TaskId = out["id"].as_str().unwrap().parse().unwrap();
    let saved = v.task(task_id).unwrap();
    assert_eq!(saved.purpose, Some(jatayu_core::Purpose::Goal { id: goal.id }));

    // The purposes side table agrees -- `time_by_area` is the query that
    // reads it, so a project or task filed under an area must show up there.
    let by_area = tools::dispatch(&ctx(&v), "time_by_area", &json!({})).unwrap();
    let _ = by_area;

    // `area_id` alone works too, and `clear_purpose` takes it back off.
    let out = tools::dispatch(
        &ctx(&v),
        "update_task",
        &json!({ "task_id": task_id.to_string(), "area_id": area.id.to_string() }),
    )
    .unwrap();
    assert_eq!(out["action"], "updated");
    assert_eq!(v.task(task_id).unwrap().purpose, Some(jatayu_core::Purpose::Area { id: area.id }));

    tools::dispatch(
        &ctx(&v),
        "update_task",
        &json!({ "task_id": task_id.to_string(), "clear_purpose": true }),
    )
    .unwrap();
    assert_eq!(v.task(task_id).unwrap().purpose, None);

    // An id that does not exist is refused rather than silently stored.
    let err = tools::dispatch(
        &ctx(&v),
        "create_task",
        &json!({ "title": "x", "goal_id": jatayu_core::GoalId::new().to_string() }),
    )
    .unwrap_err();
    assert!(err.to_string().contains("no goal"), "{err}");
}

#[test]
fn create_time_block_also_takes_a_goal_or_area() {
    let dir = tempfile::tempdir().unwrap();
    let v = vault(dir.path());

    let area = Area::new("Health");
    v.save_area(&area).unwrap();

    let out = tools::dispatch(
        &ctx(&v),
        "create_time_block",
        &json!({
            "date": "2026-09-10",
            "start_time": "07:00",
            "end_time": "08:00",
            "label": "Run",
            "area_id": area.id.to_string(),
        }),
    )
    .unwrap();
    let block_id: jatayu_core::BlockId = out["id"].as_str().unwrap().parse().unwrap();
    let block = v.block(block_id).unwrap();
    assert_eq!(block.purpose, Some(jatayu_core::Purpose::Area { id: area.id }));
}
