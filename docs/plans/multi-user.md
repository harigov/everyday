# Several people on one server

Several people's vaults on one Jatayu server, each sealed under that person's
own key, sharing the machine's models, storage and backup -- and the desktop
app working exactly as well as a client of that server as it does with the
vault in its own process.

**Status: in progress** (branch `multi-user-single-server-keys`).

## What was decided, and why

- **One switch, off by default.** `jatayu_core::host::HostMode` is `Personal`
  unless `jatayu serve --multi-user` sets `MultiUser` at start. Everything
  that behaves differently on a server holding several people reads it. A
  desktop on its own vault, a phone paired with it, web access, the command
  line: nothing about any of them changes.
- **One process, one `Service` per person.** A `Service` already holds one
  vault and every piece of session state; all 587 command bodies reach the
  vault through `self`. So a server is a `Host` holding a map of
  `UserRuntime`s, each with its own `Service`, event broadcaster, web
  sessions and pairing codes. What was process-wide but is really one
  person's moved into [`UserState`](../../crates/jatayu-service/src/userstate.rs).
  What is genuinely the machine's -- the local model engines and the GPU,
  public-API pacing, HTTP pools, the public-only proxy -- stays shared, behind
  fair queues.
- **Each person's key is theirs.** The password -> KEK -> DEK hierarchy and
  every frozen label are unchanged. A header gains a `vault_id` and optional
  extra key slots (the recovery code). A *system vault* -- an ordinary vault
  whose key is the server's -- holds what the administrator owns: shared model
  keys, OAuth client secrets, backup credentials.
- **The administrator cannot read anybody's data at rest, in a backup, or
  through any admin screen.** Admin tools see names, sizes, dates and device
  lists, never contents; files are always sealed on a multi-user server;
  scratch copies live in memory; logs carry no content. Root on the running
  machine *can* read a person who is signed in -- the server has to decrypt
  to do the work -- and the app says so.
- **No unattended keys.** A person's vault stays open from sign-in until the
  server restarts. After a restart their own device sends their key back:
  the device keeps a random key `K_d`, the server keeps only the DEK wrapped
  under it, so neither half opens anything alone. Revoking the device
  deletes the wrap. People are told when a restart left them locked.
- **A recovery code when somebody joins**, as an extra header slot; no
  administrator escrow.
- **Backups the administrator can restore but not read**: one destination,
  a prefix per person, the content still sealed under each person's key.
- **The desktop is a client like any other.** Every desktop feature goes
  through one front door, `Session` (`jatayu-app/src/remote.rs`), which is
  `Local` (the vault in this process) or `Remote`. The audio features stream
  over the wire as voice already does; the server asks a trusted desktop to
  do what only a desktop can (desk actions, typing, asking on the panel);
  windows name themselves so their changes reach each other; a path on the
  client is read by the client and uploaded. A test mode forces the network
  path even on one machine, and a test refuses new shortcuts around the door.

## Pieces

| Piece | Where |
|---|---|
| Host mode switch | `jatayu-core/src/host.rs` (re-exported `jatayu_vault::host`) |
| User id | `jatayu_core::id::UserId` |
| Per-person state formerly in statics | `jatayu-service/src/userstate.rs` |
| The person's time zone | `Vault::zone`/`zone_name`/`today`, `Service::zone`/`today` -- the machine's on a personal installation, the person's setting on a server |
| Caller trust | `Ctx::is_local` (host paths and programs), `Ctx::is_present` (somebody at a desk, including a paired desktop), `Ctx::is_operator`, `Ctx::require_trusted` (a paired desktop needs a fresh password proof to move a secret) |
| Window origins over the wire | `Ctx.window`, `Ctx::origin`, header `x-jatayu-window` |
| Desk channel | `GET /v1/desk`; `jatayu-service/src/desk/hub.rs`, `jatayu-server/src/desk.rs` |
| Streams | `/v1/voice` (extended), `/v1/dictation`, `/v1/listen` |
| Host, users, login | `jatayu-server/src/host.rs`, `admin.rs`; `jatayu-vault/src/users.rs`, `layout.rs`, `system.rs` |
| Device unlock, recovery | `jatayu-core/src/vault/{device_key,recovery}.rs` |

## Phases

1. **Desktop works fully as a client**, and per-person state is split out of
   statics (still one person). Done when the desktop behaves identically with
   the network path forced.
2. **One app, many diaries**: several `Service`s side by side in one process,
   nothing crossing between them.
3. **The server becomes a background service** (still one person): the
   desktop connects to it and notices no difference; after a restart it
   unlocks it automatically.
4. **A second person**: invitation, sign-in by name and password, recovery
   code, their own devices, notifications and folders; sealed files and
   in-memory scratch; shared models with fair turns; Gmail sign-in through
   the server; one backup.
5. **Polish**: spending limits on shared AI per person, backups that include
   people who are locked, an admin page, push notifications, a synced
   `~/Jatayu` folder on the desktop, the local models in a process of their
   own.

## Rules every change keeps

- `Session::Local` always runs exactly the code it ran before; only `Remote`
  is new.
- Nothing about wire shapes changes for an existing client: new fields are
  `#[serde(default)]`, `PROTOCOL` is not bumped (a mismatch locks every phone
  out).
- Server-side host-path gates (`import_files`, `import_apple_health`, the
  files folder, stdio connections) are never widened; the client reads its
  own files and uploads them.
- No frozen AEAD label changes; new labels are `jatayu.*` and pinned.
