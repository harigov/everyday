//! Projects, tasks and the time spent on them: the todo app, and the
//! records the calendar draws.

use serde_json::{Value, json};

use super::{
    Args, Built, Hears, Keeps, Recoverable, Tool, ToolContext, day, delete_built, describe_by_id,
    done, flag, limit_arg, list, load_by_id, number, one_of, resolve_purpose, run_delete, schema,
    text,
};
use crate::agent::changes::{Before, ChangeArea, ChangeQuery};
use crate::completable::Completable;
use crate::error::{Error, Result};
use crate::id::{ProjectId, TaskId};
use crate::proposal::{About, AboutKind, Payload, ProposalKind, ProposedRecord};
use crate::store::tasks::{ParentScope, ProjectScope, TaskQuery};
use crate::task::{Assignee, Priority, Project, ProjectStatus, Task, TaskPerson, TaskStatus};
use crate::timestamped::Timestamped;

// `pub(super)` rather than private: `agent::tools`'s own argument-parsing
// tests exercise a real enum's error message, and a task's status is the
// one on hand.
pub(super) const STATUSES: &[&str] = &["backlog", "todo", "doing", "blocked", "done", "cancelled"];
const PRIORITIES: &[&str] = &["none", "low", "medium", "high", "urgent"];
const PROJECT_STATUSES: &[&str] = &["active", "paused", "done", "archived"];
const ASSIGNEES: &[&str] = &["owner", "assistant"];
const TIME_SENSITIVE_HELP: &str = "A deadline nobody can move, set by the world rather than by \
     them: taxes, a renewal, a payment, a form, an application. Needs due_date. They are \
     reminded more often as it comes.";
const ASSIGNEE_HELP: &str = "Who does it: owner (them; the default) or assistant (you, as a \
     background job when its reminder comes round).";

/// What a turn nobody asked for is told when it tries to hand the assistant
/// work for later. See [`refuse_handing_over`].
const NOT_FOR_LATER: &str = "this turn may not give the assistant work for later, or change \
     what one of its tasks will do: only they can, in a conversation. Do it now with the tools \
     you have, or set a reminder on a task of theirs and say in your reply what is left.";

/// What an MCP client is told for the same. See [`refuse_handing_over`].
const NOT_FOR_MCP: &str = "an MCP client may not give the assistant work for later, or change what \
     one of its tasks will do: that is set up in the app by the person. Make it a task of \
     theirs, and say what is left for them to hand over.";

/// Whether the call hands the task to the assistant, spelled however the
/// model spelled it: the assistant does an assigned task on its own, with all
/// its tools, when the task's reminder comes round.
fn assigned_to_assistant(args: &Args<'_>) -> bool {
    args.opt_str("assignee")
        .map(|raw| Value::String(raw.trim().to_lowercase()))
        .and_then(|spelled| serde_json::from_value::<Assignee>(spelled).ok())
        == Some(Assignee::Assistant)
}

/// Whether the call gives a task a reminder.
fn sets_a_reminder(args: &Args<'_>) -> bool {
    args.opt_str("remind_time").is_some_and(|t| !t.trim().is_empty())
}

/// A new task keeps what a stranger may have written when it is the
/// assistant's to do, or comes with a reminder: either steers what runs
/// later, with the task's words as the instructions. Mirrors the arms the
/// chat gate used to hold itself.
fn create_task_keeps(_ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    assigned_to_assistant(args) || sets_a_reminder(args)
}

/// A changed task keeps in the same two cases, and also when its title or
/// notes are rewritten on a task that is already the assistant's. Not a
/// change of status: closing its own task is how a job reports that it is
/// done, and says nothing a stranger wrote.
fn update_task_keeps(ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    if assigned_to_assistant(args) || sets_a_reminder(args) {
        return true;
    }
    let said = |key: &str| args.opt_str(key).is_some_and(|t| !t.trim().is_empty());
    if !said("title") && !said("notes") {
        return false;
    }
    args.opt_str("task_id")
        .and_then(|id| id.parse::<TaskId>().ok())
        .and_then(|id| ctx.vault.task(id).ok())
        .is_some_and(|task| task.assignee == Assignee::Assistant)
}

/// Where a task's words came from, when it was not the person: `"mail"` for
/// one made from an email (its notes begin with what
/// `jatayu-service`'s deadline sweep writes), `"assistant"` for one whose
/// notes carry steps the assistant prepared (`prepare_task`). `None` for a
/// task the person wrote. A task says so in every object a tool returns, so
/// that reading it back is heard as what it is -- see [`super::Hears`].
pub(super) fn task_origin(task: &Task) -> Option<&'static str> {
    let notes = task.notes.trim_start();
    if notes.starts_with("From an email from ") {
        Some("mail")
    } else if task.notes.contains(&format!("Prepared by {} on ", crate::agent::ASSISTANT_NAME)) {
        Some("assistant")
    } else {
        None
    }
}

