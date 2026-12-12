// Every keyboard shortcut in the application, in one table.
//
// The mechanics -- what a chord is, how a two-key sequence is matched -- are
// in `keys.ts`, which has no stores in it and is tested on its own. This file
// is the table and the dispatcher, and it is the only place a shortcut is
// declared. That matters more than it sounds: shortcuts were previously
// spread across `App.svelte` (five with a modifier) and `CalendarView.svelte`
// (seven bare letters, on a `<svelte:window>` handler of its own), so nothing
// could say what the application's keyboard was, no two of them agreed about
// what counted as "typing", and there was nowhere for a help sheet to read.
//
// # The shape of it
//
// Superhuman's, because it is the one that scales past a dozen. A modifier
// combination for the handful of things every desktop application has --
// new, find, save, lock -- and for everything else a short *sequence*: `g`
// then `j` for the journal, `g` then `l` for the library. It reads as a
// sentence, there are as many as you like of them, and none of them collides
// with what the platform or the webview has already taken.
//
// Bare single letters are reserved for what is on screen: `d`, `w` and `m`
// switch the calendar's view, `s` stars the open entry, `v` flips the
// library between covers and a list. Every one of those is `when`-gated to
// the app that owns it, so the same letter can mean something different in
// two apps without either of them being ambiguous.
//
// # The one rule
//
// A bare letter is a letter when the caret is in a field. `whileTyping` is
// how the few exceptions -- the ones with a modifier in them -- say so.

import { agent } from './agent.svelte'
import { api, mobileShell } from './api'
import { APPS } from './apps'
import { appLock } from './applock.svelte'
import { canOpenWindows, pinned } from './appwindow'
import { calendar } from './calendar.svelte'
import { feed } from './feed.svelte'
import { phone } from './phone.svelte'
import { health } from './health.svelte'
import { SEQUENCE_MS, chordOf, isTyping, match, withoutShift, type Binding } from './keys'
import { library } from './library.svelte'
import { mailboxDisplayName, mailboxHasTabs, unifiedMailboxId } from './mail'
import { mail } from './mail.svelte'
import { mailwrite } from './mailwrite.svelte'
import { menu } from './menu.svelte'
import { thisMonth } from './money'
import { money } from './money.svelte'
import { notes } from './notes.svelte'
import { overview } from './overview.svelte'
import { panels } from './panels.svelte'
import { reader } from './reader.svelte'
import { screentime } from './screentime.svelte'
import { files } from './files.svelte'
import { sidebar } from './sidebar.svelte'
import { assistant } from './assistant.svelte'
import { app, type Section } from './state.svelte'
import { addDays, todayIso } from './time'
import { todo } from './todo.svelte'
import { voice } from './voice.svelte'

/**
 * Put the caret in the bar at the top of the window, which searches the open
 * app -- see `CommandBar.svelte`.
 *
 * Found by attribute rather than by reaching into the component. Every app
 * used to have a field of its own wearing it; there is one now, and the
 * attribute is still the contract, so nothing here needs to know which
 * component draws it.
 */
export function focusSearch() {
  const field = document.querySelector<HTMLInputElement>('[data-search]')
  if (!field) return
  field.focus()
  // At the end of whatever is already there -- a search somebody is coming
  // back to, or one a menu has just started for them (`in:Receipts `).
  const end = field.value.length
  field.setSelectionRange(end, end)
}

/**
 * Is this app the one on screen, and past the lock?
 *
 * `panels.settings === null` as well as the section match: Settings is drawn
 * in the same pane an app's own view would be, in its place rather than over
 * it, so while it is open the app underneath is not actually on screen even
 * though `app.section` still names it. Without this a bare `s` left focused
 * on a Settings tab button -- not a field, so `isTyping` would not catch it
 * -- could star a journal entry nobody can see. The reader is the same: it
 * takes the app's stage while a document is open in it, so the app's own
 * bare keys stay quiet behind it.
 */
function inApp(section: Section): () => boolean {
  return () =>
    app.screen === 'main' && app.section === section && panels.settings === null && !reader.shown
}

/**
 * Is a dialog over the window?
 *
 * Asked of the document rather than of `panels`, and that is the point.
 * `panels` knows about the dialogs it owns -- the help sheet and the palette
 * -- and knows nothing about the half-dozen a component raises for itself:
 * the delete confirmation, a journal's settings, the "subscribe to a
 * calendar" sheet. So a bare letter stayed live behind all of them, and `j`
 * pressed over a confirmation asking whether to delete an entry quietly
 * opened a different one behind it.
 *
 * Settings used to be a third dialog `panels` owned and is not any longer:
 * it is a page in the panes, the way any other app is, so it must not stop
 * the app-switching keys or the palette the way a real dialog does -- that
 * is the whole point of it no longer being modal. A letter typed into one of
 * its own fields is still caught, the same way typing into Notes or Mail is:
 * by `isTyping`, below, not by this function. What a stray letter typed
 * *outside* a field must not do -- reach an app Settings is currently
 * standing in front of -- is `inApp`'s job, above.
 *
 * The invariant this leans on is already written down and already relied on:
 * every modal in the application declares `aria-modal="true"`, which is what
 * `trapFocus` is a promise about. A dialog that forgets it has a bigger
 * problem than its shortcuts.
 */
function dialogOpen(): boolean {
  // Nothing counts while the help sheet is asking what applies: it is asking
  // about the window it will not be covering. See `panels.listing`.
  if (panels.listing) return false
  // Not `panels.palette`: commands are typed into the bar at the top of the
  // window now, which is a field rather than a dialog over it, and a field
  // already stops the bare letters through `isTyping`. The chords that fire
  // while typing -- the next app, start the next thing -- should still fire
  // from there.
  if (panels.shortcuts) return true
  return modalInDom()
}

/**
 * The DOM half of `dialogOpen`, answered once per sweep of the table.
 *
 * The query itself is cheap; asking it once per *binding* is not. `match`
 * calls `when` on every candidate row and most of the `when`s here are
 * `anywhere`, so a single press asked the document thirty-two times -- four
 * even with the caret in a field, where the table narrows to the chords that
 * fire while typing. And the keyboard handler runs on every keystroke,
 * including every keystroke typed into an editor, where nothing is over the
 * window and the answer is the same `false` every time.
 *
 * It is also worse than it looks in a micro-benchmark: typing mutates the
 * document, which throws away whatever the engine had cached about the
 * selector, so each of those queries is a fresh walk. Measured on a long
 * journal entry this was the largest piece of the application's own code on
 * the typing path -- more than the editor's own `onUpdate`.
 *
 * Scoped rather than cached outright, because the answer genuinely does
 * change: a dialog opens and the next keystroke must see it. `oneSweep` holds
 * it for the length of one pass over the table and drops it on the way out,
 * so nothing that runs *between* two passes -- an action opening a dialog,
 * a component mounting one -- can be answered from a stale reading.
 *
 * And the scope belongs to whoever opened it. `sweeping` is what makes that
 * true: this table has readers other than the keyboard -- the tray composing
 * its menu, the app bar building a right-click menu from `entriesFor` -- and
 * they run outside any sweep. Caching for them as well would mean a menu
 * built from whatever was on screen at some unrelated earlier moment, which
 * a dialog dismissed with the mouse leaves nothing behind to correct.
 */
let sweeping = false
let modalSeen: boolean | null = null

function modalInDom(): boolean {
  if (!sweeping) return document.querySelector('[aria-modal="true"]') !== null
  modalSeen ??= document.querySelector('[aria-modal="true"]') !== null
  return modalSeen
}

/**
 * Run `sweep` with one shared answer to "is a dialog over the window?".
 *
 * Wrap a pass over the table, never the running of what it found: an action
 * is entitled to open a dialog, and the next thing to ask has to see it.
 *
 * The outer state is put back rather than cleared, so that a sweep nested
 * inside another -- there is none today, and an action reading the table
 * would make one -- cannot end the answer the outer pass is still using.
 */
function oneSweep<T>(sweep: () => T): T {
  const outer = sweeping
  sweeping = true
  try {
    return sweep()
  } finally {
    sweeping = outer
    if (!outer) modalSeen = null
  }
}

/** Anywhere past the lock screen, with no dialog over the window. */
/**
 * Focus is on something Enter already activates -- or something a reader is
 * typing into.
 *
 * `INPUT`/`TEXTAREA`/`SELECT` joined `BUTTON`/`A`/`SUMMARY` here for finding
 * 1: `Tab`/`Shift+Tab` (the mail category tabs) used to fire with the
 * caret in the mail search field, stealing the tab the field needed to move
 * on from rather than stepping a category.
 */
function focusIsControl(): boolean {
  const el = document.activeElement as HTMLElement | null
  if (!el || el === document.body) return false
  return (
    /^(BUTTON|A|SUMMARY|INPUT|TEXTAREA|SELECT)$/.test(el.tagName) ||
    el.getAttribute('role') === 'button' ||
    el.getAttribute('role') === 'tab'
  )
}

