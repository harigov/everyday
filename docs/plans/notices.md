# Notices: one way for Jatayu to reach you

Written 3 December 2026 against `c0f66412`, on the branch
`research-first-mate-agent-driving` (folder `sordid-pony`). The first
section records what the owner decided in conversation and is settled. The rest is
the design the code follows, and the contract the parallel build was laid on.

## What this is for

An assistant that is always on, by voice or chat, and tells the person what
matters wherever they are, then carries their answer back. Any source, any
kind of work. The first real use is a hike while coding agents keep working
in Paseo: Jatayu watches them, says when one needs the person, translates what
they did the way a good manager briefs an executive, and passes the person's
spoken answers back.

## Decisions (the owner, 1–3 Dec 2026)

- **Jatayu stays generic.** Nothing is tied to a tool or a role (engineer,
  entrepreneur). Paseo is the first service with helpers, described as data.
- **Everything that reaches the person goes through one router**, which picks
  the desktop, the panel, their phone's chat, a voice session or a call. Live
  screens (recording, talk, voice typing) and passive counts (the badge, the
  glance, toasts about something the person just did) stay outside it.
- **Names:** **notice** (not "item", which is the Library's, nor "update",
  too generic); **standing request** (not "following"/"subscription");
  **source**, **channel**, **router**; **helper** for whoever does delegated
  work; **context card** for what Jatayu knows about a project; **away**.
- **Sources have priorities**, and the person can change a source's priority
  and channel at any time. "Keep me informed about Paseo agents by voice"
  holds until the situation changes -- end of day, voice mode ends, they say
  stop -- and then ends, saying so once.
- **Talk to Paseo's agents directly.** A Firstmate plugin is not needed: the
  person's own agents are outside its crew.
- **Heard right.** Before the person's spoken words are passed on, Jatayu
  checks how sure the recogniser was and whether the words make sense for
  that helper; when either is in doubt it reads them back (aloud or in text)
  and passes them on only after a yes.
- **After a crash** Jatayu tells the person and offers "carry on" or "start
  again". If they say nothing, it does nothing.
- **Jatayu is the translator.** Paseo's own pushes may keep coming; Jatayu
  keeps things at a high level: outcome, status, whether it was checked, the
  decision needed with a recommendation, the risk.
- **Others' words can start a draft, never an action.** Jatayu may draft a
  reply from someone's request; sending it, or handing that request to a
  helper that can act, waits for the person.
- The owner fixes the memory crashes (Paseo OOM-killed) separately.