/// `task_origin` as the `"origin"` field of a task object, if it has one.
pub(super) fn mark_origin(object: &mut Value, task: &Task) {
    if let (Some(origin), Some(map)) = (task_origin(task), object.as_object_mut()) {
        map.insert("origin".into(), json!(origin));
    }
}

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::Own),
        ..tool!(
            "list_projects",
            Read,
            Tasks,
            schema(
                vec![
                    ("status", one_of("Restrict to one status.", PROJECT_STATUSES)),
                    ("include_archived", flag("Include archived projects. Off by default.")),
                ],
                &[]
            ),
            "Every project, with its id, name, status, deadline and how many tasks it \
             holds open.",
            run_list_projects
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "create_project",
            Write,
            Tasks,
            schema(
                vec![
                    ("name", text("What to call it.")),
                    ("notes", text("A description.")),
                    ("status", one_of("Defaults to active.", PROJECT_STATUSES)),
                    ("priority", one_of("Defaults to none.", PRIORITIES)),
                    ("due_date", day("Deadline for the whole project.")),
                    ("start_date", day("Earliest sensible start.")),
                    ("tags", list("Tags to attach.")),
                ],
                &["name"]
            ),
            "Create a project \u{2014} a named body of work that tasks belong to.",
            run_create_project
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "update_project",
            Write,
            Tasks,
            schema(
                vec![
                    ("project_id", text("Id of the project to change.")),
                    ("name", text("Rename it.")),
                    ("notes", text("Replace the description.")),
                    ("status", one_of("Move it to this status.", PROJECT_STATUSES)),
                    ("priority", one_of("Change its priority.", PRIORITIES)),
                    ("due_date", day("Set the deadline.")),
                    ("start_date", day("Set the start date.")),
                    ("tags", list("Replaces the tags entirely.")),
                ],
                &["project_id"]
            ),
            "Change a project. Omitted fields are left alone. Marking a project done \
             does not touch its tasks.",
            run_update_project
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "delete_project",
            Destructive,
            Tasks,
            schema(vec![("project_id", text("Id of the project to delete."))], &["project_id"]),
            "Delete a project, and with it its tasks, their subtasks and its time blocks; \
             all of it goes to Recently deleted, where the person can put it back. To keep \
             the tasks, move them out of the project first (update_task with clear_project). \
             Prefer update_project with status archived unless deletion was actually asked \
             for.",
            run_delete_project,
            Some(describe_delete_project)
        )
    },
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "list_tasks",
            Read,
            Tasks,
            schema(
                vec![
                    ("project_id", text("Only tasks in this project.")),
                    ("inbox_only", flag("Only tasks in no project.")),
                    ("parent_id", text("Only the subtasks of this task.")),
                    ("top_level_only", flag("Exclude subtasks.")),
                    ("statuses", list("Keep only these statuses. Defaults to every status.")),
                    (
                        "open_only",
                        flag("Shorthand for the statuses that are not done or cancelled.")
                    ),
                    ("tags", list("Keep only tasks carrying every one of these tags.")),
                    ("priority_at_least", one_of("Keep only tasks at or above this.", PRIORITIES)),
                    ("due_from", day("Earliest deadline, inclusive.")),
                    ("due_to", day("Latest deadline, inclusive. Use today's date for 'due now'.")),
                    ("text", text("Case-insensitive substring of the title, notes or tags.")),
                    (
                        "assignee",
                        one_of(
                            "Only their tasks (owner) or only yours (assistant). Defaults to both.",
                            ASSIGNEES
                        )
                    ),
                    limit_arg(),
                ],
                &[]
            ),
            "Tasks matching a filter. The main way to find a task before changing it. \
             For 'what is due today', pass due_to as today's date with open_only true.",
            run_list_tasks
        )
    },
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "get_task",
            Read,
            Tasks,
            schema(vec![("task_id", text("Id from list_tasks."))], &["task_id"]),
            "One task in full, including its notes and its subtasks.",
            run_get_task
        )
    },
    Tool {
        keeps: Some(Keeps::When(create_task_keeps)),
        ..tool!(
            "create_task",
            Write,
            Tasks,
            schema(
                vec![
                    ("title", text("What to do. A verb phrase reads best.")),
                    ("project_id", text("Which project it belongs to. Omit for the inbox.")),
                    ("parent_id", text("Make it a subtask of this task.")),
                    ("notes", text("Detail that does not fit in the title.")),
                    ("status", one_of("Defaults to todo.", STATUSES)),
                    ("priority", one_of("Defaults to none.", PRIORITIES)),
                    ("due_date", day("Deadline.")),
                    (
                        "due_time",
                        text(
                            "Time of day the deadline bites, HH:MM in 24-hour time. Meaningless \
                             without due_date, and refused without one."
                        )
                    ),
                    ("start_date", day("Earliest sensible start.")),
                    ("estimate_minutes", number("Expected effort in minutes.")),
                    ("tags", list("Tags to attach.")),
                    ("goal_id", text("File it under this goal, from list_goals.")),
                    ("area_id", text("Or under this area directly, from list_areas.")),
                    (
                        "remind_time",
                        text(
                            "When to remind them, HH:MM in 24-hour time, on remind_date. For \
                             the assistant's own task, when to start on it."
                        )
                    ),
                    ("remind_date", day("The day of the reminder. Defaults to today.")),
                    ("assignee", one_of(ASSIGNEE_HELP, ASSIGNEES)),
                    ("time_sensitive", flag(TIME_SENSITIVE_HELP)),
                ],
                &["title"]
            ),
            "Create a task. This is the tool for 'add a task', 'remind me to', \
             'I need to'. Create several by calling it several times. For 'remind me at \
             five', give remind_time: they are sent a reminder then. For something you are to \
             do yourself later \u{2014} 'look into shuttles tonight', 'check back on Friday' \
             \u{2014} set assignee assistant, put what to do in the title and notes, and give \
             remind_time for when to start; leave it out to start as soon as this turn ends. \
             It then runs on its own as a background job, with your tools, and what you reply \
             then is sent to them. A deadline the world set and nobody can move -- taxes, a \
             renewal, a payment -- is time_sensitive: it is reminded of more and more often as \
             the day comes, and cannot be rescheduled.",
            run_create_task,
            None,
            Some(build_create_task)
        )
    },
    Tool {
        keeps: Some(Keeps::When(update_task_keeps)),
        direct_when: Some(moves_task_directly),
        ..tool!(
            "update_task",
            Write,
            Tasks,
            schema(
                vec![
                    ("task_id", text("Id of the task to change.")),
                    ("title", text("Rename it.")),
                    ("notes", text("Replace the notes.")),
                    ("status", one_of("Move it. Use done to complete a task.", STATUSES)),
                    ("priority", one_of("Change its priority.", PRIORITIES)),
                    ("project_id", text("Move it to this project.")),
                    ("clear_project", flag("Move it back to the inbox.")),
                    ("due_date", day("Set the deadline.")),
                    ("clear_due_date", flag("Remove the deadline.")),
                    (
                        "due_time",
                        text(
                            "Time of day the deadline bites, HH:MM in 24-hour time. Allowed only \
                             once the task has a due_date, whether it already had one or this \
                             same call is setting one."
                        )
                    ),
                    ("clear_due_time", flag("Remove the time of day, keeping the due_date.")),
                    ("start_date", day("Set the start date.")),
                    ("estimate_minutes", number("Expected effort in minutes.")),
                    ("tags", list("Replaces the tags entirely.")),
                    ("goal_id", text("File it under this goal, from list_goals.")),
                    ("area_id", text("Or under this area directly, from list_areas.")),
                    ("clear_purpose", flag("Unfile it from whatever goal or area it carries.")),
                    (
                        "remind_time",
                        text(
                            "Set the reminder to this time, HH:MM in 24-hour time, on \
                             remind_date. A time later than the last reminder sends it again."
                        )
                    ),
                    ("remind_date", day("The day of the reminder. Defaults to today.")),
                    ("clear_reminder", flag("Remove the reminder.")),
                    ("assignee", one_of(ASSIGNEE_HELP, ASSIGNEES)),
                    (
                        "time_sensitive",
                        flag(
                            "Mark the task time-sensitive (true; it needs a due_date) or take that \
                             off (false), which is also what lets its deadline be changed.",
                        )
                    ),
                    (
                        "deadline_changed",
                        flag(
                            "Pass true only when the person said the deadline itself has moved -- \
                             the tax office extended it, the renewal date changed. Needed to change \
                             or clear the due_date or due_time of a time-sensitive task.",
                        )
                    ),
                ],
                &["task_id"]
            ),
            "Change a task. Omitted fields are left alone. This is how a task is \
             completed \u{2014} status done \u{2014} rescheduled, reprioritised or moved, \
             and how a reminder is snoozed: give remind_time for when to send it again. A \
             time_sensitive task cannot be rescheduled: its due date and time are fixed unless \
             the person says the deadline itself changed (deadline_changed). Never \
             delete a task to mark it finished. While you are working unasked, changing only \
             when the person's own task is due, starts or reminds them is done at once, and \
             can be undone: give `why` in a sentence. Anything else in the same call, \
             or more than 12 such moves in one run, is proposed for them to accept instead.",
            run_update_task,
            None,
            Some(build_update_task)
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        recoverable: Recoverable::Yes,
        ..tool!(
            "delete_task",
            Destructive,
            Tasks,
            schema(vec![("task_id", text("Id of the task to delete."))], &["task_id"]),
            "Delete a task and its subtasks. They go to Recently deleted, where the person \
             can put them back. To finish \
             a task use update_task with status done; to drop one you decided against, \
             status cancelled. Delete only what was never real.",
            run_delete_task,
            Some(describe_delete_task),
            Some(build_delete_task)
        )
    },
    Tool {
        keeps: Some(Keeps::No),
        ..tool!(
            "add_talking_point",
            Write,
            Tasks,
            schema(
                vec![
                    (
                        "person",
                        text(
                            "Who it is to be raised with: a name (\"Jake\") or an email address. \
                             It is kept as it was said."
                        )
                    ),
                    (
                        "point",
                        text(
                            "What to raise, as a short phrase: \"Talk about the Q3 budget\". It \
                             is the task's title and is shown as it is written."
                        )
                    ),
                    ("notes", text("Detail that does not fit in the point.")),
                ],
                &["person", "point"]
            ),
            "Note something to bring up with somebody the next time they meet: 'let me talk \
             about the budget with Jake when I meet him next', 'I need to ask Petra about the \
             launch'. It is a task with that person on it, listed on the brief before their next \
             meeting with them and ticked off there, which completes it. It is not a reminder at \
             a time: for 'remind me at five' use create_task with remind_time. If more than one \
             contact has that name the answer says so: ask which one, and give their email \
             address.",
            run_add_talking_point
        )
    },
    Tool {
        hears: Some(Hears::OriginMarked),
        ..tool!(
            "list_talking_points",
            Read,
            Tasks,
            schema(
                vec![
                    (
                        "person",
                        text(
                            "Only points for this person: a name or an email address. Omit for \
                             everybody."
                        )
                    ),
                    limit_arg(),
                ],
                &[]
            ),
            "What they have noted to raise with people -- the open tasks with somebody to \
             raise them with -- each with who. Ticking one off is update_task with status \
             done. For what is coming up at a meeting, the meeting's brief lists them.",
            run_list_talking_points
        )
    },
];