function anywhere(): boolean {
  return app.screen === 'main' && !dialogOpen()
}

/**
 * `anywhere`, but only while an app is the thing on screen.
 *
 * For the keys that act on *this app* -- start the next thing, search it.
 * Settings is not a dialog any more, so `anywhere` is true over it, but the
 * app it stands in front of is not on screen: `c` there would start a task in
 * a list nobody can see, or do nothing at all because its field is not
 * mounted. See `inApp` for the same rule applied to one app's own keys.
 */
function inAnyApp(): boolean {
  return anywhere() && panels.settings === null
}

/**
 * Dev-only: log how long a Mail shortcut takes from key to redrawn screen.
 *
 * Against "The speed budget" in `docs/plans/mail.md` -- 60ms, key to
 * redrawn screen -- which is measured, not admired, so this measures it.
 * `performance.now()` is read on either side of the frame the key's own
 * synchronous `run()` schedules; a `requestAnimationFrame` after `run()`
 * fires once the browser has actually painted that work, which is the
 * moment the budget is about, not the moment `run()` returns -- most of
 * these are optimistic and return before their `await` has gone anywhere.
 * Eliminated from a release build the same way `MOCK` is: `import.meta.env.DEV`
 * is a literal Vite substitutes at build time.
 */
function timeToPaint(hit: Binding) {
  if (!import.meta.env.DEV || hit.group !== 'Mail') return
  const start = performance.now()
  requestAnimationFrame(() => {
    requestAnimationFrame(() => {
      const ms = performance.now() - start
      console.debug(`[mail] ${hit.keys} "${hit.label}" → paint in ${ms.toFixed(1)}ms`)
    })
  })
}

/**
 * Is Money on a pane that is about one month -- where the arrows step it?
 * Not the account and rule lists, which have no month to step.
 */
function monthly(): boolean {
  return money.view !== 'accounts' && money.view !== 'rules'
}

/** Is Screen time on a pane that is about a stretch of time -- the summary
 *  or the timeline -- where the arrows step it? */
function stepsInTime(): boolean {
  return screentime.view === 'summary' || screentime.view === 'timeline'
}

/** Is the summary's range, or the timeline's day, already today's? */
function atScreenPresent(): boolean {
  return screentime.view === 'timeline'
    ? screentime.timelineDate >= todayIso()
    : screentime.atPresent
}

/** One range on the summary, one day on the timeline. */
function stepScreenTime(delta: -1 | 1) {
  if (screentime.view === 'timeline') {
    screentime.openTimeline(addDays(screentime.timelineDate, delta))
  } else {
    screentime.step(delta)
  }
}

/** Move the journal's selection by `step` rows through the loaded list. */
function stepEntry(step: 1 | -1) {
  const rows = app.entries
  if (rows.length === 0) return
  const at = rows.findIndex((e) => e.id === app.selectedEntry)
  const next = rows[Math.min(rows.length - 1, Math.max(0, at + step))]
  if (next && next.id !== app.selectedEntry) void app.openEntry(next.id)
}

/**
 * The headings actions are filed under, in the order every surface draws
 * them.
 *
 * One list rather than two. The help sheet and the system tray both draw the
 * table under headings, and each used to decide the order for itself -- the
 * tray from a `TRAY_GROUPS` list of its own, the sheet from whichever row
 * happened to be declared first. So an app added later sat fifth in one menu
 * and last in the other, for no reason anybody could see. The order here is
 * the app bar's, with the two headings that belong to no app at the top and
 * the vault's at the foot.
 */
export const GROUPS = [
  'Everywhere',
  'Go to',
  'Journal',
  'Notes',
  'Todo',
  'Calendar',
  'Library',
  'Mail',
  'Feed',
  'Money',
  'Screen time',
  'Files',
  'Health',
  'Overview',
  'Assistant',
  'Vault',
] as const
export type Group = (typeof GROUPS)[number]

/**
 * The table.
 *
 * Grouped by app, keyboard rows first and then the quick actions, so a new
 * shortcut has an obvious place to go. What the *reader* sees is ordered by
 * [`GROUPS`] rather than by this file, so where a row sits here decides only
 * its place within its own heading.
 *
 * `group` is narrowed to [`Group`] rather than left as `Binding`'s wider
 * `string`: a misspelt heading would otherwise be a section of one that no
 * surface knows how to order.
 */
