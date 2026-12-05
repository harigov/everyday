# Security fixes, December 2026

The fixes from the Dec 1 2026 security review (report at
`/tmp/jatayu-sec/report.md`), as agreed with the owner. Built by parallel agents
against a contract that is already committed (`git show HEAD --stat`):

- `jatayu_core::agent::tools`: `Keeps`, `Hears`, `Recoverable` and the
  `Tool` fields `keeps`, `hears`, `recoverable`, `draws_from`; the accessors
  `keeps()`, `always_keeps()`, `hears()`, `recoverable()`, `draws_from()`,
  `offered_despite()`, `refused_over_mcp()`; `dispatch` already refuses
  `refused_over_mcp` calls to an MCP caller; guard tests
  `every_write_says_whether_it_keeps`, `every_read_says_what_it_hears`,
  `only_a_delete_is_recoverable`,
  `every_read_of_the_assistants_own_says_what_it_draws_from`,
  `what_always_keeps_is_kept_from_mcp` (they fail until the two tools agents
  finish).
- `jatayu_core::files::FileOrigin::domain()`.
- `jatayu_core::trash` (types, `Trashed` enum, one stub payload per kind in
  `trash/<group>.rs`), `jatayu_core::vault::trash` (`TrashPayload`,
  `Vault::keep_deleted`, `trashed`, `trash_entry`, `restore_trashed`,
  `delete_trashed`, `empty_trash`, `purge_trash`, `keeps_trash`,
  `trash_retention_days`; stub `TrashPayload` impls in `vault/trash/<group>.rs`),
  the store methods on `JournalStore` (`keeps_trash`, `put_trashed`,
  `get_trashed`, `list_trashed`, `delete_trashed`, `trashed_before`),
  implemented for SQL in `jatayu-store-sql/src/trash.rs`, schema v39.
- `jatayu-service`: `domains/trash.rs` (`list_trash`, `restore_trash`,
  `delete_trash`, `empty_trash`, all `Scope::All`), `events::Kind::Trash`,
  `accountcal/restore.rs` (`restore_trashed_event` stub),
  `agent::Turn::caller_withheld` (every literal already sets `Vec::new()`).
- UI: `TrashId`, `TrashKind`, `TrashSummary` in `types.ts`; `gen:api` run;
  `api.trash / restoreTrash / deleteTrash / emptyTrash` in `api.ts`.

## Rules for every agent

- **Edit only the files your section owns.** Anything needed elsewhere goes
  in your report's `cross_asks` (file, what, why), not into the file.
- **Builds and tests go through the wrapper only**, which queues every agent
  behind one lock with a memory cap:
  `~/.cache/ky-checks/scow/agent-cargo.sh check -p <crate> [--tests]` and
  `~/.cache/ky-checks/scow/agent-cargo.sh test -p <crate> --lib <filter>` (or
  `--test <name>`). Never a bare `cargo`, never `--workspace`, never a whole
  crate's suite, never clippy. At most **three** check runs and a few focused
  test runs in total; check once your edits are done, not after each one. A
  call can wait minutes for the lock: give the Bash tool `timeout: 600000`
  and, if it times out while waiting, run it again.
- UI checks only through `~/.cache/ky-checks/scow/agent-ui.sh`
  (`svelte-check`, `test <files>`, `lint <files>`, `format <files>`). No
  `npm`, `npx`, `node`, not even `node --check`.
- Other agents are editing the same tree. An error in a file you do not own
  is their work in progress: do not fix it, do not wait for it; finish yours.
- No commits, no `git stash`, no `git checkout`/`restore` of anything.
- Keep the house style: doc comments that say why, plain English, no
  emojis. Read the signatures you call before calling them.
- Tests you add: focused, in the crate's existing style. You cannot run whole
  suites, so make expectations follow from the code you read.

## Ownership and specs

### gate -- the single approval rule and the taint (jatayu-service)

Owns: `agent/gate.rs`, `agent/confirm.rs`, `agent/trust.rs`, `agent/turn.rs`,
`agent/prompt.rs`, `agent/tests.rs`, `agent/own_tools/*`, `voice/confirm.rs`,
`jobs/watch.rs`, `jobs/task.rs`.