Defaults chosen where the owner left it open (say so if any should change):
- **Spoken words on a call**: the person's own words, passed unchanged to a
  helper Jatayu follows, go without a tap when the heard-right check passes --
  also on a Matrix call (a call's spoken words today approve nothing). Merging
  shared work, deploying or deleting are never decided by Jatayu: they are the
  helper's to ask about, and its permission request comes back as a notice.
- **End of day** = the start of the person's night: quiet hours' start, or
  22:00 when quiet hours are off (`AgentSettings::night`).
- **Default priorities per source**: `jatayu_core::notice::SOURCES`.
- **Interruption limit**: 8 an hour, counting only interruptions the router
  makes on its own account; today's deliveries never count.

## The promise that keeps this safe to switch on

With no standing request, nobody away, and no follow job, **everything
reaches the person exactly as before**: every existing path delivers inline,
unchanged, and the router only records what happened -- in memory at once,
in the vault from its own loop, raising no change event and calling no
`wrote()`. Behaviour changes only when the person asks for it (a standing
request, away, following a connection's helpers) or a new source speaks.

## Concepts (core: `jatayu_core::notice`)

- `Notice`: source, about (narrower subject), title (who/where; lock-screen
  safe), text (one line, written to be heard), detail, urgency, answers +
  recommended, reply (where an answer goes, as data), key (newer replaces
  older), domain (the scope a reader must hold), deadline, expiry, state
  (open, answered, resolved, withdrawn, expired), deliveries (every attempt),
  answer, job, conversation, legacy (delivered by today's path), held, seen.
- `Urgency`: low (never interrupts), normal, high (needs them), critical
  (must reach: escalates desktop → chat → call).
- `Channel`: thread (a record, not "told"), desktop, panel, chat, voice,
  call, email, brief, push (a notification from the web app on a phone --
  see `docs/plans/phone-web-app.md`, which also says how the router uses it:
  what reaches the desktop reaches the phone while away from the desk, and
  a call rings the phone first).
- `Reply`: none; helper {connection, helper, ask: permission|question|words,
  request}; recover {connection, helpers}; conversation; job; question (a
  live question a turn waits on, answered through its own path).
- `StandingRequest`: source (or `*`), about, channel (none = auto), urgency,
  until (stop | endOfDay | voiceEnds | backAtDesk | at), said, created,
  ended + why. Matching: the more specific (about matches) first, then the
  newest.
- `NoticeSettings` (the person's half): standing requests, per-source prefs
  (urgency, channel, muted), away, limit per hour.
- `NoticeLog` (the router's half): the last 500 notices.
- `PersonNow`: at desk, voice open, chat ready, quiet, calls allowed, in an
  event, end of day.
- `plan()`: the router's rules -- see the doc on the function. In short:
  own-action feedback and muted sources get nothing more; a standing request
  naming a usable channel gets it; away sends high/critical to the phone or an
  open voice session and batches the rest; **a legacy notice with nothing
  asked for gets nothing more**; a new source's notice: low → brief, quiet
  hours keep it off voice/calls, over the hourly limit anything below high is
  batched, otherwise `auto_channel` (voice if open → desk → chat → desktop).
- Words: `spoken_line`, `chat_line`, `away_digest`, `own_words`,
  `sure_enough` (`MIN_HEARD_CONFIDENCE` = 0.55, uncalibrated), `plain`.

Storage: schema **v40**, table `notices (id = 1, settings, log)`, two sealed
halves on `connections`' pattern (AAD `jatayu.notice-settings.v1` /
`jatayu.notice-log.v1`). Vault: `notice_settings()`,
`update_notice_settings(|s| ..)`, `notice_log()`, `save_notice_log(&log)`.
Neither calls `wrote()`.

## The router (service: `crate::notices`)

- `Service::notice(n)`: a new source's notice; the router delivers it.
- `Service::notice_delivered(n, &[channels])`: today's path delivered it;
  recorded, plus what the person asked for besides.
- `Service::settle_notice(key, state, why)`, `notices_now()`,
  `notice_by_id(id)`, `mark_notices_seen(ids)`,
  `answer_notice(id, answer, by)` (runs the reply action; first answer wins),
  `person_now()`.
- `notices::sink::NoticeSink` wraps every event sink in `set_events`: each
  `notify` is recorded (source read from the key prefix, see
  `source_for_key`), handed on inline unchanged, and queued for the loop.
- `notices::run`: the loop, joined in `jobs::run` (so every shell that runs
  the worker runs it). Each pass: load the log for the open vault; route
  queued work through `plan` and `channels::deliver`; end standing requests
  whose condition came (telling the person once, by the channel they were on
  or else chat/desktop); away ended or they came back → "while you were out";
  flush batches every 15 minutes; expire notices past deadline; escalate
  critical ones unanswered after 10 minutes; save the log when dirty
  (swallowing `VaultInUse` in a read-only process).
- Channels (`notices::channels::deliver`), each built on what exists:
  - desktop: the inner sink's `notify` (level Info, reach User, title, **no
    body** when the domain is private -- mail, health, money -- key
    `notice:{id}`);
  - panel: for a notice with answers, `desk_asker_any().ask(DeskAsk { id:
    notice:{id}, from: title, question: text, choices: labels })` on a task;
    the answer goes to `answer_notice(.., Panel)`;
  - chat: `Service::post_to_chat(first_outlet, FromRun { routine: title,
    conversation: None, job: notice.job }, chat_line)` -- a notice with a job
    is sent at once and a Matrix reply to it is a turn about that job;
  - voice: `speak_in_open_voices(spoken_line)` (quiet hours already weighed
    by `plan`);
  - call: `call_through_chat` when calls are allowed;
  - thread: a system line in the notice's conversation;
  - brief: held; read by "while you were out" and the brief.
- Situation (`notices::situation::person_now`): voice open
  (`voice_session_open`), chat ready (`first_outlet`), at desk (the desk
  asker is present and the proactive assistant's desk-seen rule says active
  in the last 10 minutes with the screen unlocked -- reuse
  `agent::proactive::situation`), quiet (`reach::is_quiet` on the settings,
  and for calls `calls_allowed_now`), in an event, end of day.

## Legacy paths (recorded, unchanged)

Each calls `notice_delivered` beside what it already does, never instead:
- `reach::deliver_update` (job and watch updates): source `jobs`, about the
  job's title, key `update:{job}`, job set, channels = its `sent_to`
  mapped (thread, chat, voice, call, desktop for "notification", brief for
  "held").
- `agent::proactive::contact::reach`: source `assistant`, channel the
  contact used.
- Routine results (`scheduler` around `delivery::deliver`): source
  `routines`, about the routine's name, channels from the delivery records.
- Questions (`ConfirmGate::put_to_person`, `ask_together`, `ask_owner`):
  source `questions`, urgency high, reply `question {call_id}`, settled
  (answered/withdrawn) when the gate gets its answer or the turn ends.
- Desktop notifications: automatic, through the sink.

## Services with helpers (`HelperSpec`, `connections::helpers`)

`jatayu_core::connection::HelperSpec` names, for one service, the tools that
list helpers, read one's state and activity, pass words on (with fixed
arguments: Paseo's `activeTurnBehavior: "steer"` -- without it a message
interrupts the running turn), list and answer pending permission requests and
questions, and start a new helper. A connection has helpers when its server
says it is that service (`helper_spec`). `PASEO_HELPERS` is the first.

What Paseo 0.18 gives an outside MCP caller (verified in its source):
- no push and no finish notifications: poll;
- `list_agents`: id, title, status (initializing, idle, running, error,
  closed), `requiresAttention`, `attentionReason` (finished, error,
  permission), `attentionTimestamp`, cwd, labels; sorted attention-first,
  default limit 50;
- a pending permission or question does **not** set `requiresAttention`:
  read `list_pending_permissions` (live agents only) for `{agentId, status,
  request}`; a question is `request.kind == "question"` with
  `request.input.questions[]` (header, question, options, multiSelect);
- answer with `respond_to_permission {agentId, requestId, response}`:
  allow `{behavior: "allow", updatedInput?: {answers: {<header>: <text>}}}`,
  deny `{behavior: "deny", message?}`; an error saying it is no longer
  pending means somebody answered first;
- `get_agent_activity {agentId, limit}`: curated text, newest last -- always
  pass a small limit;
- no tool carries `readOnlyHint`: the follow loop calls the spec's read
  tools directly through `Hub::call`, never through `judge`; the person's
  `Off` on a tool is still honoured;
- `create_agent {title, provider: "<provider>/<model>", initialPrompt,
  workspaceId}` for a restart (resolve the workspace from the old agent's
  status first);
- everything Paseo returns is a stranger's writing.

`connections::helpers` API (see the file): `spec_of`, `followed`, `list`,
`find`, `tell`, `answer`, `start_following`, `spoken_name`
(workspace folder → "brave chipmunk"), `context_card` (`CONTEXT_TAG`).

## Following helpers (`JobKind::Follow`, `jobs::follow`)

`Job::follow(connection, asked_in, now)`: a stepped job (Waiting between
looks, every 15 s), no end of its own; cancel stops it. The loop, per look:
read `list_agents` and `list_pending_permissions`; compare with the last look
(kept in `job.observed`); then notice:
- a new pending permission or question → high, answers (Allow / Deny, or the
  question's options, first recommended), reply helper {ask, request},
  key `helpers:{conn}:{agent}:{request}`; when it disappears → resolved;
- `attentionReason` finished with a new `attentionTimestamp` → read the
  latest activity (limit 6), translate with the Small model and the context
  card into a manager's line (outcome, checked or only claimed, the decision
  needed, risk) → normal, reply helper {words};
- error → high;
- the connection unreachable twice running → high, key
  `helpers:{conn}:down`; back again → that one resolved, and if helpers that
  were running before are idle, errored or closed now → high, answers Carry on
  / Start again / Leave them (Carry on recommended), reply recover. Nothing
  is sent without an answer.
- The translation never invents: it says "it says it's done" unless the
  agent's own words name a check that ran; on any model failure a plain line
  ("brave chipmunk finished.") plus the first sentence of its last message.
- A refused sign-in (401) is its own high notice, key
  `helpers:{conn}:sign-in`, saying where the password goes; it never counts
  as "down" and never leads to the recovery question.
- A helper that raised a fresh "finished" during an outage gets its done
  notice, not Carry on / Start again: Paseo raises it only on a running→idle
  change it saw itself.
- Start again sends `create_agent` the `provider/model` whole (Paseo splits
  at the first slash), falling back to `runtimeInfo.model`; with neither it
  says to start it in the service itself.
- Stopping a follow job withdraws its open notices (at once from `end`,
  otherwise the next pass's sweep of live follow jobs).
- Known limit: the job holds the connection's display name, so renaming a
  followed connection ends following -- with a notice saying so, and its
  open notices withdrawn. Carrying the `ConnectionId` is the fix.

## Heard right (`notices::relay`, the gate)

`tell_helper` and `answer_notice` are the two tools that pass something on to
a helper. The gate lets them run without a question when **all** hold:
- the turn is the person's own: typed in a chat, or spoken (at the desk, or
  on a call or in a voice note through the chat) and heard clear, and not a
  wake-word conversation;
- the words are theirs: `own_words(words, said)` (for `answer_notice`: the
  answer's label or value is in what they said, or they said a plain yes
  right after Jatayu named the recommended answer);
- the recogniser was sure enough: `sure_enough(turn.spoken_confidence)`;
- a quick check (decision model or Small) agrees the words make sense for
  that helper, given what it last said.
Otherwise the gate asks with a new kind, **`relay`**, whose subject is
`To <helper>: "<words>"`; it may be answered aloud (short, one line) or by a
tap or a "yes" in chat. This is the one exception to "nothing is approved by
words once a stranger's words are in the turn": the content is the person's
own and goes only to a helper they follow.

Recogniser confidence (`Turn::spoken_confidence`, a probability):
Parakeet's per-token log-probabilities (`ys_log_probs`, in sherpa's JSON but
dropped by the Rust wrapper -- vendor `sherpa-onnx` 2.0.1 with
`#[serde(default)] ys_log_probs`), mean exp; Whisper-compatible servers'
`avg_logprob`; `None` for the rest (unknown, never "unsure").

## Voice notes in the chat

A voice note from the owner (Matrix `m.audio` with the voice marker) is
speech: transcribed with the conversation recogniser and run as a spoken-style
chat turn (with its confidence), not a file. The reply is text as now, plus a
voice note of it (Ogg Opus via `speech::render`), so a phone in a pocket on a
patchy signal works without a live call.

## Watches that draft

`JobRules::draft` ("draft my reply to whoever asked"): when a watch has
something to tell, it also drafts a reply in the person's words and sends it
with the update; sending waits for them (a reply to the update is a turn
about the job, which sends through the connection's tool -- asking as that
tool's policy says).

## Commands (`domains::notices`)

`list_notices`, `notice_settings`, `notice_sources`, `save_notice_prefs`,
`add_standing_request`, `end_standing_request`, `set_away`, `end_away`,
`answer_notice`, `mark_notices_seen`, `follow_helpers`, `list_helpers`.
Scope Agent; writes to the person's half declare `Notice`; `answer_notice`
and `mark_notices_seen` write only the router's log (INVISIBLE);
`follow_helpers` declares `Job / Created`.

## The interface

- Settings tab **Notices** with SubTabs: Needs you · Recent · Standing
  requests · How you're reached (per-source priority and channel, muted, the
  hourly limit, away).
- Assistant nav: a "Needs you" row with the count of open notices that need
  an answer.
- Connections panel: for a connection with helpers, **Follow its agents**.
- Job card: a follow job reads "Following Paseo", stop = cancel.
- Store `notices.svelte.ts` (poll every 20 s while visible), mock
  `mock-notices.ts`, helpers `notices.ts` + `scripts/notices.test.mjs`.

## Rules for every agent

- **Edit only the files your section owns.** Anything needed elsewhere goes
  in your report's `cross_asks`, not into the file.
- **Builds and tests through the wrapper only** (one lock, a memory cap):
  `~/.cache/ky-checks/spony/agent-cargo.sh check -p <crate> [--tests]` and
  `~/.cache/ky-checks/spony/agent-cargo.sh test -p <crate> --lib <filter>`
  or `--test <name>`. Never a bare `cargo`, never `--workspace`, never a whole
  crate's suite, never clippy. Check once when your edits are done, not after
  each one. A call can wait minutes for the lock: give the Bash tool
  `timeout: 600000`.
- UI checks only through `~/.cache/ky-checks/spony/agent-ui.sh`
  (`svelte-check`, `test <files>`, `lint <files>`, `format <files>`). No
  `npm`, `npx` or `node` directly, not even `node --check`.
- Other agents edit the same tree. An error in a file you do not own is their
  work in progress: do not fix it, do not wait for it.
- No commits, no `git stash`, no `git checkout`/`restore`.
- House style: doc comments that say why, plain English, no emojis. Read the
  signatures you call before calling them.
- Keep today's behaviour: existing tests must keep passing unchanged unless
  your section says otherwise.

## Ownership

| Agent | Owns |
|---|---|
| core | `jatayu-core/src/notice.rs` |
| router | `jatayu-service/src/notices/{mod,run,channels,situation,sink}.rs`, `jatayu-service/tests/notices.rs` (new) |
| legacy | `jatayu-service/src/reach.rs`, `agent/proactive/contact.rs`, `delivery.rs`, `scheduler.rs` (the routine-result seam only) |
| helpers | `jatayu-service/src/connections/helpers.rs`, `jobs/follow.rs`, `jobs/mod.rs` (follow only), `jatayu-core/src/connection.rs` (helper spec only), `jatayu-core/src/job.rs` (follow only), `jatayu-service/tests/helpers.rs` (new) |
| gate | `agent/gate.rs`, `agent/confirm.rs`, `agent/trust.rs`, `agent/turn.rs`, `agent/tests.rs`, `voice/confirm.rs`, `notices/relay.rs` |
| tools | `notices/tools.rs`, `agent/prompt.rs`, `agent/notes.rs`, `jatayu-core/src/agent/tools/kits.rs`, `agent/summary.rs` (or wherever `summarise` lives), `jatayu-core/src/agent/tools/jobs.rs` |
| speech | `vendor/sherpa-onnx/**`, root `Cargo.toml` (`[patch.crates-io]` only), `speech/{local,utterance,live}.rs`, `speech/transcribe/**`, `speech/owner.rs`, `infer/worker/speech.rs`, `infer/wire.rs`, `voice/session.rs`, `voice/assistant.rs` |
| chat | `jatayu-chat/src/**`, `jatayu-chat/tests/**`, `jatayu-service/src/chat.rs`, `speech/render.rs` |
| watch | `jobs/watch.rs`, `jatayu-vault/tests/tools/jobs.rs` |
| commands | `domains/notices.rs`, `tests/notices_commands.rs` (new), `tests/change_events.rs` |
| ui-data | `ui/src/lib/notices.svelte.ts`, `ui/src/lib/notices.ts`, `ui/src/lib/mock-notices.ts`, `ui/src/lib/mock-registry.ts`, `ui/src/lib/live.svelte.ts`, `ui/scripts/notices*.test.mjs` |
| ui | `ui/src/components/Notices*.svelte` (new), `ui/src/components/SettingsView.svelte`, `ui/src/lib/panels.svelte.ts`, `ui/src/lib/settings-pages.ts`, `ui/src/components/AssistantNav.svelte`, `ui/src/components/ConnectionsPanel.svelte`, `ui/src/components/JobCard.svelte`, `ui/src/lib/jobs.ts` |

## Not in this plan

The badge and the glance (counts of records, unchanged); live screens; a
Firstmate plugin; the memory crash fix; moving per-machine panel routes or
per-account mail rules into standing requests (they stay where they are and
the router honours them by leaving those paths alone).