export const ACTIONS: (Binding & { group: Group })[] = [
  // ── The palette ─────────────────────────────────────────────────────
  //
  // First in the table because it is the way to everything else in it. The
  // chord rather than a bare letter, and `whileTyping`, because the whole
  // point is to be reachable from wherever the cursor already is.
  {
    keys: 'mod+k',
    label: 'Find a command',
    group: 'Everywhere',
    keywords: ['palette', 'command', 'run', 'search actions'],
    icon: 'search',
    whileTyping: true,
    // Past the lock screen, and *not* gated on `anywhere()`: the same key
    // that puts the bar into command mode takes it out again, and over a
    // dialog the bar is still the way to everything.
    when: () => app.screen === 'main',
    run: () => (panels.palette ? panels.closePalette() : panels.openPalette()),
  },
  // ── Go to ───────────────────────────────────────────────────────────
  {
    keys: 'g j',
    label: 'Journal',
    group: 'Go to',
    when: () => anywhere() && app.canShow('journal'),
    run: () => app.setSection('journal'),
  },
  {
    keys: 'g n',
    label: 'Notes',
    group: 'Go to',
    when: () => anywhere() && app.canShow('notes'),
    run: () => app.setSection('notes'),
  },
  {
    keys: 'g t',
    label: 'Todo',
    group: 'Go to',
    when: () => anywhere() && app.canShow('todo'),
    run: () => app.setSection('todo'),
  },
  {
    keys: 'g c',
    label: 'Calendar',
    group: 'Go to',
    when: () => anywhere() && app.canShow('calendar'),
    run: () => app.setSection('calendar'),
  },
  {
    keys: 'g l',
    label: 'Library',
    group: 'Go to',
    when: () => anywhere() && app.canShow('library'),
    run: () => app.setSection('library'),
  },
  {
    keys: 'g m',
    label: 'Mail',
    group: 'Go to',
    when: () => anywhere() && app.canShow('mail'),
    run: () => app.setSection('mail'),
  },
  {
    keys: 'g f',
    label: 'Feed',
    group: 'Go to',
    when: () => anywhere() && app.canShow('feed'),
    run: () => app.setSection('feed'),
  },
  {
    // `b` for bank: `m` is Mail's, and `$` is a shifted key on most layouts
    // and on none at all on some.
    keys: 'g b',
    label: 'Money',
    group: 'Go to',
    when: () => anywhere() && app.canShow('money'),
    run: () => app.setSection('money'),
  },
  {
    // `h` for hourglass, its icon: `s` is Mail's Starred while Mail is open.
    keys: 'g h',
    label: 'Screen time',
    group: 'Go to',
    when: () => anywhere() && app.canShow('screentime'),
    run: () => app.setSection('screentime'),
  },
  {
    // `e` for explorer: `f` is the Feed's, and `d` is Mail's Drafts.
    keys: 'g e',
    label: 'Files',
    group: 'Go to',
    when: () => anywhere() && app.canShow('files'),
    run: () => app.setSection('files'),
  },
  {
    // `p` for pulse, its icon: `h` is Screen time's.
    keys: 'g p',
    label: 'Health',
    group: 'Go to',
    when: () => anywhere() && app.canShow('health'),
    run: () => app.setSection('health'),
  },
  {
    keys: 'g o',
    label: 'Overview',
    group: 'Go to',
    when: () => anywhere() && app.canShow('overview'),
    run: () => app.setSection('overview'),
  },
  {
    keys: 'g a',
    label: 'Assistant',
    group: 'Go to',
    when: () => anywhere() && app.canShow('assistant'),
    run: () => app.setSection('assistant'),
  },
  {
    keys: 'mod+j',
    label: 'The next app',
    group: 'Go to',
    whileTyping: true,
    when: anywhere,
    run: () => app.nextSection(),
  },

  // ── Everywhere ──────────────────────────────────────────────────────
  {
    keys: 'mod+n',
    label: 'Start the next thing',
    group: 'Everywhere',
    whileTyping: true,
    when: inAnyApp,
    run: () => create(),
  },
  {
    keys: 'c',
    label: 'Start the next thing',
    group: 'Everywhere',
    when: inAnyApp,
    run: () => create(),
  },
  {
    keys: '/',
    label: 'Search this app',
    group: 'Everywhere',
    when: inAnyApp,
    run: focusSearch,
  },
  {
    keys: 'mod+f',
    label: 'Search this app',
    group: 'Everywhere',
    whileTyping: true,
    when: inAnyApp,
    run: focusSearch,
  },
  {
    keys: 'mod+\\',
    label: 'Show or hide the sidebar',
    group: 'Everywhere',
    keywords: ['fold', 'collapse', 'expand', 'panel', 'folders', 'navigation'],
    icon: 'sidebar',
    whileTyping: true,
    // Every app but the Overview has one; Settings draws its own tabs.
    when: () => inAnyApp() && app.section !== 'overview',
    run: () => sidebar.toggle(app.section),
  },
  {
    keys: 'mod+shift+n',
    label: 'Open this app in a new window',
    group: 'Everywhere',
    keywords: ['window', 'separate', 'pop out', 'detach', 'side by side'],
    icon: 'restore',
    whileTyping: true,
    // From the main window only: a window of one app is already that. Nor
    // for a vault on another computer -- see `appwindow.ts`.
    when: () => canOpenWindows && inAnyApp(),
    run: () => void api.openAppWindow(app.section).catch(() => {}),
  },
  {
    id: 'assistant:open',
    keys: 'a',
    label: 'The assistant',
    group: 'Everywhere',
    // A window of one app has no rail to open; in the Assistant's own window
    // the key still finds the box.
    when: () => anywhere() && agent.supported && (!pinned || app.section === 'assistant'),
    // In its own app the conversation is already the page, so the key that
    // would open the rail puts the caret in the box instead -- the thing
    // somebody pressing it there wanted.
    run: () => (app.section === 'assistant' ? agent.focusComposer() : void agent.toggle()),
  },
  {
    keys: 'mod+,',
    label: 'Settings',
    group: 'Everywhere',
    keywords: ['preferences', 'options', 'configure'],
    icon: 'settings',
    whileTyping: true,
    when: anywhere,
    run: () => panels.openSettings(),
  },
  {
    keys: 'Escape',
    label: 'Close settings',
    group: 'Everywhere',
    // Deliberately not `whileTyping`: with the caret in the password field or
    // the assistant's instructions box, Escape must do nothing, the same as
    // it does in the journal's own editor -- `match` already skips a row
    // without `whileTyping` the moment `isTyping` is true, so that is free.
    // `!modalInDom()` keeps this from firing *as well as* a sheet raised over
    // Settings -- "Add account" and the like close themselves on Escape (see
    // their own `<svelte:window>` handlers) and must not take Settings with
    // them.
    when: () => app.screen === 'main' && panels.settings !== null && !modalInDom(),
    run: () => panels.closeSettings(),
  },
  // These two are deliberately the only chords a dialog does not stop, and
  // for the same reason: neither moves the caret or navigates. Writing to
  // disk and sealing the vault are things somebody should be able to do from
  // wherever they are, including from on top of a confirmation they have not
  // answered -- and a lock takes every dialog with it on the way out.
  {
    keys: 'mod+s',
    label: 'Write everything to disk now',
    group: 'Everywhere',
    whileTyping: true,
    when: () => app.screen === 'main',
    // Every store that debounces a write, through the one registry -- not a
    // list of them kept here. This row named four stores and the notes app
    // was never added to it, so the only shortcut in the application whose
    // whole promise is "everything, now" quietly did not write notes.
    run: () => void app.flushAll(),
  },
  {
    keys: 'mod+l',
    label: 'Lock the screen',
    group: 'Everywhere',
    whileTyping: true,
    when: () => app.screen === 'main',
    run: () => void app.lockScreen(),
  },
  {
    keys: '?',
    label: 'This list',
    group: 'Everywhere',
    // Opens when nothing is over the window, and closes when the thing over
    // the window is this sheet -- which is what makes it a toggle rather
    // than a key that only works in one direction.
    when: () => app.screen === 'main' && (panels.shortcuts || anywhere()),
    run: () => panels.toggleShortcuts(),
  },

  // ── Journal ─────────────────────────────────────────────────────────
  {
    keys: 'j',
    label: 'Next entry',
    group: 'Journal',
    when: () => anywhere() && inApp('journal')(),
    run: () => stepEntry(1),
  },
  {
    keys: 'k',
    label: 'Previous entry',
    group: 'Journal',
    when: () => anywhere() && inApp('journal')(),
    run: () => stepEntry(-1),
  },
  {
    keys: 's',
    label: 'Star this entry',
    group: 'Journal',
    when: () => anywhere() && inApp('journal')() && !!app.selectedEntry,
    run: () => void app.toggleStar(app.selectedEntry!),
  },

  // ── Todo ────────────────────────────────────────────────────────────
  {
    keys: 'x',
    label: 'Show or hide finished tasks',
    group: 'Todo',
    when: () => anywhere() && inApp('todo')(),
    run: () => todo.setStatusFilter(todo.statusFilter === 'done' ? 'open' : 'done'),
  },
  {
    keys: 'b',
    label: 'The board, or the list',
    group: 'Todo',
    when: () => anywhere() && inApp('todo')() && todo.boardable,
    run: () => todo.setView(todo.effectiveView === 'board' ? 'list' : 'board'),
  },

  // ── Calendar ────────────────────────────────────────────────────────
  //
  // These were a `<svelte:window>` handler inside `CalendarView`, which is
  // why they are the only group here that is a move rather than an addition.
  {
    keys: 'd',
    label: 'One day',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.setView('day'),
  },
  {
    keys: 'w',
    label: 'A week',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.setView('week'),
  },
  {
    keys: 'm',
    label: 'A month',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.setView('month'),
  },
  {
    keys: 't',
    label: 'Jump to today',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.goToday(),
  },
  {
    keys: 'ArrowLeft',
    label: 'Back',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.step(-1),
  },
  {
    keys: 'ArrowRight',
    label: 'Forward',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')(),
    run: () => calendar.step(1),
  },
  {
    keys: 'Escape',
    label: 'Drop the selection',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')() && calendar.selection !== null,
    run: () => (calendar.selection = null),
  },
  {
    keys: 'Backspace',
    label: 'Remove the selected block',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')() && calendar.selection?.kind === 'block',
    run: () => removeSelectedBlock(),
  },
  {
    keys: 'Delete',
    label: 'Remove the selected block',
    group: 'Calendar',
    when: () => anywhere() && inApp('calendar')() && calendar.selection?.kind === 'block',
    run: () => removeSelectedBlock(),
  },

  // ── Library ─────────────────────────────────────────────────────────
  {
    keys: 'v',
    label: 'Covers, or a list',
    group: 'Library',
    when: () => anywhere() && inApp('library')(),
    run: () => library.setView(library.view === 'grid' ? 'list' : 'grid'),
  },
  {
    keys: 's',
    label: 'Favourite this item',
    group: 'Library',
    when: () => anywhere() && inApp('library')() && !!library.selected,
    run: () => void library.toggleFavourite(library.selected!),
  },

  // ── Mail ────────────────────────────────────────────────────────────
  //
  // Three deliberate departures from `docs/plans/mail.md`'s own wording,
  // each because the table this file already agreed to collided with it:
  //
  // - `Shift+U`/`Shift+I` (mark unread/read) cannot exist in this table at
  //   all. `chordOf` in `keys.ts` never records Shift on a single printable
  //   character -- "what is typed is what is matched", so `?` works on every
  //   layout -- which means a live Shift+U keypress and a live U keypress
  //   both resolve to the chord `u`, and a binding declared `shift+u` can
  //   never be reached by an actual key. Bare `u`/`i` are used instead:
  //   still Gmail's own mnemonic, just without a modifier that cannot survive
  //   the trip through this file's own matcher.
  // - `a` for reply-all collides with the global "Everywhere" row that
  //   toggles the assistant open, declared earlier in this table and so
  //   always the one `match` picks. Reply-all is `w` here -- arbitrary, kept
  //   short of a better mnemonic once `a` was gone.
  // - `g t` for Sent collides with Todo's own `g t`, declared above and
  //   `when`-gated to nothing narrower than "the backend has tasks", so it
  //   wins from inside Mail too. Sent is `g u` -- also arbitrary, for the
  //   same reason.
  {
    keys: 'j',
    label: 'Next thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => stepThread(1),
  },
  {
    keys: 'k',
    label: 'Previous thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => stepThread(-1),
  },
  // What every mail client with a list beside the message does with them --
  // but only while the list has the keyboard, so the reading pane still
  // scrolls with them once it is the pane last clicked. See `listOwnsArrows`.
  {
    keys: 'ArrowDown',
    label: 'Next thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && listOwnsArrows(),
    run: () => stepThread(1),
  },
  {
    keys: 'ArrowUp',
    label: 'Previous thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && listOwnsArrows(),
    run: () => stepThread(-1),
  },
  {
    keys: 'shift+ArrowDown',
    label: 'Select the next thread too',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && listOwnsArrows() && mailListShowing(),
    run: () => mail.extendChecked(1),
  },
  {
    keys: 'shift+ArrowUp',
    label: 'Select the previous thread too',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && listOwnsArrows() && mailListShowing(),
    run: () => mail.extendChecked(-1),
  },
  {
    keys: 'Enter',
    label: 'Open the thread',
    group: 'Mail',
    // Not while a button, link or tab has focus: Enter belongs to that
    // control, and taking it here would re-open the thread instead of
    // pressing Reply or Show images.
    when: () => anywhere() && inApp('mail')() && !!mail.selectedThread && !focusIsControl(),
    run: () => void mail.openThreadById(mail.selectedThread!),
  },
  {
    keys: 'o',
    label: 'Open the thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.selectedThread,
    run: () => void mail.openThreadById(mail.selectedThread!),
  },
  // Ahead of "Back to the list": with threads picked, Escape lets go of
  // them first, and only a second press leaves the thread.
  {
    keys: 'Escape',
    label: 'Clear the selection',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.checked.size > 0,
    run: () => mail.clearChecked(),
  },
  {
    keys: 'Escape',
    label: 'Back to the list',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => mail.closeThread(),
  },
  // Gmail's own key for "select this one". `x` is Todo's too, but each is
  // gated to its own app, so the two never meet.
  {
    keys: 'x',
    label: 'Select the thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.selectedThread,
    run: () => mail.toggleChecked(mail.selectedThread!),
  },
  {
    keys: 'mod+a',
    label: 'Select every thread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mailListShowing(),
    run: () => mail.checkAll(),
  },
  // From here to Mod+U, each acts on every picked thread when there are
  // some, and on the selected one otherwise -- see `mail.targets`.
  {
    keys: 'e',
    label: 'Archive',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => void mail.archiveMany(mail.targets),
  },
  // `#` is Gmail's; Delete and Backspace are everybody else's, Backspace
  // being the key a Mac labels "delete". In Trash, where moving mail to
  // Trash would change nothing, the same keys ask to delete it for good.
  // Delete and Backspace only from Mail's own panes: see `inMailPanes`.
  ...(['#', 'Delete', 'Backspace'] as const).flatMap((keys) => {
    const reach = () =>
      anywhere() && inApp('mail')() && mail.targets.length > 0 && (keys === '#' || inMailPanes())
    return [
      {
        keys,
        label: 'Trash',
        group: 'Mail' as const,
        when: () => reach() && mail.emptiableRole !== 'trash',
        run: () => mail.deleteTargets(),
      },
      {
        keys,
        label: 'Delete forever…',
        group: 'Mail' as const,
        when: () => reach() && mail.emptiableRole === 'trash',
        run: () => mail.deleteTargets(),
      },
    ]
  }),
  {
    keys: 's',
    label: 'Star',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => void mail.toggleStarMany(mail.targets),
  },
  // `!` (Shift+1): free in this table, the same way `#` (Shift+3, Trash)
  // already is -- `chordOf` in `keys.ts` records the character a layout
  // actually produces for a printable key rather than the modifier, so `!`
  // is matched as its own bare chord, not `shift+1`.
  {
    keys: '!',
    label: 'Toggle priority',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => void togglePriority(mail.targets),
  },
  {
    keys: 'u',
    label: 'Mark unread',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => void mail.markUnreadMany(mail.targets),
  },
  {
    keys: 'i',
    label: 'Mark read',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => void mail.markReadMany(mail.targets),
  },
  {
    keys: 'h',
    label: 'Snooze…',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => (mail.wantsSnooze = mail.targets),
  },
  {
    keys: 'l',
    label: 'Label…',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => openLabelPicker(),
  },
  {
    keys: 'v',
    label: 'Move to…',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && mail.targets.length > 0,
    run: () => moveMenu(),
  },
  // Superhuman's key for it, and free here. Not while typing, like every
  // chord without `whileTyping`: in a reply Mod+U is the editor's underline,
  // which takes the key before this table sees it.
  {
    keys: 'mod+u',
    label: 'Unsubscribe…',
    group: 'Mail',
    // Not in Sent or Drafts, whose conversations are the person's own words
    // -- as the menus have it.
    when: () =>
      anywhere() &&
      inApp('mail')() &&
      mail.targets.length > 0 &&
      mail.mailbox?.role !== 'sent' &&
      mail.mailbox?.role !== 'drafts',
    run: () => (mail.wantsUnsubscribe = mail.targets),
  },
  {
    keys: 'r',
    label: 'Reply',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.reply(mail.openThread!.messages.at(-1)!.id, false),
  },
  {
    keys: 'w',
    label: 'Reply all',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.reply(mail.openThread!.messages.at(-1)!.id, true),
  },
  // The desktop clients' own spellings of the two above -- Outlook's,
  // Thunderbird's and Apple Mail's alike.
  {
    keys: 'mod+r',
    label: 'Reply',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.reply(mail.openThread!.messages.at(-1)!.id, false),
  },
  {
    keys: 'mod+shift+r',
    label: 'Reply all',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.reply(mail.openThread!.messages.at(-1)!.id, true),
  },
  {
    keys: 'f',
    label: 'Forward',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.forward(mail.openThread!.messages.at(-1)!.id),
  },
  {
    keys: 'g i',
    label: 'Inbox',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => void selectMailboxByRole('inbox'),
  },
  {
    keys: 'g s',
    label: 'Starred',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => void selectPseudoMailbox('starred'),
  },
  {
    keys: 'g d',
    label: 'Drafts',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => void selectMailboxByRole('drafts'),
  },
  {
    keys: 'g u',
    label: 'Sent',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')(),
    run: () => void selectMailboxByRole('sent'),
  },
  {
    keys: 'g r',
    label: 'Show only unread',
    group: 'Mail',
    // Only where the toggle is on screen to show for it.
    when: () =>
      anywhere() &&
      inApp('mail')() &&
      !!mail.selectedMailbox &&
      !mail.sendsView &&
      !mail.searchQuery.trim(),
    run: () => mail.toggleOnly('unread'),
  },
  // (p) TODO: the split inbox's own two, checked against every other
  // binding above before being added. `Tab` and `Shift+Tab` are free in
  // this table -- nothing else in Mail, or anywhere else, claims them -- and
  // gating them to the inbox with nothing open means they never fight the
  // browser's own Tab-to-next-focusable-element while a dialog (the
  // compose sheet, a picker) is on screen: `anywhere()` is already false
  // whenever `dialogOpen()` is, and the thread list has no text field of
  // its own for a reader to expect to Tab out of. Opening a thread hands
  // Tab back to the browser, since there is a reply box and its own
  // buttons worth tabbing through there.
  {
    keys: 'Tab',
    label: 'Next category',
    group: 'Mail',
    // Finding 1: tabs only ever show for the inbox (`MailView.svelte`'s own
    // `showTabs`), so this must not fire in a mailbox with no tab strip on
    // screen to be stepping -- and must leave Tab to whatever has focus
    // once that focus is a control or a field, `focusIsControl` now covers
    // both.
    when: () =>
      anywhere() &&
      inApp('mail')() &&
      mailboxHasTabs(mail.mailbox) &&
      !mail.openThread &&
      !focusIsControl(),
    run: () => mail.stepCategory(1),
  },
  {
    keys: 'shift+Tab',
    label: 'Previous category',
    group: 'Mail',
    when: () =>
      anywhere() &&
      inApp('mail')() &&
      mailboxHasTabs(mail.mailbox) &&
      !mail.openThread &&
      !focusIsControl(),
    run: () => mail.stepCategory(-1),
  },
  // (p) TODO: `z` for Summarise -- `s`/`u`/`i`/`h`/`l`/`v`/`r`/`w`/`f`/`e`/
  // `o`/`j`/`k`/`#` are already Mail's own (see the departures noted at the
  // top of this section) and every one of those letters is taken elsewhere
  // in the table too; `z` is free everywhere.
  {
    keys: 'z',
    label: 'Summarise',
    group: 'Mail',
    when: () => anywhere() && inApp('mail')() && !!mail.openThread,
    run: () => void mail.summarizeOpenThread(),
  },
  // The three suggested replies beside Reply -- `MailQuickReplies` offers
  // them through `mailwrite` while they are showing. Digits are free here:
  // nothing else in the table is a bare number.
  {
    keys: '1',
    label: 'Use suggested reply 1',
    group: 'Mail',
    when: () => suggestedReplyKey(1),
    run: () => mailwrite.chooseSuggestion(0),
  },
  {
    keys: '2',
    label: 'Use suggested reply 2',
    group: 'Mail',
    when: () => suggestedReplyKey(2),
    run: () => mailwrite.chooseSuggestion(1),
  },
  {
    keys: '3',
    label: 'Use suggested reply 3',
    group: 'Mail',
    when: () => suggestedReplyKey(3),
    run: () => mailwrite.chooseSuggestion(2),
  },

  // ── Feed ────────────────────────────────────────────────────────────
  //
  // One departure from `docs/plans/feed.md`'s table, for the reason Mail's
  // section above gives for `Shift+U`: `chordOf` never records Shift on a
  // printable key, so `Shift+A` is the chord `a` -- already the assistant's,
  // declared earlier and so always the one `match` picks -- and a row spelt
  // `shift+a` could never be reached by a live press. "Mark everything in
  // view read" is `m` here.
  //
  // `c` is already "Start the next thing" for every app, and that is "add a
  // feed" here (`apps.ts`); its row below is the same key said under this
  // app's own heading, so the help sheet lists it where somebody looks.
  {
    keys: 'j',
    label: 'Next story',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    run: () => void feed.move(1),
  },
  {
    keys: 'k',
    label: 'Previous story',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    run: () => void feed.move(-1),
  },
  {
    keys: 'Enter',
    label: 'Open the story',
    group: 'Feed',
    // Not while a button, link or chip has focus: Enter belongs to that
    // control, and taking it here would re-open the story instead of
    // pressing Save or switching the filter.
    when: () => anywhere() && inApp('feed')() && !!feed.selected && !focusIsControl(),
    run: () => void feed.open(feed.selected!),
  },
  {
    keys: 'o',
    label: 'Open the story',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    // With nothing open yet it opens the first, which is what `j` does.
    run: () => void (feed.selected ? feed.open(feed.selected) : feed.move(1)),
  },
  {
    keys: 'Escape',
    label: 'Back to the list',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected,
    run: () => feed.close(),
  },
  {
    keys: 'v',
    label: 'Open the original',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected,
    run: () => void feed.openOriginal(feed.selected!),
  },
  {
    keys: 's',
    label: 'Save the story',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected,
    run: () => void feed.toggleSaved(feed.selected!),
  },
  {
    keys: 'u',
    label: 'Mark unread',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected,
    run: () => void feed.markRead([feed.selected!], false),
  },
  {
    keys: 'i',
    label: 'Mark read',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected,
    run: () => void feed.markRead([feed.selected!], true),
  },
  // `#` as in Mail; Delete and Backspace are everybody else's, and only when
  // no button, field or chip has focus -- Backspace belongs to a field, and
  // Delete to a checkbox in the sidebar's picking.
  ...(['#', 'Delete', 'Backspace'] as const).map((keys) => ({
    keys,
    label: 'Delete the story',
    group: 'Feed' as const,
    when: () =>
      anywhere() && inApp('feed')() && !!feed.selected && (keys === '#' || !focusIsControl()),
    run: () => void feed.deleteStories([feed.selected!], { advance: !phone.on }),
  })),
  {
    keys: 'm',
    label: 'Mark everything in view read',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    run: () => void feed.markAllRead(),
  },
  {
    keys: 'l',
    label: 'Add to the library',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')() && !!feed.selected && app.canShow('library'),
    run: () => void feed.addToLibrary(feed.selected!),
  },
  {
    keys: 'r',
    label: 'Refresh',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    run: () => void feed.refresh(),
  },
  {
    keys: 'c',
    label: 'Add a feed',
    group: 'Feed',
    when: () => anywhere() && inApp('feed')(),
    run: () => feed.openAdd(),
  },

  // ── Money ───────────────────────────────────────────────────────────
  //
  // The Feed's shape where the two agree: `j` and `k` through the list,
  // Escape back out of the detail, `r` to ask the network. The arrows step
  // the month, as they step the calendar's week, and `t` comes back to this
  // one, as it comes back to today there. `c` is "Start the next thing" for
  // every app (`apps.ts`), said again under this app's heading so the help
  // sheet lists it where somebody looks.
  {
    keys: 'j',
    label: 'Next transaction',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && money.view === 'transactions',
    run: () => void money.move(1),
  },
  {
    keys: 'k',
    label: 'Previous transaction',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && money.view === 'transactions',
    run: () => void money.move(-1),
  },
  {
    keys: 'x',
    label: 'Tick the transaction',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && money.view === 'transactions' && !!money.openId,
    run: () => money.toggleSelect(money.openId!),
  },
  {
    keys: 'Escape',
    label: 'Close the transaction',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && !!money.openId,
    run: () => money.open(null),
  },
  {
    keys: 'ArrowLeft',
    label: 'The month before',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && monthly(),
    run: () => void money.shiftMonth(-1),
  },
  {
    keys: 'ArrowRight',
    label: 'The month after',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && monthly(),
    run: () => void money.shiftMonth(1),
  },
  {
    keys: 't',
    label: 'This month',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && monthly(),
    run: () => void money.setMonth(thisMonth()),
  },
  {
    keys: 'r',
    label: 'Sync banks',
    group: 'Money',
    when: () => anywhere() && inApp('money')() && money.links.length > 0,
    run: () => void money.syncNow(),
  },
  {
    keys: 'c',
    label: 'Add a transaction',
    group: 'Money',
    when: () => anywhere() && inApp('money')(),
    run: () => money.create(),
  },

  // ── Screen time ─────────────────────────────────────────────────────
  //
  // Money's shape: the arrows step the range on the summary (and the day on
  // the timeline), `t` comes back to today, and `c` is "Start the next
  // thing" -- a category, the one thing typed in here.
  {
    keys: 'ArrowLeft',
    label: 'Earlier',
    group: 'Screen time',
    when: () => anywhere() && inApp('screentime')() && stepsInTime(),
    run: () => stepScreenTime(-1),
  },
  {
    keys: 'ArrowRight',
    label: 'Later',
    group: 'Screen time',
    when: () => anywhere() && inApp('screentime')() && stepsInTime() && !atScreenPresent(),
    run: () => stepScreenTime(1),
  },
  {
    keys: 't',
    label: 'Today',
    group: 'Screen time',
    when: () => anywhere() && inApp('screentime')() && stepsInTime(),
    run: () => screentime.goToday(),
  },
  {
    keys: 'c',
    label: 'New category',
    group: 'Screen time',
    when: () => anywhere() && inApp('screentime')(),
    run: () => screentime.create(),
  },

  // ── Quick actions ───────────────────────────────────────────────────
  //
  // The rows the tray and the app bar's right-click menus offer as well, and
  // the ones that have no shortcut at all. They are here rather than beside
  // each store for the reason the whole table exists: four surfaces read this
  // list -- the keyboard, the tray, the app bar and the palette -- and an
  // action declared anywhere else reaches at most one of them.
  //
  // `tray` is for the few worth doing from outside the window: starting
  // something, the timer, the lock. `quick` is an app's own menu only --
  // refreshing the Feed is worth a right-click on the Feed and not a line in
  // the menu bar. A tray row needs an `id`, because the shell sends a
  // description across to Rust and gets an id back; everything else stays on
  // this side. `group` is what decides where it sits in the menu, so the
  // menu's shape is this table's reading order.
  {
    id: 'journal:new-entry',
    label: 'New journal entry',
    group: 'Journal',
    keywords: ['write', 'today', 'note'],
    icon: 'pencil',
    tray: true,
    // A vault with no journal in it has nowhere to put an entry.
    when: () => app.screen === 'main' && app.journals.length > 0,
    run: async () => {
      if (await app.goTo('journal')) await app.newEntry()
    },
  },
  {
    id: 'todo:add',
    label: 'Add a task',
    group: 'Todo',
    keywords: ['todo', 'capture'],
    icon: 'plus',
    tray: true,
    // A backend that holds journals only has no task domain, so the action is
    // not hidden behind a disabled item -- it is not there.
    when: () => app.screen === 'main' && app.canShow('todo'),
    run: async () => {
      if (await app.goTo('todo')) todo.focusCapture()
    },
  },
  {
    id: 'calendar:book-now',
    // "New event", not "Set an hour aside": it goes to the default calendar,
    // which may be an account's, where it is a meeting rather than an hour.
    label: 'New event',
    group: 'Calendar',
    keywords: ['book', 'time', 'schedule', 'event', 'meeting', 'hour'],
    icon: 'calendar',
    tray: true,
    when: () => app.screen === 'main' && app.canShow('calendar'),
    run: async () => {
      if (await app.goTo('calendar')) await calendar.bookNow()
    },
  },
  {
    id: 'calendar:timer',
    // One row that is also a state, rather than two that are sometimes greyed
    // out. A tray is where you glance to find out whether you left the timer
    // running, so the tick has to be readable without opening anything
    // further -- and the elapsed figure is deliberately *not* in the label,
    // because a menu you have to open is not a clock and putting it there
    // would rebuild the menu once a second.
    label: 'Track time',
    group: 'Calendar',
    keywords: ['timer', 'stopwatch', 'stop'],
    icon: 'clock',
    tray: true,
    checked: () => calendar.timer !== null,
    // Starting or stopping a timer is a thing you do on your way past.
    raise: false,
    when: () => app.screen === 'main' && app.canShow('calendar'),
    run: () => (calendar.timer ? calendar.stopTimer() : calendar.startTimer({ type: 'adhoc' })),
  },
  {
    id: 'overview:page',
    // The Overview used to offer four rows here, one per pane. There are no
    // panes: it is one page of whatever somebody put on it, so it is one row
    // -- in the palette only. In the tray it was a way to open the window,
    // which "Open" already is, and in the app bar's menu it sat under "Open
    // Overview" saying the same thing twice.
    label: 'How things are going',
    group: 'Overview',
    keywords: ['now', 'day', 'week', 'balance', 'dashboard', 'chart', 'progress'],
    icon: 'compass',
    when: () => app.screen === 'main' && app.canShow('overview'),
    run: () => void app.goTo('overview'),
  },
  {
    id: 'overview:log',
    label: 'Log a habit',
    group: 'Overview',
    keywords: ['tracker', 'habit', 'dose', 'tick'],
    icon: 'plus',
    tray: true,
    when: () => app.screen === 'main' && app.canShow('overview'),
    run: async () => {
      // Straight to the page, and the field opens itself. A quick action from
      // the menu bar has no component to reach for, which is the same problem
      // `focusCapture` solves for the todo app's line.
      if (await app.goTo('overview')) overview.wantsLog = true
    },
  },
  {
    id: 'overview:arrange',
    label: 'Arrange the Overview',
    group: 'Overview',
    keywords: ['widget', 'dashboard', 'layout', 'customise', 'customize'],
    icon: 'grip',
    when: () => app.screen === 'main' && app.canShow('overview'),
    run: async () => {
      // Arranging is the Home page's; the Brief page has no cards to move.
      if (await app.goTo('overview')) {
        overview.page = 'home'
        overview.editing = true
      }
    },
  },
  {
    id: 'todo:goals',
    label: 'Goals',
    group: 'Todo',
    keywords: ['goal', 'aim', 'intention', 'purpose', 'area', 'role'],
    icon: 'target',
    quick: true,
    when: () => app.screen === 'main' && app.supportsOverview && app.canShow('todo'),
    run: async () => {
      if (await app.goTo('todo')) await todo.setScope({ kind: 'goals' })
    },
  },
  {
    // Palette-only: the todo app's menu already offers the pane, and one more
    // row for the thing that pane opens with would be two ways to say the
    // same thing.
    label: 'Add a goal',
    group: 'Todo',
    keywords: ['new goal', 'aim'],
    icon: 'plus',
    when: () => app.screen === 'main' && app.supportsOverview && app.canShow('todo'),
    run: () => void newGoal(),
  },
  {
    id: 'library:add',
    // The action a tray is for: something was recommended to you while you
    // were doing something else, and it needs to land somewhere before you
    // forget it.
    label: 'Add to library',
    group: 'Library',
    keywords: [
      'shelf',
      'book',
      'film',
      'movie',
      'tv',
      'read',
      'watch',
      'place',
      'contact',
      'people',
    ],
    icon: 'plus',
    tray: true,
    when: () => app.screen === 'main' && app.canShow('library'),
    run: async () => {
      if (await app.goTo('library')) library.focusCapture()
    },
  },
  {
    id: 'mail:compose',
    label: 'Compose a message',
    group: 'Mail',
    keywords: ['email', 'new', 'write'],
    icon: 'plus',
    tray: true,
    when: () => app.screen === 'main' && app.canShow('mail'),
    run: async () => {
      if (await app.goTo('mail')) await mail.compose()
    },
  },
  {
    id: 'feed:add',
    label: 'Add a feed',
    group: 'Feed',
    keywords: ['follow', 'rss', 'subscribe', 'newsletter', 'hacker news', 'site'],
    icon: 'plus',
    quick: true,
    when: () => app.screen === 'main' && app.canShow('feed'),
    run: async () => {
      if (await app.goTo('feed')) feed.openAdd()
    },
  },
  {
    id: 'feed:refresh',
    label: 'Refresh feeds',
    group: 'Feed',
    keywords: ['fetch', 'update', 'news', 'check', 'rss'],
    icon: 'refresh',
    quick: true,
    // Asking the network is a thing you do on your way past; the window has
    // nothing to show for it until you look.
    raise: false,
    when: () => app.screen === 'main' && app.canShow('feed'),
    run: () => void feed.refresh(),
  },
  {
    id: 'money:sync',
    label: 'Sync banks',
    group: 'Money',
    keywords: ['bank', 'transactions', 'plaid', 'update', 'refresh', 'money'],
    icon: 'refresh',
    quick: true,
    // The Feed's refresh, for the same reason: nothing to look at until you
    // choose to.
    raise: false,
    when: () => app.screen === 'main' && app.canShow('money'),
    run: () => void money.syncNow(),
  },
  {
    // Palette-only: it opens a page in the browser, which is a thing to
    // choose with the window in front, not from a menu bar in passing.
    label: 'Connect a bank',
    group: 'Money',
    keywords: ['link', 'plaid', 'account', 'bank', 'money'],
    icon: 'landmark',
    when: () => app.screen === 'main' && app.canShow('money'),
    run: async () => {
      if (!(await app.goTo('money'))) return
      money.setView('accounts')
      await money.connectBank()
    },
  },
  {
    id: 'screentime:today',
    label: "Today's screen time",
    group: 'Screen time',
    keywords: ['usage', 'apps', 'sites', 'how long', 'today', 'screen time'],
    icon: 'hourglass',
    quick: true,
    when: () => app.screen === 'main' && app.canShow('screentime'),
    run: async () => {
      if (!(await app.goTo('screentime'))) return
      screentime.setView('summary')
      screentime.setRange('day')
      screentime.goToday()
    },
  },
  {
    id: 'files:photos',
    label: 'Photos',
    group: 'Files',
    keywords: ['pictures', 'images', 'camera', 'timeline', 'albums', 'files'],
    icon: 'image',
    quick: true,
    when: () => app.screen === 'main' && app.canShow('files'),
    run: async () => {
      if (!(await app.goTo('files'))) return
      files.setView('photos')
    },
  },
  {
    id: 'files:add',
    label: 'Add files',
    group: 'Files',
    keywords: ['upload', 'import', 'save', 'picture', 'document', 'files'],
    icon: 'upload',
    quick: true,
    when: () => app.screen === 'main' && app.canShow('files'),
    run: async () => {
      if (!(await app.goTo('files'))) return
      files.create()
    },
  },
  {
    id: 'health:today',
    label: "Today's health",
    group: 'Health',
    keywords: ['steps', 'sleep', 'heart', 'medication', 'doses', 'glucose', 'today', 'health'],
    icon: 'heart-pulse',
    quick: true,
    when: () => app.screen === 'main' && app.canShow('health'),
    run: async () => {
      if (!(await app.goTo('health'))) return
      health.setView('today')
      health.goToday()
    },
  },
  {
    id: 'assistant:runs',
    // Neutral words rather than "What the assistant did": it is named by
    // its owner (`agent.displayName`), and a table row's label is a plain
    // string the tray and the help sheet also read.
    label: 'Assistant activity',
    group: 'Assistant',
    keywords: ['runs', 'log', 'routine', 'brief', 'report'],
    icon: 'inbox',
    quick: true,
    when: () => app.screen === 'main' && app.supportsAssistant,
    // Settings rather than the app: the run log is a tab there now, and the
    // app is the conversation. See `AssistantPanes.svelte`.
    run: () => assistant.setPane('runs'),
  },
  // The three ways in from anywhere in the window. Palette only (no `quick`,
  // no `tray`): they are for the person who has the bar open already.
  {
    id: 'assistant:new-conversation',
    label: 'New conversation',
    group: 'Assistant',
    keywords: ['chat', 'new chat', 'start', 'ask', 'assistant'],
    icon: 'wing',
    when: () => app.screen === 'main' && !pinned && agent.supported,
    run: async () => {
      // In its own app the thread is the page; elsewhere it is the rail.
      if (app.section !== 'assistant' && !agent.open) await agent.toggle()
      await agent.startThread()
    },
  },
  {
    id: 'assistant:talk',
    label: 'Talk to the assistant',
    group: 'Assistant',
    keywords: ['voice', 'speak', 'say', 'dictate', 'listen', 'chat'],
    icon: 'wing',
    // Only where there is a microphone to hold: not a browser on web access.
    when: () => app.screen === 'main' && !pinned && agent.supported && voice.available,
    run: () => void voice.start(),
  },
  {
    id: 'assistant:ask-about-this',
    label: 'Ask about this',
    group: 'Assistant',
    keywords: ['assistant', 'what am i looking at', 'explain', 'help with', 'chat'],
    icon: 'wing',
    // Not in the Assistant's own app, where there is nothing else on screen
    // to ask about. The rail sends what is showing with the next message.
    when: () =>
      app.screen === 'main' &&
      !pinned &&
      agent.supported &&
      app.section !== 'assistant' &&
      panels.settings === null,
    run: async () => {
      if (!agent.open) await agent.toggle()
      agent.focusComposer()
    },
  },
  {
    id: 'assistant:new-routine',
    label: 'New routine',
    group: 'Assistant',
    keywords: ['schedule', 'standing', 'every day', 'automate'],
    icon: 'clock',
    quick: true,
    when: () => app.screen === 'main' && app.supportsRoutines,
    run: () => void assistant.draft(),
  },
  {
    label: 'Assistant memory',
    group: 'Assistant',
    keywords: ['memory', 'facts', 'forget'],
    icon: 'sparkle',
    when: () => app.screen === 'main' && app.supportsAssistant,
    run: () => assistant.setPane('memory'),
  },
  {
    id: 'notes:new',
    label: 'New note',
    group: 'Notes',
    keywords: ['write', 'jot', 'memo', 'draft'],
    icon: 'pencil',
    tray: true,
    when: () => app.screen === 'main' && app.canShow('notes'),
    run: async () => {
      if (await app.goTo('notes')) await notes.create()
    },
  },
  {
    label: 'Search notes',
    group: 'Notes',
    keywords: ['find', 'note'],
    icon: 'search',
    when: () => app.screen === 'main' && app.canShow('notes'),
    run: async () => {
      if (await app.goTo('notes')) focusSearch()
    },
  },
  {
    id: 'vault:lock',
    label: 'Lock this screen',
    group: 'Vault',
    keywords: ['sign out', 'seal', 'away'],
    icon: 'lock',
    // Not in the tray, which offers one lock -- the one below, which is also
    // the app bar's. A screen hidden behind the tray has nothing on it to
    // cover, and the key is what a lock from outside the window is for.
    // Nothing to lock on a vault with no password on it.
    when: () => app.screen === 'main' && (app.status?.encrypted === true || appLock.on),
    run: () => void app.lockScreen(),
  },
  {
    id: 'vault:lock-all',
    label: 'Lock the vault everywhere',
    group: 'Vault',
    keywords: ['sign out', 'seal', 'forget', 'key', 'everywhere', 'all'],
    icon: 'lock',
    tray: true,
    // The one action in the tray about *not* coming back to the window.
    raise: false,
    // The heavier of the two, and worth spelling out where it is offered:
    // this drops the key. Every other window looking at this vault goes to
    // its lock screen, and the assistant stops until somebody types the
    // password again. What the app bar's Lock does too.
    when: () => app.screen === 'main' && app.status?.encrypted === true,
    run: () => void app.lock(),
  },

  // ── Palette only ────────────────────────────────────────────────────
  //
  // Worth doing and not worth a key. There are more things than there are
  // comfortable chords, and a palette is where the rest live -- which is also
  // what stops the shortcut table growing a second tier of unmemorable
  // three-key sequences.
  {
    label: 'About you',
    group: 'Everywhere',
    keywords: ['profile', 'name', 'birthday', 'me', 'owner'],
    icon: 'star',
    when: () => app.screen === 'main',
    run: () => panels.openSettings('profile'),
  },
  {
    label: 'Accounts',
    group: 'Everywhere',
    keywords: ['mail', 'email', 'google', 'microsoft', 'icloud', 'fastmail', 'sign in', 'oauth'],
    icon: 'inbox',
    when: () => app.screen === 'main' && (app.canShow('mail') || app.canShow('calendar')),
    run: () => panels.openSettings('accounts'),
  },
  {
    label: 'Refresh subscribed calendars',
    group: 'Calendar',
    keywords: ['sync', 'feed', 'ics'],
    when: () => app.screen === 'main' && app.canShow('calendar'),
    run: () => calendar.syncAll(),
  },
  {
    label: 'Lock this app with Face ID or a passcode',
    group: 'Vault',
    keywords: ['face id', 'touch id', 'fingerprint', 'biometrics', 'passcode', 'cover', 'privacy'],
    icon: 'lock',
    when: () => app.screen === 'main' && mobileShell,
    run: () => panels.openSettings('vault', 'security'),
  },
  {
    label: 'Export my data',
    group: 'Vault',
    keywords: ['export', 'download', 'markdown', 'csv', 'backup', 'leave', 'zip'],
    icon: 'upload',
    when: () => app.screen === 'main',
    run: () => panels.openSettings('data'),
  },
  {
    label: 'Import an export',
    group: 'Vault',
    keywords: ['import', 'restore', 'markdown', 'csv', 'zip', 'read in'],
    icon: 'upload',
    when: () => app.screen === 'main',
    run: () => panels.openSettings('data'),
  },
  {
    label: 'Use a vault on another computer',
    group: 'Vault',
    keywords: ['remote', 'server', 'connect', 'pair'],
    icon: 'monitor',
    when: () => app.screen === 'main' && !app.remote,
    run: () => panels.openSettings('vault', 'sharing'),
  },
  {
    label: 'Stop using the other computer',
    group: 'Vault',
    keywords: ['disconnect', 'local', 'remote'],
    icon: 'monitor',
    when: () => app.screen === 'main' && !!app.remote,
    run: () => app.disconnectRemote(),
  },
]

