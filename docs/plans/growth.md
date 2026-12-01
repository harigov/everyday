# Feedback: the assistant as mentor

> Written 30 November 2026. Hari asked for mentoring on top of summaries and
> action items: feedback that helps them improve a little every day, drawn
> from their mail, meetings, reading and the rest of what Jatayu holds --
> never overwhelming, always deeply thoughtful. This is the design and the
> build contract.

## What it is

The assistant already plays chief of staff, coach and mentor at once (the
playbook in `jatayu_core::agent::proactive::prompts`). What it lacked was the
mentor's body: somewhere to keep feedback, rules for how often it may come,
the facts to ground it in, and places to show it where it matters. It is part
of the assistant's job, not a second character: no module, table, settings
page or routine of its own, and no "coach" or "mentor" anywhere the person
reads. They see **feedback**, **one thing to try** and **what you're working
on**.

### The shape of one note

Evidence, then one small experiment, asked rather than told:

> Your last five replies to Sam ran about three times longer than his
> messages, most of it background he already had. *Try three lines in your
> next reply: the answer, the ask, the date.*

Every note has a theme ("concise replies"), a source (mail, meetings,
reading, people, habits, time, journal, health, or what they told the
assistant), and optionally what it is about -- a person, a meeting, a story --
so it can be shown at the moment it matters.

### Where it comes from

| Source | What the code gathers | What the model may notice |
|---|---|---|
| Mail (their sent replies) | Per correspondent: replies, median words theirs vs yours, median hours to reply, same-day share; four recent replies beside what they answered | Length, tone, clarity, slow replies to people who matter, promises made |
| Meetings (transcripts) | Per meeting: their share of the words, questions asked by them and by others, longest stretch talking alone; the note's decisions and next steps; meetings coming up with the same people | Talking more than listening, decisions without an owner, a prep note before the next meeting |
| Reading (Feed, Library) | The last three days' finished or kept stories and episodes, with a short summary | One idea connected to something they are working on |
| People | Contacts past the catch-up their circle asks for | Drift, never a verdict on a relationship |
| Habits and goals | Already in the dream's digest | Gaps between what they said matters and what they did |
| Time | Screen time by application and category, yesterday and the week | Hours going somewhere other than their priorities |
| Journal | Only when they turn it on | Patterns they could see themselves (energy after late nights), never what they confided |
| Health | Only when they turn it on | Health trackers beside the rest |

Money is not a source: no dream ever reads it.

### How it is given

- **At most one a day** (the person can choose *a few a week*, *weekly* or
  *off*). The cadence is a ceiling enforced in code; the model is told that
  most days need nothing.
- **The nightly dream chooses it** (`offer_feedback`, written for real like
  the picture), with what it is about and when to look back.
- **Shown** on the Home card *One thing to try* (with *I'll try it* / *Not for
  me*), in the morning brief's *One thing to try* section, beside a reply to
  the person it is about, on a meeting brief with them, and on the meeting's
  own note. A meeting note also carries a private *For you* line: their share
  of the talk, the questions they asked, their longest stretch -- a mirror, no
  judgement.
- **Closing the loop.** *I'll try it* sets a look back (seven days unless the
  assistant says otherwise). When it is due the card asks *How did it go?*
  (*It helped* / *Not really* / *Still trying*), and the nightly dream looks at
  the evidence since and settles it (`settle_feedback`) with what it found.
- **Dropped themes.** A theme turned down twice in ninety days -- not for
  them, ignored for seven days, or no help -- is refused by code until the
  window passes.
- **The week and the month.** The weekly dream chooses one theme for the
  week (`set_week_theme`); the monthly dream writes a short review of the
  month's feedback and what changed (`write_month_review`). Both show in
  About you; the week's theme also in the weekly brief.
- **What they are working on.** Up to five lines in their own words, in About
  you, or told to the assistant in conversation (`set_growth_focus`, only
  from what they just said). Feedback that serves a focus says so.

### Never

Grades, scores, streak guilt, comparisons with anyone, interrupting focused
work, feedback on character instead of on what was done, quoting their words
back as leverage, anything from the journal or health without their say-so,
anything at all while feedback is off. Every note carries its evidence, so a
wrong one shows why it was wrong.

## Where it lives

- `jatayu_core::agent::growth` -- the records (`Growth` in
  `AssistantBook.growth`, `GrowthSettings` in `AgentSettings.growth`) and the
  pure rules: cadence, sources, dropped themes, lapsing, answers, look backs,
  focus, the week's theme, the review, `GrowthView`. **No schema change**:
  both live in rows that already exist and are sealed JSON.
- `jatayu_core::agent::growth::prompts` -- `MENTOR` (read beside the playbook
  by the nightly dream and daytime runs), `WEEK`, `MONTH`.
- `jatayu_core::agent::growth::mail` -- reply counts.
- `jatayu_core::meeting::talk` -- `TalkStats` from a transcript.
- `jatayu_core::agent::tools::growth` -- the six tools.
- `jatayu_core::vault::growth` -- `growth_view`, `respond_growth`,
  `save_growth_focus`, `lapse_growth`.
- `jatayu_service::agent::growth` -- the digest's *Feedback* section and its
  sources.
- `jatayu_service::domains::growth` -- commands `growth`,
  `respond_growth_note`, `save_growth_focus` (scope Agent), `talk_stats`
  (scope Meetings). Change kind: `assistantBook`.
