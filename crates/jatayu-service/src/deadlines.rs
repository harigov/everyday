//! Time-sensitive tasks' own reminders, on the scheduler's minute. When each
//! is due is [`jatayu_core::deadline`]'s; this sends it, where
//! [`ReminderSettings::time_sensitive`] says, and stamps
//! [`Task::nudged_at`](jatayu_core::Task::nudged_at) first so a reminder goes
//! once -- the way `reminders` does it.
//!
//! [`ReminderSettings::time_sensitive`]: jatayu_core::ReminderSettings::time_sensitive

use std::sync::Arc;

use jatayu_core::deadline::{describe, due_nudge};
use jatayu_core::store::tasks::TaskQuery;
use jatayu_core::{Assignee, ReminderTo, Task, Vault};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::ctx::Scope;
use crate::events::{Change, Kind, Level, Notification, Op};
use crate::reminders::{MISSED_AFTER, to_chat};
use crate::service::{Service, blocking};

/// What the chat calls these, the way it names a routine or "Reminder".
const FROM: &str = "Deadline";

/// One pass: every open time-sensitive task whose next reminder has come
/// round. Called by the scheduler's tick, which has already checked the vault
/// is open and writable.
pub(crate) async fn sweep(service: &Arc<Service>) {
    let Some(vault) = service.get() else { return };
    let now = service.now();
    let found = blocking({
        let vault = vault.clone();
        move || Ok(take_due(&vault, now)?)
    })
    .await;
    let due = match found {
        Ok(due) => due,
        Err(e) => {
            tracing::warn!(error = %e.message, "could not look for deadline reminders that are due");
            return;
        }
    };
    if due.changed {
        service.events().changed(Change::new(Kind::Task, Op::Updated));
    }
    for nudge in due.send {
        // Off the tick's path, as `reminders` does it: a message to the chat
        // can wait minutes behind whatever the chat is doing.
        let (service, vault) = (service.clone(), vault.clone());
        tokio::spawn(async move { send(&service, &vault, nudge, now).await });
    }
}

/// What [`take_due`] found to do.
#[derive(Default)]
struct Due {
    send: Vec<Nudge>,
    /// Whether any task was written.
    changed: bool,
}

/// One reminder, as it is sent.
struct Nudge {
    task: Task,
    to: ReminderTo,
    zone: TimeZone,
}

/// Stamp every task whose reminder is due, and say which are to be sent.
fn take_due(vault: &Vault, now: Timestamp) -> jatayu_core::Result<Due> {
    let mut due = Due::default();
    if !vault.supports_tasks() {
        return Ok(due);
    }
    let settings = vault.agent_settings().unwrap_or_default();
    let (to, zone) = (settings.reminders.time_sensitive, settings.now().time_zone().clone());
    let query = TaskQuery { has_due: Some(true), ..TaskQuery::open() };
    for task in vault.tasks(&query)? {
        if !wants_nudge(&task) {
            continue;
        }
        let Some(at) = due_nudge(&task, now, &zone) else { continue };
        // One task that cannot be written -- the vault locked half way -- is
        // left for the next minute and does not hold up the others.
        let id = task.id;
        match take_one(vault, task, at, now, to, &zone) {
            Ok((stamped, nudge)) => {
                due.changed |= stamped;
                due.send.extend(nudge);
            }
            Err(e) => {
                tracing::warn!(task = %id, error = %e, "could not deal with a deadline reminder")
            }
        }
    }
    Ok(due)
}

/// Whether a task is one of the person's own time-sensitive ones. The
/// assistant's tasks are done by it when their reminder comes round, and are
/// not chased.
fn wants_nudge(task: &Task) -> bool {
    task.time_sensitive && task.assignee == Assignee::Owner
}

/// [`take_due`] for one task: stamped first, so a crash between the stamp and
/// the send loses one reminder rather than repeating it every minute, then
/// sent unless it is more than a day late.
fn take_one(
    vault: &Vault,
    mut task: Task,
    at: Timestamp,
    now: Timestamp,
    to: ReminderTo,
    zone: &TimeZone,
) -> jatayu_core::Result<(bool, Option<Nudge>)> {
    task.nudged_at = Some(now);
    jatayu_core::Timestamped::touch(&mut task);
    vault.save_task(&task)?;
    if now.duration_since(at) > MISSED_AFTER {
        tracing::info!(task = %task.id, "a deadline reminder was missed by more than a day; not sent");
        return Ok((true, None));
    }
    Ok((true, Some(Nudge { task, to, zone: zone.clone() })))
}

/// The line under a reminder's title.
fn detail(task: &Task, now: Timestamp, zone: &TimeZone) -> String {
    format!("{} \u{b7} Time-sensitive", describe(task, now, zone))
}

/// A reminder as the chat shows it.
fn chat_message(title: &str, detail: &str) -> String {
    format!("\u{23f0} **{}**\n\n{detail}", crate::chat::escape_markdown(title.trim()))
}

/// Send one reminder where it is to go. A chat that is not connected, or
/// does not take the message, sends it to the desktop instead.
async fn send(service: &Arc<Service>, vault: &Arc<Vault>, nudge: Nudge, now: Timestamp) {
    let Nudge { task, to, zone } = nudge;
    let detail = detail(&task, now, &zone);
    let mut desktop = to.desktop();
    if to.chat() {
        let message = chat_message(&task.title, &detail);
        if let Err(why) = to_chat(service, vault, FROM, &task.title, message, None).await {
            tracing::info!(task = %task.id, %why, "a deadline reminder went to the desktop instead");
            desktop = true;
        }
    }
    if desktop {
        // A warning, not the plain info of an ordinary reminder: this is a
        // deadline that cannot move.
        let notice = Notification::new(Level::Warning, task.title.trim())
            .domain(Scope::Tasks)
            .for_user()
            .key(format!("deadline:{}", task.id))
            .body(detail);
        service.events().notify(notice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_when_and_that_it_is_time_sensitive() {
        let zone = TimeZone::UTC;
        let mut task = Task::new("File taxes");
        task.due_date = Some(jiff::civil::date(2026, 4, 15));
        let now = "2026-04-14T09:00:00Z".parse().unwrap();
        assert_eq!(detail(&task, now, &zone), "Due tomorrow \u{b7} Time-sensitive");
    }

    #[test]
    fn the_chat_message_escapes_the_title() {
        assert_eq!(
            chat_message("Pay *rent*", "Due today \u{b7} Time-sensitive"),
            "\u{23f0} **Pay \\*rent\\***\n\nDue today \u{b7} Time-sensitive",
        );
    }

    #[test]
    fn only_the_persons_time_sensitive_tasks_are_chased() {
        let mut task = Task::new("File taxes");
        assert!(!wants_nudge(&task));
        task.time_sensitive = true;
        assert!(wants_nudge(&task));
        task.assignee = Assignee::Assistant;
        assert!(!wants_nudge(&task));
    }
}