1. Replace `approved_by_voice`, `approved_by_chat` and `save_already_asked`
   with one `approved_by_words(name, arguments, kind) -> bool`:
   - `if self.strangers_heard() { return false }` -- once, at the top. Words
     never pre-approve anything in a turn that read a stranger.
   - Voice (`spoken_request` set, not `woken`, name in `CHANGED_BY_VOICE`):
     `destructive` and `outward` approve (as the untainted voice path does now).
   - Chat (`chat_request` set): `destructive` approves when the request asks
     for it (or agrees to an `earlier_reply` that proposed it -- keep the
     existing `request_asks_for` / `agrees` / `proposal_asks_for`) **and**
     `tools::recoverable(ctx, name, args)`. `outward` approves only a move:
     an update that only changes when (no cancellation -- a cancellation tells
     guests and is not recoverable), so replace `only_moves_or_cancels` for
     chat with a moves-only check.
   - `keep` is never approved by words (a `keep` question only exists once a
     stranger was heard).
   Delete `chat_may_approve_destructive` (confirm.rs), `keep_request` and the
   keep waiver. `earlier_reply` stays for the chat "yes".
2. `keeps_what_strangers_may_have_written` becomes:
   `strangers_heard() && note_budget.is_none() && (tools::keeps(ctx, name, args) || <own tool keeps>)`.
   Service-only tools that keep (e.g. `remember_pronunciation`, anything in
   `own_tools` that writes what later turns read as the person's wishes) get
   one small `own_tools` predicate; core tools answer through `tools::keeps`
   (the tools agents encode the old match arms as `Keeps::When` predicates,
   including `remember`'s `!ctx.unattended`).
3. The routine-address question (`unvouched_routine_addresses`) must still
   run for `create_routine` / `update_routine` whenever the keep question does
   not (it already does once the waiver is gone -- verify, and test).
4. `trust.rs`: `reads_strangers_words` = `tools::hears(name) == Some(Hears::Strangers)`
   plus the non-catalogue tools it names today (web search, pages, desk/onscreen
   reads...). `reads_back_saved_words` = `Hears::Saved` when it returned
   something, or `Hears::OriginMarked` when `marks_saved_words` finds a record;
   `marks_saved_words` also treats `"origin": "mail"` as not the person (task
   objects say so -- see tools-1). Remove `READS_BACK_WHAT_WAS_SAVED` and
   `READS_ORIGIN_MARKED_RECORDS` for catalogue tools (keep entries only for
   tools not in the catalogue, if any).
5. The desk `open` tool with an `app` or `file_id` (no address): ask once a
   stranger was heard, with an existing confirm kind (do not invent a kind --
   the UI and the chat relay only know the existing ones).
6. `jobs/watch.rs` act turn and the assistant-task turn (`jobs/task.rs`):
   start the turn as having heard a stranger when its prompt carries what was
   observed / the task's notes; wrap the observation with the same untrusted
   fence and defang the rest of the code uses (`jatayu_core::prompt`), not a
   bare `"""`.
7. `Turn::caller_withheld`: wherever a turn builds its `ToolContext`
   (`with_withheld`) and its catalogue, withhold `withheld_for(job)` plus
   `caller_withheld`, and do not offer a tool for which
   `!tools::offered_despite(tool, withheld)`. Replace the `caller_withheld: _`
   placeholder in turn.rs.
8. Tests in `agent/tests.rs`: update the ones that codified the waiver
   (typed "remember ..." after mail now asks `keep`); add: chat delete under
   taint asks; chat "yes" after a proposing reply, under taint, asks; untainted
   typed "delete the note X" approves `delete_note`; chat delete of an event
   with guests asks; `set_priority` after mail asks `keep`; a routine with an
   address after mail asks `keep` and without mail asks `routine`; spoken
   delete under taint asks.

### tools-1 -- classify the assistant's own tools (jatayu-core)

Owns: `agent/tools/{journals,notes,tasks,time,trackers,purpose,routines,jobs,proposals,memory,conversations,skills,proactive,growth,listening}.rs`,
`src/purpose.rs`, `src/tracker.rs`.

- Every tool sets exactly one of `keeps` (writes) / `hears` (reads) with
  struct-update syntax: `Tool { keeps: Some(Keeps::No), ..tool!(..) }`.
  - `Keeps::Always`: remember-like and steering writes -- `confirm_memory`,
    `update_profile`, `create_skill`, `update_skill`, `create_routine`,
    `accept_proposal`, `write_picture`, `set_priority`, `add_pause`,
    `set_next_wake`, `set_growth_focus`, `set_week_theme`,
    `write_month_review`, `offer_feedback`, `settle_feedback`,
    `write_own_journal`, every goal/area/purpose write (`create_goal`,
    `update_goal`, `set_purpose`, area writes), every tracker write that sets
    a name, standard or target (`create_tracker`, `update_tracker`,
    `set_target`), job starts (`start_research`, `start_watch`,
    `start_project`, `update_job`).
  - `Keeps::When`: `remember` = `!ctx.unattended`; `update_routine` = any key
    other than `routine_id`/`enabled`; `create_task` = assigned to the
    assistant or a `remind_time`; `update_task` = assigned to the assistant,
    a `remind_time`, or title/notes of a task already the assistant's (mirror
    the arms in `jatayu-service/src/agent/gate.rs`
    `keeps_what_strangers_may_have_written` exactly, reading the vault through
    `ctx.vault`).
  - `Keeps::No` for every other write.
  - Reads: `Hears::Own` for the person's own records; `Hears::OriginMarked`
    for notes, entries, `search`, `read_own_journal`, and task reads
    (`list_tasks`, `get_task`, `stuck_tasks`, any other task listing);
    `Hears::Saved` for `job_status`, `list_runs`, `get_brief`, `get_proposal`,
    `list_proposals`, `feedback_record`, `outreach_record`, `list_memories`,
    conversation reads.
- Task tool JSON: add `"origin": "mail"` to a task object whose notes begin
  with `From an email from ` (what `jatayu-service/src/mail/deadlines.rs`
  writes), and `"origin": "assistant"` to one carrying a step block the
  assistant prepared (`prepare_task`). One helper, used by every task read.
- `recoverable: Recoverable::Yes` on the deletes of: notes, templates (if a
  tool exists), journal entries/journals, projects, tasks, time blocks,
  goals, areas, trackers, readings, memories (`forget`), skills, routines,
  conversations.
- `draws_from` on every read in `Domain::Agent` (test
  `every_read_of_the_assistants_own_says_what_it_draws_from`): the domains
  its answer may carry. `feedback_record` and `outreach_record` draw on Mail,
  Meetings, Journals, Health, Calendars, Agent (read their sources);
  `list_memories` on Agent plus every domain memories are written from; a
  read of only the assistant's own words `&[Domain::Agent]`.
- `src/purpose.rs` / `src/tracker.rs`: cap goal and area titles at 120
  characters and tracker names at 80 in their validation, refusing longer
  with a plain message (they are read into every system prompt).

### tools-2 -- classify the domain tools (jatayu-core)

Owns: `agent/tools/{mail,calendar,files,library,health,money,news,meetings,screentime,documents}.rs`.

- `keeps`/`hears` on every tool as for tools-1: `Hears::Strangers` for every
  read of mail, news/stories, invitations and event descriptions from
  others, money (bank memos), screen time titles, meetings transcripts and
  meeting notes, documents (any file text); `Hears::Own` where only the
  person's own data or figures come back. `Keeps::No` for these writes
  unless one is read back as the person's wishes.
- `recoverable`: `Yes` on library shelf/item/log deletes, album deletes,
  health deletes of what the person entered (medication, dose, allergy,
  condition, lab, meal, food, workout), money category/rule deletes.
  `delete_event`: `Recoverable::When(..)` = the event's calendar is the
  vault's own (not synced) **or** the event has no guests.
- Files tools: a caller withheld a file's `FileOrigin::domain()`
  (`ctx.withheld`) is shown none of those files and refused each by id --
  generalise the existing Health-only `exclude_origins` / refusal to every
  origin whose domain is withheld.
- Calendar invites over MCP: `create_event`/`update_event`/`delete_event`
  that reach guests (`effect_for` = Outward) need the account's send
  permission the way mail's `require_permission(Permission::Send)` does for an
  MCP caller -- reuse that check for the calendar's account.

### auth -- where data goes, and what a scope reaches (service + server + core llm)

Owns: `jatayu-service/src/ctx.rs`, `domains/{accounts,models,backup,connections,files,quick,transcribing,meta}.rs`,
`jatayu-core/src/llm.rs`, `jatayu-core/src/vault/llm.rs`,
`jatayu-server/src/routes.rs`, `jatayu-server/src/mcp.rs`.

- `ctx.rs`: move the rule in `domains/accounts.rs` (~line 242: local passes;
  a present desktop needs `require_trusted`; others refused) into
  `Ctx::require_owner_for_destination(&self, now) -> CommandResult<()>`;
  accounts uses it.
- Apply it whenever a destination changes:
  - `save_model_settings`: when any of `ModelSettings::all_endpoints()`
    differs before/after; `set_model_key`, `clear_model_key` always.
  - backup: `save_backup_settings` when the destination changes;
    `set_backup_keys`.
  - `update_connection` when the host (`owner()`) changes; and on such a move
    also clear `secret.headers` and `secret.client_secret`, not only
    `bearer`/`grant`.
- `core llm.rs`: `acknowledgement_name()` uses `all_endpoints()` (speech,
  voice and image included) -- one list. Fix its test.
- Files scope: `domains/files.rs` and server `routes.rs` `/v1/files` (list
  and get) refuse/hide a file whose `FileOrigin::domain()` the caller does
  not hold (generalise the Health-only `sees_health`/`refuse_healths`).
  `/v1/blob` (`get_blob`): require `Scope::All` (media tokens, which only
  whole clients get, keep working).
- `domains/quick.rs`: `quick_note_*` require Notes, `quick_entry_labels`
  Journals (in addition to Quick). `domains/transcribing.rs`:
  `transcribe_file` requires Files.
- `domains/meta.rs`: make `withheld_domains` `pub(crate)` (the internals
  agent calls it from `Service::send_message`).
- Server `mcp.rs`: leave out of the tool list every `tools::always_keeps`
  tool; refuse a call when `tools::refused_over_mcp(ctx, name, args)`; the
  `confirmDestructive` decision uses `tools::effect_for` (the call's own
  effect, so an invite is Outward), not the static `effect`; leave out a
  tool when `!tools::offered_despite(tool, withheld)` for the token's
  withheld domains. Update `crates/jatayu-service/tests/mcp.rs` expectations
  only by reporting them (that file is not yours) -- the supervisor
  regenerates the snapshot.

### egress -- the safe client by default on a shared server (service, connect, mail)

Owns: `jatayu-service/src/http.rs` and the `http::client()` call sites
(`websearch.rs`, `maps.rs`, `weather.rs`, `health/food.rs`, `modellist.rs`,
`decision.rs`, `mail/view.rs`, `accountcal/{graph,graph_write,google,google_write,caldav,caldav_write}.rs`,
`images/{gemini,openai}.rs`, `speech/transcribe/*`, `speech/synth/{remote,gemini}.rs`,
`news/view.rs`, `news/fetch.rs`, `feeds.rs`, `llm.rs`, `connections/mod.rs`),
`jatayu-server/src/wake.rs`, `jatayu-connect/src/transport/http.rs`,
`jatayu-connect/src/oauth.rs`, and the mail connectors' connect path
(`jatayu-mail/src/{imap,smtp}.rs` or wherever the host is resolved).

- `http::client()`: on a multi-user server (`jatayu_core::host::is_multi_user()`)
  it *is* the public-only client (`PublicOnly` resolver, public redirect
  policy, no proxy); add `http::host_client()` -- the unfiltered one -- for
  the few uses that legitimately need the server's own network (an
  administrator's ntfy server, the administrator's backup target, local
  engines on loopback that the admin configured). Go through every call
  site and decide; say which you moved to `host_client()` and why.
