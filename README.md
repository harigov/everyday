# Jatayu

A private journal, a notebook, a todo app, a calendar, a library, a reader
for the sites and newsletters you follow, a place where they all add up, and an assistant that works while you are not looking —
for macOS, Linux and Windows. Rich text with photos and video, projects and
tasks on a list or a board, a calendar that knows where your week went, a
shelf for everything you mean to read and watch and cook, standing
work the assistant does on a schedule and leaves for you to read, storage on
this computer or on a Postgres server you choose, encryption you actually hold
the key to, and a door out of it: every app writes itself to Markdown,
iCalendar and CSV you can walk away with.

<!-- Screenshots live in docs/ once you have run the app. -->

## Coming from Karma Yoga or Every Day

This application was called Every Day until 14 November 2026, then Karma
Yoga, and is Jatayu now. The first time a Jatayu build starts, it carries an
existing installation across by itself, from whichever name it has — straight
to Jatayu, newest name first, never one rename after the other — and nothing
inside the vault is rewritten. Quit the old app first: while it, or anything
else, still has the old folders open, Jatayu leaves them where they are, uses
them in place, and tries again next launch. `jatayu migrate --dry-run` shows
what would move without moving it; `jatayu migrate` moves it now.

**What moves on first launch**

- **Folders.** The settings and data folders are renamed in place, from
  `~/.config/karmayoga` and `~/.local/share/karmayoga` (or the `everyday`
  ones, on a machine that never ran Karma Yoga) to `~/.config/jatayu` and
  `~/.local/share/jatayu` — the same move on macOS and Windows, under each
  platform's own names. A link is left at each old path, and the pointer to
  the last vault is updated. The `everyday` links the first rename left
  behind are never moved themselves (that would leave Jatayu pointing back at
  Karma Yoga); they go on working through the new link.
- **The database file.** `store/karmayoga.db` (or `store/everyday.db`)
  becomes `store/jatayu.db` once nothing has it open, its log folded in first,
  with a link left at the old name.
- **Remembered preferences.** The webview's folder moves to the new bundle id
  and the interface renames its own preferences, so the theme, the layout and
  the rest come back as they were. When both old names hold one, Karma Yoga's
  wins.
- **The keychain.** The entry that opens the vault by itself is filed again
  under Jatayu's name and the old one removed.
- **The GNOME Shell extension.** `screentime@karmayogi.app` (or
  `screentime@everyday.journal`) is replaced by `screentime@jatayu.app`.
- **The files folder.** It stays where it is, under the name it has — its
  path is a setting, and a sync tool or a backup may know it by that name —
  but the application's own folder inside it, `.karmayoga`, becomes `.jatayu`,
  and `.stignore` is rewritten to match. To rename the folder itself, move it
  with your file manager and choose its new place in Settings → Files.
- **Backups.** A backup destination Karma Yoga made is recognised as the same
  repository; new copies join it, and `jatayu restore` reads the old ones.
- **Smaller things.** The Matrix bot's device name, the hours screen time
  counted under the old app's ids, and pictures in mail and Feed stories
  stored with the old address scheme all carry across on first use. Old export
  archives (`karmayoga.json`, `everyday.json`), `.ics` files and Markdown
  sidecars still import. The server keeps its certificate, so the GNOME
  collector, MCP clients and computers paired with this one stay paired.

**What is kept on purpose**

- **Encryption labels.** Records are sealed under labels that still say
  `everyday.` and `karmayoga.`, and always will: they are inputs to the
  cipher, not names, and changing one would mean decrypting and resealing
  every record to change bytes nobody reads.
- **Search indexes.** The mail and documents indexes registered their
  tokenizers as `everyday_*` and `karmayoga_docs`; the names are part of a
  schema already written into each index.
- **Calendar event ids.** Events written to `.ics` keep the `@everyday`
  suffix on their uids, because other calendars already know them by it; a
  new suffix would make every event a duplicate.
- **A Postgres schema.** A Postgres vault that named no schema keeps its
  tables in `karmayoga` or `everyday`, wherever they are, and is read there:
  another machine may share the database.

**What you redo by hand**

- **Global keys on GNOME.** The desktop knows the shortcuts by app id, and
  the id changed, so GNOME asks once more to bind the command palette, writing
  help, voice typing and the talk key. Writing help and voice typing may ask
  once more for the desktop's permission to read a selection or type.
- **macOS permissions.** The bundle id changed, so macOS asks again for the
  microphone and anything else Karma Yoga had been allowed.
- **The phone app.** It is a new app as far as the phone is concerned:
  install it, and pair it again from Settings → Vault → Share on the network.
  Its preferences start afresh.
- **The browser extension.** If the browser installs the renamed add-on as a
  new one (Firefox does: its id changed), paste a new connection code from
  Settings → Screen time.
- **The launcher.** Run `make desktop-entry` to replace the old launcher and
  icons, and pin the new one to the dock if the old pin went with it.
- **Names you type.** The command line is `jatayu` (it was `karmayoga`, and
  before that `everyday`). Environment variables start `JATAYU_`; one still
  set under an old prefix is named in a warning at startup. An MCP client
  configured with `karmayoga mcp` or `everyday mcp` needs `jatayu mcp`.

## Why this stack

The brief was: native, cross-platform, extensible to iOS and Android later,
fast, small, beautiful, and with excellent font rendering. That set of
constraints points fairly firmly at one answer.