fn describe_delete_project(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    describe_by_id::<ProjectId, Project>(
        args,
        "project_id",
        "project",
        |id| ctx.vault.project(id),
        |p| p.name,
    )
}

fn describe_delete_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Option<String> {
    describe_by_id::<TaskId, Task>(args, "task_id", "task", |id| ctx.vault.task(id), |t| t.title)
}

fn task_json(ctx: &ToolContext<'_>, t: &Task) -> Value {
    let mut v = json!({
        "id": t.id.to_string(),
        "title": t.title,
        "status": t.status.as_str(),
    });
    let m = v.as_object_mut().unwrap();
    if t.priority != Priority::None {
        m.insert("priority".into(), json!(t.priority.as_str()));
    }
    if let Some(p) = t.project_id {
        m.insert("project_id".into(), json!(p.to_string()));
    }
    if let Some(p) = t.parent_id {
        m.insert("parent_id".into(), json!(p.to_string()));
    }
    if let Some(d) = t.due_date {
        m.insert("due_date".into(), json!(d.to_string()));
    }
    if let Some(time) = t.due_time {
        m.insert("due_time".into(), json!(time.strftime("%H:%M").to_string()));
    }
    if let Some(d) = t.start_date {
        m.insert("start_date".into(), json!(d.to_string()));
    }
    if !t.assignee.is_owner() {
        m.insert("assignee".into(), json!(t.assignee.as_str()));
    }
    if let Some(at) = t.remind_at {
        m.insert("remind_at".into(), json!(local(ctx, at)));
        // Whether it is still to come, so "did you remind me?" has an answer.
        m.insert("reminder_sent".into(), json!(t.reminder_sent()));
    }
    if t.time_sensitive {
        m.insert("time_sensitive".into(), json!(true));
    }
    if let Some(crate::task::TaskSource::Mail { subject, from, .. }) = &t.source {
        // The sender's words, kept on the task so it can say where it came
        // from: labelled as theirs, as any mail text the model reads is.
        let said = |text: &str| -> String {
            crate::hidden::strip_hidden(text).trim().chars().take(200).collect()
        };
        m.insert(
            "from_mail".into(),
            json!({ "untrusted_text": { "subject": said(subject), "from": said(from) } }),
        );
    }
    if let Some(e) = t.estimate_minutes {
        m.insert("estimate_minutes".into(), json!(e));
    }
    if !t.tags.is_empty() {
        m.insert("tags".into(), json!(t.tags));
    }
    if !t.notes.trim().is_empty() {
        m.insert("notes".into(), json!(t.notes));
    }
    mark_origin(&mut v, t);
    v
}

