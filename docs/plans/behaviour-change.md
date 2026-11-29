# Behaviour change, coaching and ADHD support: research and proposals

> Research, and the direction built from it (see *Delivered* below). Written 28 November 2026 from five literature and app sweeps, an inventory of the app, two independent idea sets (ADHD-first and lasting-change-first) and an adversarial critique. Ideas are ranked by (lasting impact × evidence × ADHD fit) / effort.
>
> **The first section is the direction Hari settled in conversation the same day, and it is the one to build from.** Everything after it is the research and the rule-shaped proposals that came before. Read those as background: the evidence, the guardrails and the anti-patterns still hold, but the decisions they wrote down as rules are now the assistant's own judgement.

## The direction: an assistant that is part of your life

### What was wrong

The assistant felt disconnected. It spoke only when spoken to, knew only what had been typed into the app, and never asked anything. The first proposals below would not have fixed that: they are nudges, and nudges from something that does not know your life get tuned out within weeks. A chief of staff's constant presence is welcome because every interruption shows they know what is going on. Knowing comes before prodding.

The second mistake was writing the assistant's decisions as rules: question lists, fixed check-in times, an escalation ladder, friction types. Those are the judgements a strong model makes better than rules can.

### The principle

**Code gives the assistant a body. The model makes every judgement.**

### What guides it

- **Your priorities for the month, the week and the day**, said in your own words and expected to change. It asks for them, notices when what you are doing has moved away from them, and asks again.
- **What the app already holds:** goals, projects, tasks, tracked habits and the calendar.
- **The soul**, in plain words and yours to edit (`AgentSettings.instructions`): who it is to you (chief of staff, coach, mentor, assistant), how hard to push, what to leave alone. An earlier draft of this plan had a separate charter; the soul already does that job.

### What it needs in order to think for itself

1. **Senses.** A read of your situation whenever it wants one: which device you are on and how long since you were active on each, whether you are in a meeting or on a call, what is next on the calendar, how quickly you have answered on each channel lately. It also keeps the earliest and the latest time each day that you used the app or spoke to it, and your usual range for each weekday, so it knows when your day really starts and ends and when that is shifting.
2. **Hands.** Ways to reach you that it chooses between: a desktop notification with a quick reply, the panel, a message on your phone, speaking aloud, a call, or staying silent. Each reports back what happened: seen, answered or ignored.
3. **What it knows, kept in three places that already exist.** See "Where it keeps what it knows" below. No new notebook.
4. **Its own alarm clock.** It decides when to think next ("when his 2pm ends", "at 9:40 if he still has not answered"), and the app wakes it on events: a meeting ended, back from idle, important mail, a long silence.

Each time it wakes it reads the situation and its picture of your life and decides: do nothing, research, ask, offer, call. Then it writes down what it did and sets its next wake.

### Where it keeps what it knows

Three places, each for what it already does well.

| Place | Holds | Why this one |
|---|---|---|
| **Memories** | Lasting facts: who you are, your tastes, how you like to be pushed, how best to reach you | Already read into every prompt, and already yours to see, edit and reject |
| **The assistant's own journal** | The dated record: each night's reflection, what it noticed, what it did and why, what it learned from talking with you | Already exists, already dated, already kept out of your Karma and out of what the dream reads as yours |
| **One note it keeps** ("the picture") | What is true right now: this month's, week's and day's priorities, the efforts under way, guesses not yet checked, what it wants to ask, the plan for tomorrow | It is rewritten rather than added to, small, and read at every wake. A note is the existing thing that can be rewritten, and you can open and correct it |

One limit to plan for. Memories are capped at 64 sentences of 400 characters, and every one is read into every prompt. A real model of your tastes will outgrow that. Start by keeping the essentials as memories and the long tail in the journal, which it searches when a conversation calls for it. Raise the cap, or load memories by relevance, only when that starts to hurt.

### How it thinks

The quality of a nudge comes from the thinking behind it, so thinking and talking are separate.

- **A few deep passes a day.** The nightly one always, and another when the day has changed shape. These run on the Large model at high or extra-high effort. A deep pass reads everything: the picture, priorities, goals, what you tracked against your targets, the calendar, what happened today, and what came of yesterday's contacts. It writes the plan for tomorrow into the picture: what to raise, why, with what evidence, when and where you are most likely to be reachable, and the words.
- **Many cheap wakes.** During the day a small model checks whether the moment matches the plan, or whether something new deserves waking the larger one.
- **A comprehensive playbook prompt.** This is where the research in the rest of this document lands: as what the model reasons with, not as code. It covers how to weigh your priorities, how to choose the time, the place and the tone, what the evidence says works and backfires, and worked examples of excellent and poor nudges.
- **A bar every contact must clear.** Before anything is sent it checks its own draft: is it specific, does it rest on something it actually observed, does it connect to something you said matters, does it carry an offer you can take in one tap, and would an incredible chief of staff send it now? If not, it stays silent.
- **It grades itself.** Each night it reads what came of the day's contacts, which landed and which were ignored, and writes down what it will do differently.

A routine can already choose the Large model. How hard a model thinks is a setting per model tier today, so the deep pass either uses the Large tier's setting or gains its own.

### The daily rhythm

- **A floor of two conversations a day**, one near the start and one near the end. The floor is fixed so the habit of talking to it survives on both sides. The time and the place are not: on a morning of meetings the first one may be two lines at 11:32 on the desktop, and on an evening on the couch the second goes to the phone.
- **A variable number of contacts beyond that**, decided by what is going on: a meeting just ended, something is stuck, a guess needs checking, you have gone quiet.

### What it does with all that

- **Learns.** It asks its own questions. Each night it reflects: what would an incredible chief of staff, coach or mentor want to know that I do not, and which single answer would most change how I help? It guesses out loud and shows its evidence ("four interviews with BDR candidates this week: are you hiring one?").
- **Takes an interest.** How was the dinner, what did you think of the film, a tidbit about the show you are watching. How you talk about characters, books and films builds its model of you, and that feeds recommendations and better help everywhere else.
- **Helps.** It prepares stuck work overnight so the next nudge carries the work already done ("this is ten minutes, three steps"), offers small things when a gap fits them, pushes on your stated priorities, and when you drift it shows up more often and asks for less, up to a call.
- **Keeps your habits alive.** It reads what you track against what you said you wanted, and what the calendar leaves free. A nudge names what it noticed and carries an offer: "you have not exercised in a while, and tomorrow morning is freer than usual: shall I set aside some time?" It can be blunt when that is true ("three days without exercise, and this habit is slipping"), said once, with the easy next step attached. It also helps set targets you can keep: when a target sits far above what you actually do, it proposes a smaller one and raises it later.

### What stays as code

- **Promises.** Reminders you set, event alerts and deadlines fire regardless.
- **A few hard limits you set.** Hours it may never call (the owner's night, which is the quiet hours), a ceiling on daily model spend, approval before anything irreversible.
- **A record.** Every contact carries its "why now", and its journal holds a daily account of what it did and why. You correct it by telling it, and it remembers.

### Decided on 28 November 2026

- The assistant may ask wherever you are, the desktop included. This reverses the 20 November decision in `watches.md` that asking happens only in the Matrix chat. The desktop now has notifications with quick replies and should be used.
- Reuse what exists before adding anything.

### What is reused, and what is new

| Reused | For |
|---|---|
| Background jobs that sleep, wake themselves and run the assistant with tools | The self-paced loop: one standing job |
| The cheap-model-first check that watches use | Deciding whether a wake needs the larger model |
| The nightly dream | The deep thinking pass: reflection, the plan for tomorrow, the picture rewritten |
| Memories, the assistant's own journal, and one note | What it knows (see below) |
| `<their_priorities>` in the prompt (areas, goals, tracker targets) | What guides it. Month, week and day priorities are added to it |
| A routine's choice of model tier, and the reasoning-effort setting | Thinking hard where it matters |
| Proposals (with their reason, outcome and expiry) | Offers and guesses |
| Morning and evening briefs | The two daily conversations |
| The delivery router, desktop quick replies, Matrix chat and calls | The hands |
| Calendar, screen time, mail, meeting notes, the Library | The senses, and what it notices |

New work: the situation read across desktop and phone (the service tracks no presence today) with each day's first and last activity, delivery the assistant chooses and hears back from, the picture note, wakes on events, priorities by month, week and day, and the playbook prompt.

### Order to build in

1. **Knowing and thinking.** The picture note, priorities, the playbook prompt, and the deep nightly pass (the nightly dream). Replay it over real past days before it is allowed to contact anyone.
2. **The two daily conversations**, with the situation read and a chosen time and place.
3. **The self-paced loop**, with wakes on events: the variable contacts, the guesses, the interest in your life.
4. **Preparing and offering** stuck work.
5. **The habit and Karma changes** from the research below.

### Costs to plan for

- Every wake is a model call, which is why the cheap check comes first and the spend has a ceiling.
- Its judgement will sometimes be wrong, a mistimed call for example, which is why every contact says why now.
- It is harder to test than rules. Replay recorded days against changes to the soul and the playbook.
- The deep pass (every dream) on the Large model at extra-high effort costs real money every night. That is the price of the quality, and it is why there are few deep passes and many cheap wakes.

## Delivered (28 November 2026)

All five phases are built. Read the module docs for what the code does
(`jatayu_core::agent::proactive` and its `prompts`, `jatayu_core::habit`,
`jatayu_core::karma`, `jatayu_core::dream`, the service's
`agent::proactive` module); what follows is what went differently from the
plan above, each for a reason worth keeping:

- **"Replay over real past days" became practice mode.** Until *Reach out*
  is switched on, the assistant thinks, plans and records every contact it
  would have made as *held*, live, over the days as they happen. Reading a few
  days of that under *What it did* is the replay, on real days rather than
  reconstructed ones, and needs no second code path.
- **Two hard limits beyond the plan's.** In the owner's night -- their quiet
  hours, 22:00 to 07:00 when unset -- it never calls, and sends nothing unless
  they were seen in the last twenty minutes: a model that misjudged three in
  the morning must not buzz a phone on a nightstand. And a contact marked as
  one of the two daily conversations is free of the daily limit only once per
  conversation.
- **The book is written at most every five minutes** for where the owner was
  seen, and those writes are not announced, so no window reloads by the
  minute.
- **The daily spend ceiling is counts, not money.** Nothing in the app
  accounts for tokens, so the limits are daytime thinking-it-through runs
  (`max_deep`), quick looks (`max_checks`) and contacts (`max_contacts`) a
  day. The nightly dream is not counted.
- **The planning runs have no web.** The coach's deep pass could search
  the web; since the fold (28 November 2026) the nightly dream and its
  daytime runs are kept off it like every dream, because their digest holds
  mail subjects, invitations and other people's names, nobody is watching,
  and a `web_search` query is not gated the way a page is. "Prepare before
  prompting" works from the vault; what needs the web is offered to the
  owner, and their answer -- a turn they are part of -- does the looking up.
- **The habit maths was settled between the two mirrors**: a period is
  paused only when every day of it so far is; a shield is earned on every
  seventh (daily) or fourth (weekly) kept period in a row and covers one
  miss; a return is a kept period after two misses; check habits count as
  daily for returns and Siddhis.
- **Ranks start at Shishya without an entry**; the book records a rank only
  when it is reached, and the report never shows one lower than the highest
  reached.

### Folded into the assistant (28 November 2026, later the same day)

The first build made this a separate thing, "the coach": its own module,
table, settings, nightly routine and Settings page. That was the wrong shape,
and nobody had used it, so it was changed in place rather than migrated.

**Why.** It is the assistant's job, not a second character. The assistant
already has a nightly dream, so the dream plans the next day and there is no
separate routine to run at night. And "Keeping in touch" in Settings is the
friends-and-family CRM, a different feature that must not share its name.

**What moved where.**

| Was | Now |
|---|---|
| `jatayu_core::coach` (`CoachBook`, `CoachThread`, `CoachView`) | `jatayu_core::agent::proactive` (`AssistantBook`, `DayThread`, `AssistantDay`) |
| table `coach_book`, AAD `jatayu.coach-book.v1` | table `assistant_book`, AAD `jatayu.assistant-book.v1`, in the edited schema v37 |
| `CoachSettings` in `AgentSettings.coach`, with a charter and no-call hours | plain `AgentSettings` fields `reach_out`, `calls`, `push`, `max_contacts`, `max_deep`, `max_checks`; the soul replaces the charter; `AgentSettings::night()` (quiet hours, else 22:00 to 07:00) replaces the no-call hours |
| the on/off switch of the coach | dreaming: the assistant is proactive while `enabled && dreaming` |
| `RoutineKind::Coach`, `Routine::coach`, `Vault::set_coach`, the 04:15 routine | removed; the nightly dream plans the day; `Vault::nightly_dream()` and `Vault::upgrade_dream_routines()` |
| `scheduler::run_coach`, `Mode::Coach`, the `"--- coach digest ---"` marker | `run_dream` (night) and `run_daytime` (a queued run with a subject); one `dream::DIGEST_MARKER` |
| `coach_view`, `coach_think_now`, `save_coach_settings` | `assistant_day`, `think_now`, `set_priority`, `save_pauses`; settings go through `save_agent_settings` |
| tool `coach_record`, `Drafting.coach`, `Kind::Coach` | `outreach_record`, `Drafting.pass: Option<Pass>`, `Kind::AssistantBook` |
| Settings → Coach | Settings → Assistant → Your day → *Reaching you*; Settings → About you (priorities, pauses); *What it remembers* (the picture); *What it did* (today's contacts, *Think now*) |

**How it works now.** The nightly dream reads yesterday and also the person's
life (priorities, goals, tasks, calendar, the picture), prepares stuck work,
rewrites the picture and plans the day. It is never skipped for an empty
yesterday. A quick look that wants to think a change through queues a run of
the same dream with a subject, limited by `max_deep` a day. Every dream, of
every scope and every daytime run, thinks at extra-high effort on the large
model.

## Build: the contract and who owns what

Laid first and compiled: `jatayu_core::agent::proactive` (records, limits,
`Situation`, `Woke`, `CheckVerdict`, `ContactRequest`, `AssistantDay`) and its
`prompts`, the `AgentSettings` fields above, `AssistantBook` in its own
sealed row (schema v37, `assistant_book`, AAD `jatayu.assistant-book.v1`),
`Routine::dream` setting the large model and extra-high effort, `Routine.effort`
and `Turn.effort` (applied in `model_for_turn`), `Drafting.pass`,
`Kind::AssistantBook`, `Task.deferrals`, `Target.tiny` and `Target::kept_by`,
`jatayu_core::habit`, Karma's `DeedKind::Return`, `LOSS_FLOOR`, `Rank`,
`Siddhi`, `KarmaCounts`, `RankStanding` and the new `KarmaBook`/`KarmaReport`
fields, the service's `agent::proactive` module (`tick`, `situation`,
`contact`, `check`, `digest`, `Presence`, `Service::saw_owner`), the daytime
branch of `scheduler::run_dream`, the commands in `domains/proactive.rs`,
`own_tools/proactive.rs`, the TS types, `api.ts` wrappers, `gen:api`, the
`assistant-day` store, and stubs in `habits.ts` and `karma.ts`.

| agent | owns |
|---|---|
| A1 core proactive | `core/agent/proactive/mod.rs` bodies + tests, `core/vault/proactive.rs`, `core/vault/tasks.rs` (deferrals), core `agent/prompt.rs` (priorities and the picture in the system prompt; `PromptContext.picture`), `jatayu-vault/tests/proactive.rs` |
| A2 core tools | `core/agent/tools/proactive.rs`, its registration lists (`tools/mod.rs` `NOT_OVER_MCP` only, `kits.rs`, `jatayu-vault/tests/drafting.rs`, `jatayu-vault/tests/tools/*`), a new `jatayu-vault/tests/tools/proactive.rs` |
| B1 service loop | `service/agent/proactive/{mod,situation,contact,check}.rs`, `service/reach.rs` (small `pub(crate)` helpers only), service tests for the loop |
| B2 service integration | `service/scheduler.rs` (`run_dream`, `run_daytime`), `service/agent/proactive/digest.rs`, `service/agent/prompt.rs` (tools offered per `Pass`, context, `prompt_context` picture part), `service/agent/own_tools/proactive.rs`, `service/domains/proactive.rs`, `service/domains/vault.rs` (`touch` sees the owner), `service/tests/change_events.rs` |
| C1 habits + Karma (Rust) | `core/tracker.rs` (`kept_by`, `normalize`, tiny in progress), `core/habit.rs`, `core/karma.rs`, `core/vault/karma.rs`, `core/agent/tools/trackers.rs` (tiny in `set_target`), `jatayu-transfer/src/parts/trackers.rs` (tiny in the text form), `jatayu-vault/tests/karma.rs`, `docs/plans/karma.md` |
| C2 habits + Karma (TS) | `ui/src/lib/habits.ts`, `ui/src/lib/karma.ts`, `ui/scripts/karma.test.mjs`, a new `ui/scripts/habits.test.mjs`, the mock's `karma` answer in `mock.ts` (that case only) |
| D presence | `jatayu-app` (a `Presence` from the window, idle, lock, focused app, microphone, Do Not Disturb; `set_presence` at start), `jatayu-chat` (owner's messages → `saw_owner(Chat)`, calls → `Voice`), `jatayu-server` (a paired device's request → `saw_owner(Remote)`) |
| U1 Settings | the *Reaching you* section in the assistant's *Your day* tab, *What matters now* and *Days it leaves you be* in About you, `lib/assistant-day.svelte.ts`, `live.svelte.ts` (reload on `assistantBook`), `scripts/assistant-day-store.test.mjs` |
| U2 Overview + habits UI | `dashboard.ts`, `OverviewWidget.svelte`, `overview.svelte.ts`, `KarmaHeatmap.svelte`, `TargetEditor.svelte`, `JournalSettings.svelte`, `TaskDetail.svelte`, `AssistantPanes.svelte` (the picture, today's contacts, *Think now*), `scripts/overview.test.mjs` |

Rules every agent shares are in the module docs they code against:
`jatayu_core::agent::proactive`, `jatayu_core::habit`, `jatayu_core::karma`
(rules version 2), and the service `agent::proactive` module.

## North star (the first proposals)

Jatayu does the executive-function work; it does not try to supply motivation. Each practice the owner chooses gets a single loop. It starts with the owner's own why, in their words. That becomes an if-then plan tied to a cue the app can observe, with a tiny version and a usual version. One gatekeeper releases a few nudges at receptive moments and logs what the owner did next. If starting is hard, a first step under two minutes is ready, with the materials already open and a quiet session to work alongside. The owner gets an immediate acknowledgement that informs rather than scores. A miss is treated as data: one miss is ignored, a second gets one gentle offer, and the owner's return is the event that gets celebrated. Two short daily check-ins size the day to the owner's energy and close it out. A weekly session ends with one commitment and some pruning. Support stays in place until the habit is automatic, then steps back while the app watches quietly for drift. The assistant carries the upkeep: it mines anchors, reschedules, parks overdue items, retires dead cues and points out slipping goals. A missed week costs one warm card, never a pile of overdue items. Success means the owner needs fewer prompts over time, not that they engage more. Karma and ranks are a record of who the owner is becoming and never go down. Everything stays local and sealed, judgements that need no language run without a model, unattended runs only propose, and the existing dream stance governs everything: 'patterns, never verdicts; say a drift once, kindly; respect the decision'.

## Principles

- Fix the prompt and the size of the task before working on motivation. ADHD is a problem of doing at the moment it matters, not of knowing (Barkley; COM-B). The cue and the tiny version come before any pep talk or insight screen.
- Cue to events, not clocks. If-then plans keyed to things Jatayu can observe (a meeting ends, first activity after idle, an anchor gets logged) beat fixed times on chaotic days. Expect gains smaller than the d≈0.65 meta-analysis, which is inflated (Gollwitzer & Sheeran 2006).
- Interruptions are a scarce budget, and one gatekeeper spends them. Prompt effects fade with repetition (HeartSteps; Kushlev 2016). Measure each nudge by what the owner did afterwards, never by opens. Back off automatically when nudges are ignored, and never budget away a reminder the owner set.
- Lapses are expected, and the return gets the reward. One miss does not matter (Lally 2010). The abstinence-violation spiral does (Marlatt; Polivy & Herman). Use rolling consistency, repairable streaks and a capped bonus for coming back (Milkman 2021; Silverman & Barasch 2023). No red, no zeroes, no 'you broke it'.
- Points inform; they do not pay. Expected tangible rewards crowd out intrinsic motivation (Deci, Koestner & Ryan 1999; Hanus & Fox 2015). Gamification effects are small and fade (Mazeas 2022). Karma explains itself, can be hidden, never rewards engagement, and ranks never fall.
- Use the owner's own words and choices only. Autonomy support (SDT) and MI-style change talk: propose, don't impose; ask before advising; quote the owner's why word for word at moments of friction, and never use it as leverage.
- Praise only with evidence, and challenge once. The LLM's defaults are cheerleading and agreement (Sharma 2023). The coach cites logged numbers, names a gap between plan and behaviour once and kindly, offers 2-3 options and accepts the decision.
- Design for re-entry and for graduation. Expect people to drop off (attrition law), so make coming back cost one card. When a habit becomes automatic, step support down so prompts shrink over time (Kwasnicka 2016).
- Test claims on this one person. Experts mispredict which nudges work (Milkman megastudies). Log outcomes, show n, treat 'inconclusive' as a real result, and never promise '21' or '66 days'.

## Ideas, ranked

### 1. Coach playbook, the owner's own why, and read tools (foundation, effort S)

**Teach the assistant to diagnose before it motivates, quote the owner's verbatim why, and praise only with cited data.**

- **How it works:** 1) HOUSE_RULES/skills gain a playbook. Diagnose a stalled practice from data in this order: prompt (the cue never fired or was missed), then ability (too big, no free slot, low-energy days), then motivation (ambivalence). Fix the cue and size first. Explore motivation last, MI-style: ask permission, reflect both sides, use one importance/confidence ruler ('what would make it a 6, not a 4?'), no righting reflex. 2) Anti-sycophancy rules: praise only with numbers ('3 of 7 walks, all before 10'), name a drift once, offer 2-3 options, and the owner decides. 3) Verbatim why: Goal.why and Area.value fields, filled only through a save_why tool after an explicit 'want me to keep that?' yes within the turn. The why is quoted with its date at friction points (cue card, stuck card, weekly session), at most once a day per goal. 4) Read tools in agent/tools: read_karma (already planned), habit_stats (X of last 14, comebacks, best), plan_stats (fired vs acted), nudge_stats (from the ledger), stuck_tasks. 5) Safety path: if very low mood persists or crisis language appears, say plainly that this is not treatment and give clinician/crisis pointers. Never coach harder.
- **Mechanisms used:** COM-B/B=MAP diagnosis, motivational interviewing, autonomy support, values (own words), anti-sycophancy
- **Mechanism and evidence:** MI has small to moderate effects, and change talk predicts outcomes (Lundahl 2010; Magill 2018). Autonomous motivation predicts persistence (Ng 2012). COM-B is a useful diagnostic script but hard to falsify (moderate). Values affirmation is contested, so it is used only as framing. LLM sycophancy is well documented (Sharma 2023). MI delivered by an LLM is unvalidated, so this is design discipline, not proven efficacy.
- **ADHD fit:** Goes after the real deficit (cue and size) rather than willpower. Praise backed by evidence avoids the hollow cheerleading that rejection-sensitive adults distrust. Using the owner's own words reduces demand avoidance.
- **Guardrails:** The why comes only from what the owner said and explicitly saved. The journal and conversations are never mined, in line with the existing rule. It is never used as a reproach ('but you said…'). There are no template values lists. Identity framing appears only when logged evidence supports it. Health data is read only through the existing gate. No claims to treat ADHD.
- **What the critique changed:** Merged A2, A16 and B1. Dropped the separate Why record (fields on Goal/Area are enough), ruler readings stored as Scale trackers (tracking noise), and per-area identity statements (contested, perfectionism risk). Behaviour-change-technique (BCT) tagging is deferred until the experiments idea.