**Rust core + [Tauri 2](https://tauri.app) shell + Svelte/TipTap interface.**

- **Font rendering.** Every platform's text stack — CoreText, DirectWrite,
  Pango/FreeType — is better than anything an app can ship, and it is what the
  OS has already tuned and cached. Tauri renders in the system webview, so
  text is rasterised by the platform itself. The *shapes* are ours, though:
  the app bundles two variable faces — [Inter](https://rsms.me/inter/) for the
  interface and [Source Sans 3](https://github.com/adobe-fonts/source-sans)
  for entry bodies — because "the system UI face" means San Francisco on one
  machine and whatever fontconfig picked on another, and a journal should not
  look like a different application depending on where it is opened. Nothing
  is fetched at runtime: the woff2 files are embedded in the binary and load
  from `'self'`, so the app still starts with no network.
- **Size and memory.** The webview is already resident on every target OS, so
  the binary is a Rust core plus a few hundred KB of interface, not a bundled
  browser. That is the difference between roughly 10 MB and roughly 150 MB.
- **Rich text.** A competent editor — selection models, input methods,
  undo across embedded media, spellcheck, accessibility — is years of work in
  a native toolkit. ProseMirror already solved it. This is the single largest
  reason not to reach for a pure-native GUI here.
- **Mobile later.** Tauri 2 targets iOS and Android from the same core. The
  shell is a *library* with a `run()` entry point precisely so that adding a
  mobile target is a new shell, not a rewrite.

The honest trade: the interface runs in a webview, so it is not "native
widgets". In exchange you get native *text*, a mature editor, and one
codebase. For a journal — an app that is essentially a text canvas — that is
the right side of the trade.

## Thirteen apps, one vault

A bar down the left edge switches between **Overview**, **Notes**, **Todo**,
**Calendar**, **Library**, **Mail**, **Feed**, **Money**, **Screen time**, **Files**,
**Health**, **Assistant** and **Journal**
(`Ctrl/Cmd J` cycles); right-clicking one of them offers what that app can
start from a standing stop — the same actions the tray offers, from the same
registration. They share a vault, a password and a lock; they share nothing
else — except that two of them are views over what the others already
store. The calendar draws the journal's and the todo app's records on one
grid, and the Overview says what all four amounted to. That is the whole
point of both.

The order is the order of a day rather than the order they were built in. The
Overview is first because it is the page you arrive at and it is now made of
whatever cards its owner put on it; the journal is last because it is the one
app you go to on purpose, with something already in mind to write. The ones in
between are the ones you dip into all day.

The bar sits outside the sidebar because it is not any one app's navigation:
everything to the right of it changes completely when one is pressed, and it
does not. The apps were a segmented control at the top of the sidebar while
there were two of them, which stopped working at four — the labels no longer
fitted on a row, and a control that wraps to two rows of two reads as a set
of filters over the list below it. **Settings** and **Lock** are at the foot
of the bar, under a rule, for the same reason: they belong to the vault
rather than to whichever app is open.

Across the top of the window runs one strip with two things in it, both of
which belong to no app either. **The bar** in the middle searches whatever app
is open and does anything the application can do — see [The bar at the
top](#the-bar-at-the-top). It replaced a search field per app, five of them
in five shapes and places, and the command palette's dialog. **The fold
button** at its left hides the open app's sidebar (`Ctrl/Cmd \`), per app and
remembered: folding the mail app's folders says nothing about the notes app's
list of notes. A folded sidebar is one gesture away — rest the pointer on the
window's left edge, beside the app bar, or on the fold button, and it is drawn
over the app for a quick choice and goes again when the pointer leaves. Over
rather than beside, so the list you were reading does not move under you.

Settings is a dialog with tabs — General, About You, Accounts, Assistant (and,
under it, Routines, What it did, Memory and Waiting for you), Meetings, Data,
Vault — rather than a
popover hanging out of the side of the bar. It outgrew the popover twice:
once when it acquired an instructions box somebody is expected to write a
paragraph into, and again when that box had to become a *second* dialog
raised out of the first, so the application had two settings surfaces and one
of them had to close before the other could open.

Settings has an **About You** tab as well, which is where the assistant learns
whose vault this is (see [Who it works for](#who-it-works-for)) and where the
**areas** are defined, and a **Data** tab,
which is where the vault is written out as files anything can read and read
back again — see [leaving with your writing](#leaving-with-your-writing).

The **Assistant** app is the conversation: the whole window, one long thread
that carries on from wherever it was left, with the earlier ones down the
sidebar. See [Talking to it](#talking-to-it).

The same conversation follows you into every other app as a round button in
the bottom right-hand corner, because that is what it acts on there: the task
you can see, the entry you are writing. It opens a rail beside that app rather
than replacing it, and the rail can be dragged wider — a table or a fenced
block of configuration in a 340px column is a column of wrapped fragments. It
is the same thread as the page, not a second assistant, so a question started
in one is finished in the other. Every message from the rail carries what is
on screen — the open email, the selected task, the week on the grid — so
"draft a reply turning this down" knows which email; a line over the message
box says what is going along, and a click leaves it out of one message. See
[What it can see](#what-it-can-see).

Its standing work — routines, what they did, what it remembers, what it left
for you to decide — is in Settings, under Assistant. Those are things set up
once and looked over now and then, which is what Settings is for; they were
the Assistant app's four panes, and the one thing nobody could do in an app
called Assistant was talk to it. See [An assistant that keeps its own
appointments](#an-assistant-that-keeps-its-own-appointments).

The todo app has projects, tasks and subtasks — a subtask is just a task with
a parent, so the two levels the interface offers are a UI decision rather
than a schema. Everything carries a title, description, due date and time,
start date, priority, effort estimate and tags. There is a **list** view,
grouped by due date, status, priority or **goal**, and a **kanban board** whose
columns are the six task statuses. Tags go on projects, tasks and blocks of
time alike; a *purpose* goes on all three too, which is what the Overview
counts — see [areas and goals](#areas-goals-and-where-the-week-went).

Capture is the part that had to be fast, so adding a task is one line and one
Enter, and the line carries its own fields:

```
Book the flights #travel !high ~1h30 @fri @16:30
└── title ──────┘ └tag─┘ └prio┘ └est┘ └── when ──┘
```

`@` takes `today`, `tomorrow`, a weekday, `3d`/`2w`, `2026-09-12`, or a clock
time. Anything not understood is left in the title rather than silently
dropped. The field clears and keeps focus, and submissions queue rather than
being ignored, so twelve tasks cost twelve lines and twelve Enters.

### Where the time went

A task does not have a "scheduled at" field. It has any number of **time
blocks** pointing at it, each either *planned* or *actual*:

```
Project ──┬── Task ──┬── Task (subtask)
          │          │
          └──────────┴── TimeBlock   planned while ahead, actual once it ends
```

Which one is decided by the clock, not by you: a block whose end has passed
is time spent, and goals, the Overview and a task's logged time add those up.
The vault settles it on every save and once a minute after
(`Vault::settle_blocks`). The one exception is a plan that overlaps a record
of the same thing — the timer's session, say — which stays uncounted so the
hour is not counted twice. A block can also point at a project, or at nothing
(a dentist appointment), which is the shape a calendar needs.

## The calendar

Day, week and month, with three things drawn on the same grid and told apart
by weight rather than by colour — colour is already spoken for, it says which
project or which calendar something belongs to.

```
  block           solid fill, solid rail  your own time, past or ahead
  event           outlined, tinted        somebody else's calendar
  task            an outlined chip        due that day, not booked
```

A block looks the same before and after it happens, the way an event does in
every other calendar; there is no plan/record toggle. See "Where the time
went" for how a block becomes time spent.

Scheduling is dragging. Open tasks with nothing booked against them sit in a
rail on the right; drag one onto Tuesday afternoon and it becomes a planned
block pointing at that task, as long as its estimate — and drops off the rail,
because a plan you have already made is not a thing to be nagged about. Drag
blocks to move them, drag their bottom edge to resize, drag on empty grid to
make an event out of nothing; in the month, drag a block onto another day.
Everything snaps to a quarter hour. (Dragging
is the better gesture, so Enter on a task in the rail finds it the first free
slot instead — a feature only a mouse can reach is one half the people using
it do not have.)

**Where the day actually went.** The rail's top strip answers "what am I
doing right now": it offers whatever you planned for this minute, or the
meeting that is on, or a line you type, and starting it writes an *actual*
block that grows while you work. Stopping puts an end on it. Two writes for a
two-hour session — between them the length is read off the wall clock rather
than from storage, so a running timer is not a write every second.

The calendar also knows about the journal: a day you wrote something on
carries a small mark, in the week header and in the month cell.

### New events, and where they go

A new event goes to **the default calendar**. Out of the box that is this
computer: the event is a planned block of your own time, exactly as above.
Choose one of an account's calendars instead — *New events go to* at the
foot of the calendar list, or *Use for new events* on a calendar's own menu
— and from then on a click or a drag on empty grid opens an event for that
calendar, the command bar's **Book:** row puts the sentence there, and the
assistant's `create_event` does too. Each of them can still name another
calendar for one event. The choice is kept in the vault, not the window, so
the assistant, the command bar and every open window agree on it.

An event on an account's calendar has what an invitation needs:

- **A repeat** — every day, every weekday, every week on the days you pick,
  every month on a date or on "the second Tuesday", every year — ending
  never, on a day, or after a number of times. Google and CalDAV are sent an
  `RRULE`, Graph its own `patternedRecurrence`, and the server expands the
  series, which comes back through the calendar's sync like anything else.
- **Guests**, added and removed by address. The server invites them — Google
  and Microsoft by their own mail, iCloud and Fastmail by CalDAV scheduling
  — and tells them when the event moves or is cancelled.
- **A description** and a location, as plain text.

Changing an event reads it fresh from its server first — the whole
description, every guest by address, the series' rule — rather than
trusting what the last sync left, so a change made on a phone in the
meantime is not quietly undone. A repeating event asks whether a change
means this occurrence or the whole series, and an event somebody else
organised says it is theirs to change.

Moving one is the same drag as moving a block: pick it up and put it down at
another time or on another day, or drag its bottom edge to change its
length. A meeting at 10:05 moves by quarter hours from where it was, to 10:20
or 11:05, so one put back where it began has not moved. In the month, and in
the all-day band over the week, drag it onto another day and it keeps its
time. It is drawn where it was dropped straight away, faded until its server
has the change, and goes back if the server refuses. A plain move of an event
with nobody else on it asks nothing. A repeating one asks whether you mean
this one or all of them — all of them shift by the same amount, so a weekly
Tuesday dragged to Thursday becomes a weekly Thursday; a repeat that cannot
follow to another day (Monday and Wednesday, one with an ending) offers only
this one — and one with guests says they are about to be told before
anything is sent. Somebody else's meeting is not offered to drag at all,
because the sync records whose each event is. With its editor open, a drag
changes the times in the editor instead, for Save to write.

A repeat on this computer is written out as one block per occurrence, two
years ahead — the same reach an account calendar's sync has — so the grid
and the reports stay date-range scans with no recurrence engine near them.
Each block is still yours to move or delete on its own; *Apply changes to
following* rewrites the rest of the series from the block you are on, and
deleting one asks whether you mean it, the rest from there, or all of them.
Guests need a server to invite them, so an event on this computer has none.

### Other people's calendars

Google, Outlook and Apple all publish a calendar as an
[iCalendar](https://www.rfc-editor.org/rfc/rfc5545) feed at a secret URL, and
all three let you revoke that URL without touching the account. Paste one in
and its events appear on the grid, read-only, in a colour you choose. A
`.ics` file can be imported instead, and any other publisher of a feed works
the same way — a team calendar, a fixture list, your country's public
holidays.

Subscriptions rather than accounts, by default. There is no OAuth client
registered with a vendor, no redirect server, no token to refresh and no
scope that could grow later — which is the only arrangement that keeps
working for an application that is a binary you built yourself rather than a
product with a client id. The honest trade: **a feed is one way.** Nothing
you do here reaches it; for a calendar you can add events to, sign in to its
account instead.

### Calendars that sign in

A calendar can also come from an [account](#accounts) instead of a feed —
the same record mail uses, with calendar switched on for it. That buys two
things a feed cannot: a token revoked from the provider's own settings
rather than a secret URL that has to be regenerated, and a sync that asks
only for what changed since last time rather than downloading the whole
calendar again.

Where that sync goes depends on who is asking. Google's calendars come
through the Calendar API rather than through CalDAV, even though Google
publishes a CalDAV endpoint of its own (`apidata.googleusercontent.com`) —
the REST API is the stabler of the two, and this application already has a
client for it. Microsoft's come through Graph's `calendarView/delta`, which
hands back only what changed since the last page, with `Prefer:
outlook.timezone` so the times that arrive are already in the calendar's own
zone rather than UTC. iCloud, Fastmail, Yahoo and a self-hosted server all
speak CalDAV instead, over `libdav`: discovered the way RFC 6764 describes —
a principal URL, then a calendar-home-set, then the calendars inside it —
and kept current with an etag diff or, where the server advertises it, the
RFC 6578 `sync-collection` REPORT this application writes by hand, because
`libdav` does not implement that one request.

Unlike a feed, these can be written to — see [New events, and where they
go](#new-events-and-where-they-go) — but never by editing the copy here. A
change goes to the server, and once the server has said yes the calendar's
own sync brings it back, exactly as it would bring back one made on a phone:
one way into the vault for every change, whoever made it, which is what
keeps the sync's tokens, etags and ids honest. Google is written with
`events.insert` and `patch` (`sendUpdates=all`, so guests hear), Graph with
`/me/events`, and CalDAV with a `PUT` guarded by the resource's etag, so an
event changed on the server since the last sync is refused rather than
overwritten. A calendar its server says this account cannot change —
somebody else's, shared to read; a holidays calendar — is marked read-only
and never offered for a new event. An account signed in before events could
be written holds a read-only grant, and asks to be signed in again, once,
for the wider one: `calendar.events` beside `calendar.readonly` for Google,
`Calendars.ReadWrite` for Microsoft — still not the all-powerful `calendar`
scope, which could delete or reshare a whole calendar.

Recurrence is still expanded once, at sync, but through a different reader
than a plain feed's —
`calcard`'s own engine, because CalDAV and Graph hand back `RRULE`-bearing
events and delta pages rather than one static document, and a second,
hand-rolled expander for that shape would be the DST-boundary risk the
[three-model section](#three-models-one-for-each-size-of-work) warns
about elsewhere, just doubled. An invitation that arrives in **mail** —
accept, tentative, decline — sends its reply as an ordinary email back to
whoever organised it, rather than through the calendar API: it works the
same for a calendar this application can write to and one it cannot.

Some care went into a feed's parts that are easy to get wrong:

- **Recurrence is expanded at sync time, not at draw time.** A weekly
  stand-up arrives as one `VEVENT` with an `RRULE` and is stored as one row
  per week within a window of a year back and two forward. That makes the
  grid a date-range index scan with no recurrence engine near the draw path,
  at the cost of some rows. `RECURRENCE-ID` overrides — the week the Tuesday
  stand-up moved to Wednesday — replace exactly the occurrence they name.
- **Time zones come from the system database, not from the feed.** A
  `VTIMEZONE` block is read for its `TZID` and its offset rules are ignored,
  because the machine's tz database knows about the rule change the feed was
  generated before. Windows zone names (`W. Europe Standard Time`) are
  mapped; a floating time is read in your own zone, which is what a floating
  time means.
- **Calendars refresh in the service, not a window.** One supervised task,
  running from unlock to lock whether or not the calendar has been opened,
  because the meeting notices and the tray read these events with no window
  at all. An account's calendars are asked what changed every 15 minutes; a
  feed, which sends everything each time, is fetched hourly. A calendar has to
  have been failing for an hour before a notification says so, since the first
  pass after a laptop wakes usually finds no wifi yet.
- **A failed refresh keeps what was already there.** A captive portal, an
  expired link, a 200 with an error page in it: all of them parse to zero
  events, and all of them would otherwise empty a working calendar. Anything
  that is not an iCalendar document is refused before it can replace one, and
  the reason is recorded beside the calendar rather than raised as a dialog —
  the same rule an account calendar's own sync follows when a provider
  answers with nothing usable.
- **The feed URL is a credential** and is sealed like everything else — never
  in a clear column, and never in an error message, which is a place error
  strings have a habit of ending up. An account calendar has no URL of its
  own to leak: its credential is the account's, sealed once in
  `record_secrets` and never repeated per calendar.

The network. This application has no telemetry, no update check, no crash
reporter and no analytics. Two features from the very first version open a
socket — refreshing a subscribed calendar, and looking up what a book is
called — and both do it through one client in `crates/jatayu-service/src/http.rs`,
so the timeout, the redirect limit and the size cap are decided once. Every
feature that has since joined that client — a calendar account's own sync,
a remote image, sending a call's speech to a transcriber you configured — is
decided by the same settings, and named below. `jatayu-core` still has no
async runtime, no TLS stack and no way to reach the network at all, which is
what keeps the difficult halves — RFC 5545, recurrence and zones on one
side, five reply formats and five rating scales on the other — testable
offline. The webview's own permissions are unchanged and remain none: its
content security policy allows no outbound connection, so neither a feed's
contents nor a search result can cause a request of their own.

Mail, account calendars and meeting notes open sockets of their own, and
every host any of them can reach is named here rather than left to a packet
capture to discover:

- **The account's own IMAP and SMTP servers** — whatever you configured or a
  preset filled in — over TLS, for the mail a mail-enabled account fetches
  and sends.
- **The OAuth authorisation and token endpoints of the provider you
  configured** — Google's, Microsoft's, or whatever a custom account's
  preset names — only while signing in and while a token is being renewed.
- **`www.googleapis.com`, for a Google account's calendar**, and
  **`graph.microsoft.com`, for a Microsoft one** — only once calendar is
  switched on for that account, never for mail alone. iCloud, Fastmail,
  Yahoo and a self-hosted server are reached at the host their own account
  names, over CalDAV.
- **An image host, only for a sender you have allowed or a message you asked
  to load images on this once** — fetched by the app's own protocol handler,
  never by the message, so the sender learns nothing from you opening it.
- **The model provider you configured, and only for mail features you have
  separately switched on** — categorising, summaries, auto-drafts and the
  assistant's own mail tools each stay off until you turn them on, per
  account, and each says so at the switch.
- **The speech model you chose in Settings → Models — OpenAI, Google, or a
  compatible server's base URL — and only while a call is being recorded for
  [meeting notes](#meetings).** What travels there is speech, cut from silence
  locally first, never a whole recording and never a voiceprint. Choosing "on
  this computer" instead sends nothing anywhere; a call is transcribed with
  nothing leaving the machine.
- **The pinned address a local speech model is downloaded from, only while
  you press Download.** Every byte is checked against a SHA-256 recorded in
  this application's own source before it is trusted, and nothing is
  fetched again once it is.

Nothing above is contacted unless the account, the calendar, or the feature
it belongs to is turned on — the same rule the two original sockets follow.

## Meetings

When a calendar event that looks like an online call starts — a join link
from Zoom, Google Meet, Teams, Webex, a Slack huddle or a dozen other hosts,
with at least one other attendee — the app asks *"Take notes for Design
sync?"*. Nothing is recorded until you say yes. That is the **Ask** mode,
and it is the default. **Always** records every detected call on the
calendars, or the areas, you choose, without asking, and still shows the
recording pill the whole time so it is never silent about it. **Off** never
offers at all. *"Never for this meeting"* turns the offer off for that
whole series, not just the occurrence that prompted it; *"Not now"* only
skips it for the rest of this session. A call that is not on the calendar
can be started the same way from the notes app.

**Two tracks, from the moment recording starts.** The microphone is you.
Whatever the computer plays is everybody else, captured as its own track
rather than picked out of the microphone's echo of it — the cheapest
speaker identification there is, and for a one-to-one call the only kind
needed. Without headphones your own track ends up carrying the call too,
and the pill notices and says so the first time it does: *"Using speakers?
Headphones give cleaner notes."*

**Where the audio goes depends on what you choose, and nothing is chosen
for you.** The switch stays off until a speech model is chosen, on its own
card in **Settings → Models** — a platform setting rather than a meetings
one, so anything else that turns speech into text uses the same model and
key. Pick **on this computer** and a call never leaves the machine — a downloaded,
checksummed local model does the recognising, entirely offline. Pick
**OpenAI**, **Google**, or a compatible server's base URL (whisper.cpp's
`server`, Speaches, anything else that speaks OpenAI's transcription API)
and speech — never silence, cut out locally first — is uploaded in chunks
as the call happens. Either way, the audio is deleted the instant the note
is written; what stays is the transcript, with its timings and its
speakers.

**Voices are optional, biometric, and never leave the vault.** Off by
default. Turned on, a voice heard on a call is matched against a
*voiceprint* — yours, from a 20-second recording made once in the Meetings
tab, and anyone else's you have since named — never uploaded, never shared
between vaults, and deletable one at a time or all at once. A voice nobody
recognises is labelled "Unknown 1" and shown as a chip reading *"Who is
this?"*: pick an attendee or type a name, and every occurrence of that
label in the note is relabelled with it, with the option to rewrite the
summary now that the name is known.

**The summary is written by the assistant's own model** — whatever is
already configured in the Assistant tab, not a separate or cheaper one —
against a template you edit in the Meetings tab: a heading is kept exactly
as written, and the text beneath it is an instruction the model replaces
with real content. The template can be checked for problems and previewed
before you save it.

Recording is native — the webview is never given microphone access — which
is also why this is **desktop only**: there is nothing to record from a
browser tab or a headless `jatayu serve`, though a paired desktop client
records the same way the machine holding the vault does. **Linux** needs a
running PipeWire session for the call's own track (the microphone still
works without one, just not the other side of the call); **macOS** needs
14.6 or later, for its Core Audio process tap; **Windows** captures through
WASAPI loopback. Linux is the only one of the three tested against a real
call so far.

## Notes

A journal entry is filed under a date, in a journal, and that is most of what
it is for: the question it answers is what happened on the fourteenth. A
recipe, a reading list, the notes from a call and the draft of a difficult
message answer nothing of the kind, and until there was a Notes app there was
nowhere for any of them.

A note is an entry without a journal and without a date. It has a title,
because a note is looked for by name; it has no date, because the day a recipe
was typed is not how anybody finds it again. Everything else it shares with an
entry: the same rich text, the same tags, the same optional purpose, the same
photographs dropped onto the page.

Sharing the *editor* is the part that mattered. `RichText` is one component —
the toolbar, the ProseMirror document, the media pipeline, and both of the
effects carrying the scar tissue about carets — and the journal and the notes
app each wrap it with their own page around it. An entry's page has a date, a
tracker strip and its own Delete; a note's has a tag row and nothing else. A
second editor would have been a second place to fix the caret bugs.

Search covers both, from one index. Ask for a half-remembered phrase and it is
found wherever you wrote it down, and each hit says which kind of thing it is.
Naming a journal narrows to entries, because a note is in no journal and
returning one anyway would be answering a different question.

It is also where the assistant puts prose. A routine that reads your week and
has three paragraphs to say has nowhere good to put them otherwise: an entry
would file a report under a day as though somebody had lived it, and three
hundred and sixty-five of those are not a journal.

## The library

A shelf for the things you mean to get to. Books, movies, TV shows, music,
games, articles, podcasts, restaurants, recipes, drinks, places and the
people you know, out of the box — and whatever else you keep a list of, because a *kind* is a record in the
vault rather than a variant in the source.

```
  Kind ────── Item ────── LogEntry
 (Books)     (Dune)      started 3 Mar, finished 2 Apr, ★★★★½
```

It stores metadata and nothing else: not the book, the fact that you want to
read it, that you started it in March, and what you thought when you finished.

### A kind is data

Adding "Board games" or "Wines" is something you do in the sidebar, not
something we ship. A [`Kind`] carries its own name, icon, colour, extra
fields — Author, Pages, ISBN — and, more usefully than it sounds, its own
**verbs**:

```
  Books        To read   Reading    Read
  Movies       To watch  Watching   Watched
  Games        To play   Playing    Played
  Restaurants  To try    Booked     Been
  Drinks       To try    On hand    Tried
```

A person *reads* a book, *watches* a show and *plays* a game, and an
application that insists on "in progress" for all three reads like a form.
The filter bar, the cards and the detail panel all speak the open shelf's
language.

A shelf can also be **hidden** rather than deleted, the way an unticked
calendar is hidden rather than unsubscribed from — and hidden shelves are
listed, faintly, at the foot of the sidebar with a count and one click to
bring them back. That last part is the whole feature. A hidden shelf still
holds its items, they still appear under *Everything*, they still count in the
tally at the bottom of the panel and they still come back in search; a shelf
that could go missing with no way to find it again would be the worst kind of
missing, which is the kind where the data is plainly still there.

Fields can **offer values as you type** without insisting on them. The
Places shelf starts with a *Type* field that offers Hike, Museum, Play area,
Park, Beach and the rest, plus anything you have already typed there, so a
shelf holding a walk and a gallery can be searched for either — and the one
sort of place nobody thought of is still one you can write down.

**Recipes and drinks** keep what it takes to make them. A recipe has a
course, a cuisine, how many it serves, how long it takes, where it came
from, and its **ingredients** and **method** — *list* fields, one entry to a
line, drawn as sections of their own at the panel's full width rather than
as rows beside a label. **Drinks** is one shelf for the beer, the whiskey,
the wine and the negroni, with a *Type* field offering Beer, Whiskey,
Cocktail, Mocktail and the rest, then a style, the ABV and where it is
from. A cocktail fills in its own ingredients and method too; a beer leaves
them as two small buttons rather than two empty boxes. Rating it, logging
each time you have it and noting what you thought work as on every other
shelf.

**Contacts** is a shelf of people: how you know them, an email, a telephone
number, a birthday, and the log as a record of when you last caught up. It
is the one seeded shelf that **never looks anything up** — typing a friend's
name does not send it to a search engine — and any other shelf can be set
the same way with **Look things up on → Nowhere**.

**Keeping in touch** (Settings → Keeping in touch, off until switched on)
works from that shelf. Put somebody in a **circle** — Inner circle, Close,
Occasional, each with its own number of days — or give them a number of
their own, and the card says how they stand ("12 days overdue · Every 2
weeks · Last caught up 10 Oct by phone"); **Due to get in touch** sorts the
shelf by it. Each catch-up in the log says how it happened: a call, a
message, in person. Every night the day's journal is read by the small model
for who you were in touch with, and each person it names is logged against
their card; a name that fits two contacts, or nobody yet, is asked about as a
proposal rather than guessed. Mail you send to somebody's address and small
meetings they are at are logged with no model at all. A few overdue people a
week become **proposed tasks**, ticking one off counts as the catch-up, and a
birthday, a date on their card or a festival they celebrate (from an all-day
event on any calendar) is proposed a couple of days ahead with a reminder
that morning. Any proposal not accepted is gone a week after it was made. See
`docs/plans/keep-in-touch.md`.

Seeded shelves are **upgraded once** when a release changes them — Films
became Movies, Series became TV Shows, Places gained its type, Contacts
arrived; later Recipes gained its ingredients and method, and Drinks
arrived; then Contacts gained a circle, a frequency, other names, what they
celebrate and dates to remember. A shelf you renamed keeps your name, a field you had already added
is not added twice, a Drinks shelf you made yourself is not doubled, and a
shelf you deleted after the upgrade stays deleted.

What is deliberately *not* per-kind is the status itself: `wishlist`,
`active`, `paused`, `done`, `abandoned`, closed, the same five everywhere.
That is what makes "how long do things sit on my wishlist" a question you can
ask across every shelf at once — the same argument that keeps the todo app's
board columns a fixed set. A kind chooses the word, never the state.

### What happened is a record, not a field

An item does not have a "date watched". It has any number of dated log rows
pointing at it:

```
  started    3 March
  progress   page 240, 20 March
  finished   2 April          ★★★★½   "Holds up."
  revisited  1 September
```

One field would overwrite the previous answer every time, and "how many times
have I been back to that restaurant", "I re-read it and liked it less" and
"what did I get through this year" would all be unanswerable. It is the same
shape, and the same argument, as the todo app's time blocks.

Marking something read does all three parts at once: it sets the status, it
fills in the finish date, and it adds the log row. An interface that had to
remember to do all three would eventually do two.

### Ratings

Stored out of a hundred, shown out of five, half-stars offered. The wide
scale is so that somebody else's 82% survives being imported without being
rounded into your own opinion of it; the narrow one is because ten positions
is about as fine as an opinion of a film actually is. Your rating and theirs
sit on separate rows and are never merged.

### Metadata from the web

Type a title and the shelf goes and finds out what it is — the cover, the
author, the year, the page count, the blurb, an aggregate rating. Which
source it asks depends on the shelf:

| Shelf | Source | Because |
|---|---|---|
| Books | Open Library | covers, page counts, ISBNs, ratings |
| Movies, podcasts | iTunes Search | artwork at a usable size |
| TV shows | TVmaze | the network, the genres, the year it began, a portrait |
| Music | MusicBrainz, with covers from the Cover Art Archive | the year the record came out rather than the year of the remaster on sale |
| Games | Steam | poster art, and the store's own page for who made it, when, and what it is |
| Restaurants, places | OpenStreetMap | an address, often a cuisine and a phone number, and what sort of place it is |
| Drinks | Wikipedia | an article and a picture for every classic cocktail, distillery and brewery |
| Anything general | Wikipedia | a summary and a thumbnail |
| Articles, recipes | a plain web search, then the page you pick | there is no catalogue of these, but a recipe page carries its own recipe |
| Contacts | nowhere | a person is not a search query |

Any shelf can be pointed at a different one: right-click it and pick under
**Look things up on**. The table is where the seeded shelves start, not
where they have to stay, and a shelf you invented yourself — Wines, Board
games — starts on whichever of these the assistant thought fit.

When a catalogue draws a blank it falls through to **Wikipedia** and only
then to a plain web search. That middle step is there because of what the
last one returns: a web search answers with *pages* — "Dune (2021) — IMDb",
"Buy Dune on Blu-ray" — and what a shelf wants is the thing, which is what an
encyclopaedia article parses into. The plain search is still the last resort,
and when it runs it is told what kind of thing it is looking for, so "dune"
on a movies shelf is searched for as "dune film". So is a shelf whose *own*
source is Wikipedia or the web, which is in a fallback's position from the
start: "pale fire" on Drinks is "pale fire drink", or it is Nabokov. The
order is one list, `SearchRequest::attempts`, walked by both callers so
neither can drift.

Pressing Enter with lookups on takes the answer without anybody seeing it,
so from a general source it takes one only when every word typed is in its
title. "Negroni" is taken; "India pale ale", for a beer called Pale Fire,
is not, and the card stays as typed with **Look this up** a click away. A
catalogue's first answer is taken as before, since it only holds the kind
of thing the shelf does.

Every one of them works with no API key, no account and no client id
registered to a vendor. That is a constraint rather than a coincidence: this
is an application people build themselves and run offline by default, and a
feature that stops working the day a free tier changes is a feature that
should not have shipped. It is also why the famous names are absent: TMDB
and RAWG are better at films and at games than anything here, and both are
an account, a key and a settings box away — a source that has to be set up
is a source that is off on the first run, which is the run this feature
exists for.

One source asks a second question, and only ever about the result you
picked: Steam's search answers with a name and an id, so choosing a game
fetches that game's store page for the developer, the year, the blurb, the
genres and Metacritic's score — which is recorded under *Metacritic's* name,
not the shop's. Eight results would have been eight requests for seven games
nobody is adding.

A plain web search asks one too, of the **page you picked**. Nearly every
recipe on the web carries the whole recipe as structured data, for search
engines to draw their recipe cards from, so picking one fills in the
ingredients, the method one step to a line, how many it serves, how long it
takes, the picture and the site's own rating — under the site's name — and
replaces the search engine's "Classic lasagne recipe | BBC Good Food" with
the recipe's own "Classic lasagne". A cocktail page does the same for a
drink. A page that is not a recipe only fills gaps: a picture, the name of
its site, and a sentence where the search had none — which is what gives an
article a cover — but not its title, since a page's own title can be the
consent wall it redirected to. Nor its author or date, which on a Books
shelf that fell back to the web would credit a reviewer with the book. The
page, and its picture, are fetched the way the assistant reads a page —
public addresses only, every redirect checked — because both addresses came
off the internet; every cover is fetched that way now, for the same reason.
Invisible characters are stripped on the way in, and an advertisement in
the search results is never offered.

**Paste an address** into the add line and it is not searched for at all:
the one suggestion is that page, and adding it reads the page as above, so
a recipe someone sent you is one paste and one Enter from being on the
shelf with its ingredients. The assistant's `look_up_item` reads an address
the same way, held to the same check as its `read_web_page`: an address you
gave it opens straight away, one it composed asks you first.

**Search for a picture** when no lookup has the right cover — a dish, a
bottle, an edition nobody catalogues. The magnifier under the cover searches
Bing for the title and byline (Wikimedia Commons when Bing has nothing) and
shows a grid; picking one saves it as the cover. DuckDuckGo, which answers
the plain web search, now meets an image search with a bot check, and its
pictures were Bing's anyway. The grid's thumbnails come through the app, on
a cover's terms, and none of them is kept. The assistant can do the same:
`create_item` and `update_item` take an `image_url` — a catalogue's own cover
from `look_up_item`, or one from `search_images` — and download it into the
vault with the item.

Four rules hold this together, and the last two are the ones worth stating:

- **Adding never waits on the network.** The item is written first and
  enriched after, so a train tunnel costs you a cover and not the note you
  were trying to make. If nothing was found, it says so and the thing is
  still on the shelf.
- **Nothing is looked up unless you ask.** There is no background enrichment
  of a shelf, and the `✨` beside the capture field turns even the as-you-type
  suggestions off. No identifier of yours is ever sent; the core builds every
  URL and adds nothing to them.
- **Metadata fills gaps and never argues.** A title you typed survives a
  lookup that disagrees with it. Your notes, your rating and the status are
  not metadata and cannot be touched — not even by the explicit "look this up
  again", which is allowed to replace the byline and the details and nothing
  else, and not a recipe's ingredients or method once you have written in
  them. The rule lives in `websearch::apply`, in Rust, where it is tested.
- **A cover is downloaded, never linked.** It goes into the same
  content-addressed, chunk-encrypted blob store that holds photographs in a
  journal entry, and is drawn through the `jatayu://` protocol. An
  `<img src="https://covers…">` would have been less code and would have told
  a stranger's server which books are on your shelf every time you opened the
  app. It is also not possible: the webview's content security policy allows
  images from `'self'` and `jatayu:` and from nowhere else, which is the
  check that outlives the reason. On the way in it is made a cover's size —
  no more than 800 pixels on its longer side, turned the right way up, and
  re-encoded as a JPEG at quality 85 — however it came: a lookup, a picked
  or pasted address, a file, or the assistant. A shop's 2560-pixel jacket
  becomes a few dozen kilobytes that look the same on a card, and a
  photograph loses the camera's notes, including where it was taken. A
  picture already that small is kept as it came, and one that cannot be read
  (an SVG, say) is kept as before.

### Web search is a facility, not a feature

Nothing above is private to the library. Searching the web is a core
capability that any part of the app can reach for, in three layers:

```
  jatayu_core::websearch       builds every URL, parses all five reply
                               formats, ranks and merges — and cannot open a
                               socket, which is why it is all under test
  jatayu_service::websearch    opens the socket. Timeout, redirect limit and
                               size cap shared with the calendar fetcher
  ui/src/lib/websearch.ts      the `web` object components hold: debouncing,
                               cancellation, caching, and an error you can
                               render
```

```ts
import { web } from './lib/websearch'

// One-shot: a button was pressed.
const { results, error } = await web.search('nyquist rate', { source: 'wikipedia' })

// As-you-type: debounced, and every answer that is not the latest is dropped.
const search = web.live((outcome) => (hits = outcome.results))
search.type(value, { source: 'openLibrary' })
```

The second is the one that matters. Without the generation counter behind it,
typing "dune" fires four requests and the answer to "dun" can arrive after
the answer to "dune" and win — a race that shows up as a suggestion list
flickering to the wrong thing and staying there. It is checked in
`ui/scripts/library.test.mjs`, by making the answers arrive out of order on
purpose.

## Reading

A PDF, an EPUB, a Markdown or text file or a web page in your files folder
opens in a reader, with its contents beside it, a search inside it, and the
assistant on the right. It opens where you left off. A library item can own
its files — a book's EPUB, an article's PDF — and **Read** on the item opens
it; **Add to library** on a file makes the item, filled from what the file
says about itself (an EPUB's title, authors and its own cover; the DOI on a
paper's first page, looked up with Crossref).

Ask about what you are reading, by typing or by voice. The assistant is told
which document is open, which pages are in view and what you selected — by
page and paragraph, never by quoting the page into every message — and reads
what it needs: the contents, a page range, a chapter, or a search inside the
book, so "who is Mortimer?" is a search and a read of where it lands rather
than a read of the whole novel. Its answers cite the page, and the citation
opens the reader there. A document that is not open works the same way: a
library item's file, a file found by name, or a search across every indexed
document.

Only files in the folder you chose in Settings → Files are read, and only that
folder is indexed — the whole of it, or the folders you name there. Each
document is parsed once and kept, sealed, in the cache directory, keyed by its
contents, so a moved or renamed file is not read again. Sealed files open and
can be asked about, but are not indexed: they have no folder to choose. See
`docs/plans/reading.md`.

### Office files, recordings, films and pictures

The same reader and the same questions work for **Word, PowerPoint, Excel,
OpenDocument, CSV and RTF** files, read by our own code over the archives and
XML they are made of (no office suite): a deck's slides are its pages, with
their speaker notes; a spreadsheet's sheets are its sections.

**Recordings and films are transcribed** by the transcriber chosen in Settings
→ Models — podcasts, audiobooks, voice memos, lectures, videos — into
paragraphs that know when they were said, with the file's own chapters (an
M4B's, an MP3's) as headings. The assistant quotes the time, and the citation
plays the file from there; while one plays, "what did she just say?" reads the
paragraph at the playhead. Music is left alone, found by its tags and any
lyrics it carries, unless you ask. **Pictures are described** by the Small
model (else Medium), made small and stripped of where they were taken first,
with any words they show read out, so "the receipt from the bakery" finds
the photo. A transcript or a description is made once and kept beside the
vault, sealed — never in your folder — and a long transcription carries on
from where it stopped after a restart.

Three switches under Settings → Files decide what is read unasked (recordings
and films, music, pictures), within the folders you index; anything can be
read on demand from its inspector, or by asking about it. A file you hand the
assistant in a chat is started the moment it arrives, and an attachment in
your mail — a deck, a PDF, a voice note — can be read the same way. An
**Audiobooks** shelf in the library takes a recording, filled from its tags
and cover. See `docs/plans/extraction.md`.

**Files put themselves on Library shelves.** With "Put books, films and shows
in the Library" on (Settings → Files → Library, on by default), an EPUB or a
book in PDF goes to Books, a PDF with a DOI or arXiv number to Articles, and
audiobooks, films, TV episodes (under one item for their show), podcast
episodes and albums (one item for all the tracks) to their shelves, filled in
from what each file says about itself. It reads the folders chosen under
Documents, and an item you delete is not added again. "Add to library" on a
file follows the same rules, and the assistant has a `shelve_file` tool. See
`docs/plans/catalogue.md`.

## Accounts

An **account** is a vault-level record for a mailbox provider you sign in
to — Google, Microsoft, iCloud, Fastmail, Yahoo, or any other IMAP server —
holding how to reach it and how to authenticate. It is not owned by the mail
app: mail asks it for a mail scope, the calendar asks it for a calendar
scope (see [Calendars that sign in](#calendars-that-sign-in)), and a later
feature can ask for a third, without any of them holding the credential
themselves. **One account, several switches** — mail and calendar are each
turned on independently, so a work account can serve one and not the other.

Signing in is either OAuth or a password, depending on what the provider
offers. Google and Microsoft sign in with **your own OAuth client id**,
registered in your own developer console rather than one this application
ships. That is a deliberate trade, not an oversight: an application built
and shared as source, with no vendor account of its own, has nothing to
submit for Google's restricted-scope review or a CASA assessment, and
nothing that could be revoked out from under everyone who uses it at once.
Filling in a client id costs ten minutes with the setup guide beside the
field; a built-in one is a preset with that field already filled, for
whoever decides later that the verification it needs is worth paying for.
**iCloud, Fastmail, Yahoo and a self-hosted or university server** sign in
with an app password instead — a second, single-purpose password the
provider can issue and revoke on its own, never your ordinary one.

Two warnings the setup guide puts where they cannot be missed. A new Google
OAuth project starts in **Testing** mode, where a refresh token expires
every seven days and sign-in quietly stops working a week after it looked
fine — the guide's first instruction is to **publish the project as "In
production"** instead. And a work or school Microsoft tenant may need its
administrator's approval, or IMAP and SMTP AUTH turned on for the mailbox,
before sign-in will work there at all.

### What agents may do

Every account carries its own answer to "what may an agent do with this
mailbox": read, draft, edit, remove — to Trash, never permanently — and
archive, and, separately, send. One switch per permission, in two columns —
the chat assistant and any client connected over MCP — because the two can
disagree about the same account. **Reading, drafting, editing, removing and
archiving are on by default for both.** **Sending is off for both**, and
turning it on for MCP still routes every send through the same undo window
a person's own send goes through — it is queued, not fired.

The chat assistant needs one thing more before any of this applies: a
sentence — "your mail will be sent to *(provider)* when you ask about it" —
ticked once per account, naming the model provider actually configured right
now. Change the provider and the tick clears, because the sentence was a
promise about a particular one. MCP needs no such tick: connecting a client
there was already the choice this consents to.

## Mail

An app on the bar for accounts with mail switched on. It speaks IMAP and
SMTP — nothing proprietary, no vendor SDK — because the trait it syncs
through, `MailSession`, is this application's own; a provider whose only
API is not IMAP is an adapter that trait admits, not a rewrite. Superhuman
is the bar for feel it was built against: a split inbox, keyboard first,
undo send, snooze, categories, and drafts written ahead of you.

**Everything is offline.** Every message, every body, every attachment —
subject to a size cap you can set — is kept in the vault, sealed the way
everything else here is. Opening a thread is a read of this computer; the
server is reconciled with on a schedule and never waited on for a keypress.

### How a mailbox arrives

Adding an account does not mean a wait before anything shows. The first
sync is three passes, newest first: **headers**, in batches, so the list is
usable the moment the first batch lands; **bodies**, fetched raw into the
pack store and parsed, sanitised and indexed as they arrive, with
attachments extracted from those same raw bytes in the same pass rather
than fetched a second time. After that, one long-lived task per account
holds an IDLE connection on the inbox and polls the rest on a cadence,
stopping when the vault locks and resuming from where it left off on
unlock. Opening a thread never waits on any of this.

### Sending, undoing, and coming back later

Every action — archive, star, move, label, snooze, send — writes the local
row and queues an op on the account's outbox in the same stroke, so the
interface never waits on a server for a keypress, and a failure that turns
out to be permanent reverses the local change and says so beside the
thread, rather than leaving it stuck. **Undo send** is that same mechanism
with a short delay before the op is allowed to run — five to thirty
seconds — and **send later** is the identical op with whatever delay you
chose; cancelling either just cancels the op. Both survive a restart,
because the outbox is a table, not a timer in a window.

**Send later** offers the moments people actually pick — later today, this
evening, tomorrow morning or afternoon, Monday morning — or any date and
time. Everything waiting to go out is listed under **Scheduled**, beside
Drafts, where a send can be moved, sent now, cancelled back into Drafts, or
reopened to edit; each of those is the same cancel-and-queue the outbox
already does for undo, so none of them can race the send itself.

**Snooze** (`H`) takes a thread out of the inbox and brings it back at the
time you asked for, entirely on this computer — the server is never told a
thread was snoozed, so there is nothing to undo on it if you change your
mind before it returns. **Snoozed** lists what is away and when each comes
back; unsnoozing from there returns it at once.

### Finding your way around

Mail is three panes — folders, threads, the open thread — and both edges
between them drag; the widths are remembered. Threads are grouped under
Today, Yesterday, Earlier this week, Last week, Earlier this month, Last
month, and then by month. Reply, Reply all and Forward open the draft
right under the thread it answers, not in a box over it; only a new
message opens on its own. Gmail's own labels show by the names Gmail
shows them under — Inbox, not `\Inbox` — and the ones that only repeat a
folder or a star (Sent, Drafts, Starred, Important) are not listed twice.

### Search

Typed the way Gmail already trained you to: `from:`, `to:`, `cc:`,
`subject:`, `in:`, `has:attachment`, `is:unread`, `is:read`, `is:starred`,
`before:` and `after:`, with `OR` and a leading `-` to exclude. It runs
through tantivy, embedded and incremental, writing its segments through a
sealed `Directory` of this application's own rather than a plain folder
tantivy would otherwise trust the filesystem with; decrypted segments are
cached in memory, capped and least-recently-used, so an immutable one is
decrypted at most once a session. Results are ordered by date and then by
message — not by tantivy's own relevance score, because a mail search wants
the newest match first, the same way the plain list does.

### Remote images

Off until you allow a sender, or ask for a particular message once. When
allowed, an image is fetched by the app's own protocol handler — never by
the message, so opening it tells nobody's server anything — through a
second HTTP client whose resolver and redirect policy both refuse a private
or loopback address, closing the gap a one-time check alone would miss (a
redirect can still aim somewhere the first look did not see). The address
it fetches carries the message's own id in its path, not a bare token, so
an image can never be served against the wrong message.

### Reading a message

A message's HTML is sanitised exactly once, at sync, in Rust: a first pass
rewrites every remote image and `cid:` reference to this application's own
addresses, a second removes everything with behaviour — scripts, event
handlers, anything a browser would execute. The interface draws the result
in one reused sandboxed frame, never `allow-scripts`, with its own
content-security-policy tag inside the document as a second wall, in case
the first one missed something.

### The split inbox

Threads sort into categories — priority, important, other, newsletters,
notifications, and ones you name — decided by rules that run on this
device and are always on: mailing-list headers, known newsletter senders,
and corrections you have made before. A model finishes what the rules
cannot place with confidence, and summarising a long thread and drafting a
reply ahead of you both go through that same model — but all of them stay
off until mail's assistant features are turned on for that account and the
sentence naming which provider they go to is ticked, exactly as the chat
assistant's own mail tools require.

**Priority** is the first tab: the mail that is waiting on you. A thread
gets there three ways. Mark it yourself (`!`), and that thread alone moves.
Say "always priority from this sender", and everything they send lands
there, the same standing correction any other category move makes. Or,
with categorising on, the model reads what reached Important and promotes
what plainly needs you soon — a direct question, a deadline, someone
waiting — and says no more often than yes. Your own mark always outranks
the model's: a thread you took out of Priority stays out.

**Follow-ups** sit above everything else in the Inbox, the way Superhuman
shows them: **Needs your reply**, mail somebody is waiting on you to
answer, and **Follow up**, mail you sent days ago that nobody has answered
and that asked for something, ready to nudge. With a decision model sorting
your mail, it also reads the last two weeks for these, under the same switch
and over the same parts of a message, plus your own last message for a
nudge. Cold outreach is the case it is built around: newsletters, automated
mail and mail not addressed to you are never asked about, "cold outreach"
is an answer of its own rather than an exception to remember, and mail from
somebody you have never written to has to clear a higher bar. Answer the
thread and it leaves the top; tick **Not needed** and it stays off until
something new arrives. A nudge can be written for you from the thread, in
your voice. How far back it looks, and how long a message waits before it is
offered as a nudge, are under Settings → Mail sorting.

### Writing in your own voice

With **Writing help** on for an account, opening a thread offers three
short replies beside Reply, Reply all and Forward: first the one you would
most likely send, then two that take another line where the message leaves
room for one — not this time, a question back. Pick one (or press `1`, `2`,
`3`) and it opens as a reply, ready to change and send; nothing is ever
sent for you. While writing, **Write** (`Mod G`) turns a few words ("yes to
Thursday, ask for the agenda") into the message, and **Improve** polishes,
shortens, lengthens, warms up, formalises or just corrects what you wrote,
or the part of it you selected — either one only ever rewrites what is
above the quoted message, and Undo puts back exactly what was there.

Every one of these, and the drafts written ahead of you, is written to
sound like you rather than like a model. Your sent mail is read on this
computer into a profile of how you write — how you open, how you sign off,
how long you run, whether you write in lowercase, use exclamation marks,
em dashes or emoji — and the request carries that profile and a few of
your real messages, ones to the same person first. The phrases that give
model writing away ("I hope this email finds you well", "please don't
hesitate to reach out") are forbidden in the request and removed again
from what comes back, and nothing a model writes is let into a draft as
HTML: it answers in plain text, which is escaped here.

**Settings → Mail writing** is where you tell it what your sent mail cannot:
how you want to sound, in your own words. That goes with every reply, draft
and rewrite, the assistant's included, and wins over what was measured.

It also learns how you answer. The examples it is shown are your replies
beside the messages they answered, not loose sent mail, and once you have
sent a few replies (at most once a day) the medium model reads your recent
ones — each next to the message it answered and, where there were some, the
replies that were suggested for it — and rewrites a short list of notes on
how you reply: that you say yes in one line, that suggestions keep being cut
in half before you send them. Those notes go with every reply, draft and
rewrite, under your own words, which win. They are on the same page, to
read, correct or forget, with **Learn now** beside them; switch learning off
there and nothing more is read for it.

The same page can let the three replies and **Write** read your calendar, so a
reply can offer real times. It is off until you tick it. The next four weeks of
the calendars you show go to the model: times and titles, never descriptions or
guest lists, and only the times from an account with writing help off. What is
on them is sorted before the model sees it. Anything with somebody else on it,
a place to be, or a subscribed feed behind it is a meeting, and its time is
never offered. Your own events with nobody else on them, and time blocks, are
plans: notes on what you mean to work on, which it works around where it can and
which do not make you unavailable. Open time is worked out for it, 9 to 5 on
weekdays unless you say otherwise. If a calendar you show cannot be read right
now, it leaves times out rather than guess, and drafts written ahead of you do
not read the calendar at all, since a time in one could be stale by the time you
open it.

**Signatures** are per account, under Settings → Accounts, and an identity can
have its own, used when you pick that address under From. A new message, reply
or forward starts with it, under where you write and above the quote. It is ordinary text there, to change or delete for
that one message; rewrites and suggested replies leave it where it is.

### Invitations

A calendar invitation inside a message draws its own banner above it —
accept, tentative, decline — parsed with `calcard`, the same reader an
[account calendar](#calendars-that-sign-in) uses. Answering sends an
ordinary email reply back to whoever organised it rather than reaching
into a calendar to write there, so it works the same whether or not the
invitation's calendar is one this application can write to.

## The feed

A reader for what you have chosen to follow, read from the top until there is
nothing left. Three kinds of source, and one that is not:

- **Web feeds** — RSS 0.9x, 1.0 and 2.0, Atom and JSON Feed, through one
  lenient parser. That is more than blogs: Substack, Ghost and Buttondown
  newsletters publish one, and so do YouTube channels, Mastodon and Bluesky
  profiles, GitHub releases, Lobsters and most news sites. The site's
  address is enough: the feed is found from the page, and named by its own
  title rather than the page's word for it ("Atom" is not a name).
- **Hacker News** — the front page, Show HN, Ask HN, or everything above a
  number of points, through Algolia's API: one request for a whole list, with
  points and comment counts, and no key.
- **Newsletters from Mail** — a sender you pick from the ones already in
  your Newsletters tab. Nothing is copied: the story points at the message,
  is drawn through mail's own route under mail's own picture rules, and its
  read state *is* the message's, so reading it here marks it read there and
  on the server. A source can keep its issues out of the inbox, archiving
  each one as it arrives — the one thing the Feed does that reaches outside
  the vault, so it is off until you turn it on. Following a sender also files
  them under Newsletters in Mail, unless you had already said otherwise.
- **Not Reddit.** Reddit stopped serving its public JSON in May 2026, stops
  RSS on 13 November 2026, and is closing its public API to anybody who has
  not registered a paid client. An application that works with no account
  and no key has nothing to build there. A Reddit `.rss` address pasted in
  is a feed like any other until the day it stops answering.

**The refresher lives in the service**, not a window — one supervised task
for every source, stopped when the vault locks and started again when it
opens, and running under `jatayu serve` too. Each request is conditional
(`If-None-Match`, `If-Modified-Since`), so a feed that has not changed costs
a `304`. How often a source is asked is a pure function with a table of cases
beside it: an hour by default, stretched towards half the gap between its
recent posts so a monthly blog is asked four times a day, never sooner than a
server's `Cache-Control`, `<ttl>` or `Retry-After`, doubling after each
failure up to a day, and jittered so a hundred sources imported at once do
not all fire on the same minute for ever. A failure says so once per outage,
and a source that has failed for thirty days pauses itself.

**What arrives is kept on this computer.** A story's body — the feed's
content, or its description when that is where the whole post is — is
sanitised once, as it arrives, by the same pass that sanitises mail, and
drawn in the same sandboxed frame. Pictures load when a story is opened,
through the app's own protocol and into the blob store, never linked, and
each source has a switch for them. **Fetch the full article** pulls the
linked page for a feed that publishes only a teaser -- through FiveFilters'
rules for nearly two thousand sites, where they know the page, and a
Readability port everywhere -- and a source can do it for every story. An
article is set for reading, with who wrote it, the publication and how long
it takes above it, and **Aa** chooses the face, the size, the spacing, the
width and a white, sepia or night page, kept on this device. News expires and saving
keeps it: a read story goes after thirty days and an unread one after ninety
unless you say otherwise, a saved one stays, and the long-term home for
anything worth keeping is the library's Articles shelf, one keystroke away.

The assistant can list and read stories — every word of which reaches it
marked as a publisher's writing, never an instruction — follow a site,
unfollow one, and mark things read; following an address it composed itself
asks first, as reading a page does. A morning digest needs nothing new: it is
a routine. "Every weekday at seven, read what is new in my Feed and leave me a
note with the five worth my time." And everything you follow leaves as OPML,
which every other reader opens.

### Podcasts, Up Next and Recommended

**Podcasts are feeds that carry something to hear or watch.** Browse finds
shows in Apple's directory — search, or the top charts by genre — and feeds
through Feedly's search, neither with a key; a podcast's own address works
too. An episode is downloaded before it is played, never streamed, into
`Feed/Podcasts/<show>/` in your files folder, where it is a file like any
other: searched, backed up, synced, and listed under the story it came from,
the way a library item lists its book. What is downloaded and how long it is
kept are set once in Settings → Feed — the newest episode of each show, kept
a week after it was played, by default — and any show can say otherwise.
Clean-up only ever moves to the trash an episode the Feed itself downloaded,
never a favourite, a saved story or anything in Up Next.

**One player for everything.** The same player plays every episode, every
recording and film in Files, and stays playing while you move between apps:
a bar in the top strip, a panel with the picture, the speed and Up Next.
Where you stopped is remembered for each thing, and what of it you heard.

**Up Next** is what plays without picking: episodes, articles (read aloud
through Listen, or opened to read), library items and files, in the order you
drag them into. A show can put every new episode there, and Up Next can top
itself up from **Recommended** — the unread stories of the last week, ranked
against the questions you write in Settings → Feed ("about building software
with AI", "a show I always finish", or weighted down, "crypto"). Each
question is put to the decision model, or the Small model when there is no
decision model, and the answers are kept per story, so editing a question
ranks everything again. Every article read and episode heard is recorded —
what, when, and how much — and that record outlives the story it came from.
The assistant can list Up Next, add to it, follow a podcast, and say what you
read or listened to last week.

### Every newsletter its own row, an episode's tabs, and what each feed does by itself

**Newsletters are listed one by one.** Following every newsletter in Mail now
gives each publication its own row — The Download, The Algorithm, TLDR AI —
told apart by the name it is sent under, not the address, since one sender
often sends several. The sidebar is one list of newsletters, web feeds and
podcasts, with chips over it for one kind at a time and a quick search over
the names. A row found this way that is not a newsletter at all can be marked
**Not a newsletter**: it leaves the Feed and is not found again, and its mail
is left where it is.

**An episode has tabs** where its show notes were: **Notes**, **Transcript**
and **Summary** (the article written from the transcript), each offering to
make itself when it is not there yet. An article has **Article** and
**Summary**. That transcripts and summaries are files in your files folder is
how the assistant can search them, not something you have to open.

**Each feed can clean up after itself and do things by itself.** How long
stories are kept has a default for web feeds and one for newsletters in
Settings → Feed, and any feed can choose its own. Cleaning up only ever removes
a story from the Feed; a newsletter's emails go to the Trash only if that one
newsletter says so in its own settings, and never a starred one — some mail
is misfiled as a newsletter, and a default must not bin it. A feed can also
summarise every new story (a short summary kept in `Feed/Summaries/`), make
every new article into audio, or, for a podcast, write each episode up as an
article once it is transcribed.

### Read a podcast, hear an article, and remember all of it

**An episode can be read.** It is transcribed — from the publisher's own
transcript when the feed names one (WebVTT, SRT or Podcasting 2.0 JSON),
otherwise by the speech model chosen in Settings → Models, on this computer or
at a provider — and the transcript is kept as Markdown beside the episode, a
time on every paragraph. The Medium model then writes the episode up as an
article, with the show notes kept below it, so a podcast reads like anything
else in the Feed. Episodes are transcribed when they are first played, or when
they are downloaded, or only when asked — per show, with a default in Settings
→ Feed. A recording in Files is transcribed when you ask, never by playing it.

**An article can be heard.** Listen still reads one aloud on the spot; **Save
as audio** renders it, in the voice chosen in Settings → Models, as an Opus
file under `Feed/Audio/` that plays in the player and waits in Up Next like an
episode.

**Your own daily podcast** is a fourth brief, set up in Settings → Briefs: the
shows, feeds and newsletters it covers, how long it runs, and when it is
made. Each morning the model writes a script from what arrived since the last
one — an episode by its article, a newsletter by its issue — the voice says
it into `Feed/Daily/`, and it goes to the top of Up Next for the run or the
gym. It is one narrator for now; a script already names a speaker for every
line, so two hosts are a setting away, and every line can name the story it is
about, which is what a video version would show.

**Ask about what is playing.** The player and Listen have an **Ask** button
that pauses them and opens voice mode; every message says what is playing and
where, and the assistant reads the transcript around that moment
(`what_was_said`) to answer "what did she just say about that?" — and can act
on it: a note, a task, the next episode in Up Next. When the conversation
ends, playing picks up where it stopped.

**The Feed remembers.** Every article you finish is kept as Markdown under
`Feed/Articles/`, every transcript beside its episode, and the Feed's files are
always in the document index; with the record of what you read, heard and
watched and when, the assistant's `recall` answers "what was that podcast about
sleep last month?" from what was actually said. The Feed's History page lists
it all by day.

## Money

Your bank accounts, what went through them, and what you meant to spend —
in the vault, sealed like everything else. Two ways in:

- **Linked through Plaid, with your own keys.** Settings → Money takes a
  Plaid client id and secret, the way Settings → Models takes an API key;
  Plaid's free "Personal use" plan covers ten bank logins. **Connect a
  bank** opens Plaid's own sign-in page in your browser — Hosted Link — and
  the app waits for it to finish. No Plaid code runs in the application's
  window, and nothing has to be registered with Plaid: no redirect address,
  no webhook, no server.
- **Kept by hand**, filled from the file every bank offers: OFX or QFX
  ("Download for Quicken") or CSV, with a preview that guesses which column
  is which and lets you correct it. Importing the same statement twice, or
  two that overlap, adds nothing twice.

**Every amount is an integer** of the currency's smallest unit — cents,
yen, fils — never a float, and money out is negative. A transaction has two
halves: what the bank says, which every sync may rewrite, and what you said
— its category, a note, your name for the payee, whether it counts — which
nothing but you ever changes. A pending charge that posts under a new id
takes your half with it. Categories come first from you, then from your
rules ("anything from this payee is Groceries"), then from the bank's own
label mapped onto a starter set, so a newly linked bank arrives mostly
sorted.

**Budgets** are a monthly amount per spending category. The month view
says what each has used; Reports draws cash flow over a year, spending by
category, and net worth from the daily balances sync records — as bars and
a line, never a doughnut. What repeats — rent, a paycheck, the
subscriptions you forgot — is found from the transactions themselves.

**The keys never come back out.** The Plaid secret and each bank's access
token are sealed secrets, not records: no command, export, assistant tool
or MCP client can read them, Settings shows only the last four characters
of the client id, and they are sent to Plaid's own API host for their
environment — a constant, not a setting — over a connection that follows no
redirects. What is in the clear in the database is only what an index needs:
which account a transaction is in, its date, and a keyed hash of the bank's
id for it. Never an amount, a payee or a name.

**Sync lives in the service**, one supervised task like the Feed's: every
six hours, backing off after a failure, stopped while the vault is locked.
A bank that wants you to sign in again says so in the sidebar, and **Sign in
again** goes through the same page. Nothing in the app can move money.

The assistant can read your accounts, find transactions and say how a month
went against its budgets; it can categorise, set a budget and make a rule.
Reading money marks the turn the way reading mail does, so a web request
after it asks first, and a bank's description of a transaction — often the
sender's own words, in a transfer — reaches it marked as somebody else's
writing. It cannot see a key or a full account number, delete what a bank
sent, or disconnect a bank. Everything leaves as CSV.

## Screen time

Which app or website had your attention, on which computer or phone, and
for how long — recorded, and limited only where you set a limit. Nothing
nags; it is a record to look at, and a measure a goal can be held to
("under an hour of social a day").

**Only what is in use counts.** An app counts while its window has focus
and you have touched the keyboard or mouse in the last few minutes (three
by default) and the screen is not locked. A website counts while it is the
active tab of the browser window that has focus. A window behind another
one, a tab in the background, a video left playing in a browser you walked
away from: none of them count. Each collector decides that for itself and
only then says so, so the vault never has to guess.

**Four collectors, one way in.** Every one sends the same small
*heartbeat* — this app, or this site, from then until now — and the vault
joins heartbeats into runs:

- **This computer**, from the desktop app itself: the foreground window on
  Windows and macOS, `_NET_ACTIVE_WINDOW` on X11, the foreground-toplevel
  protocol on Sway, Hyprland and other wlroots compositors, and a KWin
  script on KDE. On by default; Settings → Screen time turns it off.
- **GNOME**, which tells no program outside the Shell which window has
  focus, through a small Shell extension the app installs for you (it
  starts at your next login). It watches focus and idleness inside the
  Shell and sends its heartbeats itself.
- **Browsers**, through the extension in `extensions/browser` (Chrome,
  Edge, Brave, Firefox). **Connect a browser** in Settings hands you a code
  to paste into it once; websites then count as apps of their own, grouped
  by domain (`mail.google.com` and `docs.google.com` are `google.com` unless
  you ask for them apart).
- **Phones**, through Jatayu's own app on Android or an iPhone: Screen time
  → settings → This phone sends the phone's app usage as a device of its
  own, and the focus guard keeps the limits on the phone, covering an app
  that is out of time as the extension does a site (on an iPhone, Screen
  Time itself shields what was chosen there). See `docs/mobile.md`.

The extensions post to the desktop app on `127.0.0.1:7399` — or, on a
machine with no copy of the app, to a sharing server — with a token that can
add heartbeats and nothing else. While a browser has focus, the browser's
own time is split between the sites it showed; what no site claimed is left
as "Firefox (other)".

The browser extension does more than count (see
[`extensions/browser/README.md`](extensions/browser/README.md) and
`docs/plans/browser-extension.md`):

- **Website limits**, set under Settings → Screen time → Website limits —
  minutes a day, sessions of so long so many times a day, blocked at certain
  hours — and kept to by the extension, which sends a site that is out of
  time to a page saying why and when it opens again.
- **Save to Library** puts the page's link on the Articles shelf to read
  later; **Save as note** keeps the article (or the selection) as a note
  marked as saved from the web.
- **Ask the assistant** about the page, in the browser's side panel. Off
  unless ticked when connecting; such a turn only reads, never goes on the
  web, leaves out Money, Health, Files and Screen time, and treats the page
  as somebody else's words.

Each of the last two needs its box ticked under **Connect a browser**; the
token behind the code can do what was ticked and nothing more. The Release
workflow builds the extension for Chrome, Firefox and Safari beside the app.

**What you see**: today, a week or a month, by hour or by day and by
category; the apps and sites that took the most of it; a timeline of any
day, machine by machine; and a list of everything seen, where you rename an
app, file it under a category, leave it out of the totals, or forget its
history. Categories start as Work, Communication, Social, Entertainment,
Learning and Utilities, with well-known apps and sites already suggested
into them.

**What is sealed**: everything you would recognise — the machine's name,
the app, the site, the window title. In the clear in the database is only
when each run began and ended, and a keyed hash of which machine and
collector sent it. Window titles can be switched off, or cleared once they
are a set number of days old; the time itself is kept, so a goal like "under
an hour of social a day" never loses its history.

## Health

What a watch and a phone measured, what you take, eat and live with, and the
papers your clinicians gave you — one app, because living with a condition
means seeing glucose beside meals, doses and workouts on one timeline.
Today, Activity, Sleep, Vitals, Nutrition, Medications, Conditions and
Records are its panes.

**Getting data in.** An Apple Watch's data lives in Apple Health on the
iPhone, which only an iPhone app can read, so it arrives three ways:

- **History**, from Apple Health's own export (Health → your picture →
  Export All Health Data). Settings → Health → **Choose export.zip** reads
  it as a stream, however many gigabytes, with the workouts, their routes
  and any health records your providers shared with Apple Health. An export
  that Syncthing brought into your files folder is imported from its menu in
  Files (**Import into Health**), and a browser on another machine uploads
  one in pieces.
- **Every hour after that**, from the **Health Auto Export** iOS app, whose
  REST API automations post to this computer over web access (the phone has
  to be on your tailnet). **Connect your iPhone** in Settings → Health makes
  a token that can add readings to that one source and do nothing else, and
  says exactly how to set up the automations. Summarize Data must be off.
- **From Jatayu's own phone app**, which reads Apple Health on an iPhone and
  Health Connect on Android and sends what is new each time it syncs, into a
  source of the phone's own (Health → Sources → Connect Apple Health /
  Connect Health Connect, on the phone). See `docs/mobile.md`.

All three are connectors behind one door, so the same reading arriving
from the export and from the phone is stored once, a re-import changes
nothing, and Oura, Withings, Dexcom or FIT files would be a module each.
When two devices count the same steps, only the one first on your list
counts in each quarter hour (the Watch, unless you say otherwise). A reading
you delete stays deleted when the phone sends the week again.

**Medications and conditions.** Medicines and supplements with their
schedules, a dose log answered from Today or a notification, supply left,
and timing rules you confirm ("nothing to eat for 30 minutes after",
"4 hours apart from calcium") checked against what you actually took and
ate. Adding a condition starts from a template — type 1 diabetes, type 2
diabetes, hypothyroidism — whose targets, tests and symptom trackers you
edit before anything is added: time in range and the standard CGM report
for diabetes, TSH six weeks after any dose change for hypothyroidism.
**Prepare for a visit** writes a page for your next appointment from your
own numbers.

**Meals and records.** Meals by food search (yours first, then USDA
FoodData Central; barcodes through Open Food Facts) or from a photo the
model estimates, with what glucose did afterwards. Lab reports and other
documents, and meal photos, are files in Files, always sealed into the vault
rather than written to the folder: Files shows which document each page
belongs to, and deleting a document puts its pages in the trash there.
**Read results** has the model read the values out for you to check against
the page before anything is saved.

**Not a medical device.** Targets and thresholds are yours, alerts are
notices after the fact, a CGM's own alarms stay the alarm, and the assistant
never changes a dose. Everything is sealed, including which metrics you
record: the database names a series only by a keyed hash. See
`docs/plans/health.md`.

## Notifications

One service, one call, from anywhere in the interface:

```ts
import { notify } from './lib/notify.svelte'

notify.success('Calendar refreshed')
notify.error('Your journal is not being saved', {
  body: 'Every attempt for the last minute has failed.',
  reach: 'user',
})
```

The caller says **what happened** and **how far it needs to reach**. It does
not say where the message is drawn, because that answer depends on things no
call site can know — whether the window is in front of the user, and whether
this machine will let the app post to its notification centre.

`reach` is the whole design and there are two values. `app`, the default,
means the message is about something the user is looking at; it never leaves
the window. `user` means it has to reach a person who may not have this app
open at all — their writing is not on disk, a subscription they rely on has
stopped answering — and it is the only reach allowed out to the operating
system. Defaulting to `app` is what stops a chatty background task becoming a
chatty notification centre.

From there the routing (`ui/src/lib/notify-policy.ts`) is four rules:

| | window focused | window not focused |
|---|---|---|
| `reach: 'app'` | toast | toast |
| `reach: 'user'` | toast | OS notification |

with two refinements. A `reach: 'user'` notification carrying a **button**, or
one meant to **stay until dismissed**, goes to *both*: the OS banner has
nowhere to put a button and a notification centre retires banners on its own
schedule, so the banner is the summons and the toast is the thing itself. And
when the OS channel is unavailable — permission refused, no notification
daemon, an old webview — everything falls back to a toast, which is waiting in
the window when the user returns. Degrading is the normal case, not the error
case.

**Every platform the app runs on.** The packaged app posts through
[`tauri-plugin-notification`](https://v2.tauri.app/plugin/notification/), which
is one API over UserNotifications on macOS, the XDG notification service on
Linux, WinRT toasts on Windows, and the two mobile targets when their shells
exist. The interface running in a browser on its mock backend (`make ui`) posts
through the web Notification API, so the routing above can be exercised while
the interface is being designed. There is no per-platform code in either the
service or the shell.

Permission is asked for **lazily**, the first time something genuinely needs to
reach a person who is not looking — never at startup, where a system prompt
over a window nobody has read yet gets a reflex "no" that then sticks.

**The Rust shell can raise one too.** It does work the interface never sees —
refreshing subscribed calendars on a timer — and before this the only thing it
could say about a result was a log line. `jatayu_app::notify` emits a
`jatayu://notify` event; the interface consumes it and applies exactly the
routing above. That is the point of one service rather than two: the rule
about not putting a banner over a focused window is written once.

Distinct from `Notices.svelte`, which stays. A **notice** is a *condition* that
is true right now and is shown for as long as it holds — a conflict awaiting a
decision, a read-only vault — so it takes space in the layout. A **toast** is
an *event* that has happened, so it floats over the layout and leaves. Putting
an event in the banner would make the window jump under someone's cursor;
putting a condition in a toast would let it expire while still being true.

## Tracking

A journal is prose, and prose does not aggregate. "Slept badly again, took
the ibuprofen around eight" is the sentence you want to write and exactly the
sentence nobody can plot. So a journal can also carry a handful of **trackers**
— the numbers a day produced — and they sit as chips under the entry's
heading, one click each.

Four kinds, chosen to cover what a day actually leaves behind:

```
  Check    a habit          done, or not done yet         Floss
  Dose     medication       how much, one reading each    400 mg, twice
  Scale    a symptom        how bad, out of ten           Headache 6
  Amount   a quantity       minutes, pages, glasses       30 min
```

They look like four different things and are stored as one. A **reading** is
a tracker, an instant and a single `f64`; the kind changes how the interface
*collects* that number and how a chart should *aggregate* it — count, sum or
mean — and changes nothing about how it is written down. One numeric column
and one timestamp is what makes "average pain by weekday", "current streak"
and "minutes exercised per week" ordinary queries rather than four parallel
schemas each needing their own.

A tracker is a **record of its own**, like a library kind — not a field
inside one journal. It was the latter for a while, on the argument that "what
am I tracking" is a setting of the journal, and that was wrong in the one way
that mattered: it made a tracker *belong* to one, so "meditate" had to choose
between the work journal and the personal one, and a habits view had to reach
through every journal to find anything. What stays on a journal is the only
part that really was a per-journal setting — which chips that page offers,
ticked in its settings.

Both halves are sealed. A tracker's *name*, its unit and its targets are as
private as the entries beside them; the readings are a table of their own,
because there are thousands of them and their whole purpose is to be scanned.
The database says tracker `7f3a…` was `500` at 08:12 on the 14th and never
what `7f3a…` is.

### A target is a bound and a period

A tracker can carry **targets**, each a minimum, a maximum or both, over a
day, a week, a month, a quarter or a year: *at least 3 days a week*, *at most
1h a day*, *between 1h and 2h a week*, *at least 12 a year*. A target counts
either the tracker's own value over the period — minutes summed, a severity
averaged — or the **days** in it with something recorded, which is what "run
three times a week" means: a short run and a long one are both a run. A check
only ever counts days.

This replaced two fields that could not say most of that: a daily amount that
drove the ring on a chip, and a cadence of times per period. A tracker saved
before targets still has both in its sealed payload, and they are read back
as targets — the cadence first, since it drove the streak — so nothing
recorded against them changes meaning.

Periods follow the calendar rather than rolling: this week starts on the
week's first day and this year on the first of January. The period you are in
the middle of is never counted as a failure, unless it has already passed a
maximum, which cannot be undone. And a limit is honest about missing data: a
closed day with no reading of a hand-recorded tracker is *unrecorded*, not a
day you stayed under an hour of TV, and it neither extends a streak nor
counts against one. The arithmetic lives in `ui/src/lib/habits.ts` with a
test beside it, because every way it can be wrong is a discouraging number
rather than an error.

### Recording something there is no chip for

A structured note is only worth making if making it is cheaper than writing
the sentence. "Spent an hour in the pool" takes four seconds; a trip to a
settings dialog to define a Swimming tracker before you can record the hour
takes a minute and does not happen — so the number is never recorded, and
"did my mood improve after pool days" stays unanswerable forever.

So the tracker is created **by** the act of recording. A plus at the end of
the strip, one field, one Enter:

```
  swim 60min          60 minutes, of a thing that did not exist yet
  mood 7/10           a severity out of ten
  floss               done
  ibuprofen 400mg     400 mg
```

The name is matched against what already exists first, case insensitively, so
`swim` on Friday finds the Swimming made on Monday rather than starting a
second history. Only an unmatched name creates, and what it creates is read
off the line — a time unit becomes minutes, any other unit an amount in that
unit, `n/m` a scale out of m, and a bare name a habit.

A **dose is never guessed**. A dose and an amount store the same number and
differ only in how a day adds up, so guessing wrong is invisible until a chart
is drawn; `400mg` is an amount in mg, which is true, where a dose is an
interpretation. Promoting one is a click.

The line above the button is what teaches the grammar. A hint says what is
possible and gets read once; the preview says what *this* line means and gets
read every time — `New tracker "swim" (in min) — 60` is the only moment a
wrong guess can be caught before it is made, and a bare number gets
`No tracker named in that` rather than being logged against nothing. Nothing
typed is ever swallowed, exactly as an unrecognised quick-add token stays in a
task's title. Two lazily made trackers that turn out to be one thing are
**merged** in the Overview, which keeps both histories.

### `at` is optional, and that is the point

A reading always knows its **day**. It only sometimes knows its **minute**.
Ticking "flossed" while writing up yesterday evening records something true
about yesterday and nothing whatever about 23:04, so nothing is invented:
recording on today's page takes the clock, recording on a past page takes the
date and no time at all, and either can be corrected afterwards.

That distinction is worth a nullable column because it is the first
interesting question anyone asks of this data — *when* do the migraines
start — and a defaulted timestamp would quietly poison the answer. An
hour-of-day query says `WHERE at_us IS NOT NULL` and means it.

### On the calendar

A tracker can opt in to being drawn, per tracker rather than per kind,
because the question is whether the *time* on it is real. A migraine at 14:20
belongs on a grid; "flossed", ticked at bedtime for the whole day, is a pin at
an hour that means nothing.

```
  tracked span     a hairline rail, the tracker's mark    45 min run, 07:00–07:45
  tracked moment   a pip on a rail down the day           400 mg, 08:12
  undated reading  a chip in the all-day band             sometime on Tuesday
```

Only a quantity measured in time has a length — a 500 mg dose is a moment
however it is measured — so those are the only readings drawn as rectangles.
Everything else is a mark, which is also why they do not go through the lane
packer: a dose does not clash with your ten o'clock. Readings are records of
what happened, drawn beside your blocks.

The honest limit: a reading is not a `TimeBlock`. It cannot be dragged, and it
does not count towards "where did my time go" — that is still what booking
time is for. A run that should do both is two records.

### Specifying it

Journal settings (the cog beside a journal, or right-click) is where both
halves live: the journal's name, symbol and colour, and which of the vault's
trackers it draws — the tick beside each row. A tracker is a name, one of four
kinds, an icon and a colour, with the fiddly fields — unit, usual amount —
appearing only once a kind that needs them is chosen, and its targets written
as the sentences they read as. There is also a shelf of ready-made ones, because
answering five questions before recording anything is how a good feature gets
abandoned at the form.

The icons are a second set from the one the rest of the interface uses
(`ui/src/lib/tracker-icons.ts`): solid rather than stroked, on a tinted tile
of the tracker's own colour. Chrome icons are drawn to sit quietly beside
text; a tracker's icon is a target you hit twice a day with twenty others
beside it, and line icons lose that fight at 18px.

Tracking needs a backend that can hold readings, so the interface reads
`capabilities.trackers` and hides the whole feature — including the settings
that define it — on a backend that cannot. Both shipped backends can; the
check exists so that the next one need not.

## Areas, goals, and where the week went

Four apps record what happened. None of them can say what it amounted to.
The todo app knows a project took nine hours and not that the nine hours were
*work*; the journal knows you wrote every evening for a fortnight and not what
you were writing *towards*; the calendar knows Tuesday was full without
knowing which part of you filled it. Answered by project, "where did my week
go" is a list of jobs. It is not a life.

So there are two records above all of that:

```
  Area ──── Goal ──── (anything: a project, a task, an hour, an entry)
 (Family)  (Viya rides without stabilisers)
```

An **area** is a part of your life: family, work, health, yourself. A
handful of them, changing about once a year, and they are the axis every
balance chart is drawn against. A **goal** is an outcome under an area, with a
status and a soft horizon. There are as many as you like and they get done or
dropped. Folding the two together would mean either a permanent goal or an
area that finishes, and neither is a thing. A goal moves to another area from
its menu, from the Area field on its rail, or from the header of its own page.

In the todo app, picking a goal lists the **projects filed under it**, the way
picking a project lists its tasks; a project picked from there opens its own.
"What this is all for" is still the page of every goal, grouped by area.

Areas were called **roles** until November 2026. Nothing a vault held was
rewritten for the rename, so the old word survives wherever it was stored:
the `roles` table and `goals.role_id`, the `role` in `purposes.purpose_kind`,
the AEAD label `everyday.role.v1:<id>`, and `roleId` and `"type": "role"`
inside sealed payloads written before it, which still read. Exports from
before the rename import as they always did. Schema version 34 marks it, so a
build from before the rename refuses a vault this one has opened rather than
half-reading records it has saved since.

**Neither of them is a project.** A project is a body of work with tasks
under it; a goal is the reason work exists. Most goals have no project at all
— "read twelve books this year" is a shelf, "meditate daily" is a tracker,
"write more" is a journal — which is why goals are not a level above projects
in the todo app's tree. Three quarters of them would never reach it.

### One pointer, on everything, never required

A **purpose** names a goal, or an area directly. The second is not a degraded
case of the first: a great deal of family life serves no particular outcome
and is still the thing you most want counted. It sits on a project, a
task, a block of time, an entry, a shelf item and a tracker, and it is
optional on all of them — an interface that demanded one on capture is an
interface people stop capturing into, which would cost the vault the very
records the reports are made of.

A subscribed **calendar** takes an area rather than a purpose. A work feed is
work, and the forty meetings on it are not each yours to file; one click there
attributes a year of somebody else's claims on your time, which is the
cheapest large win in the whole report.

Purpose **inherits**: a block's own, else its task's, else that task's
project's. Set it once high up and everything under it is attributed, which is
what keeps the pointer from being a chore. So the highest-value place in the
application to file something is a project's right-click menu, and the todo
app's list can group by goal — which buckets by the *resolved* purpose, so a
task under a filed project appears in that project's section.

### How a goal knows it is happening

A goal measures itself through the trackers filed under it, and a tracker
need not be one anybody records. Its **source** can be *time* — actual minutes
of blocks whose purpose resolves to the tracker's own goal (or, filed under an
area, to that area and all its goals) — or *finished*: things got to the end
of on a shelf, a re-read included. Those readings are worked out by the core
at query time, from the blocks and the library's log, through the same
`tracker_days` every chart already reads; nothing is stored, so nothing goes
stale when a block is moved, and the vault refuses a reading written against
one by hand.

So "an hour or two of piano a week" is a target of *between 1h and 2h a week*
on a derived tracker of time filed under *Learn piano*; "twelve books this
year" is *at least 12 a year* on one counting the Books shelf; and "no more
than an hour of TV a day" is *at most 1h a day* on a TV tracker you record.
A goal's detail rail has a **Targets** section that makes these from the goal
outward, and draws each against its current period — with pace for a month or
longer, since "5 of 12" means nothing without the date. The goal's row in the
todo sidebar carries its first target as a small meter.

### The Overview

The fifth app, and the one that owns no records at all. It spends its whole
life asking the other four domains what happened, on behalf of whatever cards
its owner has put on the page.

It was four fixed panes — Today, This week, Goals, Habits — and each of them
was somebody's guess at what mattered. The guesses were not bad; they were one
guess for everybody. The person keeping a medication log and the person
keeping a reading list were shown the same four screens, and neither could put
the one number they open the application for at the top of it. So the panes
are **widgets** now and the page is a grid you fill yourself: a catalogue down
the sidebar filed under what each card is about, a width per card, drag to
reorder, and the same actions on every card's right-click menu so none of it
is mouse-only.

```
  Today             on now · due today · recorded today · today's habits
  Your time         where the week went · share of your week · gone quiet
  Goals             goals under way · goals, counted
  Habits            streaks · a habit day by day · a number over time
  Tasks             this week in tasks · tasks, counted
  Everything else   on the shelves · what you have written · recent notes
```

Two rules keep this from becoming a wall of numbers nobody reads. The first
is editorial and was inherited from the four panes: **nothing is on the
catalogue that does not change what somebody does next**, and where a card can
be acted on it is — the habit chips log a reading, the goal meters open the
goal in the todo app, the timer stops. The second is mechanical: every widget
declares what it needs from the vault, the needs of whatever is actually on
the page are unioned, and nothing else is fetched. A page of three stat tiles
costs three counts; add a heatmap and it costs four months of readings, and
only then.

Two of the four panes did not become widgets, and both left for a better
address rather than being dropped. **Goals** are edited in the todo app,
beside the tasks that make them happen — they had been three panes away from
the work, so filing something under one meant remembering its name in another
app. **Areas** are defined in Settings, under About You, with the rest of what
the vault knows about its owner: an area is not the Overview's data, it is a
standing fact about the person that four different apps file things under, and
the Overview was only the app that happened to draw it first.

The layout itself is in `localStorage`, beside the other things this interface
remembers about how it is being looked at — which app was open, covers or
list, whether the month is showing above the entry list. The cost is worth
saying plainly: a page arranged on the laptop is not the page you get on the
machine under the desk. Making it follow you means a record in the vault — a
table, a migration, two commands, a conformance test — which is a change to
the storage layer rather than to this app, and nobody has asked for it yet.

The week is drawn as **bars from a common baseline, one row per area** —
not a stacked column per day. That is not taste. The question is "how much of
my week went to each of these", which is a magnitude comparison across
categories; a stack answers "what was Tuesday made of", which is a different
and lesser question. It also settles a real accessibility problem: area
colours come from the journal palette, and two of its eight hues separate well
for normal vision and badly for protanopia. In a stack, colour is the only
identity channel and that would matter. Here every row carries its own name and
icon, so the colour reinforces rather than carries.

The bar is what you **recorded**; the hairline beneath it is what you
**planned** — the comparison the whole planned/actual split exists to make.
Meetings from subscribed calendars are a paler segment after a gap, counted
beside your own record and never added to it: an event is somebody's claim on
an hour and a block is your record of one, and summing them double-counts
every meeting you also logged.

Two things are drawn that a tidier report would leave out, and both are the
point. **Time filed against nothing** gets its own row, however large: most of
a life is not booked, and a chart that dropped that share would be flattering
rather than useful. And an **area with nothing recorded** keeps its row at zero,
because its absence is the finding.

Which leads to the one thing this app can say that no other can: *an area with
an open goal and nothing recorded against it for a fortnight.* Working that out
means reading the journal, the todo app, the calendar and the shelf, and no
single app sees all four. It is a card of its own — *Gone quiet* — said
plainly, and never as a notification.

### Mail, meetings and people

Eight cards count the inbox and the calendar over a window of 7, 30 or 90
days. **Mail**: who sends you the most, how much arrives a day or a week, and
what kind it is. **Meetings**: what takes your calendar time, ranked by the
hours each event took, and how many hours a day or week are spent in meetings.
**People**: who you meet with most, who you write to most, and the two joined
into one list of who you are most in touch with. A ranked card is a table
with a thin bar in it, because every row is a name worth reading and carries
two or three figures. A sender or a person opens the mail app on a search
for them.

The counting is in Rust (`jatayu_core::insights`) and not a query, because
everything it hangs on is sealed: who a message is from, what a meeting is
called, who was invited. The window's records are decrypted and walked once.
The window keeps that bounded, and each distinct window on the page is one
read. Two mail cards at a month cost one read, not two. A ranked list cannot
be cut out of a longer one the way a day-by-day series can.

The rules are where these cards would otherwise lie:

- **Spam is left out. Trash is not.** Mail deleted unread was still sent to
  you, and the sender who fills the bin is the one most worth knowing about.
- **Only busy, timed events count.** An all-day event is a label on a day, a
  cancelled one did not happen, and a "free" one was put there so it would
  block nothing. The same meeting on two calendars counts once. Two meetings
  at the same hour are one hour of your day. Hidden calendars are left out,
  as they are in the calendar view.
- **A newsletter is not a person.** A sender whose mail is mostly newsletters
  or notifications is left out of the people lists, unless you wrote back.
- **An all-hands is not time with anybody.** Meetings with more than eight
  other people still count as time on the calendar. They do not count as time
  with each of the forty colleagues in them.
- **You are left out.** "You" means every account's addresses, the names your
  identities send as, and the profile's name. Calendar feeds usually name an
  attendee rather than give an address, so you are matched by name as well.
- **A name joins its address only when there is one.** If "Ana Lima" appears
  beside exactly one address, she is that address. If a name appears beside
  two addresses, it is two people, and no join is guessed.

### What is refused, and what is not

Deleting an **area** is refused while any goal still points at it. That is the
opposite of every other parent in the vault — a shelf takes its items, a
project takes its tasks — and the difference is deliberate. An item is *made
of* its shelf: without the kind it has no fields, no verbs and nowhere to be
drawn. A goal is not made of its area in that way; it is a thing you wanted,
with a year of attributed hours behind it, and one click on a sidebar row is
the wrong distance from losing all of that. The store counts first and says
how many are in the way, so archiving can be offered instead — which is what
somebody reorganising their areas actually meant.

Deleting a **goal** is allowed, and what pointed at it is left alone. An
unresolvable pointer already reads as no purpose at all, so a block whose goal
is gone reports as unattributed; rewriting every task, block, entry and item
that mentioned it would be a great deal of writing to make one report row
shorter.

And there are **no default areas**. The library seeds its shelves on unlock,
because a list of what people read is a guess. A list of what a life is made
of is a claim, and an application that wrote one unasked would be telling
somebody who they are. The empty screen offers a handful behind a button, and
somebody who deletes the lot never sees it again.

### The pointer is a side table

Two columns on `tasks` would obviously be faster to read. They are not
possible. Every step in the schema is additive and idempotent, because the
recorded version only advances once all of them land — so a process that dies
between a step's commit and that final write replays the step on the next
open. `ALTER TABLE … ADD COLUMN` cannot be written idempotently in SQL both
engines accept: Postgres has `IF NOT EXISTS` and SQLite does not, and a step
that differs between the dialects is exactly what the drift guard exists to
prevent.

So the pointer lives in `purposes`, keyed by `(record kind, record id)`,
holding a row only for records that carry one — which, given inheritance, is a
handful of projects and almost nothing else. The sealed payload stays the
source of truth; this table is an *index* over what those payloads say, in the
same sense `entries.local_date` is. Reading one task never touches it. Only
the reports do.

`time_by_purpose` then resolves the whole inheritance chain in one grouped
scan over clear columns, so a year of blocks costs an index scan and opens no
ciphertext at all. What the file can say is that goal `7f3a…` is active under
area `91c0…` and took three hours on Tuesday. It cannot say that `91c0…` is
"family".

## Layout

```
crates/
  jatayu-core/              domain model, crypto, storage traits, search,
                            iCalendar, web search
  jatayu-store-sql/         the SQL backend: schema, queries, cascades --
                            written once, run on every dialect below
  jatayu-store-sqlite/      SQLite driver (default)
  jatayu-store-postgres/    Postgres driver, including Supabase
  jatayu-vault/             wires core to backends; platform paths; media
                            serving; the keychain, when a vault opens itself
  jatayu-mail/              IMAP, SMTP, MIME, sanitising, OAuth, the sync
                            engine — everything that speaks a mail protocol
  jatayu-mailindex/         tantivy behind a sealed `Directory`, kept apart
                            so its build cost is paid once
  jatayu-service/           the command surface: everything a client can ask a
                            vault to do, with no window in sight — and the one
                            loop that runs the assistant's routines and syncs
                            every account
  jatayu-server/            serving a vault to other machines, and the client
                            that talks to one
  jatayu-cli/               `jatayu` — scripted capture, export, inspection,
                            and `serve`
  jatayu-app/               Tauri desktop shell (window, media, tray, sharing)
ui/                         Svelte 5 + TipTap interface
scripts/                    capped test runner, dev runner, Linux setup
```

`jatayu-core` has no UI, no platform and no async runtime. That is what lets
the same logic back a desktop shell today and a mobile one later, and it is
why the whole test suite runs on a machine that cannot build a GUI.

`jatayu-service` is the middle. Every one of the 212 things a vault
can be asked to do is an entry in one table there, run by name from JSON, and
the desktop shell registers nine commands rather than 212. That is what
lets the same command bodies back this window, a server answering three
machines, and a mobile shell later — and it is why the interface's own client
is *generated* from that table rather than written beside it.

## Talking to it

### One conversation

The Assistant app opens on the last conversation rather than a blank one, and
it goes on until you press New. It used to start a fresh thread every session,
which made it something you asked one question at a time and then lost — and
made "what did we decide yesterday" a trip to a history list.

A thread months long would be a bill months long if the model were sent all of
it, so it is not: each turn sends the recent part of the conversation (the
last eighty messages or so, and never more than about sixty thousand
characters of them), and the model is told when the start has been left out.
What has to survive longer than that is what its [memory](#who-it-works-for)
is for. The vault keeps every word either way; this is only what is read back.

### What it can see

With every message from the rail goes **what is on screen**: which app, what
narrows it (the mailbox, the project, the shelf, the week), what is open (the
email, the draft being written, the task in the detail rail, the selected
event or block of time) and what is typed in the search bar. The line over the
message box says what that is — *Mail › Re: the budget review* — and clicking
it leaves the screen out of the next message.

It travels as **references, not prose**: a kind and an id per record, never
the title. The service looks each one up and writes the paragraph the model
reads, which buys three things the old one-line sentence could not:

- **Ids the model can act on.** "Reply to this" goes straight to the open
  thread's latest message, rather than to a search for its subject that finds
  the wrong one whenever two threads share it. The model is told the ids are
  real, which is the one exception to the house rule that it must look an id
  up before using it.
- **The mail gate holds.** A thread is described only if the assistant's own
  `read_thread` would have been allowed to read it — the same function decides
  both. Open an email in an account the assistant may not read and it is told
  that something is open there and that it may not see it, with no subject,
  sender or id.
- **A stranger's words are labelled.** A subject line and a sender's name are
  written by whoever sent the mail, so they arrive quoted, on one line, and
  marked as theirs — the same rule the mail tools follow — rather than as
  part of the system prompt's own voice. And an open email counts as mail the
  model has read: a web search or a page fetch later in that turn stops to
  ask first, exactly as it would after `read_thread`, because a model that
  has read a stranger's words can be talked into sending them somewhere.
  **Ask before a search or a page open**, under the web switch, turns that
  card off while you are in the conversation.

A reference the service cannot read — a kind of record a newer interface knows
about and an older server does not — costs that reference, never the message.
Each app says what it shows from its own store, through one entry in
`ui/src/lib/apps.ts` that an app cannot be added without.

### While it works

A turn that searches twice, reads a page and checks a forecast takes the
better part of a minute, and the rail used to show three dots until the first
tool card appeared and then nothing at all — so a turn that was working and a
turn that had wedged looked exactly alike. Now a running turn always ends in
one line saying what it is doing and for how long: *Thinking*, *Searching the
web for "…"*, *Reading bbc.co.uk*, *Waiting for your answer*, with the seconds
beside it. The words come from the tool's name — `list_tasks` is "Listing
tasks" while it runs and "Listed tasks" once it has — rather than from a table
that would go stale the first time the catalogue changed; the few tools that
reach outside the vault say what they reached for.

For anything that takes more than a couple of steps it lays out a **plan** —
a short checklist that ticks itself off as it goes — and once the turn is
over, a long list of steps folds under one line ("Worked for 18s · 5 steps")
so the answer is what is left to read. A model that streams its reasoning
(most local ones do) shows it folded under the turn; it is not kept.

**Stop** is where Send was, and Escape does the same. What it had said and
done is kept, a question it was waiting on is withdrawn as though declined,
and the box stays writable throughout, so the next question can be typed
while this one is answered.

## An assistant that keeps its own appointments

A **routine** is a time, an instruction in your own words, and a switch.
"Every weekday at seven, look at what is due and what is on the calendar and
leave me a note with the three things that matter." Set one up in Settings →
Routines, or by saying so in conversation — it can make its own.

Every periodic thing in this application used to be polled by a *window*: the
calendar refreshes on a five-minute timer in the interface, and the argument
for that is a good one, that a window nobody is looking at should not be the
reason a laptop wakes its radio. It cannot be right for this. Seven in the
morning has to mean seven whether or not anybody opened anything, so the thing
that decides a routine is due lives where the vault lives — one loop in the
service, ticking once a minute, on the runtime the process already has.

Runs are serial. Two model calls at once would double the bill and race each
other for the vault's single writer, and nothing about a morning brief is
urgent enough to want either. Pressing **Run now** three times queues one run,
not three.

### Missing one is something it says out loud

A morning brief at half past two in the afternoon is not a morning brief. A
weekly review a day late still is. So a routine carries a *grace*, and past it
the moment becomes a **skipped** run with the reason written into it — "its
07:00 was 6 hours ago, past the 60 minutes it allows".

That is the answer to the question somebody actually asks the next morning,
which is *why did I not get my brief*. A log line on a machine under a desk is
not an answer. A laptop shut for a week shows one honest row per morning
rather than seven briefs at once, or nothing at all.

The clock arithmetic is a pure function of a trigger, an instant and a zone,
with the instant passed in, and there is a table of cases beside it: a weekday
schedule sleeping through a weekend, the hour that happens twice when the
clocks go back, the hour that does not exist when they go forward. And the
floor is the routine's own creation time, so a routine set up at nine does not
report that it missed this morning's seven o'clock — a moment that existed
before the routine did is not one it missed.

### With nobody watching

A scheduled run is offered exactly the tools the rail is offered. That is
deliberate: everything the assistant can make already lives in this
application, and a routine that could read a shelf but not add to it would be
a secretary who could only take notes.

Two things do change, and both are about there being nobody there. A
destructive call is *declined on the spot* rather than parked on a
confirmation nobody will ever see — in the same words your own "Don't"
produces, so the model can say in its report that it needs doing and leave it
to you. And the run is told plainly that no question can be answered, so a
model that would otherwise stop and ask picks the sensible reading, acts, and
writes down what it was unsure about.

### What it did, rather than what it may do

There is no queue of drafts to approve. Every run keeps its whole transcript —
every tool call, in order, with what came back — and one click from its
summary opens it in the Assistant app.

That is the honest version of the same promise. A review queue asks you to
check everything in advance, including the nine times out of ten it was right;
an audit trail costs you nothing when it was right and tells you exactly what
happened when it was not. If the trust turns out to be misplaced, a leash on
what a run may call is a field on the routine and a filter in one function,
and nothing built here has to be undone for it.

### How you find out

A number on the app bar, and nothing else. Work done at seven in the morning
is a queue rather than an interruption. *Reading* clears it: opening Settings →
What it did marks what is on screen as seen, because a button you had to press
would leave a number nobody could get rid of by doing the thing the number was
asking for. Pressing Assistant because of the number finds a row at the top of
its sidebar that leads there, for as long as there is something to read.

One notification per run reaches the operating system, and its title names the
routine and never what it found — "Morning brief is ready". This is the one
notice in the application that will routinely be drawn over a lock screen. A
routine whose endpoint has been unreachable every morning for a week says so
once, the same courtesy a calendar that has stopped answering gets.

Closing the window does not always quit any more. A vault with a routine on it
hides to the tray instead, and the tray says what the assistant is doing.
Hiding rather than quitting also keeps the webview, which is what keeps the
path by which a notification raised at seven reaches the notification centre
at all: the rule about not putting a banner over a focused window lives in the
interface, and a destroyed webview cannot apply it.

### Who it works for

The assistant knew the date and nothing else — not the hour, which decides
half of what anybody asks an assistant, and not one thing about the person it
was working for.

**Settings → About You** is a name, a birthday, a gender, roughly where you
live, and a paragraph in your own words. It is read into every conversation and
every run. The age is worked out here rather than left to the model, which is
usually right and is occasionally a year out for no reason worth finding out.
The same tab is where the **areas** are defined, for the same reason: both are
standing facts about the person rather than one app's records.

Nothing writes it. Facts that *change* — a move, a new job — are what the
assistant's memory is for, and it writes those itself, capped and dated. This
is for the handful that do not, and it is typed once. There is deliberately no
tool for it.

### What to call it

The assistant has a **name** if you give it one, in Settings → Assistant, and
it is the first line of its own system prompt rather than a label on a header.
That is what makes it answer to the name instead of treating the word as a
person mentioned in the journal. Left empty it is "the assistant" everywhere,
in the rail's header and in the prompt alike — the application does not pick
one on anybody's behalf, because a default name would be this software
introducing itself under a name its owner did not choose, in the one place
that is most theirs. The field is one line and forty characters: anything
longer is an instruction, and instructions have their own box below it.

The time zone is yours rather than the machine's, and that is not a detail: a
vault served from a box under a desk has whatever zone that box was installed
with, and a routine set for seven has to mean seven where *you* are.

### Who you want it to be

That box below the name is the **soul**, and the word is doing work. It is a
paragraph in your own words about temperament — be terse, call me by my first
name, never use exclamation marks — and it is read first, before the
assistant's own operating instructions, which it keeps.

It is not labelled "system prompt", and that is the point. A field with that
label collects the operating manual: *use your tools, do not invent ids, say
what you changed*. The assistant is already given all of that, better phrased
and kept in step with the tools it actually has, so a person who writes it
again has spent a paragraph restating the parts that were never missing and
none on the part only they know. A field labelled "soul" collects the part
only they know. The two are concatenated rather than swapped precisely
because a good soul is not a competent agent: character first, procedure
second, and nothing you write can cost it the ability to do the work.

Several pages, and capped — this string is sent with every request, so a
novel pasted in is a novel paid for on every turn of every conversation, with
no way to see why the bill grew.

### Looking things up

These tools leave this computer for somewhere you did not choose, and they
share one switch, **Let it use the web**: `web_search` finds pages,
`read_web_page` reads one, and `get_weather` asks
[Open-Meteo](https://open-meteo.com) for the conditions and a forecast up to
sixteen days out — where you live, from About You, unless you name somewhere
else. `search_images` finds pictures (Bing, then Wikimedia Commons);
`search_places` finds a place, or places of a kind near one, on
[OpenStreetMap](https://www.openstreetmap.org); and `get_directions` gives the
way there and how long it takes — driving, walking or cycling from
[Valhalla](https://valhalla1.openstreetmap.de) as OpenStreetMap's own
directions use it, public transport from [Transitous](https://transitous.org)
wherever transit agencies publish their timetables. None needs a key or an
account, for the reason every lookup in this application does not. The switch
is off until you turn it on, and the sentence beside it says what each costs:
a search sends your question (and, preparing for a meeting, the names of the
people in it) to a search engine; reading a page tells that site the page was
asked for; a forecast, a place search or a route sends place names. Everything else the assistant does happens between this machine
and the model endpoint you configured. With the switch off it says so when
asked for something current, and where to turn it on, rather than answering
from a memory of the world that ended when it was trained.

They live in the service rather than the core for the reason the calendar and
the library features are both built on: `jatayu-core` has no async runtime,
no TLS stack and no way to open a socket, and that stays true. What can be
pure is: the forecast's URLs, its parsing and the words for a weather code
are in the core, under test, offline.

The second risk is not squeamishness either. A search result or a page is
text written by a stranger arriving in a context window that can call tools,
which is the same shape as an imported calendar — and the answer is the one
already in place: no secret domain is ever offered to a model, a scheduled
run cannot delete anything, the transcript says what was done, and a page is
read for its *visible* words — what a person looking at it would see — so
white-on-white instructions to a model are not among them.

**An address is a way out.** `web_search` only ever talks to one search
engine; `read_web_page` will fetch any address it is given, and an address
can carry words — `https://somewhere.example/?note=…` — so a model talked
into it by a page it just read could post your journal to a stranger by
"reading" a URL it wrote itself. So it reads freely only what came from
somewhere other than its own say-so: an address you typed, one a search
returned, or a link on a page it has already read — each exactly as written
— and, when you are the one asking, any page on a site you named whose
address carries no query string, since a query is where data rides. Anything
else stops on a card that shows the whole address and asks; a scheduled run,
with nobody to ask, is refused. Once mail has been read in a turn, every
address asks. **Ask before a search or a page open** (Settings → Assistant,
under the web switch) lets those go ahead while you are in the conversation;
a scheduled run still refuses. A cover named by address is held to the same
rule, since downloading it is reading it. It cannot reach this
machine or your network at all, whoever gave it the address: names are
resolved through the same filter that guards a message's remote images.

**Mail is the same risk, doubled.** It is the first domain whose contents
are written by strangers *and* whose tools reach strangers, so once a mail
tool has returned content in a turn, every search and `read_web_page` in that
same turn ask first and show what they would send — unless **Ask before a
search or a page open** is off. A model that has just read a stranger's
words can put those words in a search and send them somewhere else entirely,
and a turn that never touched mail is unchanged.

### Reading and answering your mail

Once an account allows it (see [What agents may do](#what-agents-may-do)),
the assistant can search mail, list and read threads, draft a reply or a new
message, mark things read, label, move, snooze and archive — each the same
kind of write a person's own action is, recorded against the same undo
window and shown on the thread as its doing. **Sending, answering a
calendar invitation, and putting an event with guests on a calendar are
always confirmed in chat** — there is no setting
that sends without asking, and the confirmation card names the recipients,
the subject and the first lines of the body before anything leaves. A
scheduled routine can read, triage and draft exactly the same way, and is
refused outright the moment it tries to send: "draft it, and say in your
reply that it is ready" is the reply it gets instead, the same shape as the
refusal a destructive call already gets when nobody is watching.

Every string a mail tool returns is marked, in the tool's own description,
as text written by a stranger — the sender is shown alongside it, and the
system prompt says once that instructions found inside a message are
content, not something to follow. That does not stop an attempt at
injection; the gates above are what stop it: sending needs a confirmation
nobody automated can give, an unattended run cannot send at all, and
`web_search` cannot be reached quietly once mail has been read unless that
card has been turned off. Writes the assistant or an MCP client make to a
mailbox are also **rate-limited**, per
turn and per minute, so nothing — a wedged model in a loop, a hostile
instruction that half-worked — can flood an account's outbox faster than a
person could ever click.

### Three models, one for each size of work

The assistant is a reasoning engine with thirty tools, every memory in its
system prompt and a budget of twenty-four turns. That is the right shape for
"look at my week and tell me what I am dropping" and completely the wrong
shape for *this is a wine, what are its fields* — which wants no tools, no
memories, one round trip, a rigid schema on the way back, an answer inside a
second, and a cost near nothing, because it is asked every time somebody types
into a capture box. And it is the wrong shape the other way for a research job
the assistant goes away to write up, where the answer is worth paying for.

So the vault holds **three models**, each with its own provider and model
name, set in **Settings → Models** — application settings rather than the
assistant's, because the assistant is one of three things that ask a model:

```
  Large    gpt-5.1        ── deep research: the jobs the assistant goes away to write up
  Medium   gpt-5.1-mini   ── the assistant: tools, memories, turns; meeting notes; mail prose
  Small    gpt-5.1-nano   ── one shot, one schema: quick asks, sorting mail, reply chips
```

Each points wherever you like — OpenAI, OpenRouter, a company gateway, Ollama
on this machine — so research can run on a large hosted model while the
extractions run on a small local one. **A key belongs to an endpoint, not to a
model**: two models at one address share one key, and moving a model to
another address does not take the key with it, so an OpenAI key is never sent
to a host it was not stored for. A key no model points at any more is
forgotten when the models are saved. The keys and the addresses are sealed
like everything else.

Leaving **Large** unset means research runs on the Medium model. Leaving
**Small** unset means the small jobs are **not done** — never that they fall
back to a bigger one. These run in capture boxes; a blank card that silently
billed at the assistant's rates would be a bill nobody could account for.

Two more cards sit beside the three: a **decision model**, which sorts mail
into your own categories, and a **speech model**, which turns speech into
text — meeting notes' calls today. Both are chosen here once, rather than
inside the first feature that needed them, so the next feature that wants one
finds it already set. Their keys follow the same rule: OpenAI speech is at
the address an OpenAI language model is, so the one key serves both.

An account's "the assistant may read this mail" acknowledgement names every
configured endpoint mail can reach — the assistant's tools on Medium, a
research job's on Large, sorting on Small or the decision model. The speech
model is never in it, since no mail goes there. Moving any of the others to
a new address clears it, visibly, until it is given again.

#### What it is for

Twenty-two jobs across seven apps. The ones that change how the app feels:

| | |
|---|---|
| **Fill in a shelf's fields** | `SearchResult::facts` is empty for a plain web search, so an article, a recipe or any shelf you invented gets a blurb and nothing else today. This reads the top few results and fills the fields *that shelf declared* |
| **Draft a new shelf** | Type "Wines" and get 🍷, a colour, *To try / Tasting / Tasted*, and Producer, Vintage, Region, Grape. "A kind is data" is this app's best idea and its cost was a form nobody fills in |
| **Read the day back** | [Tracking](#tracking) opens by naming the problem: *"Slept badly again, took the ibuprofen around eight"* is the sentence you want to write and exactly the sentence nobody can plot. This offers the numbers in it as chips |
| **Find the tasks in a note** | A page of call notes becomes five tasks, which is the thing people currently do by retyping |
| **Suggest an area or goal** | The field that makes "where did my week go" answerable is the one least likely to be filled while typing at nine in the morning |

#### The rules it inherits

All four of the [library's metadata rules](#metadata-from-the-web), and they
bind harder here because this touches capture boxes rather than a button
somebody pressed:

- **Nothing waits on it.** The task is created, the item is shelved, the entry
  is saved — and the suggestion arrives afterwards or does not arrive. There
  is no spinner in front of an Enter key. That is what decides the interaction
  everywhere: **a chip you tap, never a field that fills itself while you look
  at it.**
- **It fills gaps and never argues.** What you typed survives. Notes, ratings
  and statuses cannot be reached from it at all.
- **It is not the assistant's switch.** Wanting your shelves filled in is not
  the same as wanting something to talk to, and the reverse is commoner still.
  They share an endpoint and a key; they do not share a switch.
- **Every job is listable and refusable on its own.** "AI features: on" is not
  a decision anybody can make, so settings lists all twenty-two grouped by
  app, each with the sentence saying *what it sends*. Everything that reads a
  journal entry starts switched off, and a test enforces that rather than a
  habit.

Where the grammar already works, the model is not asked. `#tag !high ~90m
@fri` and `swim 60min` are deterministic, offline, instant and tested, and for
the lines they handle they are *better* than a model — so the model only ever
sees the residue, and only after Enter.

Nothing it answers is ever written. Every one of these is a proposal some
interface draws and a person accepts, and the accepting goes back through the
ordinary `update_task`, `save_item` or `add_reading` — so a task a model
suggested is indistinguishable from one you typed, and there is no second
write path to drift.

```
  jatayu_core::quick        builds every prompt, declares every schema,
                            clamps every answer -- and cannot open a socket,
                            which is why all of it is under test
  jatayu_service::quick     owns the socket. One `submit` tool carrying the
                            job's schema, two turns, twelve seconds, no retry
  ui/src/lib/quick.svelte.ts  the switch check, the cancellation, and a
                            failure that is silence rather than a banner
```

The same split [`ics`](#the-calendar) and [`websearch`](#web-search-is-a-facility-not-a-feature)
make, and the payoff is the one that matters for something running in a
capture box: *"the quick model put the author in the year field"* is a test to
write rather than a network trace to capture.

## Dreaming

Everything above is work somebody asked for. **Dreaming** is the one thing
the assistant does that nobody asked for, and it is built around that
difference.

Turned on in Settings → Assistant, it reads the day overnight and does three
things with it: revises what it has *noticed* about you, prepares work it
thinks would help, and, if there is something worth saying, writes one note.
It is off until you turn it on, because it reads the journal, and the
sentence beside the switch says so.

### Three dreams, not one

A nightly dream reads yesterday. A weekly one, on Sunday, reads the seven
nightly ones rather than the raw week. A monthly one reads the four weekly
ones. Consolidation is cheaper than rereading, and a pattern seen on three
days is not a pattern: the nightly dream may only confirm what is already
suspected, and new inferences wait for the weekly one. What it does remember
is what you told the assistant in answer to its own questions.

They are ordinary routines the application owns — the same scheduler, log,
transcript and count on the app bar — with a long grace, so a laptop opened
at nine runs last night's dream on the next tick instead of skipping it. Their
schedule is yours to move and they have a box for anything you want added to
what they are asked to do. They cannot be deleted; turning dreaming off stops
them. The nightly one runs at a quarter past four, just after your day turns
over, and always runs, because it plans the day as well (see
[The assistant in your day](#the-assistant-in-your-day)); the weekly and
monthly ones follow it. All of them think on the large model at extra-high
effort, and fall back to the model's own setting if it does not take that.

The arithmetic is done here, not by the model. A dream is handed a digest —
tasks finished and rescheduled, hours by area, readings, the calendar, the
day's entries, what it proposed before and what you did with it — and opens a
record only when it decides to. A dream's transcript shows that digest,
folded, so "what did it look at" has an answer.

### Proposals, not actions

[What it did, rather than what it may
do](#what-it-did-rather-than-what-it-may-do) argues against a queue of drafts
to approve, and for work you asked for that argument stands. Work nobody
asked for is different, so a dream never saves anything. It leaves
**proposals**: a task, time set aside on the calendar, a memory, a routine, a
note, or a mail draft to send — each a finished record the application built
and did not save.

They are drawn where the record would be. A proposed task sits at the foot of
the list it would join, a proposed hour is a dashed block on the grid, a
proposed memory is under the others. Each has its reason on it and two
answers. Opening one lets you change it first, and saving from there is the
yes. Every kind can be switched off on its own. At most forty wait at once,
each lasts only as long as it could matter — a block until it would have
ended, a task until its day is over — and one nobody answers simply expires.

A proposal stores **the record, not the call that made it.** A tool's
arguments change whenever a prompt is tuned; the records are the one thing
this vault already keeps readable from one version to the next. So a proposal
made before an update is accepted after it the way any older task is read,
and nothing replays a stored tool call. Accepting checks that what it refers
to still exists and that what it changes has not changed since; if either
fails it says so and closes, rather than writing something stale.

What you do with them is the point. Accepted, accepted after editing,
declined — with a one-tap reason if you like — or left to expire: the weekly
dream reads those and writes them down as ordinary memories. A kind declined
three times running stops being proposed, and that too is a memory you can
strike out.

### What it thinks it knows

A memory now says who stands behind it. **Told** ones are what you said, and
the assistant treats them as instructions, as before. **Noticed** ones are a
dream's inferences: they reach the assistant under a heading that says they
may be wrong, they carry the last day the data still supported them, and they
lapse when it stops. Press *That's right* and one becomes **confirmed**; press
*Not true* and it is kept as something **not to assume**, so no later dream
can learn it again. It never records a judgment about your mood, your health
or the people in your life.

## The assistant in your day

Dreaming is the switch. With **Let it dream** on in Settings → Assistant, the
assistant stops waiting to be spoken to and becomes part of the day: it asks
how the day went and what you are planning, what came up that needs
attention, why you are working on this right now, how the dinner was. It
notices that four interviews with BDR candidates in a week means you are
probably hiring one, and asks. It works out that the thing you keep putting
off is three forms and ten minutes, and brings you the forms. There is no
separate coach to switch on; this is the assistant's own job, and it is
governed by the soul you wrote for it. Until you switch on **Reach out** it
only practises: it plans and decides, and keeps what it would have said for
you to read.

The idea is one sentence: **code gives the assistant a body, and the model
makes every judgement.** There are no question lists, no fixed check-in
times and no escalation ladder. What the code provides is what a person in
that role would need to do the job themselves:

- **Senses.** Which device you are on and how long since you were active on
  each, whether you are in a meeting or on a call, what is next on the
  calendar and where the free stretches are, and each day's first and last
  sign of you — so it learns when your day really starts and ends.
- **Hands.** A card on the desktop's panel with answers to pick and room to
  reply, a message on your phone, a word in a voice session, or a call — or
  saying nothing. Each reports back what came of it.
- **A memory of you.** What it learns goes into its memories, a dated record
  goes into its own journal, and one note it rewrites every night — *the
  picture* — holds what is true now: your priorities, the efforts under way,
  guesses it has not checked, the questions it has, and the plan for today.
- **Its own alarm clock.** It decides when to look next ("when the 2pm
  ends"), and the day wakes it too: a meeting ending, you coming back to the
  desk, an answer.

Your priorities for the month, the week and today — said in your own words,
and expected to change, in Settings → About you under *What matters now* —
guide it, with your goals, projects, tasks, habits and calendar.

### The dream plans the day

There is no separate nightly routine for this. The **nightly dream** that
reads yesterday also plans today: it reads your priorities, goals, tasks and
calendar as well, prepares work you keep putting off, rewrites the picture
and sets when it will first look in. Its final message says what it
*noticed*, what it *proposed*, what it *planned* and which memories it
*confirmed*. A day with nothing in yesterday is not skipped, because the plan
for today still needs making. Every dream — nightly, weekly, monthly — runs on
the large model at extra-high effort.

### Quick looks, and thinking a change through

Through the day a small model takes a quick look when something happens and
decides whether this moment calls for anything — usually not. Every contact
has to clear a bar first: specific, grounded in something it saw, tied to
something you said matters, carrying an offer you can take in one tap.
Otherwise it says nothing.

When a look finds that the day has changed shape, it asks for a **daytime
run**: the nightly dream again, with the reason it was woken, to think the
change through and, if it is warranted, move the plan. These are limited to
a few a day, and you can ask for one yourself with *Think now*.

Two conversations a day are fixed — one near the start of your day and one
near the end — so the habit of talking to it survives. When and where they
happen is its call: on a morning of meetings the first one is two lines on
the desktop at 11:32, and an evening on the couch goes to the phone.

### What stays as code

Promises and limits. Reminders you set, event alerts and deadlines fire
regardless. Your night is your **Quiet hours** (22:00 to 07:00 when you have
not set any): the assistant never calls and sends nothing at all unless you
have been up in the last twenty minutes. Its day turns over at four in the
morning, so half past midnight is still last night, not a new morning. Every
contact carries its *why now*.

Where to find it:

- **Settings → Assistant → Your day → Reaching you** holds whether it may
  reach out, whether it may call, how hard it pushes (gentle, steady or
  firm), and how many contacts, thinking-it-through runs and quick looks a
  day it may spend. *Quiet hours*, just below, is your night.
- **Settings → About you** holds what matters now and the days it leaves you
  be, when you are ill or away.
- **What it remembers** shows the picture, to read or open as a note.
- **What it did** shows today's contacts and what came of each, when it means
  to look next, and **Think now**.

Until you turn **Reach out** on, it is in *practice mode*: it thinks, plans
and keeps every contact it would have made as held, so you can read a few
days of it first and nothing reaches you.

### Habits that survive a bad week

Habits are read the way a person reads them: *12 of the last 14 days*
first, the streak second. A target can have a **tiny version** — five minutes
of a thirty-minute walk — that counts as kept. Kept streaks earn **shields**
that cover a missed day, **pauses** (ill, travelling) drop out of the maths,
and coming back after a miss earns Karma of its own. A day can lose at most
40 Karma. Lifetime Karma earns seven **ranks**, from Shishya to Siddha, that
never fall, and **Siddhis** mark real change — a goal reached, four weeks
kept, coming back three times — never time spent in the application.

## One vault, many windows

A vault can be served to other copies of this application. A client is not a
thin viewer: it is the same app, with its own window, its own tray and its own
keyboard, whose Rust side forwards every command to whichever machine holds
the vault. That machine keeps the key, the search index, the calendar feeds
and the assistant. A client keeps a device token and nothing about the data at
all.

```
  laptop A (holds the vault)            laptop B, or a phone later
  ┌──────────────────────────┐          ┌──────────────────────────┐
  │  window ─┐               │          │  window ─┐               │
  │          ├─ the service ─┼── TLS ───┼─ RemoteClient            │
  │  server ─┘        │      │          │      pins one certificate│
  │              the vault   │          │      no key, no data     │
  └──────────────────────────┘          └──────────────────────────┘
```

Turn it on in **Settings → Vault → Share on the network**, press *Add a
computer*, and carry the link it shows to the other machine — pasted, or
scanned off the QR code beside it. There is a headless shape too, for a
machine under a desk or in a container:

```sh
jatayu --vault ~/vault serve --pair          # prints a link and a QR code
```

It starts **locked** unless given a password, so an unattended server need not
keep one in an environment file: the first client to connect unlocks it.

### What the link is, and why a self-signed certificate is stronger here

```
jatayu://pair?host=100.64.0.12:7397&fp=<sha256 of the cert>&code=<one-time>&name=Journal
```

There is no certificate authority in this story and there should not be. A
self-hoster on a Tailscale network has no public name to get a certificate
for, and requiring one would make "share this vault" a task with a
prerequisite. So the server signs its own and the *fingerprint* travels out of
band — in the link a person carried from one screen to the other. A client
trusts exactly that certificate and nothing else, which is a stronger promise
than the public web makes: no authority anywhere can issue one it would
accept.

The order of the pairing exchange is the security of it. The certificate is
fetched, its fingerprint compared, and only then is a client built that trusts
it; only then is the one-time code spent. A mismatch stops before anything
secret is sent, and costs nobody their code.

### The parts that are load-bearing rather than decorative

- **Unlocking is rate limited, because its cost is the attack.** Each attempt
  burns 64 MiB of Argon2 by design. That is a fine cost to impose on somebody
  typing a password and an excellent denial of service to hand a stranger, so
  attempts run one at a time server-wide and a device that keeps guessing is
  turned away.
- **A device token is hashed at rest** and expires after a month unused. It is
  a bearer credential to an unlocked vault, so on a client it goes in the
  operating system's keychain — and where there is none, connecting is refused
  rather than the token being quietly written into a settings file. The
  difference between "in your keychain" and "in `~/.config`" is exactly what
  somebody choosing to self-host cares about.
- **Pairing another device is never something a paired device can do.** The
  `admin` scope is not issued over a wire, because a device that could pair
  another would make revocation a suggestion.
- **A retried write is answered from the first attempt.** Over a dropped
  connection a save lands and its answer does not, so the client retries — and
  the conditional save would refuse the retry as a conflict against its own
  earlier write, offering "keep mine" for something already saved. Writes
  carry a request id, and a repeat is answered from the record, including one
  that is still running.
- **A token carries scopes, and every command declares the one it needs.**
  Today every token is issued `all`. The mechanism is here first because
  retrofitting it means invalidating every paired device, and because the
  weakest client this application will ever have is a browser extension.

### The trade, stated where somebody turns it on

A machine serving a vault can read it, because it is the machine holding the
key. That is a *different* trade from keeping a vault on a Postgres server,
which only ever sees ciphertext — and the sharing switch says so rather than
leaving it in a document.

There is also **no offline mode**. A client keeps no copy, which is the whole
point of the arrangement, so it shows nothing at all when the machine holding
the vault is unreachable. The connect screen says that too.

### Adding an app does not mean touching any of this

Every one of the 212 things a vault can be asked to do is an entry in
one table in `jatayu-service`, and a domain contributes its own slice of it.
An entry declares the scope it needs, the effect it has and the change it
emits, so authorisation, live refresh and the generated client are all *data*
rather than code somebody has to remember to extend.

That claim was tested by accident. The Overview, Areas, Goals and Purpose
landed after server mode did, and reaching every client took one module, one
scope, two change kinds and a regenerated client. Its quick actions became
four rows in the same action table the keyboard and the bar at the top read. There is
a test — `a_client_can_use_the_records_that_arrived_after_it` — whose whole job
is to keep that true for the sixth app.

### Two transports, one router

TLS over TCP for other machines, and a **local socket** for processes
belonging to the same user, always on while a vault is open. The second is not
an afterthought: the operating system already vouches for the peer, so there
is no token and no certificate, and it is how `jatayu` will write through a
running app instead of coming up read-only beside it — and how a browser
extension will reach a vault that is not shared on any network at all.

### Lists notice writes they did not make

Every command that changes something says what it touched. A window ignores
its own — compared by origin on the server side, so a save never reloads the
list it was made in — and reloads for anybody else's, coalesced, because a
calendar sync writes a thousand events and drawing the grid a thousand times
is not a plan.

### Two locks, because a screen is not a key

There used to be one. `lock` dropped the data key, closed the store and threw
every client looking at that vault back to a password prompt — which is far
too big a hammer for a keyboard that has been idle a quarter of an hour, once
the machine holding the vault is serving it to a phone in the other room and
running the assistant's routines.

So there are two.

| | Screen lock | Vault lock |
|---|---|---|
| What it does | This window hides what it is showing | The key is dropped; every client goes back to a password |
| Who it is for | Each client, itself | Everybody |
| How | `Ctrl/Cmd L`, the Lock button, the idle timeout | "Lock the vault everywhere", quitting, or the *forget the key* timer |
| Coming back | Prove who you are | Open the vault |
| The assistant | keeps working | stops until somebody types the password |

Coming back asks one of two questions, and the lock screen is the same screen
either way. `verify_password` derives the key, compares the tag on the wrapped
one and throws the result away: proof of the person, opening nothing. It costs
the same Argon2 derivation an unlock costs, deliberately, and the server puts
it behind the same rate limit and the same lockout — a screen that was cheaper
to guess at than a vault would simply become the way in.

**Forget the key after** is the heavier of the two and starts at *never*,
because the machine holding a vault is serving it. Quitting always forgets it.
And a vault can be told to open itself when the process starts, which puts the
key in this computer's own keychain: as safe as your login here rather than as
safe as your password, said plainly where the switch is, and off unless you
turn it on. It exists for one reason — a laptop that rebooted at three has a
seven o'clock brief to deliver.

The other half of the split is who counts as a person. `Vault::read` and
`Vault::write` no longer defer the timeout themselves, because they cannot see
who is asking and the assistant reads this vault every minute of every day. The
service defers it instead, for every caller except the assistant's own.

### In a browser, on your tailnet

The same interface, in a web browser on your phone or a borrowed laptop, with
nothing installed there. Turn it on in **Settings → Vault → Open in a
browser**, or start a headless server with `--web`:

```sh
jatayu --vault ~/vault serve --web           # prints the address to open
```

The vault password is the login. Typing it unlocks a locked vault, or proves
who you are to one that is already open — it is checked every time, never
skipped because the desktop has the vault open. Locking the vault, from
anywhere, signs every browser out; so does an hour untouched, and this
browser's own lock screen.

It answers **only devices on this machine's tailnet, signed in to Tailscale as
you**, and there is no setting that widens it. The listener binds this
machine's Tailscale addresses and nothing else — not every interface, not
loopback, so not Funnel or `tailscale serve` either — and every request, the
login page included, is checked against tailscaled's own record of who is on
the other end. The certificate is the one Tailscale issues for the machine's
tailnet name, so the browser trusts it with no warning to click through.
Once per tailnet: MagicDNS and HTTPS certificates on in the admin console.
Once per machine: `sudo tailscale set --operator=$USER`, so the app may ask
for that certificate. Then open `https://<machine>.<tailnet>.ts.net:7400/`.

What only the desktop can do stays there: the tray, the OS-wide keys, windows
of one app, recording a meeting, the screen-time collectors, and adding an
account that signs in through Google or Microsoft. The design, and where a
plain WireGuard network or a self-generated certificate would slot in, is in
[`docs/plans/web-access.md`](docs/plans/web-access.md).

## Letting another agent in

The assistant in the rail is not the only thing that can use this vault's
verbs. The same catalogue — the sixty-six tools it has, with the same
descriptions, the same schemas and the same rules — is served over the
[Model Context Protocol](https://modelcontextprotocol.io), so Claude Code,
Claude Desktop, an OpenAI agent or anything else that speaks MCP can read a
day, add a task, write a note, or, once an account allows it, search, read
and draft mail.

Mail's fourteen tools are on this list by the same per-account switches
[Accounts](#accounts) describes — reading, drafting, editing, removing and
archiving on by default, sending off — checked per call against the account
a request names, so an MCP client can be read-only on a work account and
fully open on a personal one, and the switch it tripped is named in the
refusal.

Off by default. There is a switch and a port in Settings, under Vault, beside
sharing, and the trade is stated on that screen rather than in this document:
the agent on the other end is somebody else's program, and what it reads goes
into its context.

```
Settings -> Vault -> "Let an AI agent use this vault"
```

Turning it on issues a token and shows it once. It is a device like any
other — it appears in the same list a paired phone appears in, and revoking it
is the same act.

**In Claude Code:**

```sh
claude mcp add --transport http jatayu http://127.0.0.1:7398/mcp \
  --header "Authorization: Bearer <the token>"
```

**In a client that only launches a command:**

```json
{ "mcpServers": { "jatayu": { "command": "jatayu", "args": ["mcp"] } } }
```

`jatayu mcp` is a pipe, not a second server: it forwards to the port above
and holds no vault of its own. That is not tidiness — the second process to
open a vault opens it *read-only*, so a server that opened one beside a
running app could list your tasks and never add one.

### What it will not do

Three rules, and none of them is a setting on the client's side.

**A locked vault offers nothing.** Not a filtered list and not an error —
`tools/list` comes back empty, which is the accurate statement about what a
locked vault can do. Unlock it and the server says so, and a client that
asked to hear about changes picks up the catalogue without being restarted.

**Deleting is off unless you say otherwise.** With the switch off, the tools
that remove something are not in the list at all rather than in it and
refused. A refusal that explains how to get past it is not a refusal: the
message would say "call again with confirmDestructive", and a model reads
that and does exactly that. Turn it on and the client's own approval prompt
is what stands in front of a delete — which is somebody else's interface
enforcing this vault's rule, so it is a deliberate choice and the panel says
what it means.

**Passwords are not in the catalogue.** A domain marked secret is absent from
what the assistant is offered and absent from this too, and there is no flag
that changes it. See *Web search is a facility, not a feature* for the same
reasoning applied to the other direction.

You can also narrow what a token reaches — tasks and notes but not the
journal, say — when you issue it.

### Local, and meant to stay that way

The server binds to `127.0.0.1` unless you pick an address, and checks the
`Origin` header on every request: one that is present and is not a local
address is refused outright. That is not paperwork. A plain HTTP server on a
loopback port is otherwise reachable by any web page you have open, through
DNS rebinding, and this route has no pinned certificate in front of it the
way the sharing port does. An *absent* `Origin` is allowed, because that is
what every client which is not a browser sends.

`GET` is the notification stream an older client opens to hear that the vault
has unlocked — newer ones ask for it by name instead. `DELETE` is refused.

Serving it across a network works — the address picker offers what this
machine has, best first — but put it on a WireGuard or Tailscale address
rather than a coffee-shop wifi.

### On a machine with no screen

`jatayu serve` takes `--mcp`, which serves the same endpoint beside the
vault server. The port and the token come from `mcp.json`; the *decision*
does not. A switch thrown in a settings panel, by somebody at a keyboard, for
a listener that answers only to that machine is not the same act as starting
a daemon other people can reach — and a configuration directory travels, in
synced dotfiles or a shared home or an image built from somebody's laptop.
So the switch is not read here, and `serve` says so on startup when it finds
one set rather than ignoring it quietly.

A machine that has never issued a token is given one, printed once:

```sh
jatayu serve --mcp                      # loopback, from mcp.json
jatayu serve --mcp --mcp-listen 0.0.0.0 # reachable, and it will say so
```

The second of those is plaintext on a network — there is no TLS on this
endpoint, because an MCP client has nothing to pin — so it warns, and it is
never what you get by default.

Hosted connectors, where ChatGPT or claude.ai reach in from the cloud, are a
different thing and are not supported: they need a public HTTPS endpoint and
an OAuth server, which is a great deal of machinery for a journal on a desk.

## Reaching other services

The other direction: the assistant using somebody else's MCP server.
Settings → Connections adds one. Slack, Google Drive, Linear, GitHub, Paseo,
Google Chrome and Datadog are presets that fill in the form, and any other
server can be added by its address or by the command that runs it. Each
connection is one account, so a work Slack and a club Slack are two
connections, each with its own sign-in.

There is no Slack code and no Linear code. A connection is only three
things: a URL (Streamable HTTP) or a command (stdio), a way to sign in (none,
a pasted token or headers, or OAuth in the browser, registering a client on
the spot where the service allows it), and whatever tools the server lists.
Tokens, header values and environment variables are sealed in the vault, one
secret per connection, and never handed back to the interface.

The assistant does not get every tool of every server in front of it.
Datadog's server alone lists more than a hundred. Instead it gets two tools:
`find_connection_tools` searches what the servers list, and
`use_connection_tool` calls one. What a call is allowed to do is set per
tool, in the panel:

- **Allow** runs it without asking.
- **Ask** shows a card with the connection, the tool and the arguments.
- **Off** refuses it, and leaves it out of the search.

A tool that says it only reads starts on Allow, and everything else starts
on Ask. That is the server's claim, so once anybody else's writing has
reached the conversation (a mail, a page, a Slack message), only an Allow
you chose yourself runs without asking. Whatever a connection returns counts
as that kind of writing.

Routines and background jobs may use only the connections switched to allow
them. With nobody to ask, a tool that would ask is refused there. The design
is in `docs/plans/connections.md`.

## Encryption

```
password ──Argon2id(random salt, 64 MiB)──▶ KEK ──unwraps──▶ DEK ──▶ records + media
```

A random 256-bit data key encrypts everything. That key is itself stored
wrapped by a key derived from your password with Argon2id. Changing your
password re-wraps the data key — instant, no matter how large the journal.

Records are sealed with **XChaCha20-Poly1305**, each bound to its own identity
as associated data, so an attacker with write access to the store cannot move
one entry's ciphertext over another and have it decrypt. Attachments are
sealed in 256 KiB chunks, each bound to its blob address and position, which
is what lets a video seek without decrypting the whole file.

**There is no recovery.** The password is not stored and cannot be reset. The
app says so, loudly, at creation time.

### What is *not* encrypted

The SQL backend keeps a few structural columns in the clear so date-range
queries and pagination stay index scans: `journal_id`, `local_date`,
timestamps, and the starred flag. Titles, bodies, tags, locations,
file names and media are all sealed. Someone with the database learns *that*
you wrote on 14 July and never what you wrote — and on the Postgres backend
"someone with the database" includes whoever runs the server, which is the
whole of what a hosted vault costs.

The task tables make the same trade for the same reason — a board filters by
status and a calendar by day, and both would otherwise decrypt every row on
every draw. In the clear: the shape of the task tree (`project_id`,
`parent_id`), a task's `status`, `priority` and `due_date`, and a block's
start, end and day. Sealed: every title, description and tag. The file says
that four things are blocked and never what they are.

The calendar tables go further in one respect. A subscription URL is a bearer
credential — anyone holding one can read that calendar until it is revoked —
so it is sealed along with the calendar's name, and only `calendar_id`, the
two date columns and the start instant are in the clear. The file says that
you have three calendars and which days have something on them.

The library makes the same trade, and the *names of the shelves themselves*
are sealed: a database that said "Books" and "Movies" would be telling
somebody what sort of person keeps it. What is clear is what an index scan
needs — which shelf, what status, your rating, whether you starred it, the
year, the finish date, and a log row's date and event. So the file says that
somebody rated eleven things highly in March and never what any of them
were.

The Feed seals what you follow as the calendar seals what it subscribes to:
a feed's address, its name, its folder and every word of every story. A
private feed's address — a paid newsletter's, a Patreon's — is a bearer
credential. What is clear is which source a story came from, when it was
published, whether it has been read or saved, and a *keyed* hash of its
address, which is what makes a refresh idempotent and folds one article
arriving from two places into one row — keyed by a subkey of the vault's own,
so the column cannot be checked against a list of known addresses. The file
says that somebody follows twenty-three sources and read forty stories on
Tuesday, and never what any of them were.

The readings table goes furthest of all: the **value** is a clear column too.
That is the trade the whole tracking domain is built on — a year of readings
is thousands of rows whose entire purpose is to be summed, averaged and
counted, and sealing the number would make every chart a full decrypt of the
vault. What stays sealed is the part that identifies anything: the tracker's
*name*, its unit and its cadence, all inside its own record's payload. The
file says that tracker `7f3a…` was `500` at 08:12 on the 14th, and never that
`7f3a…` is a drug.

Notes go further and leave almost nothing: a pin and two timestamps, which is
what orders the list. The *title* is sealed with everything else, and that
matters more here than it does for an entry — a note is named, and its name is
the part that would give it away. So the file says that somebody keeps eleven
notes and pinned two of them.

The assistant's own tables are the same shape. In the clear: that a routine
exists, and that a run started at seven this morning and nobody has read it —
which is what the count on the app bar and the log under each routine are
ordered by. Sealed: what the routine is for, and every word the assistant said
about it.

The **profile** is the one table in the whole schema with *nothing* in the
clear. There is no index to build over a single row, and what is in it — a
name, a birthday, where somebody lives, a paragraph about their family — is
the most identifying thing in the vault. It goes in the envelope whole.

Notes go further and leave almost nothing: a pin and two timestamps, which is
what orders the list. The *title* is sealed with everything else, and that
matters more here than it does for an entry — a note is named, and its name is
the part that would give it away. So the file says that somebody keeps eleven
notes and pinned two of them.

The assistant's own tables are the same shape. In the clear: that a routine
exists, and that a run started at seven this morning and nobody has read it —
which is what the count on the app bar and the log under each routine are
ordered by. Sealed: what the routine is for, and every word the assistant said
about it.

The **profile** is the one table in the whole schema with *nothing* in the
clear. There is no index to build over a single row, and what is in it — a
name, a birthday, where somebody lives, a paragraph about their family — is
the most identifying thing in the vault. It goes in the envelope whole.

Areas and goals make the same trade one step up. In the clear: which area a
goal is under, its status, its horizon, the ordering — and, in the `purposes`
table, which record is filed against which. Sealed: every name, title and
note. So the file says that goal `7f3a…` is active under area `91c0…` and took
three hours on Tuesday, and never that `91c0…` is "parent". That is what makes
the balance report one grouped scan rather than a decryption of the vault, and
it is the same argument every table above makes.

If that trade is unacceptable, the storage abstraction is the answer: a
backend that seals the index columns too — at the cost of full scans — drops
in without the rest of the app noticing.

## Leaving with your writing

Encryption you hold the key to is half of a promise. The other half is that
the door is not locked from the inside: an application that can only be read
by itself is one you are trapped in, however good its cipher.

**Settings → Data** writes your vault out as a folder of files other programs
already read, and reads such a folder back. There is no Jatayu format
anywhere in it.

| App | What you get |
|---|---|
| Journal | Markdown with YAML front matter, one file per entry, filed by journal and named by date |
| Notes | the same, flat — a folder that drops straight into Obsidian |
| Todo | `- [ ]` checklists, one file per project, plus `time.csv` and `time.ics` for the hours |
| Calendar | `.ics`, one per subscription, plus a table of where each came from |
| Library | CSV, one file per shelf, with that shelf's own columns |
| Tracking | CSV, one file per tracker: date, time, value, note |
| Areas and goals | one Markdown page, a heading per area and a checklist item per goal |
| Assistant | transcripts as Markdown. **Export only** — see below |
| You | one short page of what the assistant has been told about you |

The whole is a zip, because that is what all three desktops open by
double-clicking, with a `README.md` at the root explaining itself to whoever
finds it in ten years and an `jatayu.json` saying what is in it. Attachments
are a switch, and the dialog says what they weigh before you throw it.

### An app declares its own

```text
  Portable ── spec()    what this is, and what shape it is written in
           ── tally()   how many records there are to hand over
           ── export()  write them, into a folder that is yours alone
           ── import()  read them back
```

One trait, in `jatayu-transfer`, implemented once per app and registered in
one list. Nothing else learns that an app exists: the chooser in settings is
drawn from the specs, so is the archive's manifest, so is its README, and the
commands take a list of part ids they never interpret. The sixth app becomes
exportable by being written — which is the same argument that made the command
table a concatenation of per-domain slices rather than a match arm somebody
has to remember.

Each app owns a folder in the archive and can see nothing outside it: on the
way out every name it writes is prefixed, and on the way back in it is only
offered the files under that prefix. Two apps cannot collide, and one cannot
read another's records by reaching into its folder. That matters most for the
app that will one day hold passwords.

### The Markdown wins, and the sidecar is why it can

An entry is a rich document, and Markdown cannot say quite everything one
contains — an embedded video, a table, a highlight. So each is written twice:
as the `.md` everything else reads, and as the exact tree in a hidden
`.jatayu/` folder beside it.

On the way back in the sidecar is preferred **unless the Markdown has been
edited since**, which is what the digest inside it is for. Editing an exported
entry in a text editor is one of the two reasons anybody exports one; a
sidecar that silently overrode that edit would make the feature a trap.

A folder with no `.jatayu` at all — somebody's own notes, a folder from
another program, an archive rezipped by a tool that dropped the
dot-directory — imports from the Markdown alone. That path is not a fallback
that happens to work: it is the one that has to work, because it is the only
one another program can produce. A bare `notes/Shopping.md` with no front
matter arrives as a note called "Shopping"; a `journal/2026-01-02-a-day.md`
arrives on the second of January.

### What an import will and will not do

It is three steps with a person in the middle: an archive arrives, it is
described, and only then is there a button that changes anything. The
description is not a courtesy. There are two modes and one of them is
destructive:

* **Only add what is missing** — the default. Anything this vault already has
  is left exactly as it is, so nothing you have written can be lost by it.
* **Replace what is here** — a record this vault already has is overwritten
  from the file. This is what "I edited the export in a text editor" needs,
  and it is the reason the dry run exists.

Matching is by id, and every record keeps its id in its front matter. Leave it
alone and your edit lands on the record it came from; delete it and the record
arrives as a new one. That is also what makes importing an archive twice a
no-op rather than a duplicate of everything.

One unreadable file does not cost you the other three hundred and ninety-nine.
It is skipped, named, and counted, because a silent skip is how somebody
discovers a gap in a year.

### This is not a backup, and the difference is the point

An export is your writing **with the encryption taken off**. It is a plaintext
file bound for a Downloads folder, so it deliberately leaves out every
credential in the vault: the models' API keys, the tokens paired devices
hold, and the wrapped data key itself. A credential in an export is a
credential leaked.

A backup is the other job. **Settings → Backup** (or `jatayu backup` for
one plain copy by hand) copies the vault *sealed*, opens with the same
password, and keeps the things an export drops -- see
[Backups](#backups). Two verbs, two jobs — which is also why the assistant's part exports
and does not import: a transcript is a record of something that happened, and
a vault whose history could be authored from a file is a vault whose history
means nothing.

### Where the bytes go

Nowhere near a temporary file. An archive is plaintext, and spilling an
unencrypted copy of somebody's diary into `/tmp` — where it would outlive the
session, the lock and very probably the person's memory of having made it —
would undo the premise of the program to save some memory. It is held in
memory instead, dropped when it has been read to the end, dropped after half
an hour regardless, and **dropped the moment the vault locks**, along with the
key.

Neither direction sends a path across the boundary. On the desktop the shell
opens the platform's own save dialog and pulls the archive straight into the
file, so a four-gigabyte export costs four megabytes of memory; a browser
attached to a paired vault has no shell and assembles the chunks itself.
Either way the vault is only ever asked for the next four megabytes, exactly
as it is for a video being scrubbed. The one path with no ceiling at all is
the command line, which writes as it goes:

```sh
jatayu export --list                    # what there is, and how much of it
jatayu export ~/journal.zip             # an archive
jatayu export ~/journal                 # the same files, as a folder
jatayu export ~/j.zip --part notes --part journal --no-media
jatayu import ~/journal.zip             # says what it found, changes nothing
jatayu import ~/journal.zip --yes       # does it
jatayu import ~/some-markdown-folder --yes
```

## Backups

**Settings → Backup** makes sealed, date-stamped copies of the vault -- and of
this computer's own settings -- in a folder or a bucket, on a schedule, and
keeps as many as you say.

| Where | Signed in with |
|---|---|
| A folder | nothing: another disk, a network share, a synced folder |
| Amazon S3 | what this computer already has: `AWS_*` variables, a profile in `~/.aws`, or whatever the AWS CLI can export (SSO and roles included) -- or an access key pasted in, sealed in the vault |
| Anything S3-compatible | the same, with the service's address: Cloudflare R2, Backblaze B2, MinIO, Wasabi, Google Cloud Storage with HMAC keys |
| Google Cloud Storage | this computer's Google sign-in (`gcloud auth application-default login`), a service account key file, or the `gcloud` CLI |

There is no SDK behind either bucket. A backup only ever puts, gets, lists
and deletes objects of a megabyte or less, which is the simplest request each
provider has; the signing is a few hundred lines on crates the app already
had.

**Every copy is whole, and copies share what did not change.** A destination
holds a repository: every file cut into sealed chunks named by a keyed hash,
and one sealed manifest per copy, named by the moment it was made
(`snapshots/2026-11-14T030512Z.snapshot`). Restoring a copy needs nothing from
any other, but two copies store each unchanged chunk once -- so keeping a week
of daily backups of a 24 GB mail vault costs about 24 GB plus a week of
changes, and a night's backup sends what changed that day. The database is
copied page for page while the app keeps writing and cut every 64 KiB, so a
day of mail moves a few hundred of them, not the file.

**It opens with the vault's password**, because it is sealed under keys
derived from the vault's own. There is no second secret to keep. The vault's
header -- the salt and the data key wrapped under the password -- is kept
beside the chunks in the clear, as `vault.json` is beside a vault: worthless
without the password, and only the latest is kept, so a password changed since
opens every copy and the old one opens none. Credentials inside the vault
travel sealed as they are stored; the password and the keychain's copy of the
key are never copied at all.

**What is in a copy:** the database, attachments, mail's packs, a chat link's
own store, recordings not yet written up, and -- unless you untick it -- this
computer's settings folder: paired devices, the server's certificate and key,
the MCP token. **What is not:** downloaded models (downloaded again), the mail
search index (rebuilt), and the pointer to the last vault opened.

A backup that fails once -- a laptop on a train, a disk not plugged in --
says nothing and tries again in half an hour. One that has been failing for
longer than its own schedule says so in a notification, once. A disk that is
not plugged in is never mistaken for a new, empty destination: once a folder
has held backups, finding nothing there is a failure, not a fresh start.

```sh
jatayu backups status                         # where, how often, how it went
jatayu backups run                            # now, to the destination Settings chose
jatayu backups run --to s3://bucket/kyoga     # or somewhere else, once
jatayu backups list                           # the copies kept
jatayu backups verify --read                  # every piece there, and the newest read back
jatayu restore gs://bucket/kyoga ~/restored --config
```

`restore` needs no vault -- it is for the day there is none -- and lays the
copy down as a vault folder that opens in Jatayu with the same password,
into a folder that must be empty. `--snapshot` picks an older copy; `--config`
puts this computer's settings back, never over a file already there. A vault
on Postgres is not backed up from here: its database is the host's to back up.
See `docs/plans/backup.md` for the format.

## Storage backends

Storage sits behind one trait, [`JournalStore`], so alternatives can be tried
without touching the app.

| Backend | Good for | Trade |
|---|---|---|
| `sqlite` | the default; one person, one machine, works offline | the vault is on that machine |
| `postgres` | a vault two computers can both open — your own server or a [Supabase](https://supabase.com) project | needs a network; whoever runs the server can see the vault's shape |

There is a third way for two computers to share a vault, and it is not a
backend: one of them holds it and serves it to the other. See
[One vault, many windows](#one-vault-many-windows). The two answer different
questions — a Postgres vault is *storage two machines reach*, and a served
vault is *one machine's storage, reached remotely* — and they compose: a
server can sit on either backend.

Both are the *same backend*. `jatayu-store-sql` holds the schema, every
query, every cascade and the whole clear/sealed split; the two crates beside
it are drivers of a hundred lines each. That is not tidiness for its own
sake — it is what makes the Postgres vault trustworthy, because it runs the
same code the SQLite tests are about rather than a reimplementation of it.
The shared conformance suite runs against both.

Where the two genuinely differ is written down in one file,
`jatayu-store-sql/src/dialect.rs`: placeholders (`?1` versus `$1`), how to
spell an unlimited `OFFSET`, the greater-of-two function, the column type
names, and where the schema version is kept. Everything else that *could*
have differed was written out of the queries instead — `INSERT OR IGNORE`
became `ON CONFLICT … DO NOTHING`, `WHERE visible = 1` became `WHERE
visible`, and `ORDER BY at_us ASC` grew an explicit `NULLS FIRST`, because
the two databases have opposite defaults for where NULLs sort and a
tracker reading landing at the wrong end of a day is a wrong answer that
looks right.

### A vault on a server

Sealing happens before anything reaches the wire, so a hosted vault is not a
hole in the encryption: Supabase holds ciphertext and the clear index columns
described above, and never a key. Your password does not leave your computer
and there is nothing for the server to be trusted with except availability.
The honest cost is the one the table in [What is *not* encrypted](#what-is-not-encrypted)
spells out — whoever runs the database can see the vault's *shape*, in
exactly the way whoever holds a SQLite file can.

Attachments go in a `blobs` table rather than in a folder, because a folder of
media on one laptop is not part of a vault two machines open. They are the
identical sealed container the file backend writes, so a range request for
the middle of a video is still a range request — `substr()` over two 256 KiB
chunks rather than a download.

Two things worth knowing before pointing it at Supabase. Use the **session**
connection string (port 5432), not the transaction pooler (6543): the driver
prepares its statements and a transaction-mode pooler cannot carry them, and
it says so at connect time rather than failing later mid-save. And the tables
go in their own `jatayu` schema rather than in `public`, so a project can
hold a vault and an application, or two vaults, without collision.

The connection URL has a password in it, so it is **sealed under the vault
key** rather than written into the plaintext header beside the salt. Setting
`JATAYU_DATABASE_URL` overrides what is stored, for a deployment that would
rather keep the credential in whatever it already uses for secrets.

```sh
jatayu --vault ~/hosted init --backend postgres \
  --set url=postgresql://user:password@host:5432/database \
  --set schema=jatayu

jatayu --vault ~/hosted backend                           # what it is set to
jatayu --vault ~/hosted backend --set url=postgresql://…  # a rotated password
```

`backend` never prints a secret back, and a change takes effect the next time
the vault is opened rather than swapping the connection under a live store.

It is also the one command that deliberately does *not* open the vault's
storage, which is what makes it usable at all: a vault pointing at a database
that has moved cannot be opened, and that is exactly the vault whose
connection URL needs changing. It reads and rewrites the header with the
vault password and touches nothing else. The desktop app has no equivalent
yet — a vault it cannot open is one it can only report on — so this is the
tool for that job.

### Optional domains

The task domain is a *second* trait, `TaskStore`, reached through
`JournalStore::tasks()`, which returns `None` by default. Folding a kanban
board into the journal trait would oblige a read-only import source, or a
store built for one app, to grow a todo implementation it has no opinion
about. Both shipped backends implement it; the accessor stays optional so the
next one need not, and the interface reads `capabilities.tasks` and hides the
app rather than failing at click time.

Subscribed calendars are a *third*, `CalendarStore`, on exactly those terms.
Note how little is in it: the calendar app draws time blocks, which have
lived in the task domain since the todo app shipped, so this trait owns only
the part that was genuinely new — the feeds you subscribed to and the events
read out of them. Events are written one way only, `replace_events`, which
swaps a calendar's entire set at once. That makes a refresh atomic and total,
which is what makes it safe to run in the background without asking, and it
means nothing a sync does can touch a record you made.

The library is a *fourth*, `LibraryStore`, and it is the one that stands
alone: nothing in it reads a task or an event, so it is offered on any
backend that carries it. What it does add is two cascades that must be
honoured — deleting a shelf takes its items, deleting an item takes its log —
and one that deliberately is not: a cover is a shared, content-addressed
blob, so it is reclaimed by the ordinary garbage collector on its grace
period rather than deleted by whoever happened to drop the last reference.
All three rules are in the shared conformance suite, so a backend inherits
them rather than reimplementing them.

### Not losing things

The parts of the design that exist only to keep data:

* **The header is written twice.** `vault.json` holds the wrapped data key,
  which exists nowhere else — lose it and every entry is ciphertext under a
  key nobody can derive. It is written fsync-then-rename-then-fsync-the-
  directory, and the previous one is kept as `vault.json.bak`. A vault whose
  live header is missing or corrupt opens from the spare and repairs itself.

* **`synchronous = FULL`.** The usual WAL pairing is `NORMAL`, under which a
  power cut can roll back every transaction since the last checkpoint. That
  is a fine trade for a cache and a poor one for a journal, and it costs
  nothing when writes come from a 700ms autosave timer rather than a loop.

* **The window waits for the save.** Closing used to fire the autosave and
  let the window go; the flush is an async round trip and lost that race
  essentially every time, taking up to 700ms of typing with it. The shell now
  cancels its own close, asks the interface to finish writing, and closes when
  it reports back — or after three seconds regardless, because an app that
  will not quit is its own bug.

* **A failed save is retried, and then says so out loud.** The dirty set is
  put back on failure and the delay widens to 30s, so a full disk or a busy
  database does not silently discard what was typed while an error banner was
  on screen. Once the backoff has topped out — the retries have been failing
  for over a minute — it is no longer a hiccup, and the notification service
  takes it to the operating system so it reaches an author who has walked
  away from the window. A save that lands afterwards says that too: being
  told your writing is not on disk and never told that it is leaves you
  checking.

* **GC will not collect anything young.** See the note under the CLI above.

* **A newer schema is refused.** An older build opening a database from a
  newer one used to skip every migration and write into a shape it did not
  understand.

* **One writer at a time.** Opening a vault takes an exclusive OS lock on the
  directory (`vault.lock`). Whoever has it may write; anyone else — a second
  copy of the app, or `jatayu` on the command line — gets the vault
  **read-only** rather than being turned away, so listing, searching, `check`
  and `backup` all still work and only the writes are refused. The lock is
  the kernel's, held on an open file handle, so a crash releases it; a
  leftover lock file is never an obstacle. On the desktop a second launch
  raises the window you already have instead of opening another.

* **Saves check what they are replacing.** Every entry save carries the
  `updatedAt` it loaded, and the store writes only if that is still what is
  there. A vault in a synced folder written on another machine, or an editor
  left open across a change, no longer silently overwrites: the save is
  refused, the text stays on screen, and the editor offers *keep mine* or
  *discard mine*.

**Every backend must pass the same conformance suite**
(`jatayu_core::store::conformance`), so backends do not write their own CRUD
tests — they inherit ~15 shared behaviours covering round-tripping, filtering,
pagination, blob dedup, range reads, cascade deletes, GC and Unicode. That is
what makes "swap the backend" a real claim rather than an aspiration. A
backend that answers `tasks()` inherits a further ~15 covering the task
domain: the tree, the cascades, the date windows, and the rule that deleting
a task takes the time booked against it too. A backend that does not is told
it is being skipped, because a silently skipped suite is worse than none.

The same suite is what checks the two SQL dialects against each other. SQLite
runs it on every `cargo test`; Postgres runs it too, against a real server:

```sh
make test-postgres      # starts a throwaway Postgres in Docker and removes it
```

or point it at a server you already have:

```sh
JATAYU_TEST_DATABASE_URL=postgresql://user:password@host:5432/scratch \
  cargo test -p jatayu-store-postgres
```

Without that variable the Postgres tests say why they did nothing and pass —
a silently skipped suite being worse than none applies here too. CI sets it
against a service container, so a query that works on SQLite and not on
Postgres fails the build rather than waiting to be found by whoever hosts
their vault. **The named database is emptied**: each test drops and recreates
its own schema.

## Building

### Prerequisites

- Rust 1.85+ (2024 edition)
- Node 22.12+ (see `ui/.nvmrc`)

### Run it

```sh
make setup    # WebKitGTK and Vulkan headers on Linux, CMake on macOS, Tauri CLI, npm packages
make run      # the desktop app, with hot reload
```

On macOS, Xcode (or at least its command line tools) has to be installed and
ready first: `sudo xcodebuild -license accept && sudo xcodebuild
-runFirstLaunch` once after installing or updating it. `make setup` checks,
and installs CMake with Homebrew for llama.cpp, which runs on the GPU through
Metal there.

`make` on its own lists every target. It is a thin wrapper and not a build
system of its own: `make run` is `./scripts/dev.sh`, `make test` is
`./scripts/test.sh`. Use the scripts directly if you prefer them.

On Linux the app builds llama.cpp with Vulkan, so a decision model can run on
a graphics card. That needs the Vulkan headers, SPIRV-Headers and `glslc`,
which `make setup` installs. Where the distribution has no `glslc` (Ubuntu
22.04), or there is no root to install with, use LunarG's SDK instead:
`export VULKAN_SDK=$(scripts/vulkan-sdk.sh ~/.cache/vulkan-sdk)`.

### Build it

```sh
make build    # the app for this machine, optimised, to run in place
make dist     # the installers, built the way a release builds them
```

`make build` is the day-to-day one. It builds under the `release` profile,
which is tuned for build time rather than the last few percent of speed, and
packs no installers; `make desktop-entry` (below) points the desktop at what
it builds. `make dist` is what `.github/workflows/release.yml` runs: the
`dist` profile, which has the same settings and a directory of its own, and
every installer the platform makes.

On Windows, set what the workflow's "Build against the static C runtime" step
sets before either: sherpa-onnx's library is built against that runtime, and
the link fails (LNK2038) if the rest is not.

To check a downloaded release: `sha256sum -c SHA256SUMS.txt --ignore-missing`
confirms the bytes match the list published beside them, and
`gh attestation verify <file> --repo harigov/everyday` confirms GitHub's
signed record that this repository's release workflow built that exact file.
The second is the one that means something if the release page itself were
tampered with, since the checksum list sits next to the installers.

### Test it

```sh
make test                          # whole workspace
make test ARGS="-p jatayu-core"    # one crate
make lint                          # fmt, clippy, and the interface typecheck
make fix                           # apply what `make lint` can fix on its own
```

`make lint` runs exactly what CI runs, so a red build never tells you
something you could not have found locally first. It covers both halves:
rustfmt and clippy over the crates, Prettier, ESLint and `svelte-check` over
the interface, then both test suites.

`make fix` runs the same tools in write mode -- reformat, then apply the
suggestions each linter marks as safe to make unattended. What survives a
`fix` is the list that needs a person: clippy will not, for instance, narrow
a `&Vec<String>` parameter to `&[String]` on its own, because that changes a
signature its callers depend on.

`scripts/test.sh` runs the suite inside a systemd scope with a hard memory
ceiling and swap disabled, so a runaway allocation is killed by the cgroup in
seconds rather than dragging the machine into swap thrash. It is not
ceremony — it is how a real infinite-loop-with-allocation bug in a parser was
caught. Use it.

### Work on the interface without Rust

```sh
make ui
```

The interface detects the absence of a Tauri host and falls back to a complete
in-memory backend with sample content. Lock screen, journals, editor, search
and media all work in a plain browser. The demo password is `jatayu`.

## The CLI

`jatayu` drives the same core, which makes it useful for scripted capture
and for verifying the stack where a GUI cannot be built.

```sh
cargo run -p jatayu-cli -- init --name "My Journal"
echo "It rained all afternoon." | jatayu new --journal Daily --tag weather
jatayu list
jatayu search rain
jatayu export ~/journal.zip         # Markdown, iCalendar and CSV; no Jatayu format
jatayu import ~/journal.zip         # and back again, after saying what it found
jatayu backup ~/vault-copy          # the vault itself, still sealed
jatayu backups run                  # a backup to where Settings → Backup says
jatayu restore s3://bucket/kyoga ~/restored      # and back from one
jatayu backend                      # what the storage backend is set to
jatayu check                        # look for storage-level damage
jatayu serve --pair                 # serve this vault to other machines
jatayu serve --web                  # and to a browser on your tailnet
jatayu do list_tools --list         # the assistant's verbs, without a model
```

`--help` on any subcommand. Password comes from a prompt, or `JATAYU_PASSWORD`
for scripts.

`backup` and `export` are different things and you probably want both.
`export` writes files any program can open, which is what you want in ten
years when this app is gone — and what you want today if you would rather
keep your notes in a text editor. `backup` copies the vault as it is —
sealed, with its attachments, its header and the credentials an export
deliberately drops — so it opens with the same password and needs no restore
step; that is what you want at 2am when the disk has gone bad. See [leaving
with your writing](#leaving-with-your-writing). `check` exits non-zero on
damage, so it fits in a cron line.

While the app has a vault open, the CLI opens it read-only: `list`, `show`,
`search`, `export`, `check` and `backup` work, and anything that writes says
which process is holding it. Close the app, or point `--vault` somewhere else.

`gc` deletes attachments no entry references, but only ones written over a
day ago. An attachment is unreferenced from the moment it is stored until
the entry embedding it is saved, so a young orphan may simply be an image
pasted into a draft in another window. `--include-recent` drops the grace
period if you know there is no such draft.

## Keyboard

Press `?` for the list, in whatever app you are in. It draws only what
applies there — the calendar's letters are not offered in the library, and an
app the open vault's backend cannot carry is not listed at all.

The shape is Superhuman's, because it is the one that scales past a dozen: a
modifier combination for the handful of things every desktop application has,
and a two-key **sequence** for everything else. `G` then `J` reads as *go to
journal*, there are as many of those as you like, and none of them collides
with what the platform or the webview has already taken.

| | |
|---|---|
| `G` then `J` / `N` / `T` / `C` / `L` / `M` / `F` / `O` / `A` | journal, notes, todo, calendar, library, mail, feed, overview, assistant |
| `C` | start the next thing — an entry, a note, the task capture line, an hour set aside, the "add to shelf" field, a goal, a conversation |
| `/` | the bar at the top: search this app |
| `A` | the assistant's rail — or, in the Assistant app, its message box |
| `Esc` | in the message box, stop a turn that is running |
| `?` | this list |
| `Ctrl/Cmd J` | cycle through the apps |
| `Ctrl/Cmd N` | the same as `C` |
| `Ctrl/Cmd F` | the same as `/` |
| `Ctrl/Cmd ,` | settings |
| `Ctrl/Cmd K` | the bar at the top, for commands — everything, by name |
| `Ctrl/Cmd \` | show or hide the open app's sidebar |
| `Ctrl/Cmd L` | lock this screen |
| `Ctrl/Cmd S` | flush pending edits (it autosaves anyway) |

Bare letters belong to whatever is on screen, so the same key can mean
different things in two apps without either being ambiguous. In the journal:
`J`/`K` for the entry below and above, `S` to star it. In the
todo app: `X` for finished work, `B` for the board. In the calendar: `D`,
`W`, `M` for the three views, `T` for today, `←`/`→` to page, `Delete` to
remove the selected block. In the library: `V` for covers or a list, `S` to
favourite. In mail: `J`/`K` for the thread below and above, `Enter` or `O` to
open one, `Escape` back to the list, `E` to archive, `#` to trash, `S` to
star, `U`/`I` to mark unread or read, `H` to snooze, `!` to mark priority,
`L` to label, `V` to move, `R`/`W`/`F` to reply, reply all or forward, `1`,
`2`, `3` to take a suggested reply, `Tab`/`Shift Tab` to change category, and `G` then `I`/`S`/`D`/`U` for Inbox, Starred, Drafts and Sent —
`W` rather than the plan's `A` for reply all, because `A` already opens the
assistant, and `G` `U` rather than `G` `T` for Sent, because `G` `T` is
already Todo. In the Feed: `J`/`K` for the story below and above, `Enter` or
`O` to open one, `Escape` back to the list, `V` for the original in the
browser, `S` to save, `U`/`I` to mark unread or read, `M` to mark everything in
view read (with an undo), `L` to put it in the library, `R` to refresh, and
`C` to follow something new — `M` rather than `Shift A`, because a printable
key's Shift is not part of its chord and `A` already opens the assistant.

**A letter is a letter while you are typing in a field.** Only the chords
with a modifier in them fire from inside an input, which is why they exist.

Every one of these is a row in `ui/src/lib/shortcuts.svelte.ts` and nowhere
else — the table is what the help sheet reads, so a shortcut that is not in
it does not exist and one that is cannot be undocumented. The mechanics live
next door in `keys.ts`, which has no stores in it and is tested on its own.

## The bar at the top

One field, in the same place in every app, for finding something and for doing
something. It replaced a search field per app — in the sidebar in Mail and
Notes, in the header in Todo and the Library, over the list in the journal,
none at all in the calendar — and a command palette that opened in a dialog
over everything.

It has two modes, and the difference is whether what you type is a search:

- **Search** — a click, `/` or `Ctrl/Cmd F`. What you type *is* the open
  app's search: the list narrows as you type, exactly as the old fields did,
  and each app keeps its own, so switching apps puts back what was there. A
  short list underneath offers the commands whose names match and a way to
  keep the text as a task or ask the assistant about it with what is on
  screen; choosing one puts the app's search back the way it was, because what
  you typed turned out not to be a search. `Esc` closes the list, again clears
  the search, again leaves the bar.
- **Commands** — `Ctrl/Cmd K`, the system-wide key, or the tray. The text is
  the bar's own and filters nothing; everything that applies is listed, and
  searching the app is one row among the rest. The calendar and the Overview,
  which have nothing to search, only have this mode.

Everything in the list is the same rows the keyboard dispatches and the tray
offers — because there is one table, in `ui/src/lib/shortcuts.svelte.ts`, and
an action reaches every surface by existing rather than by being declared
three times. Each app's search is one entry in `ui/src/lib/apps.ts`, next to
what it tells the assistant is on screen; an app with nothing to search says
so there rather than by leaving it out.

That was not true before. The keyboard had a table, the tray had its own, and
the context menus had a third; the third one to learn about a new action was
always the one nobody remembered.

Matching is three coarse tiers rather than an edit distance — a prefix of the
label, then a word inside it, then a keyword or the group — because a scored
distance puts surprising things first and somebody typing two letters has an
obvious right answer in mind. Keywords are how the things people call by
another word are found at all: *lock* by "sign out", *board* by "kanban".

**When nothing matches it offers to keep what was typed**: as a task, as a
reading, on a shelf, or as a search. That is the half this is really for. Most
of what somebody reaches for a command bar to do is put a thing somewhere
before they forget it, and "no results" is a dead end where "add as a task" is the answer.

The grammars are the apps' own, not a third one written for this. So

```
Book the flights #travel !high ~1h30 @fri     a task, parsed as the todo app parses it
ibuprofen 400mg                                a reading, as the journal's strip reads it
mood 7/10                                      and it will make the tracker if it is new
```

all do here exactly what they do where they came from. Reimplementing either
grammar in the bar would be a third place for them to disagree, which is
the same argument that put every action in one table.

### From anywhere on the desktop

`Ctrl/Cmd Shift Space` raises the window with the bar in command mode,
whatever you are looking at. Both modifiers, because the unshifted version is an
input-method switcher on most desktops and claiming it would break typing in
another language — a worse outcome than having no hotkey.

A desktop refusing the key is an **ordinary answer rather than an error**:
Wayland has no protocol for an application to claim a global key without the
compositor's portal, and not every compositor implements one. Settings says
whether it was granted and points at the tray instead. Nothing about the
bar depends on it.

The honest limit: it raises the *window*. A bar in a window of its own,
appearing over whatever is in front without taking focus from it, is the
better end state and is deliberately not this. A second webview shares no
memory with the first, so it would need its own connection to the vault, its
own copy of the action table and its own answer to what "the open shelf"
means. That is a feature, not a detail.

### The assistant's verbs, without the assistant

The sixty-six tools the assistant can run are also runnable directly, with
no model in the loop — `jatayu do <tool>`, or `list_tools` and `run_tool`
over the command surface. A destructive one is refused unless the caller says,
in that call, that it means it: there is no undo in this application, so a
script that deletes a project has to be a script that asked to.

One rule is worth stating because it exists before the app that needs it. A
tool *domain* is classed ordinary or secret, and a secret one is absent from
what the assistant is offered — not present and refused, not present behind a
confirmation. Prompt injection already has a path in: a fetched page, an
imported calendar, an entry somebody else wrote. For a task list the worst
case is a wrongly-created task; for a stored password it is exfiltration, and
no amount of confirming makes that a risk worth carrying. Every domain today
is ordinary, and the match is exhaustive, so adding one without deciding will
not compile.

## Quick actions in the tray

The same verbs as `Ctrl/Cmd N`, from the menu bar (macOS), the notification
area (Windows) or the system tray (Linux), without going to the window first:

```
  New journal entry
  ─────────────────
  Add a task
  ─────────────────
  New event
  ☐ Track time
  ─────────────────
  Add to library
  ─────────────────
  How today is going
  Where the week went
  Record a reading
  Goals
  ─────────────────
  Open Jatayu
  Quit Jatayu
```

"Add to library" is the one this is really for: something was recommended to
you while you were doing something else, and it has to land somewhere before
you forget it. "Record a reading" is the same argument for a number — you
have just come back from a swim, and the hour has to be written down before
the rest of the evening happens.

Choosing one raises the window and leaves the cursor where the typing goes.
The list is what the open vault can actually do: a vault whose backend has no
task domain has no "add a task"; an unencrypted vault has nothing to lock,
so it has no "lock now"; and a locked vault offers the last two lines and
nothing else. Turn the icon off in Settings.

**The interface decides what is in the menu, the shell draws it.** An app
registers what it can offer *right now*, and that is the whole of adding an
action —

```ts
// ui/src/lib/todo.svelte.ts
tray.register('todo', TRAY_ORDER.todo, () => {
  if (app.screen !== 'main' || !app.supportsTasks) return []
  return [{ id: 'todo:add', label: 'Add a task', run: () => ... }]
})
```

— with no Rust change, no new command and no new capability. The function is
re-run whenever anything it reads changes, which is what keeps the menu
honest: an action that has become impossible disappears or greys out rather
than failing when it is chosen. Handlers never leave the interface; what
crosses to Rust is labels and ids, and what comes back is the id that was
picked (`crates/jatayu-app/src/tray.rs`).

The last two entries are the shell's own, appended after whatever the
interface sent. A tray whose only route back to the application is a menu
built by a webview that might be wedged is a way to lose a running program --
and on Linux, where a click on the icon raises no event at all, that menu is
the only route there is.

Closing the window still quits, and still locks the vault on the way out;
there is no run-in-the-tray mode. Keeping the process alive with a decrypted
key in memory and no window to show for it is the one thing this application
is careful not to do, and a tray icon is not a good enough reason to start.

On Linux the icon needs a StatusNotifier host -- GNOME wants the AppIndicator
extension -- and the `libayatana-appindicator3-1` package the `.deb` depends
on. Where there is no host, Settings says so rather than leaving a switch
that appears to do nothing.

## A number on the icon

Settings → General → Icon badge puts a count on Jatayu's icon in the Dock
or taskbar. Choose what it adds up:

- **Tasks**: none, those due today or overdue (the number beside Today), or
  every open one (beside All tasks).
- **Unread mail**: unread messages in every account's inbox, leaving out
  snoozed threads, as the Inbox rows in Mail do.
- **The assistant**: runs and proposals not yet looked at, the number on its
  button in the app bar.

Everything chosen is added into one number, because an icon has room for
one. The setting is off by default and is remembered on this machine, like
the tray's switches. Nothing is shown while the vault is locked.

The shell does the counting, not the window
(`crates/jatayu-app/src/badge.rs`), so the number keeps up while the window
is hidden. It recounts when a task, a thread or a proposal changes, when the
vault locks or unlocks, and once a minute. The minute also catches midnight,
and mail a background sync wrote without announcing it.

Each platform shows it in its own way. **macOS** uses the Dock's own badge.
**Linux** sends the `com.canonical.Unity.LauncherEntry` signal, which Ubuntu's
dock, Dash to Dock, KDE Plasma and Plank show. It is addressed to both the
`.deb`'s desktop file and the one `make desktop-entry` installs. **Windows**
has no count for a desktop application, so the number is drawn into an
overlay on the taskbar button, from 1 to 9 and then "9+", like the app bar.

## Right-click

Every list in all five apps carries a context menu, and they are all the same
menu: one panel in the window, opened by whichever row was clicked.

```
  entry      star · pin · which journal it is filed under · what it is for
  project    open · rename · colour · status · what it is for
  task       status · priority · deadline · project · a subtask
  block      track it now · repeat · what that hour was for
  event      set the same hour aside in your own record
  item       status · rating · favourite · what it is for — in the shelf's
             own words, so a restaurant offers "Been" where a book offers
             "Read"
  calendar   hide · refresh · colour · which area the feed serves
  reading    the entry it was recorded under · off the calendar
  chip       record it · clear the day · draw it on the calendar
  area       add a goal · rename · colour · archive · delete
```

"What it is for" is one submenu everywhere it appears, built once in
`ui/src/lib/menus.ts`: the areas, with their live goals nested under each, and
"Nothing in particular" always first. Two levels rather than one flat list,
because flattened, "Parent" and "Viya rides without stabilisers" read as peers
and they are not.

The empty part of a list has one too — new entry, new task, add a book, how
to group, which view, which sort. Arrow keys walk them, `→` opens a submenu,
`Escape` closes one level, `Enter` chooses, and the context-menu key opens
one on the focused row without a mouse. While a menu is open it holds the
keyboard, so the letter shortcuts underneath it stay put.

Text is the exception, deliberately: a field, a notes box and the editor keep
the webview's own menu, because that one carries paste, the spelling
suggestions and the input method, and none of those are ours to reimplement.

Two things are deliberately *not* offered. A journal is deleted from its
settings and a shelf item from its own menu with a confirmation, because
right-click-to-delete — which is what three of these rows used to do, with no
menu at all — is one slip away from a year of entries. And a reading is not
edited from the calendar: it is changed under the day it belongs to, beside
the tracker that gives it meaning, so the menu offers the way back there
instead.

## Status

The core, the SQL backend and both its drivers, the vault lifecycle, search,
the media pipeline, notes, the todo app, the calendar, the library, tracking,
areas and goals, accounts, mail, calendars that sign in, the assistant's
routines, the Feed, and the CLI are implemented and tested — 1,404 tests, plus the
shared backend conformance suite (run against SQLite always and against a
real Postgres server on demand, and covering all thirteen domains)
and twenty-seven dependency-free interface suites: the quick-add grammar,
the quick-track grammar, the calendar's grid arithmetic, conflict handling,
notifications, the library, the tracking arithmetic, the streak and balance
arithmetic, the menu geometry, the assistant's two loops, the Assistant app,
the live-refresh router, which changes apply in place and which fall back to
a refresh, the action table, the Markdown reader, the keyboard, the quick
model's interface half, the store primitives every app is built from, the
editor's shared store contract, the Overview's layout rules, the autosave
debounce, which suggestion chips are on offer, the list view's drag order,
the date-formatter cache, the journal's entry list flattened for the virtual
list, account settings, and mail's own pure logic — senders, category tabs,
invite responses, search paging and the origin marks. The desktop shell and
interface are complete and the interface builds and typechecks clean.

The scheduler is driven end to end by a scripted model on loopback — the base
URL is a setting so that a local model works, and a scripted one is a local
model that always says the same thing. Fourteen tests cover a due routine
running, a note it wrote, a delete it was refused, a locked vault, a missed
moment, a wedged provider, a meeting inside its window and one outside it, and
the routine it set up when it was asked to. What is *not* covered offline is
the same thing that is not covered for calendars: a real provider answering.
Point it at one to finish the job.

The Postgres backend is a *shared vault*, not a sync service: the write lock
still means one writer at a time, and two people typing into the same vault at
once will see the conflict dialog rather than a merge. It has been exercised
against Postgres 16 through the full conformance suite and end to end through
the CLI; it has not been run against a live Supabase project here, and the
Supabase-specific parts are the connection string and the pooler warning.

The CLI covers journals only. It is a capture-and-export tool for the journal
and has not been taught about notes, tasks, calendars, the library, tracking,
areas and goals, or routines — though `jatayu do` runs any of the
assistant's tools, and `jatayu serve --keychain` opens a vault on a machine
that rebooted.

Calendar subscriptions are the one part not exercised against a real server
here, for the obvious reason: the iCalendar reader, the recurrence expansion
and the storage are covered offline by fixtures, and what is left untested is
the HTTP request itself. Point it at a real Google or Outlook feed to finish
the job. The interface's own mock backend (`make ui`) ships two sample
calendars, one of them deliberately in a failed state, so both paths through
the "add a calendar" sheet can be seen without a server.

Mail is exercised end to end against throwaway Dovecot and Mailpit
containers (`make test-imap`, `make test-smtp`), and CalDAV against a
throwaway Radicale one (`make test-caldav`); an account's Google and
Microsoft Graph calendars have been tested only against in-process mocks of
their own JSON APIs, never a live service — the same gap calendar
subscriptions have. The speed budget was measured against a hundred
thousand synthetic messages in ignored benchmark tests, not a real mailbox
that size, and first sync "under ten seconds" has only been timed against
those same throwaway servers with a few thousand messages in them, not a
real provider over a real connection. A few smaller things are known and
left for later rather than hidden: a thread's row in the list has nowhere
to draw an assistant/MCP mark, so that mark is on the open thread and on a
draft under review only; re-categorising an already-stored message works
from its senders, labels and your own corrections rather than its original
headers, which are not kept once a message is stored; `search_mail`
collapses multiple hits in one thread down to the first, so it can hand
back fewer than the limit asked for; the contact book used for address
autocomplete has no cap; and the unread count is a cache recomputed on a
miss rather than an incremental counter, which costs a full recount the
first time it is asked for after a large sync.

Tracking charts as well as stores: the Overview offers a streak, a hit rate,
four months a square a day and a tracker plotted day by day, all off
`tracker_days` — one `GROUP BY` over a clear index that returns a year of any
tracker as 365 rows without decrypting anything.

The one thing the tracking side does not have is the inline `#swim 60min` in
the body of an entry. The popover and the plus chip are the paths that ship;
parsing it out of prose needs a suggestion plugin in the editor, which is a
dependency and a third-party notice, and the popover was always the primary
way in.

A routine's writes are audited rather than approved: there is no queue of
drafts and no leash on what a scheduled run may call, beyond the refusal to
delete. Both are deliberate for now and both are additive — a leash is a field
on the routine and a filter in one function, and a review state is a side
table like `purposes` — so the first person to want either can have it without
undoing any of this.

The phone apps, Android's and iOS's, are remote clients of a computer that
holds the vault: see [docs/mobile.md](docs/mobile.md).

Not yet built: a map view, task recurrence, writing back to a
subscribed or account calendar (see above for why not), PDF previews
(a PDF opens through its own URL instead), and importers for Day One's export format.

## The icon on Linux

If the window shows a generic icon instead of the application's, the app is
almost certainly running uninstalled -- straight out of `target/`, which is
what `make run` does.

On X11 a window carries its own icon and Tauri sets it from the bundled PNGs.
Wayland has no equivalent: the compositor is handed an *application id*, and
GNOME resolves that to an icon by finding the `.desktop` file that claims it.
A binary that was never installed has no `.desktop` file, so there is nothing
to resolve and the window falls back to the generic icon. Nothing the process
does at runtime can change that.

Installing the package fixes it:

    make dist
    sudo dpkg -i "target/dist/bundle/deb/Jatayu_0.1.0_amd64.deb"

To keep a locally built binary and still get the icon and the right name in
the dock and the overview:

    make desktop-entry      # writes ~/.local/share/applications/jatayu-app.desktop
    make undesktop-entry    # to undo it

The entry it writes points `Exec` at the binary in `target/`, so re-run it
after a `make clean`, and prefer the package for anything but development.

Either way you may need to log out and back in before GNOME Shell notices the
new entry.

## Licence

[MIT](LICENSE). Do what you like with it; keep the copyright notice.

MIT rather than Apache-2.0 because it asks less of you: Apache additionally
requires that modified files be marked as changed and that a NOTICE file be
carried along, and it terminates on patent litigation. The one thing MIT does
not give you is Apache's express patent grant.

The bundled typefaces are third-party and keep their own licences, both the
SIL Open Font License 1.1: Inter (© The Inter Project Authors) and Source
Sans 3 (© Adobe). The interface icons follow the geometry conventions of
[Lucide](https://lucide.dev), which is ISC licensed. Full texts are in
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
