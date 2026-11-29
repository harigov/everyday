//! The coach -- see [`crate::coach`] and `jatayu_core::coach`.
//!
//! Scoped `Agent`, as the assistant's settings, memories and proposals are.
//! The coach's settings have their own save, which `save_agent_settings`
//! keeps, so a settings pane opened earlier cannot write a stale copy over
//! them; priorities and pauses are the person's own writes into the coach's
//! book.

use std::sync::Arc;

use jatayu_core::coach::{
    CoachSettings, CoachView, CurrentPriorities, Horizon, Pause, PictureView, usual_bounds,
    validate_pauses,
};
use jatayu_core::routine::RoutineRun;
use jatayu_core::store::routines::RunQuery;
use jiff::civil::Weekday;
use serde::Deserialize;

use super::Nothing;
use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Kind, Op};
use crate::service::{Service, blocking};

/// Contacts and days a view carries.
const VIEW_CONTACTS: usize = 40;
const VIEW_DAYS: usize = 14;

/// The subject of a pass somebody asked for in Settings: what the coach reads
/// as what woke it.
const ASKED_BY_HAND: &str = "They asked you to think now, by hand";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveCoachSettings {
    pub settings: CoachSettings,
}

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

/// Everything Settings → Coach draws.
async fn coach_view(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<CoachView> {
    let vault = svc.require()?;
    let service = svc.clone();
    blocking(move || {
        let settings = vault.agent_settings()?;
        let tz = settings.zone();
        let now = service.now().to_zoned(tz.clone());
        // The owner's day, which turns over at four in the morning.
        let today = jatayu_core::coach::owner_day(now.timestamp(), &tz);
        let yesterday = today.yesterday().unwrap_or(today);
        let book = vault.coach_book()?;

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
            .filter(|c| jatayu_core::coach::owner_day(c.at, &tz) >= yesterday)
            .cloned()
            .collect();
        contacts.sort_by_key(|c| std::cmp::Reverse(c.at));
        contacts.truncate(VIEW_CONTACTS);
        // The last fortnight, the newest first.
        let mut days = book.days.clone();
        days.sort_by_key(|d| std::cmp::Reverse(d.date));
        days.truncate(VIEW_DAYS);

        Ok(CoachView {
            settings: settings.coach.clone(),
            stated: book.priorities.clone(),
            priorities: book.priorities.current(today, Weekday::Monday),
            pauses: book.pauses.clone(),
            picture,
            contacts,
            next_wake: book.next_wake.clone(),
            days,
            usual: usual_bounds(&book.days, now.weekday(), &tz),
            situation: crate::coach::situation::situation(&service, &vault, &book),
            routine_id: if vault.supports_routines() {
                vault.coach_routine()?.map(|r| r.id)
            } else {
                None
            },
            thread: book.thread.as_ref().filter(|t| t.date == today).map(|t| t.conversation),
        })
    })
    .await
}

/// Save the coach's settings -- and switch its routine on or off with them.
///
/// The settings go through `update_agent_settings`, so what the assistant's
/// own pane saved a moment ago is not written over; the routine follows them
/// (made the first time the coach is switched on, never made by switching it
/// off).
async fn save_coach_settings(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SaveCoachSettings,
) -> CommandResult<CoachSettings> {
    let vault = svc.require()?;
    args.settings.validate()?;
    let wanted = args.settings;
    let stored = blocking(move || {
        let settings = vault.update_agent_settings(|stored| {
            stored.coach = wanted.clone();
            Ok(())
        })?;
        let coach = settings.coach;
        if vault.supports_routines() && (coach.on || vault.coach_routine()?.is_some()) {
            vault.set_coach(coach.on, coach.effort)?;
        }
        Ok(coach)
    })
    .await?;

    // The coach's routine moved with its settings: a batch of the one kind,
    // as the assistant's own settings raise for the dreams'. The declared
    // `Settings` change follows from the command's table.
    let origin = ctx.caller.origin().map(str::to_string);
    let touched = crate::touched::current();
    crate::events::emit_touched(
        svc.events().as_ref(),
        origin,
        &touched,
        Kind::Routine,
        Op::Updated,
    );
    Ok(stored)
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
        let today = jatayu_core::coach::owner_day(now, &tz);
        let (book, ()) = vault
            .update_coach_book(|book| book.priorities.set(args.horizon, &args.text, today, now))?;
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
        let (book, ()) = vault.update_coach_book(|book| {
            book.pauses = pauses;
            Ok(())
        })?;
        Ok(book.pauses)
    })
    .await
}

/// Have the coach think now: queue one of its deep passes.
///
/// Queued rather than run, exactly as `run_routine` is: the scheduler takes
/// the row up between its ticks, so runs stay one at a time. A pass already
/// waiting is the answer to a second press.
async fn coach_think_now(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<()> {
    let vault = svc.require()?;
    let queued = blocking(move || {
        let settings = vault.agent_settings()?;
        if !settings.coach.on {
            return Err(CommandError::new(codes::INVALID, "switch the coach on first"));
        }
        let routine = match vault.coach_routine()? {
            Some(routine) => routine,
            None => vault.set_coach(true, settings.coach.effort)?,
        };
        let waiting = vault.runs(&RunQuery::for_routine(routine.id))?;
        if waiting.iter().any(|r| !r.outcome.is_finished()) {
            return Ok(());
        }
        let mut run = RoutineRun::new(&routine, None);
        run.subject = Some(ASKED_BY_HAND.to_string());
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
        name: "coach_view", scope: Agent, effect: Read,
        args: Nothing, returns: "CoachView", signature: &[],
        run: coach_view,
    },
    command! {
        name: "save_coach_settings", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SaveCoachSettings, returns: "CoachSettings",
        signature: &[("settings", "CoachSettings", true)],
        run: save_coach_settings,
    },
    command! {
        name: "set_priority", scope: Agent, effect: Write,
        change: Coach / Updated,
        args: SetPriority, returns: "CurrentPriorities",
        signature: &[("horizon", "PriorityHorizon", true), ("text", "string", true)],
        run: set_priority,
    },
    command! {
        name: "save_pauses", scope: Agent, effect: Write,
        change: Coach / Updated,
        args: SavePauses, returns: "Pause[]",
        signature: &[("pauses", "Pause[]", true)],
        run: save_pauses,
    },
    command! {
        name: "coach_think_now", scope: Agent, effect: Write,
        change: RoutineRun / Created,
        args: Nothing, returns: "void", signature: &[],
        run: coach_think_now,
    },
];