/**
 * What "the next thing" means in the app that is open.
 *
 * Reads `apps.ts`'s own `create` per app rather than a table kept here: that
 * used to be an `if`/`else` chain with the journal on the end of it, so a
 * new app that forgot to add a clause did not fail to compile, it silently
 * opened a fresh journal entry instead -- the one answer that is right
 * nowhere else.
 */
function create() {
  void APPS[app.section].create({
    app,
    notes,
    todo,
    calendar,
    library,
    mail,
    feed,
    money,
    screentime,
    files,
    health,
    overview,
    assistant,
    agent,
    focusNewGoal,
  })
}

/**
 * "The next thing" in the todo app's goals pane is a goal.
 *
 * The composer belongs to that pane and there is one per area, so this goes
 * there and puts the caret in the first of them. Reaching it by selector is
 * what this file already does for the search field. One goal's own pane
 * marks its new-project line the same way, so Ctrl/Cmd N there adds a
 * project under the goal.
 */
async function newGoal() {
  if (!(await app.goTo('todo'))) return
  await todo.setScope({ kind: 'goals' })
  focusNewGoal()
}

function focusNewGoal() {
  setTimeout(() => document.querySelector<HTMLInputElement>('[data-newgoal]')?.focus(), 0)
}

function removeSelectedBlock() {
  const selection = calendar.selection
  if (selection?.kind === 'block') void calendar.removeBlock(selection.id)
}