fn project_json(p: &Project, open_tasks: Option<u64>) -> Value {
    let mut v = json!({
        "id": p.id.to_string(),
        "name": p.name,
        "status": p.status.as_str(),
    });
    let m = v.as_object_mut().unwrap();
    if p.priority != Priority::None {
        m.insert("priority".into(), json!(p.priority.as_str()));
    }
    if let Some(d) = p.due_date {
        m.insert("due_date".into(), json!(d.to_string()));
    }
    if !p.notes.trim().is_empty() {
        m.insert("notes".into(), json!(p.notes));
    }
    if !p.tags.is_empty() {
        m.insert("tags".into(), json!(p.tags));
    }
    if let Some(n) = open_tasks {
        m.insert("open_tasks".into(), json!(n));
    }
    v
}

fn run_list_projects(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let want: Option<ProjectStatus> = args.opt_enum("status", PROJECT_STATUSES)?;
    let include_archived = args.bool_or("include_archived", false);

    let counts = ctx.vault.task_stats(ctx.today)?.open_by_project;
    let rows: Vec<Value> = ctx
        .vault
        .projects()?
        .into_iter()
        .filter(|p| match want {
            Some(s) => p.status == s,
            None => include_archived || p.status != ProjectStatus::Archived,
        })
        .map(|p| {
            // Projects with nothing open are omitted from the counts rather
            // than listed as zero, so an absent row means none rather than
            // unknown.
            let open = counts.iter().find(|c| c.project_id == Some(p.id)).map_or(0, |c| c.open);
            project_json(&p, Some(open))
        })
        .collect();

    Ok(json!({ "count": rows.len(), "projects": rows }))
}

fn run_create_project(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut p = Project::new(args.str("name")?);
    p.notes = args.opt_str("notes").unwrap_or_default().to_string();
    if let Some(s) = args.opt_enum("status", PROJECT_STATUSES)? {
        p.set_status(s);
    }
    if let Some(pr) = args.opt_enum("priority", PRIORITIES)? {
        p.priority = pr;
    }
    p.due_date = args.opt_date("due_date")?;
    p.start_date = args.opt_date("start_date")?;
    p.tags = args.strings("tags");

    ctx.vault.save_project(&p)?;
    done("created", "project", &p.name, p.id.to_string())
}

fn run_update_project(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut p: Project = load_by_id(args, "project_id", "project", |id| ctx.vault.project(id))?;

    if let Some(name) = args.opt_str("name") {
        p.name = name.to_string();
    }
    if let Some(notes) = args.opt_str("notes") {
        p.notes = notes.to_string();
    }
    // Through `set_status`, never by assignment: the helper is what keeps
    // `completed_at` honest -- set when a project is finished, cleared when
    // it is reopened. Assigning the field directly leaves a reopened project
    // wearing the date it was closed.
    if let Some(s) = args.opt_enum("status", PROJECT_STATUSES)? {
        p.set_status(s);
    }
    if let Some(pr) = args.opt_enum("priority", PRIORITIES)? {
        p.priority = pr;
    }
    if let Some(d) = args.opt_date("due_date")? {
        p.due_date = Some(d);
    }
    if let Some(d) = args.opt_date("start_date")? {
        p.start_date = Some(d);
    }
    if args.has_key("tags") {
        p.tags = args.strings("tags");
    }
    p.touch();

    ctx.vault.save_project(&p)?;
    done("updated", "project", &p.name, p.id.to_string())
}

fn run_delete_project(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    run_delete::<ProjectId, Project>(
        args,
        "project_id",
        "project",
        |id| ctx.vault.project(id),
        |id| ctx.vault.delete_project(id),
        |p| p.name,
    )
}

fn run_list_tasks(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let mut query = TaskQuery {
        tags: args.strings("tags"),
        due_from: args.opt_date("due_from")?,
        due_to: args.opt_date("due_to")?,
        text: args.opt_str("text").unwrap_or_default().to_string(),
        limit: Some(args.limit()),
        ..Default::default()
    };

    if let Some(id) = args.opt_id::<ProjectId>("project_id", "project")? {
        query.project = ProjectScope::Project { id };
    } else if args.bool_or("inbox_only", false) {
        query.project = ProjectScope::Inbox;
    }

    if let Some(id) = args.opt_id::<TaskId>("parent_id", "task")? {
        query.parent = ParentScope::Of { id };
    } else if args.bool_or("top_level_only", false) {
        query.parent = ParentScope::TopLevel;
    }

    if let Some(p) = args.opt_enum::<Priority>("priority_at_least", PRIORITIES)? {
        query.priority_at_least = Some(p);
    }
    query.assignee = args.opt_enum("assignee", ASSIGNEES)?;

    // `open_only` and an explicit list of statuses are two ways to say the
    // same kind of thing, and a model will sometimes send both. The explicit
    // list wins, because it is the more specific request.
    let named = args.strings("statuses");
    if !named.is_empty() {
        let mut statuses = Vec::new();
        for raw in &named {
            let parsed: TaskStatus =
                serde_json::from_value(json!(raw.to_lowercase())).map_err(|_| {
                    args.bad(format!(
                        "`statuses` must contain only {}, got {raw:?}",
                        STATUSES.join(", ")
                    ))
                })?;
            statuses.push(parsed);
        }
        query.statuses = statuses;
    } else if args.bool_or("open_only", false) {
        query.statuses = TaskStatus::ALL.into_iter().filter(|s| s.is_open()).collect();
    }

    let rows = ctx.vault.tasks(&query)?;
    Ok(json!({
        "count": rows.len(),
        "tasks": rows.iter().map(|t| task_json(ctx, t)).collect::<Vec<_>>(),
    }))
}

fn run_get_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let task: Task = load_by_id(args, "task_id", "task", |id| ctx.vault.task(id))?;
    let children = ctx.vault.tasks(&TaskQuery::children_of(task.id))?;
    let mut out = task_json(ctx, &task);
    if !children.is_empty() {
        let subtasks: Vec<Value> = children.iter().map(|t| task_json(ctx, t)).collect();
        out.as_object_mut().unwrap().insert("subtasks".into(), json!(subtasks));
    }
    Ok(out)
}