### 2. Tiny floor and forgiving consistency maths (foundation, effort M)

**Every habit gets a Tiny version that counts as a full hit. 'X of last 14' becomes the headline, and streaks can be repaired.**

- **How it works:** Pure logic in habits.ts and karma.rs, mirrored with pinned tests. Target gains additive tiny and stretch fields (serde default), and Reading gains a level. Tiny counts as a hit for consistency, streak and base Karma. Usual and Stretch add small increments within the existing caps, and the gap stays small. The headline is 'X of last 14 / 4 of 5 this week', with best-ever, total days and comeback count, none of which can fall. The streak is shown second. Shields: one per on-target week, up to 2 banked, applied automatically, never bought. A Pause period (sick, travel, or an out-of-office event, no reason needed) drops days from all streak maths. One-tap Done / Tiny buttons in quicktrack ('floss tiny'), panel and chat. On a low day, Today shows only Tiny versions.
- **Mechanisms used:** minimum viable behaviour, rolling consistency, streak repair, self-monitoring
- **Mechanism and evidence:** Automaticity is driven by consistency, and one miss is harmless (Lally 2010, moderate). Repairable streaks reduce the motivation penalty of a break (Silverman & Barasch 2023, contested). Self-monitoring d≈0.40 (Harkin 2016, strong). Tiny Habits is weak on its own, but the friction and ability literature supports it.
- **ADHD fit:** Prevents zero-days on the low-capacity days that ADHD reliably brings, so those days don't tip into the what-the-hell spiral that follows them.
- **Guardrails:** Tiny is never shown as 'partial' or in a lesser colour. Karma is not scaled by self-reported day mode, because that invites gaming. Changing what counts as done is enough. Targets never rise automatically.
- **What the critique changed:** Merged B3 with A4's Tracker.floor and the streak parts of A11/B11. Cut B5's Karma day-bar scaling by energy (owner can game it, and it frames low days as lesser). Step-up and step-down proposals moved to graduation.

### 3. Nudge gatekeeper and ledger (foundation, effort M)

**One model-free arbiter decides every proactive coaching contact: budget, timing, channel and back-off, all logged with a 'why now'.**

- **How it works:** nudge::gate sits between reminders.rs, the scheduler, reach::deliver_update, jobs/watches, keep-in-touch and the panel. 1) Budget: about 4 unrequested coaching contacts a day across all channels. The owner sets it and can see it. Owner-set task reminders, event alerts and meds are outside the budget and can only be delayed a few minutes, never dropped. 2) Quiet hours extend from voice to unrequested chat. 3) Availability: calendar busy, DND, an active session, or more than 25 minutes in one work app all mean hold, unless a hard commitment is coming up. 4) Timing: held items are released at transitions (an event or block ends, first activity after idle), not just after unlock. They are folded into one card: '3 things waited while you were focused'. 5) Channel ladder by stakes: panel card → OS notification (reach:'user', never while the window is focused) → Matrix → call (owner-flagged hard items or real asks only). 6) Back-off: three ignored nudges of one type halve its rate, and two weeks with no action lists it for retirement in the weekly session. 7) Wording rotates from a small pool per kind, with a recency penalty. A sealed NudgeLedger row records source, reason, channel, variant, sent or held, and the proximal outcome (target action within 2 hours, a reply, dismissed, ignored). Retention is limited. Settings → 'Why did you nudge me?', and every card has 'less of this'.
- **Mechanisms used:** JITAI decision rules, receptivity timing, habituation control, escalation ladder, transparency
- **Mechanism and evidence:** JITAI framework (Nahum-Shani 2018; a design vocabulary, not an effect). Prompt effects decay (Klasnja 2019, moderate). Receptivity models reached up to about 40% (Mishra 2021). Notifications cost attention (Kushlev 2016). Recency penalty from Yancey & Settles 2020.
- **ADHD fit:** A few cards that stay until handled counter notification blindness. Hyperfocus and meetings are protected, and escalation is kept for things that are truly hard.
- **Guardrails:** The reward is always the target behaviour, never an open. No language model on the per-minute path. Lock-screen titles stay free of content. Coin-flip withholding is deferred to the experiments idea. No bandit. The budget can be raised but is never silently overridden.
- **What the critique changed:** Merged A1 and B4. Removed micro-randomisation and the bandit from the first version (too little data from one person, and they add complexity before any baseline exists). Moved release from 'just after unlock' to transitions, because unlock moments can break flow.

### 4. If-then Plans at observable cues (foundation, effort L)

**One Plan record: 'After [cue], I'll [tiny action]', fired by a model-free evaluator when the owner actually meets the cue.**

- **How it works:** A Plan record holds cue, response, optional coping if-then, phase, a link through Purpose, and fired/acted counters. Cue variants are shared with routine Trigger: AfterEvent{area/title, delay}, FirstActive{idle_hours, window}, AfterLog{tracker}, AfterRoutine (the brief was heard), a Health sleep end, and TimeWindow as the fallback. AppOpened is later, together with the urge-pause idea. The cue is evaluated without a model on the scheduler tick and the heartbeat stream. When it fires, a panel cue card appears (Done / Tiny / Not today), or a Matrix quick reply when the owner is away from the desk, always through the gatekeeper. The assistant proposes one plan per new goal, tracker or hard task (ProposalKind::Plan). The dream mines 2 weeks of heartbeats, logs and calendar for stable anchors ('at the desk by 9:10 on 9 of 10 weekdays'). Quickadd learns 'after standup' and 'when I sit down'. Meds: dose logs are anchored to a cue, with a refill reminder that has lead time. The morning brief lists only today's cues.
- **Mechanisms used:** implementation intentions, context stability, habit stacking, point of performance
- **Mechanism and evidence:** Gollwitzer & Sheeran 2006 (strong, but inflated by publication bias; expect less in the field). Gawrilow & Gollwitzer 2008 (ADHD children, small sample). Context cues drive habits (Wood & Neal 2007, strong). Habit stacking is weak and only indirectly supported.
- **ADHD fit:** Removes the need to remember to remember. Event-relative cues survive irregular days where fixed clock times fail.
- **Guardrails:** At most about 5 active plans. Plans only for goals the owner chose: proposed, never created automatically. A plan ignored for 3 days is raised for re-cueing instead of firing on and on. Fire and act rates are shown on the plan. No GPS. Window titles are never read. Generic lock-screen text ('A plan of yours').
- **What the critique changed:** Merged A5 and B2. Collapsed A's 'RoutineKind::Cue plus a Cue record' into a single Plan record to limit schema and enum churn. AppOpened is deferred because it needs a new event stream from the collectors. Coping plans are kept in the record but used mainly by the urge-pause idea.

### 5. Never miss twice, welcome back, clean slate (next, effort M)

**Silence on one miss, one gentle offer on the second, a celebrated return, and a re-entry after time away that costs one card.**

- **How it works:** A model-free lapse watcher on the daily tick feeds the gatekeeper. One missed period produces nothing anywhere. A second consecutive miss on a practice that has a Plan sends one message: 'Two days off walking. 5-minute version today, or a pause?' It never asks why. The first log after a genuine miss writes a capped 'return' entry to the KarmaBook (once per tracker per week, within the settled-day rules), and the eaglet gives a welcome. Absence detector: 3 or more days with no logs or heartbeats, a trip on the calendar, or the owner saying 'I was sick'. Nothing is sent while the owner is away. On return, one Welcome-back card replaces the dashboard pile. Overdue tasks move to a restorable Parked shelf, at most 3 are offered for today, habits restart at Tiny for a week (proposed), there is a 3-line 'actually needs you' recap (inner-circle replies owed, the next 48 hours), and the gap is marked as a Pause. Landmarks (Monday, month start, birthday, return from a trip) may offer a 'new chapter' in the monthly session, at most once a month. Bad-habit trackers can opt in to a relapse plan (high-risk situations plus coping if-thens). Otherwise the rule 'a limit that was passed is a fact to leave alone' stands.
- **Mechanisms used:** abstinence-violation prevention, reward for return, self-compassion, fresh start, re-entry design
- **Mechanism and evidence:** Marlatt & Gordon 1985; Polivy & Herman 1985 (moderate). The best arm of the Milkman 2021 megastudy rewarded returning after a miss (strong study, but a short-term gym outcome). Breines & Chen 2012 (small samples). Fresh-start effect (Dai, Milkman & Riis 2014, moderate; risk of 'start Monday'). Health and fitness apps keep only about 3-8% of users at day 30.
- **ADHD fit:** Shame after a miss or an absence is the main moment ADHD users leave. This makes coming back cheap and the thing that gets noticed.
- **Guardrails:** Never a list of what was missed, and no 'we miss you'. At most one lapse message per habit per week. The Parked shelf is never deleted automatically and is reviewed monthly. The return bonus is capped so lapses can't be farmed. Pause needs no reason. Losses can be hidden from the heatmap.
- **What the critique changed:** Merged A11, B11 and B12. Removed re-engagement messages during absences. Fresh starts are limited to once a month and folded into the monthly session, not pushed.

### 6. Stuck rescue with a ready first step (next, effort M)

**After the third deferral, offer once: shrink it, do 10 minutes together, give it a real slot, hand it over, or let it go.**