- `llm.rs`'s own client and `connections/mod.rs`'s: the same rule.
- `jatayu-connect`: let the service hand the transport (and OAuth) a client
  or resolver instead of each building its own `reqwest::Client`, so the
  multi-user rule reaches MCP connections and OAuth discovery.
- Mail and CalDAV hosts on a multi-user server: after the textual
  `refuse_private_host`, resolve the name and refuse if any answer is a
  forbidden address (`is_forbidden_address`), in the connectors' own connect
  path; also refuse non-canonical IPv4 forms (`127.1`, octal) as private.
- Calendar subscriptions and followed feeds: follow redirects with the
  public redirect policy (`person_client` semantics) on a multi-user server.

### parse -- documents parsed in a worker process (service, cli, app)

Owns: `jatayu-service/src/infer/*`, `jatayu-service/src/documents/parse/*`,
`jatayu-service/src/documents/task.rs`, the `__infer` entry points
(`jatayu-cli/src/main.rs` or wherever `__infer` is dispatched;
`jatayu-app/src/main.rs`/`lib.rs` if the app binary must answer it too).

- Add a `Kind::Parse` worker (unix): the worker parses a document's bytes
  (PDF, EPUB, Markdown, text, HTML -- whatever `documents::parse` handles)
  and returns the parsed document over the wire; no key, no vault, no
  password reaches it (`env_allowed` already strips `JATAYU_*`). Set a
  memory limit (`setrlimit(RLIMIT_AS)` in the worker) and a per-file timeout
  in the parent.