/// Everything `create_task` does to build the record, without saving it --
/// the half `run_create_task` and `build_create_task` share.
fn task_from_create_args(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Task> {
    let mut t = Task::new(args.str("title")?);
    t.project_id = resolve_project(ctx, args, "project_id")?;
    t.parent_id = resolve_parent(ctx, args)?;
    t.notes = args.opt_str("notes").unwrap_or_default().to_string();
    if let Some(s) = args.opt_enum("status", STATUSES)? {
        t.set_status(s);
    }
    if let Some(p) = args.opt_enum("priority", PRIORITIES)? {
        t.priority = p;
    }
    t.due_date = args.opt_date("due_date")?;
    // A time of day makes no sense floating free of a date -- there is
    // nothing for `t.due_time` to mean without `t.due_date` -- so this is
    // refused here rather than stored as a value nothing ever reads.
    let due_time = args.opt_time("due_time")?;
    if due_time.is_some() && t.due_date.is_none() {
        return Err(args.bad("`due_time` needs a `due_date`; give one or leave both out"));
    }
    t.due_time = due_time;
    t.start_date = args.opt_date("start_date")?;
    t.estimate_minutes = args.opt_u32("estimate_minutes");
    t.tags = args.strings("tags");
    t.purpose = resolve_purpose(ctx, args)?;
    if let Some(who) = args.opt_enum("assignee", ASSIGNEES)? {
        t.assignee = who;
    }
    t.remind_at = reminder_from_args(ctx, args)?;
    if args.bool_or("time_sensitive", false) {
        if t.due_date.is_none() {
            return Err(args.bad(
                "a time_sensitive task needs a `due_date`: it is a deadline. Give the date \
                 (and due_time if it has an hour), or leave time_sensitive out",
            ));
        }
        t.time_sensitive = true;
    }
    Ok(t)
}

fn run_create_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let t = task_from_create_args(ctx, args)?;
    refuse_handing_over(ctx, None, &t)?;
    ctx.vault.save_task(&t)?;
    let mut out = done("created", "task", &t.title, t.id.to_string())?;
    say_when(ctx, &t, &mut out);
    Ok(out)
}

fn build_create_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    let t = task_from_create_args(ctx, args)?;
    // A dream drafts, and a routine with nobody to confirm parks, through
    // here rather than through `run_create_task`: neither may give the
    // assistant work for later either.
    refuse_handing_over(ctx, None, &t)?;
    let caption = format!("Create task: {}", t.title);
    Ok(Built {
        payload: Payload::Create { record: ProposedRecord::Task(Box::new(t)) },
        caption,
        about: None,
    })
}

/// Everything `update_task` does to the loaded record, without saving it --
/// the half `run_update_task` and `build_update_task` share. `t` arrives as
/// the record was read from the vault and leaves as the after-image a
/// `Payload::Replace` would carry.
fn apply_update_task_args(ctx: &ToolContext<'_>, args: &Args<'_>, mut t: Task) -> Result<Task> {
    if let Some(title) = args.opt_str("title") {
        t.title = title.to_string();
    }
    if let Some(notes) = args.opt_str("notes") {
        t.notes = notes.to_string();
    }
    // See `run_update_project`: `set_status` owns `completed_at`. A task
    // finished by assignment has no completion date, so "what did I get done
    // this week" never sees it; one reopened by assignment keeps the old one
    // and renders as a todo that was finished on Tuesday.
    if let Some(s) = args.opt_enum("status", STATUSES)? {
        t.set_status(s);
    }
    if let Some(p) = args.opt_enum("priority", PRIORITIES)? {
        t.priority = p;
    }
    // Clearing needs its own flag: a model has no way to send "no project"
    // in a field typed as a string, and `""` would have to be guessed at.
    if args.bool_or("clear_project", false) {
        t.project_id = None;
    } else if let Some(p) = resolve_project(ctx, args, "project_id")? {
        t.project_id = Some(p);
    }
    let (was_time_sensitive, due_before) = (t.time_sensitive, (t.due_date, t.due_time));
    // The due date is resolved before the due time below, so a `due_time`
    // given in the same call as a fresh `due_date` sees the date it belongs
    // to rather than whatever the task had before this call.
    if args.bool_or("clear_due_date", false) {
        t.due_date = None;
        t.due_time = None;
    } else if let Some(d) = args.opt_date("due_date")? {
        t.due_date = Some(d);
    }
    if args.bool_or("clear_due_time", false) {
        t.due_time = None;
    } else if let Some(time) = args.opt_time("due_time")? {
        if t.due_date.is_none() {
            return Err(args.bad(
                "`due_time` needs a `due_date`; this task has none, and none was given \
                 in this call either",
            ));
        }
        t.due_time = Some(time);
    }
    apply_time_sensitive(ctx, args, &mut t, was_time_sensitive, due_before)?;
    if let Some(d) = args.opt_date("start_date")? {
        t.start_date = Some(d);
    }
    if let Some(e) = args.opt_u32("estimate_minutes") {
        t.estimate_minutes = Some(e);
    }
    if args.has_key("tags") {
        t.tags = args.strings("tags");
    }
    if args.bool_or("clear_purpose", false) {
        t.purpose = None;
    } else if let Some(p) = resolve_purpose(ctx, args)? {
        t.purpose = Some(p);
    }
    if let Some(who) = args.opt_enum::<Assignee>("assignee", ASSIGNEES)? {
        // Handed over: whatever went out for it as theirs is not the
        // assistant having done it, so the assistant's start is due afresh.
        if who == Assignee::Assistant && t.assignee != Assignee::Assistant {
            t.reminded_at = None;
        }
        t.assignee = who;
    }
    if args.bool_or("clear_reminder", false) {
        t.remind_at = None;
    } else if let Some(at) = reminder_from_args(ctx, args)? {
        t.remind_at = Some(at);
    }
    t.touch();
    Ok(t)
}

