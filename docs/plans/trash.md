# Recently deleted

Added with the December 2026 security fixes (`docs/plans/security-fixes-dec-2026.md`).
Code: `jatayu_core::trash` (the types), `jatayu_core::vault::trash` (keep, list,
restore, let go), `jatayu-store-sql/src/trash.rs` (schema v39),
`jatayu-service/src/domains/trash.rs` (the four commands), the assistant's
`list_deleted` and `restore_deleted` (`agent/tools/trash.rs`).

## Why

A delete the assistant makes, or one a stranger's words talk it into, used to be
gone. The approval rule can now let a delete through on a plain "yes" because
what it removes can be put back: only a delete that is *not* recoverable always
asks. Recently deleted is what makes that true. It is also what a person wants
anyway after clicking the wrong thing.

## How it works

A delete of a kept kind first saves a `TrashEntry` -- the record and everything
the delete takes with it -- then deletes as it always did. Putting it back writes
every record again under its old id through the vault's ordinary saves, so links
resolve again and search indexes it again. After the retention period the hourly
sweep (`vault.purge_trash`, beside `purge_files_trash` in the files task's sweep)
deletes the entry for good.

- **Snapshot, not a flag.** A "deleted" flag needs a filter in every list,
  search, count and tool; one forgotten filter hands a deleted record to a model.
  A snapshot leaves every query as it was.
- **Domain records, not raw rows.** Rows break on the first migration inside the
  retention period, and some deletes rewrite records they do not delete (a note's
  delete detaches the recording that pointed at it). Domain types stay readable
  through `serde` defaults.
- **Capture before delete.** A crash between the two leaves the record and its
  copy, which putting back overwrites with the same thing. The other order could
  lose it. `keep_deleted` returning `Ok(None)` means the backend keeps no trash
  (Markdown, the test store): delete anyway.
- **Sealed.** One table; in the clear only the id and when it was deleted (what
  the sweep queries). The summary a list shows and the payload are each sealed
  under their own AAD, so a database says something was deleted on Tuesday, never
  what.

## What is kept

Notes (with transcript, meeting and recording pointers, file references),
templates, writing help, journal entries and journals; projects, tasks, time
blocks, goals, areas, trackers and readings; memories, skills, routines (not
their runs), conversations; shelves, items, logs, albums (membership only);
medications, doses, allergies, conditions, labs, meals, foods, workouts; money
categories and rules; events on a calendar of the vault's own, and events on a
synced calendar without guests.

## What is not

- Mail (the server's Trash) and files (their own trash).
- Events on a synced calendar with guests: deleting one tells them, which cannot
  be taken back, so its delete still asks.
- Copies of what is held elsewhere: bank transactions, imported health samples,
  screen time, feeds.
- Housekeeping that cleans itself up: jobs, runs, proposals.
- Secrets and biometrics, deleted for real on purpose: accounts, connections,
  chat links, voiceprints.

## Retention

One setting for files and records alike, `FilesSettings::trash_days` (30 days by
default); `0` keeps everything until it is emptied. A list shows `purge_at`, worked
out when listed from the setting as it stands, not stored.

## Restore

`restore_trashed` writes the payload, then forgets the entry. Putting back twice
is putting back once (records of the same id are overwritten). A note's file
references are held while it sits in Recently deleted and released only when the
entry is let go (`TrashPayload::release`), so the pictures are not cleaned up
while the note could come back.

An **event on a synced calendar** is not put back by the vault: it has to be made
again on its server first, through the server-first create path
(`accountcal::restore`). The command does that; the assistant's tool does not --
`restore_deleted` refuses an event with "restore it from Recently deleted in the
app". An unattended run (a routine, a job) may not restore at all.

## Who sees it

- The four commands (`list_trash`, `restore_trash`, `delete_trash`,
  `empty_trash`) are `Scope::All`: only a whole copy of the app reaches them,
  never an MCP client. Letting go for good is `Destructive` and is not a tool.
- `list_deleted` (Read, `Hears::Saved`, Agent domain, `draws_from` every domain)
  is not in `NOT_OVER_MCP`, which holds writes only; a token withheld any domain
  is not offered it. `restore_deleted` (Write, `Keeps::When`, below) is in
  `NOT_OVER_MCP`. A caller
  withheld a domain is not offered the list, and `restore_deleted` answers "not
  found" for an entry of a withheld domain (`TrashKind::domain`).
- `list_deleted` is `Hears::Saved`: a title or detail was once somebody's words
  (a memory's first words, a note written from a mail), so a non-empty answer
  arms the taint like any other saved text.

## Accepted risks

- **Dream-written steps are not treated as a stranger's words** (the owner's call,
  Dec 1 2026). A picture or a prepared step the nightly dream wrote may have been
  shaped by something a stranger said earlier; it is not marked as untrusted when
  restored. The dream's output is held to the same standing as anything else it
  keeps.
- `restore_deleted` is `Keeps::When` the entry brings back something that steers
  or acts: a memory, skill, routine, goal, area or tracker, or a task (or any
  task in a project) given to the assistant or with a reminder. After a
  stranger's words such a restore is put to the person, as making one new would
  be. Anything else (a note, an entry, a plain task) is put back without asking:
  it was the person's own and the delete went through its own approval.