- Unlike the engine workers, the parse worker runs on **every** unix
  installation, personal ones included (one small pool, started on first
  use); the multi-user-only rule in `infer/mod.rs` stays for the engines.
  The worker binary must be the one running (`current_exe`) -- make sure
  both the CLI and the desktop app answer the worker entry point.
- `documents`: parse through the worker on unix; in-process elsewhere.
  When the worker dies or times out on a file, mark that file unreadable in
  the existing failure bookkeeping (the app never goes down); persist the
  failure so it is not retried every start (find where `progress.failed`
  lives; if it is memory only, keep a sealed list in the vault through an
  existing settings/state record -- report what you chose).
- Tests: a worker round trip on a small PDF and Markdown; a crash in the
  worker (a test-only request that aborts) is reported as a failed file.

### parsers-mail -- hostile input in mail and calendars (mail, core, service)

Owns: `jatayu-mail/src/{text,mime,compose}.rs`, `jatayu-core/src/ics/{read,rrule}.rs`,
`jatayu-core/src/mail/unsubscribe.rs`, `jatayu-service/src/mail/unsubscribe.rs`,
`jatayu-service/src/domains/mail.rs`.

- `text.rs` (`html_to_text`): before html2text, measure nesting depth with a
  cheap linear scan; past a limit (e.g. 1,000) strip tags and fall back to
  plain text instead of building the tree. Test with 100k nested `<b>`.