/// The `time_sensitive` and `deadline_changed` arguments of `update_task`,
/// applied after the due date and time have been.
///
/// A time-sensitive deadline is the world's, not the person's, so moving or
/// clearing it is refused unless they said it was the deadline itself that
/// changed -- the model's own idea of "a better day for it" is exactly what
/// the flag is there to stop. Switching it off first is the other way out.
fn apply_time_sensitive(
    ctx: &ToolContext<'_>,
    args: &Args<'_>,
    t: &mut Task,
    was: bool,
    due_before: (Option<jiff::civil::Date>, Option<jiff::civil::Time>),
) -> Result<()> {
    let setting = args.opt_bool("time_sensitive");
    if was && setting != Some(false) {
        let moved = (t.due_date, t.due_time) != due_before;
        if moved && !args.bool_or("deadline_changed", false) {
            return Err(args.bad(
                "this task is time-sensitive: its deadline is fixed and cannot be rescheduled. \
                 Only move it if the person said the deadline itself changed (the date was \
                 extended or set differently by whoever set it), and then pass \
                 deadline_changed: true. Otherwise do not change it: help them get it done in \
                 time, or tell them it cannot be rescheduled.",
            ));
        }
        if t.due_date.is_none() {
            return Err(args.bad(
                "a time-sensitive task needs a due_date. To remove the deadline altogether, \
                 also pass time_sensitive: false.",
            ));
        }
    }
    match setting {
        Some(true) if !was => {
            if t.due_date.is_none() {
                return Err(args.bad(
                    "a time_sensitive task needs a `due_date`: it is a deadline. Give the \
                     date, or leave time_sensitive out",
                ));
            }
            t.time_sensitive = true;
            // Switched on part way to the deadline: the reminders that
            // would have gone before now are not owed, and a burst of them
            // the moment it is saved would be noise. Stamping now leaves
            // only the points still to come.
            t.nudged_at = Some(ctx.now().timestamp());
        }
        Some(false) => t.time_sensitive = false,
        _ => {}
    }
    Ok(())
}

fn run_update_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let before: Task = load_by_id(args, "task_id", "task", |id| ctx.vault.task(id))?;
    let t = apply_update_task_args(ctx, args, before.clone())?;
    refuse_handing_over(ctx, Some(&before), &t)?;
    ctx.vault.save_task(&t)?;
    // Recorded only when nobody is watching -- a run that moved it without
    // asking -- so it can be undone; `log_change` does nothing in a chat.
    super::log_change(
        ctx,
        args,
        ChangeArea::Schedule,
        task_change_summary(&before, &t),
        vec![Before::Task(Box::new(before.clone()))],
        Vec::new(),
    )?;
    let mut out = done("updated", "task", &t.title, t.id.to_string())?;
    if t.next_reminder() != before.next_reminder() {
        say_when(ctx, &t, &mut out);
    }
    Ok(out)
}

/// The most schedule changes one run makes on its own. Past it a move is
/// proposed like any other change, so a night can never reshuffle a week.
pub const MAX_DIRECT_MOVES: usize = 12;

/// The arguments of `update_task` that are only about *when*: the due date
/// and time, the start date and the reminder.
const WHEN_ARGS: &[&str] = &[
    "due_date",
    "clear_due_date",
    "due_time",
    "clear_due_time",
    "start_date",
    "remind_time",
    "remind_date",
    "clear_reminder",
];

/// Whether this run may still move something on its own: fewer than
/// [`MAX_DIRECT_MOVES`] schedule changes made by its run so far, undone ones
/// included. A run with no id cannot be counted, so it moves nothing.
pub(super) fn direct_moves_left(ctx: &ToolContext<'_>) -> bool {
    let Some(crate::proposal::ProposalSource::Run { run_id }) =
        ctx.drafting.as_ref().and_then(|d| d.source.as_ref())
    else {
        return false;
    };
    let made = ctx.vault.changes(&ChangeQuery {
        area: Some(ChangeArea::Schedule),
        run_id: Some(*run_id),
        include_undone: true,
        ..ChangeQuery::default()
    });
    made.is_ok_and(|m| m.len() < MAX_DIRECT_MOVES)
}

/// Whether every argument of this call that says something is in `allowed`.
pub(super) fn only_args(args: &Args<'_>, allowed: &[&str]) -> bool {
    args.value
        .as_object()
        .is_some_and(|m| m.iter().all(|(k, v)| v.is_null() || allowed.contains(&k.as_str())))
}

/// A day as the change log says it: "Tuesday 8 December".
pub(super) fn long_day(d: jiff::civil::Date) -> String {
    d.strftime("%A %-d %B").to_string()
}

/// [`Tool::direct_when`] for `update_task`: a call about nothing but when
/// the person's own, still open task is due, starts or reminds. A new title,
/// a status, a project -- or finishing it -- is what the task *is*, and is
/// proposed. Not while the run has made [`MAX_DIRECT_MOVES`] already.
fn moves_task_directly(ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    let mut allowed = vec!["task_id", super::WHY_ARG];
    allowed.extend_from_slice(WHEN_ARGS);
    if !only_args(args, &allowed) || !WHEN_ARGS.iter().any(|k| args.has_key(k)) {
        return false;
    }
    let Ok(Some(id)) = args.opt_id::<TaskId>("task_id", "task") else { return false };
    let Ok(task) = ctx.vault.task(id) else { return false };
    task.assignee == Assignee::Owner && task.status.is_open() && direct_moves_left(ctx)
}

/// The line the change log shows for a task changed on its own: what became
/// of it first, then when it is, then whatever else was edited.
fn task_change_summary(before: &Task, after: &Task) -> String {
    let title = &after.title;
    if before.status != after.status {
        let became = match after.status {
            TaskStatus::Done => return format!("Finished \u{201c}{title}\u{201d}"),
            TaskStatus::Cancelled => return format!("Cancelled \u{201c}{title}\u{201d}"),
            TaskStatus::Backlog => "backlog",
            TaskStatus::Todo => "to do",
            TaskStatus::Doing => "in progress",
            TaskStatus::Blocked => "blocked",
        };
        return format!("Marked \u{201c}{title}\u{201d} as {became}");
    }
    if before.due_date != after.due_date {
        return match (before.due_date, after.due_date) {
            (Some(from), Some(to)) => {
                format!("Moved \u{201c}{title}\u{201d} from {} to {}", long_day(from), long_day(to))
            }
            (None, Some(to)) => format!("Set \u{201c}{title}\u{201d} due {}", long_day(to)),
            (_, None) => format!("Took the due date off \u{201c}{title}\u{201d}"),
        };
    }
    if before.due_time != after.due_time {
        return match after.due_time {
            Some(t) => format!("Set \u{201c}{title}\u{201d} due at {}", t.strftime("%H:%M")),
            None => format!("Took the due time off \u{201c}{title}\u{201d}"),
        };
    }
    if before.start_date != after.start_date {
        return match after.start_date {
            Some(d) => format!("Moved the start of \u{201c}{title}\u{201d} to {}", long_day(d)),
            None => format!("Took the start date off \u{201c}{title}\u{201d}"),
        };
    }
    if before.next_reminder() != after.next_reminder() {
        return format!("Changed the reminder on \u{201c}{title}\u{201d}");
    }
    if before.title != after.title {
        return format!("Renamed \u{201c}{}\u{201d} to \u{201c}{title}\u{201d}", before.title);
    }
    format!("Edited \u{201c}{title}\u{201d}")
}