- `MeetingBrief.for_you` -- the suggestion of a live note about somebody
  coming.
- `BriefSection::Growth` -- *One thing to try* in a brief.
- UI: `lib/growth.svelte.ts` (store), `lib/mock-growth.ts`,
  `components/GrowthSettings.svelte` (About you), the Overview's `growth`
  card, `components/GrowthHint.svelte` (mail and meetings), the meeting
  note's *For you* line, `MeetingBriefView`'s `forYou`.

## Delivered (1 December 2026)

Built as designed, by eight agents on the contract below; what was settled
during integration and review, each for a reason worth keeping:

- **A Sunday theme is the week ahead's.** The weekly dream runs on Sunday
  morning and weeks start on Monday, so `set_week` files the theme under the
  week that starts tomorrow when today is a week's last day, and
  `week_theme` counts it as current from that Sunday to the next.
- **Answers cannot reopen a settled note.** *I'll try it*, *Not for me* and
  *Still trying* are refused once a note is settled -- a card left open on
  another screen must not undo the lapse or turn a note that worked into a
  turn-down -- while *It helped* and *Not really* are taken over anything.
  The dream looks back (`settle_feedback`) only on notes being tried.
  `tried_on` keeps the day they first said they would try it.
- **Feedback's settings have their own save** (`save_growth_settings`), and
  `save_agent_settings` keeps what is stored for them, as it keeps the safe
  websites: two windows cannot put back each other's older choice.
- **Off means off in the runs too.** With the cadence off, the dreams are not
  given the feedback guidance or the feedback writers in `Drafting::direct`,
  and the digest says *switched off* rather than *nothing*.
- **Mail is read at night only.** Daytime runs leave the mail material out;
  the digest reads mail for the tier the run is really on
  (`routine.model`, Medium when unset), never the Large tier by default.
- **The monthly dream reviews the calendar month before**, not the last
  thirty days, matching `write_month_review`'s default.
- **Existing briefs do not gain the section.** A morning or weekly brief made
  before keeps its own list of sections; *One thing to try* is turned on in
  Settings → Briefs. New briefs have it by default.
- **Not run on a real model.** A scripted model drives the nightly dream end
  to end in `tests/proactive_pass.rs`; no real model has read `MENTOR`,
  `WEEK` or `MONTH` yet.

## Build: the contract and who owns what

Laid first and compiled (committed as WIP): everything in *Where it lives*
above as types, fixed signatures and placeholder bodies; the core rules and
vault helpers and the four commands complete; the TS types, `api.ts`
wrappers, `gen:api`, the mock (`mock-growth.ts`, registered, bound to the
mock's agent settings) and the store skeleton with its public names.

| agent | owns |
|---|---|
| A core tools | `core/agent/tools/growth.rs`; registration: `core/agent/tools/kits.rs`, `NOT_OVER_MCP` in `core/agent/tools/mod.rs` (that list only), `jatayu-vault/tests/drafting.rs`, any other catalogue-coverage list in `jatayu-vault/tests/`; new `jatayu-vault/tests/tools/growth.rs` (+ its `mod` line) |
| B prompts | `core/agent/growth/prompts.rs`, `core/dream.rs` (the NIGHTLY, WEEKLY, MONTHLY and RULES texts and their tests only), `core/agent/proactive/prompts.rs` |
| C brief | `core/brief.rs`, `service/brief.rs`, `ui/src/lib/brief.ts`, `ui/src/components/BriefView.svelte`, `ui/src/components/BriefSettingsPanel.svelte`, `ui/src/lib/mock-brief.ts`, `ui/scripts/brief.test.mjs`, `jatayu-vault/tests/brief*.rs` / service brief tests |
| D1 digest | `service/agent/growth/{mod,mail,people,time}.rs`, `core/agent/growth/mail.rs`, `service/mail/voicelearn.rs` (a `pub(crate)` reader of recent reply cases only) |
| D2 meetings | `core/meeting/talk.rs`, `service/agent/growth/{meetings,reading}.rs`, `service/meeting/brief.rs` (filling `for_you`) |
| E integration | `service/scheduler.rs`, `service/agent/proactive/digest.rs`, `service/agent/proactive/check.rs`, `service/agent/prompt.rs`, `core/agent/prompt.rs` (their focus beside their priorities), `service/tests/change_events.rs`, new `service/tests/growth.rs` |
| U1 About you + Home | new `components/GrowthSettings.svelte`, `components/ProfilePanel.svelte`, `lib/growth.svelte.ts`, `lib/mock-growth.ts`, `lib/live.svelte.ts`, `lib/dashboard.ts`, `lib/overview.svelte.ts`, `components/OverviewWidget.svelte`, `scripts/dashboard.test.mjs`, new `scripts/growth-store.test.mjs` |
| U2 in place | new `components/GrowthHint.svelte`, new `lib/growth-format.ts` + `scripts/growth-format.test.mjs`, `components/MailCompose.svelte`, `components/MeetingBriefView.svelte`, the component that shows a meeting note's transcript, the panel's meeting card if it does not use `MeetingBriefView` |

The supervisor owns everything else, compiles, runs the suites and fixes the
snapshots (`surface`, `change_events`, frozen fixtures, `gen:api`).
