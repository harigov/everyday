# Time-sensitive tasks, filing, and counts in the top bar

November 2026. Three asks:

1. **Counts in the top bar.** Beside the one search field, up to four counts
   the person picks: Karma today/this week, the next event, today's tasks,
   overdue, time-sensitive tasks coming up, inbox tasks, unread mail, mail
   that needs them, how far their goals have got.
2. **Time-sensitive tasks.** Deadlines nobody can move (taxes, a renewal, a
   payment). Not offered for rescheduling, listed first, chased with more
   reminders as the day comes. Mail asking for something by such a date
   becomes a time-sensitive task.
3. **Filing.** A new task is put under a project, goal or area; a new project
   under a goal or area; a goal typed without an area gets one -- by the
   decision model. Projects may be made without asking; a new goal or area is
   asked first.

## The records (laid first, frozen)

- `Task.time_sensitive: bool` -- needs a `due_date` (`Vault::save_task`
  refuses otherwise). `Task.nudged_at` -- the last time-sensitive reminder.
  `Task.source: Option<TaskSource>` -- `Mail { account_id, thread_id,
  message_id, subject, from }`. `Task.filed` / `Project.filed:
  Option<FilingMark>`.
- `jatayu_core::filing` -- `FilingMark { at, outcome }`, `FilingOutcome
  { Filed{into, confidence}, Left, Ask{new}, Declined }`, `FiledInto
  { Project, NewProject, Goal, Area }`, `NewParent { Goal{title, area_id},
  Area{name} }`, `AreaSuggestion { Area{area_id, confidence}, NewArea{name},
  Unsure{why} }`, `FilingSettings { on, new_projects, suggest_new }` (in
  `AgentSettings.filing`), `Candidate`/`Target` and the three candidate
  builders, `FILING_CONFIDENCE`, `FILING_WINDOW_DAYS`, `MAX_CANDIDATES`.
- `jatayu_core::deadline` -- `deadline`, `nudge_points`, `due_nudge`,
  `describe`; `NUDGE_HOUR` 9, `LAST_CALL_HOURS` 2, `OVERDUE_DAYS` 14.
- `ReminderSettings.time_sensitive: ReminderTo` (default `Both`).
- `FollowUpSettings.deadlines: bool` (default on). `Thread.deadline_asked:
  Option<FollowUpMark>` + `MailStore/Vault::set_thread_deadline_asked`.
- Service: `filing.rs` (`sweep`, `saw_task`, `saw_project`,
  `suggest_goal_area`, `answer`, `FilingRef`), `deadlines.rs` (`sweep`),
  `mail/deadlines.rs` (`deadline_tick`), `glance.rs` (`GlanceStat`, `Glance`
  and parts, `glance`). Commands `glance` (All, Read), `suggest_goal_area`
  (Tasks, Read), `answer_filing` (Tasks, Write, Task/Updated). The scheduler
  calls `deadlines::sweep` and `filing::sweep` after `reminders::sweep`;
  `categorize_tick` calls `deadline_tick` after each `follow_up_tick`;
  `save_task`/`save_project` call `saw_task`/`saw_project` after saving.
- UI: every TS type in `types.ts`, `gen:api` run, mock answers for the three
  commands in `mock.ts`, seeded tasks `t-tax` (time-sensitive, from mail,
  filing asking for a new goal) and `t-passport` (time-sensitive, filed).

## Ownership

| agent | owns |
|---|---|
| A filing | core `filing.rs` (bodies + tests; types frozen), service `filing.rs`, `domains/filing.rs`, `tests/change_events.rs` (the `answer_filing` run), a new `tests/filing.rs` |
| B time-sensitive | core `deadline.rs`, service `deadlines.rs`, core `agent/tools/tasks.rs`, core `brief.rs` (time-sensitive lines only) |
| C mail deadlines | service `mail/deadlines.rs`, a new `tests/maildeadlines.rs` |
| D glance | service `glance.rs`, `domains/glance.rs`, `jatayu-app/src/badge.rs` (unread count moved to the service) |
| U1 top bar | `TopBar.svelte`, new `GlanceStrip.svelte` (+ picker), new `lib/glance.ts`, `lib/glance.svelte.ts`, `scripts/glance.test.mjs`, `lib/prefs.ts` |
| U2 tasks UI | `TaskDetail.svelte`, `TaskRow.svelte`, `TaskList.svelte`, `TaskBoard.svelte`, `lib/menus.ts`, `lib/todo.svelte.ts`, `lib/quickadd.ts` (+ test), `lib/labels.ts` |
| U3 goals/settings UI | `GoalsPane.svelte`, `GoalProjects.svelte`, `TodoView.svelte`, `lib/purpose.svelte.ts`, `AiFeaturesPanel.svelte`, `AgentPanel.svelte` (reminder routing), `MailSortingPanel.svelte` |

## Decisions

- **Filing runs after saving, not before.** Quick capture stays instant; the
  task moves into its project a second later. A goal is the exception: it
  cannot exist without an area, so the goals pane asks `suggest_goal_area`
  before saving one typed in its top field.
- **Asked once.** `filed` is set whatever came of it, so a task moved back to
  the inbox stays there.
- **Decision model first, Small model otherwise.** As mail sorting and
  follow-ups do (`mail::judge::Judge`). A decision model chooses only; naming a
  new project, goal or area is the Small model's.
- **Rescheduling a time-sensitive task** is not offered: no Today/Tomorrow/In
  a week, no drag to another day. The due date can still be corrected in the
  task's panel, behind a confirmation. The assistant's `update_task` refuses
  to move its due date unless it also clears `time_sensitive` on the
  person's word.
- **Reminders of a time-sensitive task** go at 09:00 seven, three and one
  days before, 09:00 on the day, two hours before a timed deadline, and every
  morning for two weeks after -- only the latest point missed is sent, and one
  more than a day late is stamped and not sent.
- **Mail deadlines** are asked of Inbox mail only, somebody else's newest
  message, inside the follow-up window, never Newsletters, never cold
  outreach. The task's title and date are written by the Small model from the
  message; the task says where it came from.
- **The top bar's counts** are one `glance` command, polled every minute and
  on changes; at most four, picked from the strip's own menu and remembered
  on this machine (`jatayu.topbar.glance`). Hidden on a phone and when the
  window is too narrow.