- Message-IDs / In-Reply-To / References copied from a parent into a reply:
  refuse or drop any id containing control characters or whitespace (at
  parse in `mime.rs` and when building in `compose.rs`). Test a bare CR.
- `ics/read.rs` `events_for`: the `EXPANSION_CAP * 4` cap must stop the
  whole feed (count across events, break the outer loop, report skipped).
  `parse_moment` and the BYDAY split: check every sliced byte is ASCII
  before slicing (no char-boundary panics). Start a rule's walk at the
  window's start where the rule allows (at least: skip whole periods before
  the window for YEARLY/MONTHLY without per-day work). Tests for each.
- Unsubscribe by `mailto:`: send Jatayu's own body ("unsubscribe") and keep
  the link's subject only when it is one short line (<= 80 chars, no control
  characters); never the link's body. Use the normal undo delay, not
  immediate. In bulk (Quick Cleanup / Feed), mailto-only senders are not
  sent in the same press: return them as needing their own confirmation
  (report the field you added for the UI).
- `domains/mail.rs` `refuse_a_reply_to_a_stranger`: a shared mailbox
  provider's domain (gmail.com, googlemail.com, outlook.com, hotmail.com,
  live.com, yahoo.com, icloud.com, me.com, aol.com, proton.me,
  protonmail.com, gmx.*, yandex.*...) never counts as "same domain".

### desk-tailnet -- discovery and the desk link (server, app, ui)

Owns: `jatayu-server/src/discovery.rs`, `jatayu-server/src/web/tailscale.rs`,
`jatayu-server/src/client/desk_link.rs`, `jatayu-app/src/desk/**`,
`jatayu-app/src/files.rs`, `ui/src/components/Connect.svelte`.

- `tailscale.rs`: parse `UserID`, `Tags`, `ShareeNode` for peers and the
  `Self` node. `find_tailnet` marks a peer *owned* only when it is logged in
  as the same Tailscale user and has no tags and is not shared in.
- Discovery result: carry that distinction to the UI (e.g. `via:
  'tailnet' | 'tailnet-other' | 'lan'`, or an `owned` flag -- report the wire
  change); `Connect.svelte` `pick()` gives one-tap pairing only to owned
  tailnet peers and treats the rest like LAN (needs the pairing link with the
  fingerprint). The owner's server is owned/untagged, so it keeps one-tap.