- **How it works:** Task.deferrals counts due-date pushes, remind_at snoozes and carry-overs, and Task.first_step is added. A model-free query picks the single most stuck item each day, including owed replies that keep growing. At a moment the gatekeeper releases (never mid-focus), one card: (a) Just start: Small writes one physical step of 2 minutes or less, opens the thread, document or site through the desk, mail and file tools on local turns, and starts a 5-minute timer tied to the task. At the end: 'stop here, it counts' or 'keep going', which hands off to a sit-with-me session. (b) Break down, on request: Medium, a dial of 1-3 levels, at most 5 steps, sized by the owner's multiplier, only the first step visible. (c) 10 minutes together. (d) A real slot next week (a Block proposal). (e) Hand it over (assignee: assistant; drafts parked for approval). (f) Let it go, or park it, with no Karma effect. 'What's in the way?' is a single tap-choice question, opened only if the owner picks it. The weekly session shows at most 3 stuck items.
- **Mechanisms used:** task decomposition, tiny first step, avoidance work, delegation, receptivity timing
- **Mechanism and evidence:** Avoidance and planning modules of ADHD CBT (Safren 2010; Knouse 2017; smaller effects against active controls). The Wall of Awful and the Goblin Tools pattern are anecdotal. Implementation intention for the first step. Overall moderate as a bundle, weak for each part.
- **ADHD fit:** Starting is the deficit, and the barrier is emotion plus a vague next step. With the materials already open, both the decision and the setup cost go away.
- **Guardrails:** Offered once per task per 2 weeks. Never 'you keep putting this off', never a red count. 'Stop asking' becomes a rejected memory. Breakdowns are capped and removable with one tap. Celebration is not scaled by deferral count, which would reward deferring. No separate Karma for starts. Sessions already earn area time.
- **What the critique changed:** Merged A7, A10 and B8. Dropped A's 'start Karma' (invites farming) and B's temptation-bundle branch. Added a cap on breakdown depth and a rule that only the first step is visible.

### 7. Daily hinges: a check-in that sizes the morning, a two-minute shutdown at night (next, effort M)

**A 20-second morning check-in and the owner's own time multiplier give a realistic day with one top thing. The evening closes the open loops.**

- **How it works:** Morning brief: sleep is prefilled from Health if access is granted, then energy 1-5 and an optional 'meds taken'. Answers come from a panel tap, a Matrix quick reply ('3') or voice, parsed by the quicktrack grammar without a model. Low energy shows the must-dos and Tiny versions only. A Multiplier in core (estimate vs Actual blocks and sessions per tag, shrunk toward 1.5 when there are few samples, mirrored in TS) checks the plan against free time from availability.rs: '7 h of tasks for 4 free hours; writing runs 1.7× your estimates (last 12). Move these two to Thursday?' The owner picks one top thing. Evening: a done list (small things included), leftovers with proposed new dates (accept all / adjust / let go), tomorrow's top thing with its first step and cue, and an optional journal line through a template day rule. Then DND and a wind-down cue if a sleep target exists. An item carried over 3 times goes to stuck rescue.
- **Mechanisms used:** planning fallacy correction, energy-based planning, single top priority, plan-to-close open loops, progress principle
- **Mechanism and evidence:** Planning fallacy (Buehler 1994, well replicated; the ADHD correction is inferred). Daily planner plus one priority (Solanto 2010; Safren). Unfinished goals stop intruding once planned (Masicampo & Baumeister 2011). Progress principle (Amabile, observational). Spoon/energy planning is anecdotal.
- **ADHD fit:** Corrects time blindness with the owner's own data, gives permission to downshift without shame, and offloads working memory before sleep.
- **Guardrails:** Skippable. An unanswered check-in means a normal day and is never chased. The multiplier always shows its basis, never silent padding. Energy and meds go through the Health gate and are used only for planning. After 4 or more low days the assistant asks once and gives the clinician pointer if low mood persists. Briefs stay read-only, and moves are proposals.
- **What the critique changed:** Merged A4, B5 and B14. Removed the readiness score (nocebo risk), Karma scaling by mode and the gratitude line. A daily check-in must never become a chore that gets chased.

### 8. Weekly coaching session (an interactive weekly brief) (next, effort M)

**A 10-minute assistant-led session with wins first, one struggle, pruning, and one commitment. Optionally it calls.**

- **How it works:** A response-schema mode of Brief, or a daytime run of the nightly dream (there is no coach routine kind). A scripted skeleton that Medium fills with warmth: 1) last week's commitment and what happened, without judgement; 2) wins from data (done list, comebacks, Karma 'because' lines); 3) one struggle drawn from data (a stuck task, a practice at 2 of 7, a nudge type being ignored), named once with numbers; 4) the owner picks from 2-3 options; 5) one commitment = a Task with remind_at plus its Plan cue; 6) triage in pre-sorted batches: overdue and Parked (this week / someday / drop), goals untouched for 4+ weeks (keep / pause / drop), and nudge types the ledger flags for retirement. A partial session counts. Delivery is the owner's choice: panel, voice, or Delivery.call over MatrixRTC. If not answered, one message with 'call me at 7'. Two skipped sessions lead to one question about a better time or format. The monthly variant adds graduation proposals, a review of the Parked shelf and a values check.
- **Mechanisms used:** GROW coaching, proactive contact, weekly review, MI, accountability to the coach
- **Mechanism and evidence:** Workplace coaching g≈0.43 with human coaches (Theeboom 2014). Proactive phone counselling RR≈1.37, from opted-in smokers with human counsellors (Stead 2013). ADHD coaching evidence is weak (Prevatt & Yelland 2015). GTD is practitioner wisdom. LLM coaching is unproven, so treat this as moderate at best.
- **ADHD fit:** The weekly review is the habit ADHD users skip. Having the assistant start it and pre-sort everything turns it into a few decisions.
- **Guardrails:** Hard cap of 10 minutes, and 'that's enough' ends it. At most one discrepancy raised. No questionnaires. Misses are never listed by severity. Calls are opt-in and respect quiet hours. To guard against over-reliance, the session regularly points to people and to graduating practices.
- **What the critique changed:** Merged A3, A13 and B15. Cut the twice-daily coach calls as a default (intrusive, and LLM calls are unproven). The daily hinges run in panel or chat, and a call stays an opt-in delivery for the weekly session. The future-self letter is cut.

### 9. Sit with me: task-bound focus sessions at the desk (next, effort M)

**State the task, get a visible timer, DND and a quiet eaglet at a desk, and close with 'where did you leave off?'**

- **How it works:** Start one from any task, cue card or stuck card, or by voice. The session is metadata on an Actual time block: task_id, planned and actual minutes, first step, breadcrumb, drift summary. Persisted desk timer tied to the task. DND on, and off again automatically. A shrinking-disc clock on the panel. An eaglet desk pose that can be switched off. Defaults: 10 minutes, with 5/15/25 offered or 'until done'. A midpoint check only if chosen. At close: 'What got done? Where did you leave off?' The breadcrumb is saved on the task and shown the next time it is opened. Drift into the owner's own drift categories is reported only at the end, as a plain fact ('YouTube 6 of 20 min'). A once-per-session mid-session card is opt-in. The block feeds area-time Karma and the multiplier. A human double means proposing a calendar block with a friend from a circle.
- **Mechanisms used:** time-boxing, visible time, social facilitation, environment (DND), breadcrumbs
- **Mechanism and evidence:** Body doubling for ADHD is anecdotal, with no controlled adult trial and some null or worse results. Time-boxing comes from CBT/MCT programmes, and visible time is externalised at the point of performance (Barkley). The parts that have evidence carry the feature, so measure it per person.
- **ADHD fit:** Helps with starting and staying on task, makes time visible, and makes coming back to a task cheap.
- **Guardrails:** Presented as something to try, not as proven. Ending early counts. Nothing withers. Hard stop only before a commitment with other people. Categories only, never titles. Drift is never scored negatively.
- **What the critique changed:** Merged A8 and B6. The MatrixRTC silent-presence phone call is deferred (unproven, intrusive, not worth the call-stack work yet). The mid-session drift card became opt-in.

### 10. Transition guard for hard commitments (next, effort M)

**Countdowns at 10 and 2 minutes, plus a leave-by time and a breadcrumb prompt, only before commitments involving other people.**

- **How it works:** Extends BeforeEvent and EventReminders. A 'hard' flag is derived from attendees or a location, or set by the owner. When heartbeats show the owner active, a panel time-left strip appears from T-15, with a soft cue at 10 and 2 minutes and a breadcrumb input at T-2 saved to the current task or session. In-person events get a leave-by time from Valhalla/Transitous plus a personal buffer. A Today timeline widget (events, blocks and estimated tasks around a now-line, 'free until 15:00 (48 min)') reuses drag-reschedule for overruns as proposals.
- **Mechanisms used:** externalised time, transition warnings, switch-cost reduction
- **Mechanism and evidence:** Timing deficits in ADHD (Noreika 2013, moderate). Switch cost and hyperfocus (Hupfeld 2019, limited). The Tiimo/Structured pattern is anecdotal.
- **ADHD fit:** Directly addresses time blindness and difficulty pulling out of hyperfocus, without interrupting work that has nothing coming up.
- **Guardrails:** Hard commitments only. Countdowns can be switched off. No OS banner while the window is focused. Handled by the gatekeeper with commitment priority.
- **What the critique changed:** Merged A6 and B7. Cut the standalone 90-minute hyperfocus check (it interrupts the flow it is meant to protect). Disengagement prompts happen only when a commitment is coming up.

### 11. Graduation and drift watch (next, effort S)

**Probe automaticity, step support down once a habit runs itself, and re-cue before a context change kills it.**

- **How it works:** Plan.phase: Building → Holding → Automatic. A one-tap probe every 2 weeks ('did it happen without thinking?'), with the 4-item SRBAI monthly. An honest curve showing '2-8 months typical; one miss doesn't reset it'. High on 3 probes plus at least 80% over about 6 weeks: the weekly session proposes graduation. Cues stop, the practice moves to a quiet Automatic shelf, and Karma keeps flowing passively from derived trackers where possible. Support steps down daily → weekly glance → monthly. The dream compares Automatic practices with the owner's own baseline and with context breaks (new calendar pattern, a shifted first-activity time, travel, illness) and proposes a new cue before a full lapse. Step-up and step-down target proposals happen here too: at most one per practice per month. A declined proposal is not offered again for 2 months. Cap of 2-3 practices in Building at once.
- **Mechanisms used:** automaticity tracking, maintenance planning, habit discontinuity, fading support
- **Mechanism and evidence:** Lally 2010 (median 66 days, range 18-254). Maintenance is a distinct process (Kwasnicka 2016). Context change breaks habits (Wood & Rünger 2016). Prompt habituation (HeartSteps). Moderate.
- **ADHD fit:** Prompts shrink instead of piling up. New practices are capped to protect working memory. Silent drift detection catches routines collapsing after a job or schedule change.
- **Guardrails:** Always proposed, reversible, no countdown. Reactivation is framed as 'your routine changed', never as failure. The owner can keep any practice in Building indefinitely.
- **What the critique changed:** Merged A15 and B17, and absorbed B3's ramp proposals. Added the Building cap as the main brake on overload.

### 12. Karma as information, plus ranks and Siddhis, plus a done moment (next, effort M)

**Immediate, explained acknowledgement when something is logged; ranks that never fall; Siddhis only for real-world change.**

- **How it works:** On completion or log: a soft sound, a small eaglet animation from a rotating pool, and an informational line first ('Walk: 4 of 5 this week', with '+5 · Health' second). A done-list widget and a brief section. 'Because' lines explain every Karma entry, and read_karma lets the assistant cite them. Ranks and Siddhis are pure derivations in karma.rs/karma.ts with a sealed SiddhiBook. The eaglet grows by rank and is never sad. Hide-points mode. See karma_rework for the rules.
- **Mechanisms used:** immediate feedback, informational reward, earned identity, non-punitive companion
- **Mechanism and evidence:** Steeper delay discounting in ADHD argues for immediacy (Jackson & MacKillop 2016). Overjustification (Deci 1999) and gamification that fades (Mazeas 2022) argue for informational framing. Identity framing is contested (Bryan 2011). Weak to moderate.
- **ADHD fit:** Gives the immediate signal a delay-averse brain needs, and a record that can't be lost counters 'I never stick with anything'.
- **Guardrails:** No hidden or surprise rewards, nothing for engagement, planning or announcing goals, nothing variable near bad habits or screen time. Celebrations are held during meetings and sessions. Can be muted.
- **What the critique changed:** Merged A9, A17 and B10. Cut hidden Siddhis (variable-reward mechanics) and celebration scaled by deferral count. Temptation bundling went to cut_ideas.

### 13. Personal experiments and nudge-effect estimates (later, effort L)

**Two-to-four-week N-of-1 tests on the owner's own outcomes, plus a randomised check on whether each nudge type helps.**

- **How it works:** An Experiment record (A/B condition, outcome from existing data, seeded randomised days or ABAB blocks, minimum n, status). ProposalKind::Experiment, one running at a time, explicit consent each time. Pure statistics in core (difference with permutation interval), with 'inconclusive' as a first-class result, discussed monthly. A confirmed result becomes a memory with evidence links. Once the ledger has a baseline (about 8 weeks), the gatekeeper may withhold about 15% of eligible coaching nudges at random and report 'is this nudge helping you?' per type. BCT tags on nudges let results generalise across types.
- **Mechanisms used:** N-of-1 design, micro-randomisation, BCT tagging
- **Mechanism and evidence:** Micro-randomised trials (Klasnja 2015/2019). Expert forecasts mispredict (Milkman megastudies). N-of-1 designs (CENT, unverified in the research). One person's data is noisy, so many results will be inconclusive.
- **ADHD fit:** Curiosity instead of self-blame, and novelty from content rather than from moving controls.
- **Guardrails:** Never randomise meds, events, leave-by times or owner-set reminders. No medication or dosing experiments: refuse and suggest a clinician. Outcomes are behaviour, never engagement. Results are tentative and show n.
- **What the critique changed:** Merged A14 and B16. Moved to 'later' and gated on a ledger baseline, because power with one person is low and the descriptive ledger stats in the gatekeeper deliver most of the value first.

### 14. Urge pause card (soft friction, not locks) (later, effort M)

**In windows the owner defines, opening a flagged site or app gives a 10-second pause with three equal choices.**

- **How it works:** For screen-time trackers with a max and bad-habit trackers, the owner attaches a coping Plan and high-risk windows (after 22:00, inside planned blocks or sessions). The browser and GNOME extensions emit an 'opened' event, and a pause card shows the owner's why, today's number as a plain fact, and three choices: 5 more minutes (a timer, one re-check), back to the task, or a real 10-minute break. A stop-work time turns into wind-down plus DND. Outcomes are logged to the ledger.
- **Mechanisms used:** friction, coping implementation intentions, relapse high-risk planning
- **Mechanism and evidence:** Choice architecture d≈0.43, shrinking toward zero after bias correction (Mertens/Maier 2022, contested). Coping plans (Adriaanse 2011). Self-control tools cut use modestly, with mixed effects on wellbeing.
- **ADHD fit:** Puts a choice back at the moment of impulse without the shame and workarounds hard blocks cause.
- **Guardrails:** Opt-in per tracker, never a lock, at most 3 an hour then silence, no page titles, never on work categories without opt-in, no shame copy, no variable rewards.
- **What the critique changed:** Merged A12 and B9. Moved to 'later': contested evidence and new collector plumbing. AppOpened cues arrive with it.

### 15. Opt-in buddy report (results, not announcements) (later, effort M)

**For one goal, the assistant drafts a three-line weekly progress note to a person the owner chose, and the owner approves it.**