/** `g i`/`g d`/`g u`: the "All accounts" row for this role when there is one
 *  and Mail is not narrowed to one account -- every inbox, not whichever
 *  account's happens to load first -- else the first mailbox of this role
 *  in the currently loaded set. */
function selectMailboxByRole(role: 'inbox' | 'drafts' | 'sent') {
  const unified =
    mail.selectedAccount === null
      ? mail.unifiedMailboxes.find((m) => m.id === unifiedMailboxId(role))
      : undefined
  const box = unified ?? mail.mailboxes.find((m) => m.role === role)
  if (box) void mail.selectMailbox(box.id)
}

/** `g s`: the pseudo-mailbox by name -- see `mock-mail.ts`'s own note on
 *  why "Starred" is not a real IMAP mailbox yet. */
/** By `Mailbox.pseudo`, not by name -- a real folder called "Starred" is a
 *  folder, not the view this shortcut means. */
function selectPseudoMailbox(pseudo: 'starred' | 'snoozed') {
  const box = mail.mailboxes.find((m) => m.pseudo === pseudo)
  if (box) void mail.selectMailbox(box.id)
}

/**
 * `l`: open the label picker (`MailLabelPicker.svelte`), the same way `h`
 * opens the snooze one -- a store field a component with no keyboard
 * handler of its own can still react to. Replaces the `window.prompt` this
 * app used to fall back to; see that component's own doc for why it is
 * still a text field rather than a list of existing labels.
 */
