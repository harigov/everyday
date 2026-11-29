//! The assistant's day -- see [`crate::agent::proactive`] and
//! `jatayu_core::agent::proactive`.
//!
//! Scoped `Agent`, as the assistant's settings, memories and proposals are.
//! Its switches and limits are fields of the assistant's own settings, saved
//! with them; what is here is the view of its day, the person's own writes
//! into its book (priorities, pauses), and "think now".

use std::sync::Arc;

use jatayu_core::agent::proactive::{
    AssistantDay, CurrentPriorities, Horizon, Pause, PictureView, usual_bounds, validate_pauses,
};
use jatayu_core::routine::RoutineRun;
use jatayu_core::store::routines::RunQuery;
use jiff::civil::Weekday;
use serde::Deserialize;

use super::Nothing;
use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::service::{Service, blocking};

/// Contacts and days a view carries.
const VIEW_CONTACTS: usize = 40;
const VIEW_DAYS: usize = 14;

/// The subject of a daytime run somebody asked for by hand: what the
/// assistant reads as what woke it.
const ASKED_BY_HAND: &str = "They asked you to think now, by hand";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetPriority {
    pub horizon: Horizon,
    /// Empty clears it.
    pub text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePauses {
    pub pauses: Vec<Pause>,
}

/// The assistant's day, in one read: what About you, What it remembers and
/// What it did draw of it.
async fn assistant_day(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<AssistantDay> {
    let vault = svc.require()?;
    let service = svc.clone();
    blocking(move || {
        let settings = vault.agent_settings()?;
        let tz = settings.zone();
        let now = service.now().to_zoned(tz.clone());
        // The owner's day, which turns over at four in the morning.
        let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), &tz);
        let yesterday = today.yesterday().unwrap_or(today);
        let book = vault.assistant_book()?;

        let picture = vault.picture_note()?.map(|note| PictureView {
            note_id: note.id,
            title: note.title.clone(),
            markdown: note.body.to_markdown(),
            updated_at: note.updated_at,
        });
        // Today's and yesterday's, the newest first.
        let mut contacts: Vec<_> = book
            .contacts
            .iter()
            .filter(|c| jatayu_core::agent::proactive::owner_day(c.at, &tz) >= yesterday)
            .cloned()
            .collect();
        contacts.sort_by_key(|c| std::cmp::Reverse(c.at));
        contacts.truncate(VIEW_CONTACTS);
        // The last fortnight, the newest first.
        let mut days = book.days.clone();
        days.sort_by_key(|d| std::cmp::Reverse(d.date));
        days.truncate(VIEW_DAYS);

        Ok(AssistantDay {
            on: settings.enabled && settings.dreaming,
            stated: book.priorities.clone(),
            priorities: book.priorities.current(today, Weekday::Monday),
            pauses: book.pauses.clone(),
            picture,
            contacts,
            next_wake: book.next_wake.clone(),
            days,
            usual: usual_bounds(&book.days, today.weekday(), &tz),
            situation: crate::agent::proactive::situation::situation(&service, &vault, &book),
            routine_id: if vault.supports_routines() {
                vault.nightly_dream()?.map(|r| r.id)
            } else {
                None
            },
            thread: book.thread.as_ref().filter(|t| t.date == today).map(|t| t.conversation),
        })
    })
    .await
}

/// Set one of the person's priorities (empty text clears it).
async fn set_priority(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SetPriority,
) -> CommandResult<CurrentPriorities> {
    let vault = svc.require()?;
    let service = svc.clone();
    blocking(move || {
        let tz = vault.agent_settings()?.zone();
        let now = service.now();
        let today = jatayu_core::agent::proactive::owner_day(now, &tz);
        let (book, ()) = vault.update_assistant_book(|book| {
            book.priorities.set(args.horizon, &args.text, today, now)
        })?;
        Ok(book.priorities.current(today, Weekday::Monday))
    })
    .await
}

/// Replace the pause periods.
async fn save_pauses(svc: Arc<Service>, _ctx: Ctx, args: SavePauses) -> CommandResult<Vec<Pause>> {
    let vault = svc.require()?;
    blocking(move || {
        validate_pauses(&args.pauses)?;
        let mut pauses = args.pauses;
        pauses.sort_by_key(|p| (p.from, p.to));
        let (book, ()) = vault.update_assistant_book(|book| {
            book.pauses = pauses;
            Ok(())
        })?;
        Ok(book.pauses)
    })
    .await
}

/// Have the assistant think now: queue a daytime run of the nightly dream.
///
/// Queued rather than run, exactly as `run_routine` is: the scheduler takes
/// the row up between its ticks, so runs stay one at a time. A run already
/// waiting is the answer to a second press. Counted against the day's
/// `max_deep` like any daytime run.
async fn think_now(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<()> {
    let vault = svc.require()?;
    let service = svc.clone();
    let queued = blocking(move || {
        let settings = vault.agent_settings()?;
        if !settings.enabled || !settings.dreaming {
            return Err(CommandError::new(
                codes::INVALID,
                "let the assistant dream first, in Settings \u{2192} Assistant",
            ));
        }
        // Said here rather than left to the run, which would only be closed
        // as skipped where nobody is looking.
        let today = jatayu_core::agent::proactive::owner_day(service.now(), &settings.zone());
        let spent = vault.assistant_book()?.spent_today(today).deep;
        if spent >= settings.max_deep {
            return Err(CommandError::new(
                codes::INVALID,
                "it has used today\u{2019}s times to think it through; raise the limit under \
                 Settings \u{2192} Assistant \u{2192} Your day",
            ));
        }
        let Some(routine) = vault.nightly_dream()? else {
            return Err(CommandError::new(
                codes::INVALID,
                "let the assistant dream first, in Settings \u{2192} Assistant",
            ));
        };
        let waiting = vault.runs(&RunQuery::for_routine(routine.id))?;
        if waiting.iter().any(|r| !r.outcome.is_finished()) {
            return Ok(());
        }
        let mut run = RoutineRun::new(&routine, None);
        run.subject = Some(ASKED_BY_HAND.to_string());
        run.routine_name = jatayu_core::agent::proactive::DAYTIME_RUN_NAME.into();
        vault.save_run(&run)?;
        Ok(())
    })
    .await;
    if queued.is_ok() {
        // Taken up now rather than at the next tick.
        crate::scheduler::wake();
    }
    queued
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "assistant_day", scope: Agent, effect: Read,
        args: Nothing, returns: "AssistantDay", signature: &[],
        run: assistant_day,
    },
    command! {
        name: "set_priority", scope: Agent, effect: Write,
        change: AssistantBook / Updated,
        args: SetPriority, returns: "CurrentPriorities",
        signature: &[("horizon", "PriorityHorizon", true), ("text", "string", true)],
        run: set_priority,
    },
    command! {
        name: "save_pauses", scope: Agent, effect: Write,
        change: AssistantBook / Updated,
        args: SavePauses, returns: "Pause[]",
        signature: &[("pauses", "Pause[]", true)],
        run: save_pauses,
    },
    command! {
        name: "think_now", scope: Agent, effect: Write,
        change: RoutineRun / Created,
        args: Nothing, returns: "void", signature: &[],
        run: think_now,
    },
];