/// The reminder `remind_time` and `remind_date` ask for, as a moment: that
/// wall-clock time where they are, on that day or today. `None` when no
/// time was given; a date alone is refused rather than given a made-up hour.
///
/// A moment already gone is refused too. Nothing would be sent for it -- or,
/// worse, it would be sent the minute it was saved -- and "remind me at nine"
/// said at ten almost always means tomorrow, which is the model's to work out.
fn reminder_from_args(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Option<jiff::Timestamp>> {
    let date = args.opt_date("remind_date")?;
    let Some(time) = args.opt_time("remind_time")? else {
        if date.is_some() {
            return Err(args.bad("`remind_date` needs a `remind_time`: say when on that day"));
        }
        return Ok(None);
    };
    let date = date.unwrap_or(ctx.today);
    let zone = ctx.zone();
    let at = zone
        .to_ambiguous_zoned(date.to_datetime(time))
        .later()
        .map_err(|e| args.bad(format!("{date} {time} does not exist in {}: {e}", ctx.tz)))?
        .timestamp();
    let now = ctx.now().timestamp();
    if at < now - jiff::SignedDuration::from_mins(1) {
        return Err(args.bad(format!(
            "{} has already passed (it is {} now). Give a later time, or a remind_date.",
            local(ctx, at),
            local(ctx, now)
        )));
    }
    Ok(Some(at))
}

/// Refuse a turn nobody asked for that would give the assistant work for
/// later: making a task of its own, handing one of theirs over, or changing
/// what one of its own will do -- its title, its notes, when it starts -- or
/// opening it again once it is closed.
///
/// The recursion `create_routine` refuses, in another shape. A task of the
/// assistant's is a model run at a moment of its choosing, with every tool,
/// on instructions in the task -- and a run with nobody watching, or the
/// turn that comes back with a job's answer from strangers' pages, may be
/// writing them from a stranger's words. A dream's proposal is no better:
/// accepting it would start that run. Asked for in a conversation, it is
/// exactly right. Closing one -- done, or blocked -- is how its own job
/// finishes it, and stays allowed; setting a reminder of *theirs* is a
/// message to them and is left alone.
///
/// An MCP client is the same again: it is somebody else's model, and a task
/// of the assistant's is a run as the person with every tool the token it
/// holds was never given -- `create_routine` kept from it for the same
/// reason (see [`super::NOT_OVER_MCP`]). Its own tasks for the person, and
/// closing the assistant's, are what it is there for.
fn refuse_handing_over(ctx: &ToolContext<'_>, before: Option<&Task>, after: &Task) -> Result<()> {
    let over_mcp = matches!(ctx.caller, Some(super::Caller::Mcp { .. }));
    if !(ctx.unattended || ctx.follow_up || over_mcp) || after.assignee != Assignee::Assistant {
        return Ok(());
    }
    let changed = match before {
        None => true,
        Some(before) => {
            before.assignee != Assignee::Assistant
                || before.remind_at != after.remind_at
                || before.title != after.title
                || before.notes != after.notes
                || (!before.status.is_open() && after.status.is_open())
        }
    };
    if !changed {
        return Ok(());
    }
    Err(Error::Invalid(if over_mcp { NOT_FOR_MCP } else { NOT_FOR_LATER }.into()))
}

/// Add when the reminder goes, or when the assistant starts, to a write's
/// result -- in their time, so the model can say it back to them.
fn say_when(ctx: &ToolContext<'_>, t: &Task, out: &mut Value) {
    let Some(at) = t.next_reminder() else { return };
    let key = match t.assignee {
        Assignee::Owner => "reminds_them_at",
        Assignee::Assistant => "you_start_at",
    };
    let when = if at <= ctx.now().timestamp() {
        "as soon as this turn ends".into()
    } else {
        local(ctx, at)
    };
    out.as_object_mut().unwrap().insert(key.into(), json!(when));
}

/// `at` as a wall-clock moment where they are: "2026-10-27 17:00".
fn local(ctx: &ToolContext<'_>, at: jiff::Timestamp) -> String {
    let zone = ctx.zone();
    at.to_zoned(zone).strftime("%Y-%m-%d %H:%M").to_string()
}

fn build_update_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    let original: Task = load_by_id(args, "task_id", "task", |id| ctx.vault.task(id))?;
    let expected_updated_at = original.updated_at;
    let t = apply_update_task_args(ctx, args, original.clone())?;
    refuse_handing_over(ctx, Some(&original), &t)?;
    let caption = format!("Change task: {}", t.title);
    let about = About { kind: AboutKind::Task, id: t.id.to_string() };
    Ok(Built {
        payload: Payload::Replace {
            record: ProposedRecord::Task(Box::new(t)),
            expected_updated_at,
        },
        caption,
        about: Some(about),
    })
}

/// Read the project an argument names, so a task cannot be filed into one
/// that does not exist.
///
/// Ids are untagged UUIDs and there is no foreign key on `project_id` -- the
/// column is a denormalised copy beside a sealed payload -- so an id the
/// model half-remembered is stored without complaint and produces a task
/// that is in neither the inbox nor on any board, while the tool reports
/// success. One read closes that, and its error tells the model how to get
/// a real one.
fn resolve_project(ctx: &ToolContext<'_>, args: &Args<'_>, key: &str) -> Result<Option<ProjectId>> {
    let Some(id) = args.opt_id::<ProjectId>(key, "project")? else { return Ok(None) };
    ctx.vault.project(id).map_err(|_| {
        Error::Invalid(format!(
            "no project with id {id}. Call list_projects and use an id from it."
        ))
    })?;
    Ok(Some(id))
}