function openLabelPicker() {
  const ids = mail.targets
  if (ids.length > 0) mail.wantsLabel = ids
}

/**
 * `v`: move to another mailbox, offered as a menu -- but with no row to
 * click, since this is the keyboard's own path to it. `menu.showAt` opens
 * one at a fixed point with no event behind it at all, which is the proper
 * picker in place of the synthetic `MouseEvent` this app used to build just
 * to give `menu.show` something to read a position out of.
 */
function moveMenu() {
  const ids = mail.targets
  const id = ids[0]
  if (!id) return
  const accountId =
    mail.threads.find((t) => t.id === id)?.accountId ?? mail.openThread?.thread.accountId
  const boxes = mail.mailboxes.filter((m) => m.accountId === accountId && m.role !== 'other')
  const items = boxes.map((box) => ({
    label: mailboxDisplayName(box),
    run: () => void mail.moveManyTo(ids, box.id),
  }))
  menu.showAt(window.innerWidth / 2, window.innerHeight / 2, items)
}

/** Where the pointer last went down -- see `Shortcuts.pointerDown`. */
let pressedIn: Element | null = null

/**
 * Is the keyboard in the part of the window `selector` names?
 *
 * Where focus is, when it is anywhere. Focus on nothing at all is the usual
 * state just after a row has gone (trashed, archived) or after a click on
 * plain text, and there the place the pointer last went down decides. Pressed
 * somewhere no longer on screen -- the row just trashed -- or nowhere yet
 * counts as in it.
 */