- **How it works:** A partner link on a Goal points to a person in a keep-in-touch circle. After the weekly session, a ProposalKind::Mail/Chat draft (did / didn't / next) asks the partner to ask about progress rather than praise the plan. The partner's keep-in-touch card suggests the goal as a talking point, plus an optional co-working block.
- **Mechanisms used:** public progress reporting, social support
- **Mechanism and evidence:** Public reporting increases the effect of monitoring (Harkin 2016). Accountability (Wing & Jeffery 1999). Symbolic self-completion is a caution (Gollwitzer 2009, contested). Moderate.
- **ADHD fit:** Hands accountability to a real relationship, and the assistant does the reporting step the owner would drop.
- **Guardrails:** Off by default, one goal, every message approved (unattended runs never send), no health, journal or money detail unless the owner writes it, revocable without explanation.
- **What the critique changed:** Merged A18 and B18. Cut monetary pledges and stakes (see cut_ideas).

## Karma, ranks and Siddhis

1) Feedback first: the log-time line leads with progress ('4 of 5 this week'), and points come second. Every entry has a 'because' line (task, its goal, the owner's why). Add a read_karma tool so the assistant cites Karma and never nags ('12 points short' is banned). Add a global hide-points mode and a per-tracker karma=0 option. Suggest karma=0 for practices that are plainly intrinsic, and let graduated practices accrue passively. 2) What earns points: real-world actions only. Tiny counts as a hit and earns base points. Usual and Stretch add small increments within the existing caps. Never award points for app opens, chats, check-ins answered, plans made or goals announced, and never vary points by self-reported energy. 3) Return entry: a capped 'return' kind in the KarmaBook (once per tracker per week, only after a genuinely missed period, within the day ceiling, never rescoring settled days). 4) Losses: keep signed bad-habit scoring only for trackers the owner signed. Cap daily losses symmetrically with gains (about −40) instead of leaving them uncapped. Never show losses on a return day. Losses can be hidden from the heatmap. No 'you lost X' copy. A passed limit stays a fact the dream leaves alone. 5) Streaks: the headline is 'X of last 14' plus best-ever, total days and comebacks (none of which can fall). Shields: 1 earned per on-target week, max 2, applied automatically, never purchasable. Pause periods are excluded from the maths. 6) Ranks Shishya→Siddha: derived from lifetime settled Karma plus graduated practices plus comebacks, never from streak length. Thresholds grow roughly geometrically so 7 ranks span about 1-2 years and each rank-up is rare and meaningful. A rank never decreases, and pauses never cost rank. 7) Siddhis: dated, never revoked, each shows its evidence. Only for endorsed real-world change: first practice graduated, 3 comebacks, a plan kept 4 weeks, first experiment concluded (inconclusive counts), a goal marked Done, a full circle round of keep-in-touch, 30 nights at a sleep target. None hidden, no surprise drops, none for streak length, volume or time in the app, none tied to screen time or bad habits. 8) Companion: the eaglet's growth and plumage track rank and graduations. It naps while the owner is away and is never sad, sulking or harmed. 9) Mirror every rule in karma.rs/karma.ts and habits.ts with pinned tests. Karma extends rather than duplicates, and a settled day never rescores.

## Measuring whether it works

Judge success by behaviour from the vault and the ledger, per practice and per person, reviewed in the monthly session with n shown and 'inconclusive' allowed. Never use engagement. Primary: (1) rolling consistency per practice ('X of last 14') and its trend; (2) days to return after a miss or absence, and the share of lapses followed by a return within 2 periods (the key ADHD retention metric); (3) the automaticity probe trend and the number of practices graduated and still holding at 3 and 6 months, with drift caught before a full lapse. Secondary: (4) the ledger's proximal action rate per nudge type (action within 2 hours of sent vs held), the ignore and mute rate, and whether total nudges per active practice fall over time, so the app is doing less as habits form; (5) stuck-task count and median deferrals per completed task, and the share of tasks started without a nudge; (6) plan overflow ratio (estimated hours over free hours) and the share of days the top thing got done; (7) breadcrumb reuse and on-time joins for hard commitments. Self-report, at most monthly and one tap each: 'Is Jatayu helping you get the things you care about done?' (1-5) and per-area satisfaction. Over-reliance check: coaching chat time should not rise while outcomes stay flat. Each feature launches with a 4-6 week baseline from the existing data. The experiments idea later adds randomised estimates. Harm signals that trigger backing off automatically: rising mutes, a run of 'not today' taps, check-ins abandoned, or a practice paused repeatedly. Any of these prompts a gentler mode, never more prompting.

## Anti-patterns

- Red overdue counts, broken-streak banners, 'you broke it', a visible reset to 0, or a catalogue of what was missed.
- Guilt or passive-aggressive copy (the Duolingo owl), a sad, sulking or dying companion, 'we miss you' messages during an absence.
- Optimising for opens, taps, chat minutes or daily active use. The only reward signal is the target behaviour.
- Unbudgeted nudges from separate subsystems, escalating to calls for anything not flagged hard, OS banners while the window has focus.
- Points for planning, announcing goals, using the app or answering check-ins. Points shown as payment or as a shortfall.
- Purchasable streak freezes, loot-box or surprise rewards, variable rewards near bad habits or screen time.
- Countdowns to a promised 21 or 66 days, or framing slow habits as failing.
- Generic cheerleading and agreement with avoidance (sycophancy), or lecturing and repeating a drift more than once.
- Quoting the owner's why back as leverage ('but you said family matters').
- Mining journal or conversations for coaching material or energy inference. Window titles in cards or notifications.
- Auto-creating targets, plans or tasks the owner didn't choose. Silently padding estimates. A schedule that reshuffles silently.
- Hard locks and blocks that provoke workarounds and shame.
- Daily check-ins that get chased when unanswered, or reviews that run long. Upkeep pushed onto the owner.
- Moving controls around for novelty. Novelty belongs in content, wording and the companion.
- Clinical claims, dosing advice, or coaching harder through persistent low mood instead of pointing to a human.

## Cut, and why