- Desk link: one `DeskPolicy::allows(&DeskCall) -> Result<(), &str>` in
  `jatayu-app/src/desk`, used by the local path **and** `desk_link.rs`
  `answer()`: Launch only ids in the desktop's own app list; open only
  http(s) URLs and files inside the files folder; TypeText and SelectedText
  only while a talk session started on this desktop is live; Copy allowed.
- `jatayu-app/src/files.rs` `runs_a_program`: decide by content type
  (`gio` content type / MIME sniff), not only the extension; refuse
  `.desktop` files, executables, scripts, and HTML/SVG saved from mail.

### internals -- service internals and server installs

Owns: `jatayu-service/src/service.rs`, `jatayu-service/src/idempotency.rs`,
`jatayu-service/src/domains/vault.rs`, `jatayu-service/src/scratch.rs`,
`jatayu-service/src/browser/launch.rs`, `jatayu-service/src/images/local.rs`,
`jatayu-cli/src/*` (except the `__infer` dispatch, which is parse's),
`jatayu-focus/src/*`.

- Idempotency: the key includes the command name and a hash of the args;
  `Service::locked()` clears the cache.
- `lock` / `unlock` (and `poll_auto_lock`): serialise them with one async
  mutex (or an epoch) so an unlock between `vault.lock()` and
  `Service::locked()` cannot leave a live key with stopped tasks.
- `Service::locked()`: delete decrypted recordings left in the scratch area
  (find where the meeting pipeline writes them; `scratch.rs`).
- `Service::send_message`: set `Turn::caller_withheld` from the caller's
  scopes with `domains::meta::withheld_domains` (made `pub(crate)` by auth).
- `browser/launch.rs`: the child gets `env_clear()` plus an allowlist (reuse
  `infer::spawn::env_allowed` if reachable, else a copy) so no `JATAYU_*`
  reaches Chrome; refuse to start without the sandbox when running as root
  (a clear error telling the admin to run as a normal user) instead of
  `--no-sandbox`.
- `images/local.rs`: the same environment rule for `sd-cli`; pass the prompt
  through a 0600 file if `sd-cli` accepts one, else keep argv and say so.
- `jatayu-cli`: `serve --mcp` writes an auto-issued token to a 0600 file and
  prints only its path.
- `jatayu-focus`: the KWin script goes under the runtime directory (or a
  0700 private dir), written with `create_new` -- never a predictable `/tmp`
  path.

### trash-infra -- the trash's service, sweep, tools and tests

Owns: `jatayu-core/src/vault/trash/mod.rs`, `jatayu-core/src/trash/mod.rs`,
`jatayu-core/src/agent/tools/mod.rs` (only: register `mod trash;` in the
catalogue and add the two tools to `NOT_OVER_MCP`), new
`jatayu-core/src/agent/tools/trash.rs`, `jatayu-core/src/store/conformance/trash.rs`
(+ its line in `conformance/mod.rs`), `jatayu-store-sql/src/trash.rs`,
`jatayu-service/src/domains/trash.rs`, the hourly sweep call (next to where
`purge_files_trash` is called), `docs/plans/trash.md`.

- Conformance tests for the store methods (put/get/list order/delete/
  `trashed_before`), registered so they run on SQLite and Postgres.
- The sweep calls `vault.purge_trash(now)` beside `purge_files_trash`.
- Assistant tools `list_deleted` (Read, `Hears::Saved`, Agent domain,
  `draws_from` every domain) and `restore_deleted` (Write, `Keeps::No`);
  both in `NOT_OVER_MCP`; restore of an event refuses with "restore it from
  Recently deleted in the app" (events need the server).
- `docs/plans/trash.md`: the design (from `jatayu_core::trash`'s module doc),
  the kinds in and out, retention, restore semantics, and the accepted risk
  that dream-written picture/prepared steps are not treated as a stranger's
  words (the owner's call, Dec 1 2026).

### trash-notes-journal / trash-tasks-purpose / trash-agent-library / trash-health-money / trash-events

Each owns its payload file `jatayu-core/src/trash/<group>.rs`, its capture/
restore file `jatayu-core/src/vault/trash/<group>.rs`, and the vault domain
files whose deletes it changes:

- **trash-notes-journal** (`notes`): `vault/notes.rs`, `vault/templates.rs`,
  `vault/writing.rs`, `vault/journal.rs`, `vault/meetings.rs`. Kinds: note
  (with its transcript, the meeting/recording pointers the delete detaches,
  and its file references -- do **not** drop the file refs on delete; drop
  them in `release`), template, writing assist, entry (with its file refs),
  journal (with all its entries).
- **trash-tasks-purpose** (`tasks`): `vault/tasks.rs`, `vault/purpose.rs`,
  `vault/trackers.rs`. Kinds: project (tasks, subtasks, time blocks, purpose
  links), task (subtasks, blocks), block (and `delete_block_series`: one
  entry per removed block, or one entry holding the series), goal, area,
  tracker (with its readings), reading.
- **trash-agent-library** (`agent`, `library`): `vault/agent.rs`,
  `vault/routines.rs`, `vault/library.rs`, `vault/files/albums.rs`. Kinds:
  memory, skill, routine (not its runs -- runs are housekeeping), conversation
  (with its messages), shelf (with items and logs), item (with logs), log,
  album (membership only; the files are untouched).
- **trash-health-money** (`health`): `vault/health/care.rs`,
  `vault/health/data.rs` (workouts only), `vault/money.rs`. Kinds:
  medication (with doses), dose, allergy, condition (and the trackers it
  removes when `remove_trackers`), lab, meal, food, workout, money category
  (and the transactions/rules it re-pointed, so restore re-points them),
  money rule.
- **trash-events** (`events`): `vault/calendars.rs`,
  `jatayu-service/src/domains/calendars.rs` (the event delete command),
  `jatayu-service/src/accountcal/restore.rs`. An event on a calendar of the
  vault's own: capture in the vault delete. An event on a synced calendar
  **without guests**: capture in the service before the server delete, and
  restore by making it again through the existing server-first create path
  (call existing functions; do not edit `accountcal/{google,graph,caldav}*.rs`
  -- egress owns them; report if you need a change there). An event with
  guests on a synced calendar is not kept (its delete still asks).

For every kind: follow the contract in `vault/trash/mod.rs` (capture first,
`keep_deleted`, then delete as before; `keep_deleted` returning `Ok(None)`
means the backend keeps no trash -- delete anyway); a useful `title` and a
`detail` saying what went with it; `restore` writes every record back
through the vault's ordinary saves under its old id; a delete-then-restore
test per kind (on the SQLite store the vault tests use -- see how
`jatayu-vault/tests` or `jatayu-core/src/vault/tests.rs` open a real vault)
asserting the records read back equal to before. Put those tests in a new
file you own, `crates/jatayu-vault/tests/trash_<group>.rs` (`mod support;`
then `support::vault(dir.path())` opens a real SQLite vault; core's own tests
use an in-memory store that keeps no trash), and run them with
`agent-cargo.sh test -p jatayu-vault --test trash_<group>`.

### ui -- Recently deleted, and two small fixes (ui)

Owns: new `ui/src/components/RecentlyDeleted.svelte`, new
`ui/src/lib/trash.svelte.ts`, new `ui/src/lib/mock-trash.ts` (+ its line in
`mock-registry.ts`), `ui/src/lib/live.svelte.ts` (the `trash` change
target), the side-list/menu files of Notes, Tasks, Journal and Library (add
a "Recently deleted" entry), the Settings navigation (one page listing
everything), `ui/src/components/HealthVisitBrief.svelte`, and the delete
confirmations whose copy says it cannot be undone (now: "Moves it to
Recently deleted").

- One shared `RecentlyDeleted.svelte` (filterable by kinds) used by each
  app's entry and by the Settings page: title, kind, detail, "deleted 3 days
  ago", "goes for good in 27 days", Restore, Delete forever (confirm), and
  Empty (confirm) on the Settings page. Use the shared classes in
  `app.css` (`.list-row`, `.pane-title`, `.btn`, `.check-row`, ...) -- never
  per-app copies.
- Store reloads on `trash` changes and on any `*Deleted` change.
- `HealthVisitBrief.svelte`: the print iframe gets
  `sandbox="allow-modals"` (or none needed for print -- check) and its own
  CSP meta like the other frames.
- Run `agent-ui.sh svelte-check` and `lint`/`format` on your files.