function keyboardIn(selector: string): boolean {
  const el = document.activeElement
  if (el && el !== document.body) return el.closest(selector) !== null
  return !pressedIn?.isConnected || pressedIn.closest(selector) !== null
}

/**
 * Do the arrow keys belong to the thread list right now?
 *
 * Whichever pane has the keyboard has them, as in any mail client with a
 * list beside the message: the list column, and they move through the
 * threads; the reading pane, and it scrolls with them.
 */
function listOwnsArrows(): boolean {
  return keyboardIn('[data-thread-list]')
}

/**
 * Is the keyboard in Mail's own panes -- its sidebar, the list, the reading
 * pane? What Delete and Backspace ask before they trash anything: both are
 * pressed by reflex, as a correction a moment after a field let go of the
 * caret, and that must not reach the open thread from the assistant's rail
 * or a button somewhere else in the window.
 */
function inMailPanes(): boolean {
  return keyboardIn('[data-mail-pane]')
}

/**
 * `j`/`k` and the arrows: move through the list, taking the keyboard focus
 * along when it was on a row. Left behind, it would be on the row just
 * left, and Enter or Space pressed next would open that one again.
 */
function stepThread(step: 1 | -1) {
  const onRow = document.activeElement?.closest('[data-thread]') != null
  void mail.moveSelection(step)
  if (!onRow) return
  // Once the list has drawn the row -- it scrolls to the selection itself.
  requestAnimationFrame(() => {
    const id = mail.selectedThread
    if (!id) return
    document
      .querySelector<HTMLElement>(`[data-thread="${CSS.escape(id)}"]`)
      ?.focus({ preventScroll: true })
  })
}