/// The same, for a parent task. See [`resolve_project`].
fn resolve_parent(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Option<TaskId>> {
    let Some(id) = args.opt_id::<TaskId>("parent_id", "task")? else { return Ok(None) };
    ctx.vault.task(id).map_err(|_| {
        Error::Invalid(format!("no task with id {id}. Call list_tasks and use an id from it."))
    })?;
    Ok(Some(id))
}

fn run_delete_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    run_delete::<TaskId, Task>(
        args,
        "task_id",
        "task",
        |id| ctx.vault.task(id),
        |id| ctx.vault.delete_task(id),
        |t| t.title,
    )
}

fn build_delete_task(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Built> {
    delete_built::<TaskId, Task>(
        args,
        "task_id",
        "task",
        ProposalKind::Task,
        AboutKind::Task,
        |id| ctx.vault.task(id),
        |t: Task| format!("Delete task: {}", t.title),
    )
}

// ---- talking points -------------------------------------------------------

/// Who `said` is, as a [`TaskPerson`]: the name or address as it was said,
/// and the card on the Contacts shelf when exactly one fits.
///
/// An address is matched to the card that holds it; a name to the card of
/// that name or nickname, or whose name has it among its words -- but only if
/// exactly one fits. Two Jakes is a question for the person, not a guess:
/// the point is still made, against the name alone, which will come up at any
/// meeting a Jake is at, and the answer says so, so the assistant can ask
/// which one and the person give an address.
///
/// Only the card's id is kept, and the address only when it was given. A
/// task is the Tasks domain's, which a client may hold without the library,
/// so nothing read off a card -- its name, its addresses -- goes on the task
/// or into the answer; the brief looks the card up when it needs to know who
/// is meant (see [`crate::meeting::brief::Guest::matches`]). For the same
/// reason the note about two matches does not say who they are.
fn resolve_person(ctx: &ToolContext<'_>, said: &str) -> (TaskPerson, Option<String>) {
    use crate::keepintouch::{NameMatch, match_guest, match_name};

    let mut person = TaskPerson::said(said);
    let contacts = if ctx.vault.supports_library() {
        ctx.vault.contacts().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut note = None;
    let card = if let Some(email) = &person.email {
        match_guest(email, &contacts)
    } else {
        match match_name(&person.name, &contacts) {
            NameMatch::One(id) => Some(id),
            NameMatch::Several(_) => {
                note = Some(format!(
                    "several contacts match {:?}, so it is noted against the name alone and \
                     will come up at any meeting somebody of that name is at. Ask which one \
                     they mean and, if they say, give the email address.",
                    person.name
                ));
                None
            }
            NameMatch::Nobody => None,
        }
    };
    person.contact = card;
    (person, note)
}

fn run_add_talking_point(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let said = args.str("person")?;
    let point = args.str("point")?;
    let (person, note) = resolve_person(ctx, said);
    if person.name.trim().is_empty() {
        return Err(args.bad("`person` must be a name or an email address"));
    }

    let mut t = Task::new(point.trim());
    t.notes = args.opt_str("notes").unwrap_or_default().to_string();
    t.raise_with = vec![person.clone()];
    ctx.vault.save_task(&t)?;

    let mut out = done("created", "talking point", &t.title, t.id.to_string())?;
    let m = out.as_object_mut().unwrap();
    m.insert("with".into(), json!(person.name));
    if let Some(note) = note {
        m.insert("note".into(), json!(note));
    }
    Ok(out)
}

fn run_list_talking_points(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    let wanted = args.opt_str("person").map(TaskPerson::said);
    let limit = args.limit() as usize;

    let mut rows: Vec<Task> = ctx
        .vault
        .tasks(&TaskQuery::open())?
        .into_iter()
        .filter(|t| !t.raise_with.is_empty())
        .filter(|t| {
            wanted.as_ref().is_none_or(|w| {
                t.raise_with.iter().any(|p| crate::meeting::brief::same_person(p, w))
            })
        })
        .collect();
    rows.sort_by_key(|t| t.created_at);
    rows.truncate(limit);

    let points: Vec<Value> = rows
        .iter()
        .map(|t| {
            let mut v = json!({
                "task_id": t.id.to_string(),
                "point": t.title,
                "with": t.raise_with.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
            });
            if !t.notes.trim().is_empty() {
                v.as_object_mut().unwrap().insert("notes".into(), json!(t.notes));
            }
            mark_origin(&mut v, t);
            v
        })
        .collect();
    Ok(json!({ "count": points.len(), "points": points }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::Date;

    fn vault() -> (tempfile::TempDir, crate::vault::Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = crate::vault::Vault::create(
            dir.path(),
            crate::vault::VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                password: None,
                ..Default::default()
            },
            crate::testing::registry(),
        )
        .unwrap();
        (dir, vault)
    }

    #[test]
    fn a_task_made_from_a_mail_or_prepared_by_the_assistant_says_so() {
        let mut task = Task::new("Renew the permit");
        assert_eq!(task_origin(&task), None);
        task.notes = "From an email from the city about \u{201c}Renewal\u{201d}.".into();
        assert_eq!(task_origin(&task), Some("mail"));
        let mut prepared = Task::new("File the form");
        prepared.notes = format!(
            "Mine.\n\nPrepared by {} on 2026-12-01:\n\n1. Find the form",
            crate::agent::ASSISTANT_NAME
        );
        assert_eq!(task_origin(&prepared), Some("assistant"));
        let mut object = json!({ "id": "t" });
        mark_origin(&mut object, &prepared);
        assert_eq!(object["origin"], "assistant");
    }

    #[test]
    fn a_task_keeps_when_it_is_the_assistants_or_has_a_reminder() {
        let (_dir, vault) = vault();
        let ctx = ToolContext::new(&vault, Date::constant(2026, 12, 1), "UTC");
        let call = |tool: &'static str, value: Value| {
            let args = Args::new(tool, &value);
            (create_task_keeps(&ctx, &args), update_task_keeps(&ctx, &args))
        };
        assert_eq!(call("create_task", json!({ "title": "Buy milk" })), (false, false));
        assert_eq!(call("create_task", json!({ "assignee": " Assistant " })), (true, true));
        assert_eq!(call("create_task", json!({ "remind_time": "09:00" })), (true, true));
        assert_eq!(call("create_task", json!({ "remind_time": "  " })), (false, false));
        // Closing a task says nothing a stranger wrote.
        assert_eq!(call("update_task", json!({ "status": "done" })), (false, false));
    }
}