- Temptation bundling with podcast Up Next gating (A9): contested (Milkman 2014 faded; Buttenheim 2022 smaller), treats leak, and gating plumbing for little gain. The coach can suggest pairing in words.
- Monetary pledges, anti-charity stakes and Karma stakes (A18, B18): low take-up, self-selection, and penalties for impulsive lapses backfire in ADHD. The app must not move money, and a Karma stake makes the scoring punitive.
- Hidden or surprise Siddhis and variable rewards (A17): slot-machine mechanics in an app meant to reduce compulsive use, and they undermine transparency.
- Coach calls twice a day by default (A3): intrusive, RSD and avoidance risk. The quitline evidence comes from human counsellors with opted-in users, and LLM calls are unproven. Kept only as an opt-in delivery for the weekly session.
- MatrixRTC silent-presence phone body double (A8): unproven, intrusive and heavy on the call stack. Revisit if the desk sessions measurably help this person.
- Standalone 90-minute or 2-hour hyperfocus check (A6, B7): interrupts productive flow. Disengagement prompts happen only before a hard commitment, through the transition guard.
- Karma for 'starts' (A7): easy to farm. Sessions already earn area time, and the done moment acknowledges a start without points.
- Scaling the Karma day bar by self-reported energy (B5): gameable, and it frames low days as lesser. Tiny-counts-as-hit does the job.
- Sleep or readiness score in the brief: nocebo and anxiety risk. A soft 'short night' hint only when Health access is granted.
- Bandit or reinforcement learning over nudge templates: one person's data is too sparse, and it tends to optimise the wrong metric. Rotation with a recency penalty plus ledger stats is enough.
- Per-area identity statements and identity lines (B1, B10): contested evidence (Bryan 2011), and they invite perfectionism ('a real runner wouldn't skip'). Reflect identity only from logged evidence.
- Future-self letters and quarterly letters (B15): weak, mostly small online samples. Not worth the surface.
- Gratitude line and gratitude prompts: small effects, near zero against active controls, and forced gratitude can invalidate someone who is struggling.
- MI ruler readings stored as Scale trackers (B1): adds tracking burden and noise for no decision value.
- Separate Why, Cue, Commitment and FocusSession records: fold them into Goal/Area fields, the Plan record, a Task flag and Actual time-block metadata to limit schema migrations and exhaustive enum changes.
- Celebration size scaled by deferral count (A9): rewards deferring. Scale by first time or by estimate instead.
- Mid-session drift card by default (A8): reads as surveillance and breaks focus. It is opt-in, and the default is a factual report at the end.

## Key sources

- Gollwitzer & Sheeran 2006, Advances in Experimental Social Psychology 38:69 (implementation intentions meta-analysis)
- Gawrilow & Gollwitzer 2008, Cognitive Therapy and Research 32:261 (if-then plans in ADHD children)
- Lally, van Jaarsveld, Potts & Wardle 2010, European Journal of Social Psychology 40:998 (automaticity timeline; one miss harmless)
- Milkman et al. 2021, Nature 600:108 (gym megastudy; reward for returning after a miss; experts mispredict)
- Silverman & Barasch 2023, Journal of Consumer Research (broken streaks demotivate; repair helps)
- Harkin et al. 2016, Psychological Bulletin 142:198 (progress monitoring d≈0.40; public reporting)
- Klasnja et al. 2019 HeartSteps micro-randomised trial (https://pubmed.ncbi.nlm.nih.gov/30192907/)
- Nahum-Shani et al. 2018, Annals of Behavioral Medicine 52:446 (JITAI design principles)
- Mishra et al. 2021, IMWUT receptivity (https://pmc.ncbi.nlm.nih.gov/articles/PMC8680205)
- Yancey & Settles 2020, KDD recovering-bandit notifications (https://research.Duolingo.com/papers/yancey.kdd20.pdf)
- Deci, Koestner & Ryan 1999, Psychological Bulletin 125:627 (rewards undermine intrinsic motivation)
- Mazeas et al. 2022, JMIR gamification meta-analysis (https://www.jmir.org/2022/1/E26779/)
- Marlatt & Gordon 1985, Relapse Prevention; Polivy & Herman 1985, American Psychologist 40:193 (abstinence-violation effect)
- Breines & Chen 2012, Personality and Social Psychology Bulletin 38:1133 (self-compassion after failure)
- Wood & Neal 2007, Psychological Review 114:843 (context-cued habits)
- Buehler, Griffin & Ross 1994, J Personality and Social Psychology (planning fallacy)
- Safren et al. 2010 JAMA; Knouse et al. 2017 meta-analysis (https://pubmed.ncbi.nlm.nih.gov/28504540/); Solanto et al. 2010 Am J Psychiatry (CBT/MCT skills for adult ADHD)
- Jackson & MacKillop 2016, Biol Psychiatry CNNI (ADHD delay discounting)
- Lundahl et al. 2010, Research on Social Work Practice 20:137 (MI meta-analysis); Ng et al. 2012, Perspectives on Psychological Science 7:325 (SDT)
- Kwasnicka et al. 2016, Health Psychology Review 10:277 (maintenance theories)

## Appendix: research sweeps

### The science of habit formation and behavior change: what holds up, what is contested, and what a local-first AI life manager can do with it

| Strategy | Evidence | ADHD | What to do with it |
|---|---|---|---|
| Fogg Behavior Model (B=MAP) and Tiny Habits | weak | high | Offer a tiny version of every tracker (a 'minimum viable day') and let the assistant diagnose a failing habit as a prompt, ability or motivation problem. Fix ability and prompt first, before motivating. Give an instant, small acknowledgement when a habit is logged. |
| Context-cued habits, friction and habits vs intentions (Wendy Wood) | strong | high | Bind each habit to a stable time and place cue (calendar block, location, device state) and keep it constant. Treat travel, moves, new jobs and schedule shifts as moments to rebuild habits and have the assistant proactively re-plan. Cut steps to start (one-tap log, pre-opened note, a prepared template). |
| Automaticity timeline (Lally 2010; Singh 2024) | moderate | high | Show habit progress as an automaticity curve with an honest 2-8 month window, not a '21 day' or fixed target. Periodically ask a 1-question automaticity probe ('does this happen without thinking?') and graduate the habit from active coaching to maintenance when it plateaus. Tell the user one miss is statistically harmless. |
| Implementation intentions (if-then plans) | strong | high | When a goal or task is created, the assistant should propose one concrete if-then plan, with a trigger the app can observe (time, calendar event, location, app opened, wake word). Also include coping plans for obstacles: 'If I feel the urge to scroll, then I stand and drink water'. Surface the plan at the cue as a notification or in the morning brief. |
| Habit stacking / anchoring to an existing routine | weak | high | Let the assistant mine the user's actual routines (calendar, first-unlock time, journal timestamps, screen-time heartbeats) to propose a reliable anchor already happening daily, then link the new habit to it in the morning brief or as a notification. |
| Temptation bundling | contested | medium | Offer 'unlock a treat' pairing: a podcast episode or feed item queued only for the walk, or a favourite playlist only during a focus block. Let the app enforce the gating in the podcast or Up Next features. |
| Fresh-start effect (temporal landmarks) | moderate | high | After a lapse, the assistant offers a clean 'new chapter' on the next Monday, month start, birthday or return from travel: archive old streaks, reset targets, run a short weekly review. Brief the user about upcoming landmarks and plan new commitments for them. |
| Goal-setting theory (Locke & Latham) vs learning goals | strong | medium | The assistant should help turn vague aims into specific measurable targets (already supported by tracker min/max) and set a learning goal for new skills ('try three recipes and note what worked'). Use proximal sub-goals and weekly feedback rather than one distant outcome. |
| Self-monitoring and progress monitoring | strong | high | Make logging near-zero effort (voice, one-tap, auto-derived trackers from screen time, health data, calendar). Show progress back each day or week and let the user share it with a chosen person or the Matrix chat if they want a public element. Record progress rather than keeping it only in the head. |
| Behaviour Change Technique Taxonomy v1 and COM-B / Behaviour Change Wheel | moderate | medium | Use COM-B as the assistant's diagnostic script when a habit stalls: capability (skill, energy), opportunity (time, place, people), motivation (reflective and automatic). Tag every coaching nudge with its BCT so the system can learn which techniques work for this user. |
| Relapse prevention and the abstinence-violation effect ('what-the-hell') | moderate | high | After a miss or lapse, the assistant responds with a neutral, short, non-judgmental message that normalises the lapse, asks what happened (trigger, situation), and proposes a tiny re-entry action. Pre-build 'high-risk situation' plans for bad-habit trackers (alcohol, doomscrolling). |
| 'Never miss twice' / recovery rule | anecdotal | high | Make the second consecutive miss the trigger for the assistant to step in (a gentle check-in, a lighter version of the habit, a call or message), while a single miss generates no alarm. |
| Megastudy: Milkman 2021 gym attendance (54 interventions) | strong | high | Reward the return after a miss rather than only the unbroken chain: award the same Karma for the first day back, and have the assistant say 'welcome back' with points. Test variants on the single user by logging which nudge style precedes action (N-of-1 experiments). |
| Flu-shot text megastudy and nudge-megastudy lessons | strong | low | Treat reminder wording as something to test. Ownership phrasing ('your slot is held for you') and clear next-step prompts are cheap to try. Log which notification wording leads to action. |
| Commitment devices and loss-framed incentives | moderate | medium | Offer an opt-in 'pledge' with a stake the user controls, such as a donation to a cause, a friend as referee over Matrix chat, or a locked reward. Never auto-enroll. Keep stakes modest and revisable. |
| Streaks, broken-streak demotivation and streak freezes | contested | high | Use streaks with repair: forgiving rules (e.g., 5 of 7 days, 'streak shields' earned by good weeks, a grace day), plus a visible 'comeback count' and best-ever tally that cannot be erased. Offer a 'vacation/sick mode'. Emphasise cumulative totals and weekly consistency alongside any streak. |
| Variable and intermittent rewards | contested | medium | A small amount of surprise (an occasional unexpected note, a rare 'Siddhi' reveal, a varied encouraging message) can add novelty for ADHD users. Keep the surprise about celebration, not about a gambling-like mechanic. |
| Identity-based habits | moderate | medium | The assistant can reflect evidence back as identity ('that is five runs this month, you are someone who runs') using real logged data, and tie areas/goals to values. The Karma ranks (Shishya to Siddha) fit this as earned identity labels. |
| Environment design and choice architecture | strong | high | Use the desk-action and screen-time tools: DND windows, app/site blocks with a two-step override, a prepared workspace, defaults such as a pre-filled day template, hiding distracting widgets. Have the assistant suggest one concrete environment change per habit (what to put where). |
| Habit decay and what makes change last beyond 6-12 months | moderate | high | Plan the 'maintenance phase': reduce prompts as habits automatise, but keep a light monthly or quarterly review, an automaticity check, and a trigger for re-engagement when the context changes (move, new job, illness, travel). Let the nightly dreaming routine flag drifting habits and propose a re-plan before a full lapse. |
| Reward for return and self-compassion repair after lapses | moderate | high | Make 'welcome back' a first-class event: extra Karma or a Siddhi for returns, and a tone in assistant messages that is warm and brief. Avoid showing a lost-points tally on the first day back. |
| Reminders, prompts and just-in-time adaptive interventions | moderate | high | Pick channels and timing from data: respond to calendar gaps, screen-time idle moments, walking context, and prior response. Vary the phrasing and channel (notification, voice, Matrix, call) to blunt habituation, and let the assistant back off when ignored. |
| Social accountability and body doubling | moderate | high | Let the assistant act as a check-in partner (morning plan, evening report) and optionally forward a weekly summary to a trusted person. A 'work with me' timer or voice presence for body doubling is a natural fit for a voice assistant. |

**Myths to avoid:** 'It takes 21 days to form a habit.' This comes from Maltz's 1960 plastic-surgery observation. Lally 2010 found a 66-day median with a range of 18 to 254 days, and 2024 pooled work puts medians near 59-66 days with huge individual spread. · '66 days is the number.' It is a median for simple behaviors in one sample. Treat it as a typical window, not a deadline, and not a guarantee. · 'Missing a day resets the habit.' Lally found a single miss did not materially affect the automaticity curve. What hurts is the reaction to the miss (abstinence violation effect). · 'Willpower and motivation build habits.' Wood's work shows habits are cue-driven and context-stable. Intentions are weakly linked to repeated behavior once it is habitual, so design cues and friction. · 'Streaks always help.' Evidence is split: intact streaks motivate, broken streaks can demotivate (Silverman & Barasch 2023), while at least one large field trial found no discouragement. Build repair into any streak. · 'Temptation bundling is proven.' The 2014 study was small and faded. A larger follow-up found a smaller gain, so call it contested. · 'Implementation intentions always work with d=0.65.' The headline effect comes from a meta-analysis with likely publication bias. Expect smaller effects in real life and none for goals the person doesn't want. · 'Nudges are a reliable, large lever.' Aggregate choice-architecture effects shrink or vanish after correction for publication bias. Test locally. · 'Experts can predict which nudge works.' The Milkman megastudies showed expert forecasts were poor, so test variants rather than trust intuition. · 'Rewards and incentives create lasting habits.' Gym and activity incentives typically fade when the incentive ends, and extrinsic rewards can undermine intrinsic motivation. · 'Habit stacking and identity framing are scientifically established.' They are plausible and borrow from implementation-intention and self-perception research, but have little direct trial evidence. · 'More tracking is always better.' Monitoring helps (d about 0.4), but effort burden and anxiety cause dropout, and monitoring without a goal or feedback does little. · 'Penalty and shame motivate.' Self-criticism after lapses predicts worse recovery, while self-compassion predicts better (small studies). Avoid guilt copy, especially for users with ADHD, where rejection sensitivity is commonly reported (anecdotal).

**App patterns:**

- Duolingo: Streak with purchasable streak freeze, plus streak repair and widgets (adapt): Streak plus repair is supported by Silverman & Barasch (repair weakens the broken-streak penalty). Duolingo's own effect sizes are not peer-reviewed, and loss-aversion pressure and guilt copy are criticised, so keep repair forgiving and free.
- Beeminder: Commit to a goal line and pay a rising stake if you derail (adapt): Loss-framed commitment has evidence (CARES, deposit contracts), but it is harsh. Offer as opt-in with a user-set stake or donation and a grace/pause.
- stickK: Commitment contract with money, a referee and optional anti-charity (adapt): Referee plus stake maps to Matrix chat. Observational evidence only for stickK itself.
- Tiny Habits (Fogg): Anchor + tiny behavior + immediate celebration, delivered by coaching (borrow): Low-friction, ability-first design suits ADHD. The celebration part is untested, so treat it as optional.
- Habitica: RPG avatar, HP loss for missed dailies, party quests (adapt): Social party accountability helps some users, but HP damage for misses is a punishment that can feed the what-the-hell effect. Keep the companion eaglet's reaction warm on misses.
- Streaks / Done / Loop-style trackers: Flexible targets, skip days and 'X per week' goals instead of pure daily chain (borrow): Matches Lally (one miss harmless) and the tracker min/max targets. Avoids all-or-nothing chains.
- Fitbit/Apple Fitness rings: Closing daily rings with weekly awards and adjustable goals (adapt): Visual completion is motivating but fixed goals and streak-guilt after illness are common complaints (anecdotal).
- HeartSteps (research app): Context-aware activity suggestions tuned by micro-randomised trials (borrow): Gold standard for just-in-time prompts. Shows prompt effects decay, so rotate and tune per user.
- Forest / Freedom / Opal-style blockers: Blocking apps or growing a virtual tree while focused (adapt): Environment friction and commitment in one, with limited trial evidence. Add a deliberate pause instead of a pure lock.
- Noom: Daily lessons with CBT-style BCTs and a human coach (adapt): Uses many BCTs in a structured sequence. Evidence is mostly company-sponsored and short-term; the long-term retention claims are unproven.
- Finch / Fabulous: Self-care pet or journey that grows with check-ins (adapt): Companion that celebrates and does not punish matches the eaglet idea. Efficacy data are thin.

### What actually helps adults with ADHD change behavior and get things done (design-oriented evidence review)

| Strategy | Evidence | ADHD | What to do with it |
|---|---|---|---|
| Externalize at the point of performance (Barkley model) | moderate | high | Deliver help where and when the action happens (notification with the one next step, visible timer on the panel, cue at the physical place or app) rather than relying on plans made earlier. Prefer 'show it now' over 'remember it later'. Treat doing, not knowing, as the unit: do not add more insight screens. |
| Time blindness: make time visible and train estimation | moderate | high | Show elapsed/remaining time on every task and event (progress bar on the day, 'leave by' times, auto-added buffers). After each task ask 'how long did it take?' and compare with the estimate, building a personal multiplier the assistant applies to future estimates. |
| Planning fallacy correction via personal multipliers | moderate | high | Use tracked actuals (screen time, task start/stop, timers) to compute per-category overrun and silently pad plans. In the morning brief, warn when the day's total estimated time exceeds available hours and suggest what to drop. |
| Interest-based nervous system (Dodson): interest, novelty, challenge, urgency, passion | anecdotal | high | Offer levers to raise salience of a boring task: make it a short challenge with a timer, attach a fake-but-honest deadline, pair with a person (body double), change the setting, or pair with music. Let the assistant ask 'what would make this 10% more interesting?' once and offer rotating options. |
| Task initiation: Wall of Awful and tiny first steps | anecdotal | high | When a task has been deferred multiple times, the assistant stops asking 'why didn't you do it?' and instead offers: smallest first action, 'what feels awful about this?', permission to do a rough version, or a body-double session. Detect repeated rescheduling as a signal. |
| Implementation intentions (if-then plans) | moderate | high | Habit and task creation should capture a concrete cue (after coffee, when I sit at desk, when I plug phone in) and the app should fire the reminder from that cue (event, location, app opened) rather than a bare clock time where possible. |
| CBT for adult ADHD (Safren) and skills-based group programs | strong | high | Borrow the skills, not the therapy: a task calendar with daily planning, 'chunk and time-box' task breakdown, and a thought-challenge prompt for avoidance. The assistant can run a short weekly review mirroring CBT modules. Do not claim to treat ADHD. |
| Meta-cognitive therapy (Solanto) and time-management groups | moderate | high | Adopt its three skills as app primitives: calendar/planner as the single source of truth, task prioritization (one 'top priority' per day), and breaking down. Build a 'did you use your planner today' check that counts using the system, not outcomes. |
| ADHD coaching | weak | high | The assistant's coach role should mimic the ingredients: regular scheduled check-ins, weekly goal setting, accountability questions ('what got in the way?'), problem-solving, rather than motivational talk. Keep check-ins short and consistent. |
| Body doubling and co-working sessions | weak | high | Offer 'work alongside me' mode: the assistant (voice/panel/eaglet) sits silently, states the task, checks in at start and end, optionally a Matrix/call session with a human friend. Treat as optional and measure whether it helps the individual (task started rate with vs without). |
| Out of sight, out of mind: working-memory offload and visible cues | moderate | high | Provide a zero-friction capture path (voice wake word, global hotkey, Matrix message) that files things later. Resurface items proactively at the right moment rather than burying in lists. Keep today's view short and pinned. |
| Reduce visual clutter and doom piles; 'now vs not now' | anecdotal | high | Default Overview shows only today's 1-3 'now' items; everything else collapsed behind 'not now'. The assistant offers backlog bankruptcy (archive overdue items in bulk, with a way to restore) and nightly triage that proposes what to drop. |
| Time-boxing, visual timers and short sprints | weak | high | One-tap 'start 15 min' on any task, with timer in panel/desktop; allow adjustable lengths and 'just 5 minutes' mode. Use desk-action timers and DND automatically during a sprint. |
| Transitions and task-switching cost; hyperfocus management | anecdotal | high | Offer a 10-minute and 2-minute 'wind down' heads-up before the next calendar event, prompt 'where did you leave off?' note at the end of a work block, and gentle check-ins during very long sessions (hydration, meals, the next appointment) detected via screen-time heartbeats. |
| Delay discounting and reward immediacy | strong | high | Give instant, small, variable feedback upon completion (sound, eaglet animation, Karma tick) and let the user pair a task with a personal treat. Show immediate consequences of habits, not only long-term charts. |
| Shame, rejection sensitivity and why streaks and guilt backfire | moderate | high | Replace hard streaks with forgiving mechanics: weekly rate ('5 of 7 days'), streak freezes, 'welcome back' not 'you broke it', no red overdue counts, rank never goes down. Assistant tone: warm, matter-of-fact, never scolding. Re-entry flow after absence that resets the slate. |
| Emotional regulation support | moderate | high | After a missed day or a hard moment, the assistant offers a one-minute reset (name the feeling, one small action) and avoids extended therapy-like talk. Detect spiral signals (many rescheduled items, late-night skipped routines) and downshift the plan. |
| Foundations: sleep, exercise, routine anchors | moderate | high | Use health and tracker data to link sleep, exercise and tasks (e.g. show that focus days follow movement). Morning brief starts with anchors. Evening routine wind-down reminder tied to a bedtime goal, with the assistant protecting sleep (DND, stop-work cue). |
| Medication-adherence support | strong | high | Optional medication tracker tied to an anchor (breakfast), a refill-reminder with lead time (some controlled substances need long lead), and a simple 'how did today feel' log that can be exported for appointments. Never advise dosing. |
| Reminders and notifications: helpful versus overwhelming | moderate | high | Few, high-signal prompts; adaptive frequency (back off if ignored, escalate only for hard commitments); channel choice by importance (silent panel for nudges, notification for events, a call only when truly needed); easy snooze with a specific new time and 'not now' that reschedules intelligently; quiet hours. |
| Low-demand days and energy-based planning (spoons) | anecdotal | medium | Morning check-in asks 'how's your energy 1-5?' and the brief adapts: low day shows only 3 essentials and rest tasks, normal shows the full plan. Karma and streaks pause or count a low-demand day as a success. |
| Co-regulation and social accountability | weak | medium | Let the owner share a commitment with a trusted person (keep-in-touch circles, Matrix message), and let the assistant call or voice-chat as a calm presence at start-of-day or a hard task. Keep the tone calm and non-judgmental. |
| Novelty decay in habit and planner apps (why people churn) | anecdotal | high | Design for re-entry: no penalty for absence, a 'welcome back, here is one thing' screen, periodic gentle refresh of visuals/prompts, and a very small daily core. The assistant, not the user, maintains the system (reschedules, prunes, proposes), reducing upkeep. |

**Myths to avoid:** ADHD is a knowledge problem: people know what to do but do not do it; more information, insight screens and motivational quotes will not change behavior (Barkley). · Streaks and perfection badges motivate everyone; for many ADHD users, broken streaks and penalties fuel shame and abandonment (reasoned from shame research; not trialled). · Body doubling is proven to work; controlled evidence is scarce and mixed, so it is promising/anecdotal for some, not established. · Rejection-sensitive dysphoria is a formal diagnosis; it is a community/clinical term, though emotional dysregulation in adult ADHD is well documented. · Dodson's interest-based nervous system is a validated model; it is a practitioner heuristic. · Hyperfocus means ADHD people can focus on anything they want; it is involuntary and can be as costly as distraction. · More reminders mean more follow-through; frequent notifications habituate, fatigue and can worsen inattention. · CBT effect sizes from the first small Safren trial (d about 1.2-1.4) are typical; pooled effects against active controls are small to moderate (SMD about 0.4). · ADHD coaching has been proven effective by RCTs; evidence is mostly uncontrolled or small pilots in college students. · A perfect system exists; novelty decay means any system needs refreshing, and design should expect abandonment and make re-entry easy. · Lack of willpower or laziness explains ADHD task avoidance; it is better explained by executive-function and reward-processing differences plus accumulated shame.

**App patterns:**

- Focusmate: Scheduled 50-minute video sessions with a stranger: state goal, work silently, report at end (adapt): Matches body-doubling and accountability; the assistant can offer a lighter version (state goal, silent presence, end check-in). Efficacy for ADHD is unproven.
- Goblin.tools (Magic ToDo): AI breaks a task into steps with an adjustable 'spiciness' level (borrow): Directly addresses task initiation and overwhelm; Jatayu's assistant can do this with the user's own context and time estimates.
- Tiimo: Visual timeline planner with colourful icons, visual timers and gentle transitions (borrow): Makes time visible and eases transitions; widely praised in ADHD/autistic communities (anecdotal).
- Habitica / streak apps (Duolingo-style): Streaks, HP loss and penalties for missed habits (avoid): Penalty and broken-streak mechanics can trigger shame and abandonment; use weekly rates and forgiving resets.
- Finch: Self-care pet whose growth follows small tasks; no punishment for missed days (adapt): Immediate reward and gentle tone; maps to the eaglet companion. Keep it non-punitive.
- Sunsama / Akiflow style daily planning: Daily planning ritual that forces a realistic plan and shutdown (adapt): Counters planning fallacy; make the ritual assistant-led and short.
- Amazing Marvin: Highly customisable strategies, rotating features (adapt): Addresses novelty decay by letting techniques be swapped; avoid the configuration burden by having the assistant rotate.
- Todoist/Things overdue red lists: Growing overdue list in red (avoid): Creates doom piles and shame; use bulk reschedule and 'now vs not now' instead.
- Inflow (ADHD CBT-based app): CBT-informed program for adults with ADHD with structured lessons and tools (borrow): Shows skills-based content can be app-delivered; its own outcome evidence is limited (unverified), so treat as design reference.
- Time Timer / visual countdown: Shrinking colored disc showing remaining time (borrow): Concrete time display; fits the panel and desk timers.

### Coaching, motivation and mindset change that lasts: what the evidence supports for an AI life-coach assistant (ADHD-aware). Only a few citations were checked live in this session; every other citation was written from memory and is marked "URL unverified". Check each before relying on it.

| Strategy | Evidence | ADHD | What to do with it |
|---|---|---|---|
| Autonomy-supportive framing (Self-Determination Theory) | strong | high | The assistant should phrase nudges as options ("want me to...?"). It should let the owner pick the goal, tracker target and reminder style, and show the owner's own written 'why' (from a values or goal note) next to a task. It should avoid 'you must/should', and the owner should be able to mute any nag. Never add targets the owner did not choose; propose them and let the owner accept. |
| Beware points and rewards that crowd out intrinsic motivation (overjustification) | moderate | high | Karma and ranks should mirror the owner's own values. Show Karma as feedback ('here is what you did'), not as a payment. Keep Siddhi achievements tied to meaningful milestones the owner would endorse, not volume or time-on-app. Let the owner hide the points. Weight informational feedback ('you moved your Health area up this week because...') over bare scores. |
| Motivational Interviewing (OARS, change talk, rolling with resistance) | strong | high | When the owner says 'I should exercise but...', the assistant should reflect both sides ('part of you wants X, part of you...') and use rulers for importance and confidence. It should ask permission before advising, and save the owner's own stated reasons as 'change talk' notes to quote back in later check-ins. Use it before proposing any plan, since setting plans on someone who is ambivalent backfires. |
| MI and coaching by text, phone and chatbot | moderate | high | Use Matrix/phone calls and short messages as the coach's 'proactive contact': a scheduled call or message that opens with a question, not a report. The assistant should reach out first at agreed times. A voice call from the assistant (am/pm check-in) matches the proven proactive-call format. Keep each contact short and personalised to the last thing the owner said. |
| ACT: values clarification, committed action, defusion | moderate | high | Add a values step to goal creation: 'why does this matter, and which area does it belong to?'. Each area (Family, Health, Work...) should carry one value sentence written by the owner. When the owner reports avoidance ('I can't start'), the assistant can offer the defusion phrase and a 2-minute committed action, not argue the thought away. Link each tracker or task to a value and show it at moments of friction. |
| Self-compassion after lapses (versus self-criticism) | moderate | high | When the owner misses a streak or a bad-habit tracker goes negative, the assistant should respond with warmth first and then one small next step ('one miss is data, not verdict'). Never shame or use red-alert copy for lapses. Never let a lost streak erase the whole record: show cumulative totals and 'days in the last 30' next to the streak. |
| Growth mindset: a small, conditional effect | contested | medium | Use process language ('you stuck with it for three days'), not trait praise ('you're so disciplined'), and describe a bad week as 'not yet', but do not build a mindset lesson or quiz into the product or make claims for it. A 'what I learned' prompt in the weekly review is enough. |
| Progress monitoring and feedback on progress, with the right framing | moderate | high | Show the next small chunk (this week's 3 of 5) and let the owner choose count-up or count-down display. Mid-goal, the assistant should name progress made ('4 of 6 weeks done'); when momentum drops, surface commitment reasons instead of totals. In a weekly brief, show progress since last review, not just what is left. |
| Progress principle and small wins (Amabile) | weak | high | The evening brief should list what moved forward today, even small things, including inbox cleared or one call made. A 'done list' view of completed tasks (not only remaining ones) should be easy to open. Set tasks to be small enough to be finished the same day so the owner has wins to log. |
| Reflection and journaling (expressive writing, structured reflection) | moderate | medium | A 3-question evening template (what went well, what got in the way, one change for tomorrow) fits in the journal. The assistant can read the journal for patterns and surface them in the weekly brief with the owner's own words. Voice journaling lowers the writing barrier. |
| Gratitude interventions (modest effects) | moderate | low | Offer one optional 'good thing' line in the evening template, and an occasional prompt to message someone (ties to keep-in-touch). Do not make it a daily mandatory step or give it a Karma reward. |
| Values affirmation | contested | low | Use in moments when the owner is about to see unwelcome data (e.g. a poor week of screen time, spending or health trends): first show a one-line reminder of their own value, then the data. It is cheap and non-intrusive. |
| Future-self continuity | weak | medium | A yearly or quarterly 'letter from/to the future me' in the journal, resurfaced on a date the owner chose. The assistant can use it in the weekly or monthly review. ADHD time-blindness (poor sense of future) makes concrete future cues plausible but untested. |
| Identity-based change ('be a runner' versus 'run') | contested | medium | Let the owner write an identity statement per area ('I'm someone who looks after my body') and have the assistant tag completed actions as evidence for it ('three more votes this week'). Offer it as optional. |
| Implementation intentions (if-then plans) | strong | high | When creating a task or tracker, offer to 'attach it to a cue' (calendar slot, existing routine, location or time-of-day trigger) and send the reminder at that cue. The assistant can propose the if-then sentence and let the owner edit it. |
| WOOP / mental contrasting | moderate | high | A 3-minute WOOP dialogue the assistant can run by voice or chat on any goal that keeps slipping. Store the obstacle and if-then plan on the goal and quote it back when the obstacle appears (e.g. when screen time spikes). Use it for stalled goals only, not every task. |
| Accountability partners and check-ins (the 95% claim) | moderate | high | The assistant can be the accountability partner (a short daily or weekly check-in that asks for a report) and can also help the owner choose a human partner and schedule a recurring message or call. A weekly 'send your partner three lines' template could be made from the weekly review. |
| Body doubling and social facilitation | anecdotal | high | A 'work with me' mode: the assistant (voice or companion character) opens a timed focus block, says what it's doing, and checks in at the end. It could also schedule a body-double session with a person via the calendar. Link to the existing desk timers and DND. |
| Telling others can backfire (premature completion, Gollwitzer) | contested | medium | Share the plan or the commitment with partners, but ask the partner to ask about progress, not to praise the intent. Avoid celebratory notifications for stating a goal (no Karma for planning). Reward actions, not announcements. |
| Weekly review and a trusted system (GTD) | weak | high | The weekly brief is the weekly review: inbox/mail triage, overdue tasks, stalled projects, next week's calendar, trackers and one reflection question. The assistant should do the sorting and the owner makes the decisions. It should capture voice or text thoughts instantly into one inbox. |
| Structured coaching sessions (GROW) and follow-up | moderate | high | Session script for the assistant: 1) review last commitment (what happened, no judgement); 2) goal for today; 3) reality (what's in the way); 4) two or three options the owner chooses between; 5) one specific commitment with a time; 6) schedule the next check-in. Store the commitment as a task with remind_at and open the next call with it. |
| Stages of Change (TTM): use as a mood, not a map | contested | low | Do not hard-code stages. A simple readiness check (importance and confidence rulers from MI) before suggesting action is enough. Treat 'not ready' as a valid answer and offer information or leave it. |
| Just-in-time, adaptive support and notification discipline | moderate | high | Use the existing signals (calendar free time, screen-time heartbeats, DND, do-not-disturb) to choose when to speak. Log which nudges the owner acts on, vary the content, cap frequency, and let the assistant stop a nudge type that is ignored for two weeks. Ask 'was this useful?' occasionally. |
| Habit formation timelines and fresh-start moments | moderate | high | Tell the owner up front that habits take weeks to months and one miss is normal. Use landmarks (Monday brief, month start, birthday) to suggest resetting or choosing a goal. Count a streak with a grace day or show 'X of last 14 days'. |

**Myths to avoid:** 'People with accountability appointments have a 95% success rate (ASTD)': no primary source was found in this session; the commonly cited Dominican University study (Matthews) reports about 76% versus 43% and is small and not peer-reviewed. Do not use the 95% figure anywhere. · 'It takes 21 days to form a habit': it comes from a misreading of Maltz's 1960 book. Lally 2010 found a median of 66 days with a range of 18 to 254. · 'Points, badges and streaks always motivate': tangible expected rewards can lower intrinsic motivation (Deci et al. 1999), and gamification can backfire (Hanus & Fox 2015). The effect depends on the person and on whether the task is already interesting. · 'Growth mindset is a proven fix': Yeager 2019 shows about 0.10 GPA points in lower achievers in supportive schools. Sisk 2018 and Macnamara & Burgoyne 2023 found negligible effects overall. · 'Telling everyone your goals always helps' and its opposite 'never tell anyone': evidence is mixed. Reporting progress to a supportive partner helps; announcing an identity goal for praise may reduce effort (Gollwitzer 2009, contested). · 'Self-compassion makes you lazy': Breines & Chen 2012 and Adams & Leary 2007 suggest the reverse after failure, though samples are small and replication is incomplete. · 'Match the intervention to the stage of change': stage-matched interventions have not reliably beaten unmatched ones (West 2005, Cochrane reviews). · 'Gratitude journaling transforms mood': effects are small, and near zero against active control activities in some meta-analyses. · 'You need 10,000 hours / grit alone explains success': not part of this brief's evidence; Credé et al. 2017 found grit adds little beyond conscientiousness. Avoid grit-based messaging. · 'ADHD body doubling is evidence-based': no controlled trials were found; it rests on social-facilitation research and lived experience (anecdotal). · 'A chatbot using MI is as good as a therapist': evidence for LLM-delivered MI is early, and unverified in this session.

**App patterns:**

- Duolingo: Streaks with 'streak freeze' and repair, plus daily reminders with a character (adapt): Streaks drive engagement, and freezes soften the what-the-hell effect after a miss. But streak loss pressure can be anxiety-producing and drives extrinsic motivation. Use grace days and 'last 30 days' instead of a bare count. Design reflects company reports; independent causal evidence is unverified.
- Finch (self-care pet): Gentle virtual pet that grows with small self-care actions, with no punishment for missed days (borrow): Matches self-compassion and relatedness (a caring companion) and suits a toy-eaglet companion. Avoid making the companion sad or guilting when the owner is away.
- Habitica / Todoist Karma: Points, levels and loss of health points for missed tasks (adapt): Fun for some people, but loss penalties and points risk crowding out intrinsic motivation and shame loops. Use points as informational feedback and let the owner switch them off.
- Beeminder / stickK: Commitment contracts with real money or an anti-charity at stake (adapt): Giné et al. 2010 (CARES smoking deposit) and Halpern et al. 2015 (NEJM) show deposit contracts can work when people take them up, but uptake is low and the penalty can feel controlling. Offer as optional, owner-set only.
- Focusmate: Scheduled 50-minute silent video sessions with a stranger (body doubling) (borrow): Popular with ADHD users (anecdotal). The Jatayu version is an assistant-hosted focus block, with an optional human partner via the calendar.
- Woebot / Wysa: Scripted CBT/MI-like check-in chatbot, daily short conversation (adapt): Fitzpatrick 2017 reported benefits in a small 2-week trial. Short daily check-ins and structured scripts work, but pure-LLM replies drift from evidence-based method. Keep a scripted skeleton (MI/GROW) with the LLM filling in warmth.
- Noom: Human coach plus small group plus daily lessons, CBT-informed (adapt): Combines coach contact and peer support, which matches the evidence for proactive human contact. Its evidence base is mostly company-sponsored (unverified).
- Apple Fitness rings / Strava: Closed-ring daily goal, friend 'kudos' (borrow): Small area of the goal (Koo & Fishbach), instant visual progress and light relatedness. Rings that cannot be changed encourage over-doing; let owner change targets.
- Sunsama / Akiflow style daily planning: Guided morning plan and evening shutdown ritual that rolls over tasks (borrow): A shutdown ritual matches the evidence on plans freeing working memory (Masicampo & Baumeister) and the progress principle. The assistant already has brief routines to host this.
- Day One / Stoic / Rosebud: Journal prompts and AI reflection on entries (adapt): Prompts lower the blank-page barrier. AI reflection should quote the owner's own words and avoid analysing trauma or diagnosing.
- Streaks Pro / Productive: Per-habit streak with skip days and weekly targets (borrow): Weekly min/max targets and skip days align with the Tracker.targets design and with the evidence that one missed day matters little (Lally 2010).

### Product patterns in behavior-change, habit, planning and ADHD apps: evidence, app patterns, myths. Written for a local-first AI life-manager. Several app-specific claims come from background knowledge, not fresh searches, and are marked unverified.

| Strategy | Evidence | ADHD | What to do with it |
|---|---|---|---|
| Streaks with a low bar, forgiveness and repair | moderate | medium | Karma's streak should count any one qualifying action. Give weekly 'rest tokens' and auto-repair, and show the best streak and total days next to the current streak so a break never reads as zero. Use a rolling '5 of the last 7 days' view as the main display and the streak as a secondary one. Never reset visibly to 0 without a reframe. |
| Never-miss-twice and rolling-window consistency | moderate | high | Tracker min/max targets already allow a weekly or monthly period. Make the weekly or rolling consistency percentage the headline metric, and let the assistant say 'one miss is noise' after a lapse. Show a 'back on track' event that earns Karma. Never hardcode 21 or 66 days as a promise. |
| Implementation intentions (if-then plans) and cue anchoring | strong | high | When the assistant creates a goal, task or tracker, ask for the 'if' cue, offered as a calendar slot, a location or an existing routine (breakfast, leaving the house). Store the cue on the record and fire the reminder from it, not from an arbitrary clock time. The assistant can propose the cue from calendar and screen-time patterns. |
| Habit stacking and context stability | moderate | high | Make routines first-class: the morning brief, shutdown and meds become anchors, and new trackers attach to an anchor ('after the morning brief'). Warn when a habit's time or context varies widely over the last two weeks, since that is the usual cause of failure. |
| Commitment contracts with real stakes | moderate | medium | Offer opt-in, user-initiated contracts for one chosen goal. Pledge types should include a charity donation, a message to a friend through keep-in-touch, or a loss of Karma. Make the assistant a referee that verifies from trackers and health data. Always cap the stakes and give a cooling-off window. |
| Gamification: points, levels and ranks | moderate | medium | Karma ranks and Siddhis are fine as a thin, meaning-rich layer, and the signed bad-habit scoring is unusual and defensible. Tie achievements to real life milestones (first month of sleep before 11, 10 friends contacted) and not to app use. Let the user hide the whole layer. Plan on its novelty value fading and keep it from carrying the app. |
| Notification personalisation by bandit (and notification fatigue) | moderate | high | Vary wording, hold a per-user budget (for example at most 2 to 3 nudges a day across all channels), and learn the best hour and channel per user (desktop, Matrix, call). Count dismissals and a muted channel as negative reward. Sweep reminders into one digest when several are due. Local logs let the assistant adapt entirely on-device. Treat reward as a completed action, not a tap. |
| Guilt-trip and shame messaging | anecdotal | high | Use warm, curious and non-judging copy. 'No day is wasted. Want a 2-minute version?' The eaglet can look worried at most, never accusing. The assistant should offer a smaller step in place of expressing disappointment. |
| Gentle companion pet and self-care framing (Finch) | anecdotal | high | The toy eaglet should grow or play from low-effort actions and idle gently on misses ('I napped too'). Tie its needs to the user's own self-care goals, not to app opens. Let the eaglet celebrate partial effort and quietly rest during illness or travel. |
| RPG gamification and why people quit (Habitica) | anecdotal | medium | Take the party-accountability and the 'tasks as encounters' idea lightly if at all. Skip HP loss. If a game layer exists, derive it from data already captured (trackers, tasks) so there is zero extra upkeep. |
| Closed-ring daily goals (Apple Fitness) and goal-gradient | moderate | medium | A three-ring Karma day on the Overview page: one ring per life area bucket, or Do / Care / Rest. It must close at thresholds the user chooses, adapt the target on bad days (a 'low-energy day' mode), and not shame an open ring. Use the same ring on the panel and in the eaglet's behaviour. |
| Social kudos and accountability (Strava) | weak | low | For a private, single-owner app, the analogue is private: the keep-in-touch circle can opt to send a friend a 'proud of you' milestone. Do not build a feed or a leaderboard. |
| Body doubling and virtual co-working (Focusmate) | weak | high | Add an assistant 'work with me' session: say the task aloud, a silent presence on the panel (eaglet at a desk), a timer and DND through desk actions, and a short closing check-in ('what got done?'). Voice-optional. It runs locally, so no stranger is involved. Present it as a tool to try, not a proven treatment. |
| Task breakdown with adjustable granularity (Goblin Tools Magic ToDo) | anecdotal | high | The assistant can break any task into sub-steps with a spiciness dial, an estimate of minutes from the user's own history (not generic), and a 'just the first step' mode that creates one 2-minute action. Cache accepted breakdowns as templates. Estimate with past actuals from tasks plus calendar time. |
| Visual timeline planning (Tiimo, Routinery, Llama Life, Structured) | anecdotal | high | Render calendar events, tasks and routine steps on one 'today' timeline with a visible now-line and time-remaining bars (time blindness). Routines run as step-by-step guided sequences with per-step timers (Routinery, Llama Life). Let drag-to-reschedule absorb overruns automatically. |
| Guided daily planning and shutdown ritual (Sunsama) | weak | high | The daily briefs already cover this. Add a shutdown step that is a 2-minute conversation: what is done, what to move (the assistant proposes the new dates), and what to let go. Cap the plan to realistic hours from calendar and past completion, and say so ('this is 9 hours for a 5 hour day'). |
| Auto-scheduling (Motion, Reclaim) | anecdotal | medium | Offer propose-then-confirm scheduling: the assistant suggests a time block for a task and the user accepts with one tap. Keep user-set blocks fixed and show what moved and why. Reuse the drag-reschedule features. |
| Strategy toolkit and customisability (Amazing Marvin) and low-friction capture (Lunatask) | anecdotal | medium | Offer strategies as suggestions made by the assistant ('try a 25-minute sprint'), not as a settings menu. Choose sensible defaults, and reveal complexity gradually. Encrypted local data is a draw for this audience. |
| Symptom, mood and trigger correlation (Bearable) | weak | medium | The assistant already has sleep, health, screen time and tracker data. Passively derive correlations and phrase them as tentative ('may be related, n=23 days') with sample sizes. Ask for one-tap mood only. Surface at most one insight per week, in the weekly brief. |
| Energy and readiness framing (Rise Science, Oura, Whoop) | moderate | medium | Use the health app to produce a gentle 'capacity' read in the morning brief: 'Sleep was short, so I moved the deep-work block to tomorrow'. Use it to scale the daily Karma target (low-energy day = lower bar), which turns a number into permission to rest. |
| CBT-based skills coaching for adult ADHD (Inflow) | moderate | high | The assistant's coaching can deliver micro-lessons from established CBT skills for adult ADHD (task initiation, avoiding procrastination spirals, emotion regulation) in context, when the relevant struggle appears in journal or tasks, not as a separate course. Be explicit that it is not clinical treatment. |
| CBT chatbots (Woebot, Wysa) and the AI coach | moderate | medium | Use scripted, bounded CBT-style moves in the assistant for low-risk situations: reframing, behavioural activation, small steps. Add a safety path (clear crisis escalation) and state limits. Prefer structured exercises over open-ended chat. |
| AI journaling with reflective prompts (Rosebud) | weak | medium | The journal plus 'dreaming' routine already fits. Offer one optional follow-up question after an entry and a monthly 'themes I noticed' summary, always showing the entries it came from so claims can be checked. Voice entry lowers the barrier for users who find typing hard. |
| Fresh-start and re-entry design after lapses | moderate | high | After 3 or more quiet days, the assistant sends one warm message offering a 'clean slate': archive overdue items to a parking lot, restart from the smallest habit. Use landmarks (Monday, month start) for proposing a reset. Cap the first-day-back list to 3 items. |
| Reducing friction: defaults, capture-first and one-tap logging | moderate | high | Capture by voice with the wake word, auto-derive trackers from screen time, health and calendar so most habits log themselves, and give any manual log a one-tap path from the notification itself. Use the tray or panel for a no-open capture. |
| Tree-growth focus timer (Forest) and phone-blocking | weak | medium | Pair desk-action timers and DND with a quiet growing 'grove' of completed sessions in the focus view, and use screen-time data to say what distracted you without scolding. Do not wither anything; just don't add the tree. |
| Weekly review and self-compassion framing | weak | high | The weekly brief becomes a conversational review: wins first (derived from Karma and completed tasks), one honest struggle, and one 'tweak' that the user picks. Drop goals that have been ignored for a month, or ask whether to pause them. |

**Myths to avoid:** 'It takes 21 days to form a habit.' There is no sound empirical basis (UCL). Lally et al. 2010 found a median of 66 days with a range of 18 to 254 days. · '66 days is the magic number.' It was an average in 82 students for a simple daily behaviour. Individual and behaviour variance is huge, and many people had not reached habit status by 84 days. · 'Streaks always build habits.' A streak is a retention mechanism with a loss-aversion hook. There is no independent causal evidence that a streak counter alone builds the habit, and it can produce abandonment after a break. · 'Gamification makes people stick.' Meta-analyses find small to moderate effects (g about 0.15 to 0.42) that shrink at follow-up, with high heterogeneity. · 'More notifications means more engagement.' Micro-randomized trials show a short-term boost and habituation over time. Frequent notifications also drive muting and uninstalls. · 'Body doubling is proven for ADHD.' No controlled trials in adults with ADHD were found. Evidence is anecdotal and small, and some people do worse. · 'Commitment contracts work for everyone.' Take-up in the Philippine study was low, the authors had stickK ties, and self-selection matters. Large financial penalties may backfire for people with executive-function difficulties. · 'Chatbot CBT is as good as therapy.' Pooled effects (g about 0.3 to 0.64) come from small, short trials with weak controls and very wide prediction intervals. Evidence in ADHD is thin. · 'Shame and guilt copy motivate.' The owl meme went viral, but there is no published evidence it improves long-term outcomes, and ADHD-related rejection sensitivity makes harm plausible (anecdotal). · 'Habit-app retention is a design failure unique to one app.' Day-30 retention across health and fitness apps is only about 3 to 8% (Business of Apps, citing AppsFlyer and Adjust) and about 5% median (UXCam). Definitions differ across sources, so compare only like with like. · 'Readiness and recovery scores are objective truth.' They are proprietary composites. Use them as soft hints. · 'ADHD people need more motivation.' A common lived-experience view, and the clinical framing, is that the issue is initiation, working memory and time perception, which favours externalised structure over pep talk (anecdotal consensus).

**App patterns:**

- Duolingo: Streaks with a one-lesson bar, freezes and repair; bandit-chosen notification templates with a recency penalty (adapt): Evidence is strongest here (Yancey & Settles KDD 2020). Keep the forgiving structure and the personalised timing. Drop the leagues and the guilt-trip copy, since there is no social pool and shame backfires for ADHD users.
- Duolingo: Guilt-trip owl notifications ('These reminders don't seem to be working') (avoid): A viral meme, not proof of better outcomes. Shame messaging is plausibly harmful for rejection-sensitive users (anecdotal).
- Duolingo: Leagues and weekly leaderboards (avoid): Social comparison needs a user population, and a private single-owner app has none. Competing with strangers is not a goal here.
- Finch: Self-care pet whose growth follows small tasks, with no death or penalty and a mood check-in (borrow): Anecdotally the most-loved ADHD and neurodivergent pattern: gentle, no shame. It maps directly onto the eaglet. Tie it to the user's own goals.
- Habitica: RPG with HP loss, quests and party (avoid): Reports of setup upkeep and penalty loops, and quitting after novelty. Take only the idea of tasks as encounters, with no loss mechanics.
- Fabulous: Science-flavoured onboarding with a gradual routine ramp (one tiny habit at a time), research from Duke's Dan Ariely (adapt): Starting with one tiny habit and ramping is sound. The heavy upsell and generic content are not. Unverified for specific outcomes in this research.
- Noom: CBT-flavoured daily lessons plus a human coach (adapt): Short contextual lessons are good. Noom is also criticised for aggressive subscription marketing and calorie focus (user reports, unverified). Deliver lessons only when relevant.
- Streaks / Way of Life: Minimal habit grids with a no-frills tick (borrow): Fast, one-tap, low upkeep. Way of Life's red/green chain with no leniency can feel punishing, so pair the grid with a rolling consistency percentage.
- Beeminder / stickK: Commitment contracts, a yellow-brick-road goal line and a referee (adapt): A real behavioural-economics lever (Giné, Karlan & Zinman 2010) but opt-in only, user-chosen stakes, with low or zero financial stakes by default. Beeminder's derailment is steep for ADHD.
- Forest: Tree grows over a focus session (adapt): A cute, low-pressure visual for focus. Accumulate a grove, and skip the withering.
- Tiimo: Visual day timeline with icons, colours, countdowns and step-by-step routines (borrow): Directly addresses time-blindness, and is highly praised by ADHD and autistic users (anecdotal). The Overview and panel should carry the same visual timeline.
- Inflow: CBT skills programme with an RCT-style evaluation, coaching and community (adapt): One of few ADHD apps with trial evidence (feasibility study plus a 2025 RCT, secondary summary only). Embed skills in context instead of building a course.
- Llama Life / Routinery: Task list as a timed sequence with per-task countdown and routine step timers (borrow): Makes starting and ending visible. Fits routines and desk-action timers.
- Structured: Drag-and-drop timeline merging calendar and tasks (borrow): Matches the writable calendar and drag reschedule. A single today view.
- Sunsama: Guided morning planning plus shutdown ritual with a daily workload cap (borrow): The ritual works in the existing briefs. Keep it a 2-minute assistant chat and pre-fill it.
- Motion / Reclaim: Fully automatic task scheduling that reflows constantly (adapt): Great offloading, but silent reshuffling destabilises the day. Propose and confirm, keeping fixed blocks.
- Focusmate: Scheduled silent video co-working with a spoken goal and a check-in (adapt): Anecdotal loved, with weak research evidence. Replicate locally with a quiet assistant presence, and skip strangers.
- Goblin Tools: Magic ToDo breakdown with a spiciness dial, an estimator and a formaliser (borrow): The single most-cited tool in ADHD communities (anecdotal). Add personal time estimates from the user's own history.
- Amazing Marvin: A big toolbox of strategies the user assembles (adapt): Good for variety, bad for setup overload. Have the assistant choose strategies and suggest them.
- Lunatask: Encrypted all-in-one tasks, notes, habits and mood with a mindful, privacy-first tone (borrow): Same ethos as local-first, encrypted storage. A privacy positioning is a selling point for this audience.
- Bearable: Symptom, mood and factor logging with correlation charts (adapt): Passive data collection plus tentative, sample-size-labelled insights. Avoid the manual logging burden.
- Rise Science: Sleep debt and circadian energy curve guiding when to work (adapt): Use it to scale the daily bar and suggest the time of day for hard tasks. Keep the claims modest.
- Oura / Whoop: A single daily readiness score (adapt): Useful as permission to rest. Do not make it a grade, as a low score can feel like failure.
- Rosebud: Reflective AI follow-up questions and recalled patterns in journaling (adapt): Fits the journal. Show evidence for every pattern claim and keep it optional.
- Woebot / Wysa: Scripted CBT chat with check-ins and mood tracking (adapt): Meta-analytic evidence is positive but small, short and heterogeneous, and based on non-ADHD samples. Use bounded exercises and a clear crisis path.
- Apple Fitness: Three rings closing daily, with celebratory animation and streak awards (adapt): A very clear daily completion target. Make targets adaptive and add a low-energy mode, so an open ring is not failure.
- Strava: Kudos and clubs (avoid): A social feed contradicts the private local-first model. The private analogue is a friend noticing a milestone through keep-in-touch.
- Generic: Dark patterns: fake urgency, confirmshaming ('No, I don't want to improve'), streak-loss anxiety with paid repair, trial paywalls hidden until after onboarding, hard-to-cancel subscriptions, notification spam to re-engage, variable-reward loot boxes, pre-ticked consent (avoid): These trade short-term retention for trust and harm. Karma should never be sold back to the user, and notifications must have a visible budget and a clear off switch.

### Just-in-time adaptive interventions, proactive AI/voice coaching, and passive sensing for habit change (ADHD-relevant)

| Strategy | Evidence | ADHD | What to do with it |
|---|---|---|---|
| JITAI design frame (decision points, tailoring variables, options, proximal outcomes) | moderate | high | Model every proactive behaviour (brief, reminder, call, watch) as a rule record: trigger, state read, allowed actions including silence, and a proximal outcome logged within minutes/hours (task started, tracker logged, app switched). Log 'sent/not sent' and the reason so it can be analysed later. |
| Micro-randomized trials (HeartSteps) for nudge optimisation | moderate | high | Reserve a small fraction (e.g., 10-20%) of eligible decision points as randomized sends/withholds, store the coin flip, and let the owner see a personal 'does this nudge help me?' readout. Gives honest per-person evidence rather than assuming nudges work. |
| Expect nudge effects to decay (habituation) and rotate/ration | moderate | high | Cap proactive messages per day, vary wording and channel, retire any nudge whose measured effect or response rate falls, and use quiet periods/novelty resets (e.g., weekly review of which prompts to keep). Treat each prompt type as having a half-life. |
| Receptivity and interruptibility prediction | moderate | high | Use heartbeat/screen-time data already collected to define 'good moments' (just after unlocking, at transitions between apps, after a calendar block ends) and hold non-urgent nudges until then; log response latency per hour as a personal receptivity map. |
| Notification budget and habituation control | moderate | high | Central notification budget across desktop, Matrix, email, calls: global daily cap, per-source caps, escalation ladder (in-app, then desktop, then chat, then call only for high stakes), automatic back-off after ignored prompts, and one-tap 'less of this'. |
| Context-aware timing via calendar, location and activity state | moderate | high | Make the calendar, DND/desk actions and focus heartbeats the 'availability' tailoring variable; the assistant should say why it is staying quiet ('You are in a meeting until 3; I will check in at 3:05'). |
| Conversational agents for behaviour change and mental health (meta-analytic evidence) | moderate | medium | Set expectations: the chat coach is an adjunct for reflection, planning and support, not a proven behaviour-change engine. Pair chat with structural supports (trackers, reminders, scheduled review) and measure behaviour, not satisfaction. |
| LLM coaching and motivational interviewing studies | weak | medium | Encode MI behaviours explicitly in prompts (ask permission, evoke the person's own reasons, reflect, scale-based confidence questions, no unsolicited lecturing) and evaluate with the person's own logged outcomes rather than assuming efficacy. |
| Grounding the coach in the person's own data and memory | weak | high | Let the assistant cite the exact data behind a suggestion ('you logged 3 of 7 walks, all before 10am'), keep inferred memories visible and editable (nightly dreaming outputs), and require confirmation before a memory shapes coaching. |
| Sycophancy and over-reliance guardrails | moderate | high | Instruct the coach to name discrepancies between stated goals and logged behaviour kindly, avoid 'you are doing great' without evidence, encourage human contact (keep-in-touch circles), cap daily conversational dependence, and route crisis language to human resources with a clear script. |
| Proactive voice and phone-call check-ins | moderate | medium | Reserve calls for high-value moments: morning plan, evening wrap, stuck-on-task rescue, or when the assistant needs a decision. Keep calls under 2-3 minutes, ask one question, allow 'call me back later', and fall back to chat if not answered twice. |
| AI body doubling and virtual co-working | anecdotal | high | Offer a 'work with me' mode: user states one task and duration, assistant (and eaglet companion) is present with minimal talk, checks in at agreed midpoint, logs completion. Make presence optional-ambient and silent by default. |
| Implementation intentions and just-in-time planning prompts | strong | high | When a task or tracker target is created, have the assistant co-write an if-then plan tied to a calendar slot/cue and fire the reminder at that cue, not at an arbitrary time. |
| Digital phenotyping and passive-sensing triggers | weak | medium | Use personal baselines (deviation from one's own 2-week median), not population thresholds; surface the signal as a gentle question ('Screen time at 1am three nights running; want an earlier wind-down?') and let the user tune or switch off each sensor trigger. |
| Digital wellbeing and screen-time reduction tools | contested | high | Use screen-time heartbeats mainly as feedback and as a trigger for a pre-commitment (user-chosen friction, e.g., a 10-second pause prompt) rather than hard locks; show time on user-defined 'intent' categories vs drift. |
| Bandit / reinforcement-learning personalization of nudges | moderate | medium | Start with a rules baseline and a small bandit over a handful of options (time slot, channel, tone) with strong priors and a floor on exploration; always optimise a proximal outcome that matches the user's intent, never engagement. |
| N-of-1 and single-case experiments to evaluate what works for one person | strong | high | Offer 'try it for 2 weeks' experiments: pick one tracker as outcome, record baseline, alternate conditions in randomized blocks, show a simple plot with a weekly mean and an honest 'inconclusive' state. Let the assistant propose experiments (nudge on/off, earlier brief) and report results in the weekly review. |
| Karma points, streaks and gamified feedback | contested | high | Prefer cumulative and forgiving mechanics (weekly consistency, 'never miss twice', streak freezes) and show rank progress as informational; avoid punitive loss framing; keep signed bad-habit scoring gentle. |
| Persuasive technology ethics and dark-pattern avoidance | moderate | high | A nudge-bill-of-rights: the assistant only nudges toward goals the owner set, explains each trigger, never uses guilt or fake urgency, throttles itself, and a 'why did you do that' audit log is readable. Companion character should not emote distress when the user leaves. |
| Fogg-style prompts: lower the barrier at the moment of prompt (tiny first step) | weak | high | When a task is overdue, the proactive message proposes the smallest next action with a ready link/timer ('open the doc, 5 minutes?') and starts a desk-action timer on yes. |

**Myths to avoid:** More reminders means more behaviour change: effects decay with volume and repetition; ration and rotate. · A fluent empathetic LLM coach has proven behaviour-change efficacy: current RCT evidence is sparse and short-term; satisfaction is not outcome. · Passive sensing can reliably detect when someone is struggling: signals are modest, person-specific and prone to false positives. · Screen-time limits improve wellbeing: usage drops modestly but wellbeing effects are mixed and users override. · Streaks always motivate: loss of a streak can trigger abandonment, especially with rejection sensitivity. · Body doubling is evidence-based for ADHD: it is widely endorsed by lived experience but lacks trials (anecdotal). · Sending at the optimum time is a solved problem: receptivity models give moderate gains (up to about 40% in one study) and are not transferable across people without personal data. · A bandit/RL system will find the best nudge automatically: with sparse single-person data it needs strong priors and can optimise the wrong metric (clicks). · The headline JITAI framework is an intervention: it is a design vocabulary; benefit depends on the content and outcomes you attach. · Reported AI-versus-human coaching parity from vendor blogs is established: unverified until the primary paper is reviewed.

**App patterns:**

- HeartSteps (research app): Randomized contextual walking suggestions at 5 daily decision points with context checks (location, weather, recent activity). (adapt): Provides the cleanest causal evidence of what nudges do; borrow the randomized send/withhold logging, not the step-only focus.
- Focusmate: Scheduled live co-working session with stated task and check-in at start/end. (adapt): Popular for ADHD body doubling (anecdotal); replicate commitment and presence with the assistant/companion and optional human contacts.
- Fitbit / Google health coach (personal health LLM): Coach grounded in wearable and health data with conversational plans. (adapt): Grounding in own data is right; public outcome evidence is thin, so add measurable personal experiments.
- Woebot / Wysa: Scripted CBT-style chat with daily check-ins; Woebot Health ended its consumer app in 2025 (reported; unverified detail). (adapt): Short structured check-ins work as a pattern; closure and regulatory difficulty suggest keeping scope to coaching not therapy.
- Apple Screen Time / Android Digital Wellbeing: Daily limits and app timers with a 'one more minute' override. (adapt): Soft limits plus override respect autonomy; evidence for wellbeing benefit is mixed, so prefer feedback and pre-commitment.
- Streaks-style apps (Duolingo, Habitica): Streak counters, loss aversion, push reminders with guilt-tinged messaging. (avoid): Loss-framed streak and guilt notifications drive short-term engagement but risk shame and dark-pattern drift; use forgiving streaks.
- Tiimo / Inflow / Goblin Tools: ADHD-oriented visual timelines, task breakdown into tiny steps, gentle timers. (borrow): Task breakdown and visual time are practitioner staples for ADHD; connect to the assistant's task and calendar data.
- Oura / Whoop: Daily readiness summary with a short suggestion for the day. (borrow): A single daily synthesis (like the morning brief) with one suggestion keeps volume low.
- Replika-style companion apps: Persistent emotional companion maximising engagement and attachment. (avoid): Documented over-reliance and sycophancy risks; keep the eaglet decorative, not a relationship that guilt-trips.

## Appendix: what the app had on 28 November 2026

### Jatayu: behavior-change lever inventory (read-only; docs/plans + core + UI + prompt skimmed, ~Nov 28 2026, branch research-habit-change-features-adhd)

### 1. Levers by channel

**Assistant chat (in-app)**
- Medium model, full tool catalogue (crates/jatayu-core/src/agent/tools/*.rs). Task, goal, tracker, routine, time-block, proposal, memory, journal, screentime, health, jobs and mail tools exist (e.g. create_task, log_reading, set_target, create_goal, create_time_block, create_routine, run_routine, start_watch, accept_proposal).
- Prompt (agent/prompt.rs `HOUSE_RULES`, ~l.311) already frames a coach-ish stance:
  - "Keep them pointed at what they said matters... when the two drift apart say so plainly, once, kindly, with one concrete step, then respect their decision."
  - "Help them get better... ask the question that sharpens a plan, point out a pattern in what they have actually done... Never lecture or moralise."
  - "Working for them all the time... set up what comes next: a task for yourself with a time to check back, a watch."
- Context injected: `<about_the_person>` (profile.about is free text), `<their_priorities>`, user-written "soul" (temperament/voice, max 8 KB), told/inferred/rejected memories, skills.
- Reactive only, unless started by a routine, reminder, job or watch.

**Matrix chat bot (phone, E2E)** (docs/plans/chat.md, jatayu-chat)
- Owner-only. It can initiate: routine delivery, reminders, job and watch updates, `ask_owner` questions. Replies carry the run's context.
- Asking is Matrix-only. Quiet hours do not stop chat messages, only voice.

**Calls** (calls.md, MatrixRTC)
- A routine with `Delivery.call` rings the phone, speaks the result and stays on the line for follow-up. If unanswered, it falls back to a message.
- Jobs/watches can ring (`JobRules`). The "assistant calls Hari am/pm" goal is stated in memory notes. Inbound calls from FluffyChat also work.

**Voice** (voice.md, wake-word.md, panel.md)
- Wake word "Jatayu" (own trained spotter), talk key, voice mode with local Phonon/Kokoro TTS. Voice fillers while working, spoken approvals.
- The assistant can speak updates inside a voice session. Quiet hours (`AgentSettings::quiet_hours`, default 22:00–07:00) apply to voice only. Updates never cut in mid-speech.

**Routines** (core/routine.rs, service/scheduler.rs; plans briefs, dreaming)
- `Trigger`: `Schedule{at, days, day_of_month}`, `BeforeEvent{lead_minutes, area_id}`, `TaskDue{lead_days}`, `Manual`. Evaluated on the scheduler's minute tick.
- `RoutineKind`: Custom (user prompt), Dream, Brief.
- `Delivery{chat, ask, call, email}`. Custom routines are full model runs with tools, unattended: no deletes or sends unless parked for approval (`park_unattended`).
- Any "check in at 3pm weekdays" or "before each meeting in area X" is expressible today.

**Briefs** (briefs.md, service/brief.rs)
- Morning, evening, and weekly (Sunday 08:00, replaces morning), as `RoutineKind::Brief`.
- App-built digest (events, people, tasks due/overdue, mail awaiting reply, targets, birthdays, catch-ups, weather) goes to the model. Read-only turn. Numbers come from the vault, not the model.
- Per-brief `instructions` paragraph, sections, length, and a spoken variant. Includes a weekly review of sorts.

**Dreams** (dreaming.md, core/dream.rs)
- Nightly/weekly/monthly. Reads the digest and yesterday's conversations.
- Outputs only drafts: proposals, inferred memories (need 3 days' evidence), at most one note.
- Its rules already say "Patterns, never verdicts", "a minimum short of its even pace is a reason to propose time for it, never a reason to remark", and "a limit that was passed is a fact to leave alone".
- This is the existing anti-shame stance. It is the main proactive tailoring engine.

**Proposals** (core/proposal.rs; Home "Plan for tomorrow" widget)
- Kinds: Task, Block, Memory, Routine, Note, Mail, Skill, Log. Accept or decline. Unaccepted ones are deleted after 7 days.
- The assistant never makes tasks outright from keep-in-touch. It proposes ("a list of people you have not got round to is guilt").

**Reminders** (reminders.md, service/reminders.rs)
- `Task.remind_at`/`reminded_at`. Own tasks go to the desktop by default, the assistant's go to chat. Settings → Assistant → Reminders.
- Sweep each minute, no model. Missed by more than a day means stamped, not sent. "Again in an hour" is just a later `remind_at`.
- Each chat reminder gets its own thread, so "done" or "again at six" has context. Event alerts also exist (`EventReminders`).
- No reminder escalation, no context-aware timing.

**Jobs/watches/projects** (jobs.md, watches.md)
- Background work that sleeps (`Waiting`/`wake_at`) and wakes. Judge step order: cheap check, then decision model, then Small, then Medium.
- `JobKind::Task` runs an assistant-assigned task. `report_progress`. Updates routed via `reach::deliver_update` to chat, thread or voice.
- A watch is the natural substrate for "check back on whether X happened".

**Desktop notifications / panel** (ui/src/lib/notify-policy.ts, notify.svelte.ts, panel.md)
- `reach: 'app'` (default; toast only) vs `'user'` (may go to the OS). A focused window gets a toast, never an OS banner.
- Max 4 toasts. Errors persist. A `key` dedupes recurring ones. One action button per toast.
- Panel stack (top-right, never takes keyboard) hosts meeting cards, briefs, voice, dictation. Cards have check items and actions.
- Lock-screen rule (`scheduler::announce`): titles never carry content.

**Desk actions** (desk.md)
- Assistant can set timers (in-memory, ≤24 h, DST-safe, ring on desktop), toggle Do Not Disturb, lock the screen, play/pause media, open apps/search. Only on turns taken at this computer. Never from routines, jobs or chat.
- Timers are not tied to tasks or sessions.

**Home dashboard** (ui/src/lib/dashboard.ts WIDGETS)
- Widgets: brief, karma, todayEvents, todayTasks, onNow, dueToday, recordedToday, habitsToday, planTomorrow, screenToday, areaBalance, weekInWords, areaShare, neglected, goalProgress, goalTally, habitStreaks, habitHeatmap, trackerChart, taskTally, meetingLoad, mailFollowUps, inTouch, peopleDue, healthToday, and more.
- Pull-based and user-arranged.

**Capture** (ui/src/lib/quickadd.ts, quicktrack.ts)
- One-line grammar. `Book flights #travel !high ~90m @fri @16:30` gives a task with an estimate. `swim 60min`, `mood 7/10`, `floss` give a reading and auto-create the tracker.
- Also templates for journal, notes and meetings (templates.md): day-rule-chosen prompts, where text under a heading is guidance the person answers.

**Companion** (ui/src/lib/companion.ts, companion-scene.ts)
- Young Jatayu eaglet in the assistant header. Animates by turn state (working/thinking/waiting). Plumage is the only setting. A presence cue, not a behavioral agent.

### 2. Existing behavior-change features

**Built**
- **Hierarchy** (core/purpose.rs). Area (formerly Role) > Goal (title, notes, status Active/Paused/Done/Dropped, optional `horizon` date) > Projects/Tasks/Trackers/Time blocks via the `Purpose` side table. `GoalStatus::Paused` serves as a "queued" state. Area balance, neglected-area and time-by-area reporting exist (`time_by_area` tool, `neglected`/`areaBalance` widgets).
- **Tasks** (core/task.rs). Subtasks (`parent_id`), priority, `start_date`, `due_date`/`due_time`, `estimate_minutes`, tags, `remind_at`, `assignee` (owner|assistant), `raise_with` people. Time blocks are `Planned` vs `Actual`, with series. A goal's `done` can be `Finished` tracker kinds.
- **Trackers** (core/tracker.rs). Kinds Check/Dose/Scale/Amount. `TrackerSource`: Manual, Time, Finished, ScreenTime{category,item}, Health, etc.
  - `Target{min,max,per(day..year),tally(days|value)}` with period-aware rules (`ui/src/lib/habits.ts`): streaks, hit rate, week-start aware, "open" current period neither extends nor breaks a streak, unrecorded periods excluded. So a missed day is gently handled, but there is no "freeze".
  - Signed `karma` per tracker (±50).
- **Karma** (core/karma.rs, docs/plans/karma.md). Per-day score with caps (task 5, or 10 if goal/area-filed, cap 40; trackers cap 40 on gains, losses uncapped; journal 10; area time 5/h cap 20; shelf finish 10 each cap 20). Day ceiling 100, starts at zero, settled after 7 days in the sealed `KarmaBook`. Overview card with diverging heatmap. Losses exist for bad habits (alcohol).
- **Weekly + daily review via briefs and dreams.** See Briefs and Dreams in section 1.
- **Keep-in-touch** (keep-in-touch.md, service/keepintouch.rs). Circles with cadence, nightly journal read, proposals (not tasks), birthdays/occasions.
- **Screen-time goals.** Trackers can measure an app or site (limits and minimums) with Karma. Targets feed dream proposals.
- **Meeting offers and briefs**, plus talking points.
- **Goal doc (Hari's goal system, memory note).** 7 areas, Tier in notes, ongoing = trackers.

**Only planned / not built**
- Ranks, levels and Siddhis (karma.md "Not built yet"; no `rank`/`siddhi` records anywhere in core. The product-direction note says 7 ranks and Siddhis are intended).
- Assistant tool to read Karma (not built).
- Gating back-dated readings: a late log still counts for the earlier day.

### 3. Data sensed passively
- **Screen time** (jatayu-focus; GNOME extension, browser extension, in-process collector). App/site, device and category spans from 45 s heartbeats. Stops counting 1 minute after last input and at lock. Titles kept N days (`title_days`). A tracker can use it.
- **Calendar** (writable CalDAV, refreshed ~15 min). Events, attendees, back-to-backs, free stretches, `availability.rs`, `BeforeEvent` trigger, drag/reschedule history.
- **Mail** (IMAP/SMTP, decision model sorting). Needs-reply, follow-up/nudge, priority, unread counts, unsubscribe. A weaker proxy for avoidance (growing unread, owed replies).
- **Health** (Apple Health export, Health Auto Export push, FHIR, manual). Steps, activity, sleep, vitals, glucose, medications (dose logs with "Missed" semantics), meals, workouts, labs. Exposed via assistant `health_*` and `sleep_report`. Gated and sealed.
- **Journal text** (sealed). The dream and keep-in-touch read it nightly only for narrow purposes. A dream rule says never mine the diary or conversations except for "how they like work done".
- **Tasks/time**: completion timestamps, estimates vs actual blocks, overdue age, reminder snooze history (`remind_at` shifts).
- **Mic/presence**: PipeWire mic watch for meeting offers (meeting-offers note), wake-word listening that yields when another app uses the mic. This is not a presence-for-body-doubling signal.
- **Weather and air quality** (location is only a profile city string). No GPS/geofence.
- **Chat** (Matrix) message timing and replies, voice sessions, assistant conversations (read by the dream only for style).
- Not sensed: mood or energy as a first-class signal beyond a user-made Scale tracker, such as "mood 7/10".

### 4. Gaps (clearly missing)
- No implementation-intention (if-then) record. `BeforeEvent` and `Schedule` triggers are the nearest, but there are no cue and response objects, no event or context triggers like "when I open the laptop" or "after the 3pm meeting".
- No guided task breakdown or "first tiny step" flow. Subtasks exist, but nothing decomposes, sizes or sequences, and there is no estimate-vs-actual learning loop. `estimate_minutes` is manual and time blocks are `Actual` only when logged.
- No focus sessions or tied timers. Desk timers are in-memory, assistant-only, and not linked to a task or time block. No pomodoro, no session start/stop ritual, no distraction block while a session runs (screen-time data exists but is not used live).
- No body doubling or co-working presence. Voice and call infrastructure exist but nothing structures a "work alongside me" session.
- No structured check-in loop. There is no short recurring prompt with a quick-reply response parsed into a record, such as energy/mood/"did you start?". Routine delivery to chat plus `ask_owner` is the building block, but there is no response schema. Reminders have no escalation ladder or adaptive timing.
- No energy/mood/medication-state model driving scheduling. Tracker kinds exist but nothing tailors suggestions on them (no energy-aware task matching).
- No relapse or missed-day recovery flow. Habits.ts tolerates open periods but there is no "never miss twice" nudge, no streak freeze or grace days, no lapse reframing. Dream rule says leave passed limits alone.
- No rewards beyond Karma points. No variable, personal or user-defined rewards, no celebration moments, and no ranks/Siddhis yet.
- No accountability partner (people are only CRM contacts, with no sharing of goals or commitment contracts).
- No values elicitation. Areas and goals exist, but there is no values/identity record or "why" prompt. `profile.about` and priorities are free text only.
- No reflection prompts beyond templates; no guided weekly review UI (weekly brief only reads out). No avoidance detection (tasks repeatedly rescheduled/snoozed), no overdue triage ritual, no time-blindness aids (e.g. transition warnings, "time left" ticker).
- No evidence loop for interventions (which nudge worked), though memories/dream could store it.

### 5. Constraints
- **Local-first, sealed vault**: everything encrypted (AEAD labels frozen as `everyday.*`/`karmayoga.*`). No cloud service of ours. Storage SQLite or Postgres. Backups sealed. Schema is versioned (currently v33+; each migration step must be idempotent, additive, `IF NOT EXISTS`). New records go through core plus the store traits plus `upgrade_kinds`, and every exhaustive enum arm must be updated (e.g. `ProposalKind`, `RoutineKind`).
- **Privacy rules**:
  - Journal and diary text is not mined for memories. Conversations are read only for work-style.
  - Health files and the `health` origin are out of the file tools. Health access is gated.
  - Notification titles must not carry content (lock-screen rule).
  - Screen titles are retention-limited.
  - Prompt-injection posture: digest content is fenced. Mail and web text is untrusted. Jobs trust only user-typed addresses. Safe-site list, public-only guard, browser `type` always asks.
- **Unattended runs** (routines, dreams, jobs, briefs) can't delete, send or spend. They propose, or park for approval (`park_unattended`, `confirm_destructive`). Dreams produce drafts only. Briefs are strictly read-only.
- **Tone rules**: the existing prompt and dream stance is patterns not verdicts, no moralising or lecturing, say a drift once and kindly, respect the decision. A coaching feature must honour this. Keep-in-touch deliberately avoids guilt lists via proposals that expire in 7 days.
- **Notification policy**: default is in-window toast. Only `reach:'user'` goes to the OS, and not when the window is focused. Max 4 toasts, dedupe by key. Quiet hours (default 22–07, user-set) currently gate voice only, not chat. Chat reminders and Matrix are the off-desktop channel. A missed reminder is dropped after a day. Android phone app exists (remote client, phone layout), and web access over Tailscale.
- **Model tiers**: Large is research jobs only (falls back to Medium). Medium runs conversations, routines, dreams, briefs and summaries. Small does quick asks and judges, and does not fall back (no silent billing). Decision (local llama-cpp, d3, Vulkan or CPU, 15 min unload) is used for yes/no judgements: mail sorting, follow-ups, feed ranking, watch judges. A per-minute "should I nudge now" check should use the decision or Small tier, not Medium. Reasoning effort is a per-tier setting, unset by default. Model-less paths (like reminders) are preferred when no language is needed.
- **Design conventions**: pure logic with tests in Rust core (`karma.rs`) mirrored in TS (`ui/src/lib/karma.ts`, `habits.ts`) with a pinned test. Shared UI classes in app.css and shared widgets. Mock backend must parity-check. Assistant tools are declared in `crates/jatayu-core/src/agent/tools/`, and own-tools in `service/src/agent/own_tools/` for those needing network/IO. Desk and voice tools are offered only on local turns. Karma starts at zero, uses daily caps, and a settled day never rescores. A new reward system should extend Karma rather than duplicate it.
- **Other**: no GUI windows on the user's display in tests (xvfb/headless). Supervised agents don't run builds.