/** Is a thread list on screen for Mod+A to select from -- a mailbox's, its
 *  follow-ups at the top included, or a search's -- rather than the
 *  Scheduled list, which has no threads. */
function mailListShowing(): boolean {
  return !mail.sendsView && mail.shownThreads.length > 0
}

/** Is suggested reply `n` (1-3) offered right now, with nothing else the
 *  digit could mean -- see `mailwrite.svelte.ts`'s `offerSuggestions`. */
function suggestedReplyKey(n: number): boolean {
  return (
    anywhere() &&
    inApp('mail')() &&
    !!mail.openThread &&
    !mail.composing &&
    mailwrite.suggestionCount >= n &&
    !focusIsControl()
  )
}

/**
 * `!`: flip priority on or off -- on for all of `ids` unless every one is
 * already priority, the way Star treats a mixed selection. Reads whichever
 * of `mail.threads`/`mail.searchResults`/the open thread's own copy
 * actually has each row -- the selected thread is not always in the first
 * of those, the same reason `mail.toggleStar` falls back the same way.
 */
function togglePriority(ids: string[]) {
  const isPriority = (id: string) =>
    (
      mail.threads.find((t) => t.id === id) ??
      mail.searchResults.find((t) => t.id === id) ??
      (mail.openThread?.thread.id === id ? mail.openThread.thread : undefined)
    )?.category === 'priority'
  void mail.setPriorityMany(ids, !ids.every(isPriority))
}

/**
 * The dispatcher: one window handler, and the half-finished sequence.
 *
 * The pending chords are `$state` so the window can show what has been
 * pressed -- `g …` in the corner -- which is the difference between a
 * sequence that feels deliberate and one that feels like the keyboard
 * stopped responding for a second.
 */
class Shortcuts {
  /** The chords pressed so far, when a sequence is half done. */
  pending = $state<string[]>([])
  #timer: ReturnType<typeof setTimeout> | null = null

  /** Note where the pointer went down, for the arrow keys to read -- see
   *  `listOwnsArrows`. Called by the window's own `pointerdown`. */
  pointerDown(target: EventTarget | null) {
    pressedIn = target instanceof Element ? target : null
  }

  /** Handle a key press. Returns true if a shortcut took it. */
  press(event: KeyboardEvent): boolean {
    // Something nearer the key has already dealt with it. The assistant's
    // resize handle answers the arrow keys, and without this the same
    // ArrowLeft both narrowed the rail and paged the calendar behind it.
    if (event.defaultPrevented) return false
    const chord = chordOf(event)
    if (chord === null) return false

    // Escape always abandons a half-finished sequence first, and is then
    // matched on its own. It is never part of a sequence and never
    // swallowed on a miss: what it usually closes is whatever is open, and
    // that is the business of the thing that is open.
    if (chord === 'Escape') this.#clear()

    const typing = isTyping(event.target)
    const pressed = chord === 'Escape' ? [chord] : [...this.pending, chord]
    // One pass over the table, and -- see `oneSweep` -- one answer to the
    // dialog question for the whole of it. `run` is deliberately outside:
    // what it opens must be visible to the next press, not to this one.
    // Ctrl+Shift+K with nothing bound to it as typed is Ctrl+K: see
    // `withoutShift`.
    const { hit, pending } = oneSweep(() => {
      const found = match(ACTIONS, pressed, typing)
      const loose = found.hit || found.pending ? null : withoutShift(chord)
      return loose ? match(ACTIONS, [...pressed.slice(0, -1), loose], typing) : found
    })

    if (hit) {
      this.#clear()
      event.preventDefault()
      timeToPaint(hit)
      hit.run()
      return true
    }

    if (pending) {
      this.pending = pressed
      // Swallowed, because the `g` of `g j` must not also reach the page.
      event.preventDefault()
      this.#arm()
      return true
    }

    // Not a shortcut. If a sequence was in progress it is abandoned here,
    // and the key is *not* re-interpreted on its own: pressing `g` and then
    // `q` should do nothing, rather than doing whatever `q` does.
    if (this.pending.length > 0) {
      this.#clear()
      event.preventDefault()
      return true
    }
    return false
  }

  #arm() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = setTimeout(() => {
      this.#timer = null
      this.pending = []
    }, SEQUENCE_MS)
  }

  #clear() {
    if (this.#timer) clearTimeout(this.#timer)
    this.#timer = null
    if (this.pending.length > 0) this.pending = []
  }
}

export const shortcuts = new Shortcuts()

/**
 * Every action that applies right now, in the order the table declares them.
 *
 * What the palette draws. `panels.listing` is raised for the duration for the
 * same reason the help sheet raises it -- the palette is a dialog, and without
 * this every `when` that asks "is a dialog open" would answer yes and the
 * palette would offer nothing at all.
 */
export function applicableActions(): Binding[] {
  panels.listing = true
  try {
    return distinct(ACTIONS.filter((a) => !a.when || a.when()))
  } finally {
    panels.listing = false
  }
}

/**
 * One row per thing somebody can do, in declaration order.
 *
 * Two chords for one action -- `c` and Ctrl+N, `/` and Ctrl+F -- are one
 * offer, not two, and the first declared is the one that carries it. Both
 * surfaces that *list* the table have to agree about that, and until this was
 * shared only the help sheet did it: the palette drew each pair twice under
 * one key, which Svelte refuses outright.
 */
function distinct(bindings: Binding[]): Binding[] {
  const seen = new Set<string>()
  return bindings.filter((b) => {
    const key = `${b.group}\u0000${b.label}`
    if (seen.has(key)) return false
    seen.add(key)
    return true
  })
}

/**
 * The bindings that apply right now, grouped, for the help sheet.
 *
 * `panels.listing` is raised for the duration, so the sheet does not
 * disqualify the very shortcuts it exists to list -- see the field's own
 * comment. It is lowered in a `finally`, because a `when` closure reads the
 * apps' stores and a throw from any of them would otherwise leave the window
 * believing no dialog is open.
 */
export function applicableBindings(): { group: string; items: Binding[] }[] {
  panels.listing = true
  try {
    return group(ACTIONS.filter((a) => a.keys !== undefined))
  } finally {
    panels.listing = false
  }
}

/**
 * The applicable bindings, under their headings, in [`GROUPS`] order.
 *
 * A heading nothing applies to is left out rather than drawn empty: on a
 * vault whose backend holds journals and nothing else, most of them are.
 */
function group(bindings: Binding[]): { group: string; items: Binding[] }[] {
  const items = new Map<string, Binding[]>()
  for (const binding of distinct(bindings.filter((b) => !b.when || b.when()))) {
    const under = items.get(binding.group)
    if (under) under.push(binding)
    else items.set(binding.group, [binding])
  }
  return GROUPS.filter((g) => items.has(g)).map((g) => ({ group: g, items: items.get(g)! }))
}

/**
 * The keys an action is declared with, by its id, for a button's tooltip --
 * so a hint is read from the table and never typed beside the button, where
 * it goes stale the first time a key is rebound. `undefined` for an action
 * with no id or no keys. Doesn't ask `when`: a tooltip is for a button that
 * is already on screen.
 */
export function hintFor(id: string): string | undefined {
  return ACTIONS.find((a) => a.id === id)?.keys
}

/** Every spelling of one action, for the row the sheet draws. */
export function spellings(binding: Binding): string[] {
  panels.listing = true
  try {
    return ACTIONS.filter(
      (b) =>
        b.keys !== undefined &&
        b.group === binding.group &&
        b.label === binding.label &&
        (!b.when || b.when()),
    ).map((b) => b.keys!)
  } finally {
    panels.listing = false
  }
}
