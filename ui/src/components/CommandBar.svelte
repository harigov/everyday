<script lang="ts">
  // One field at the top of the window: search whatever app is open, or do
  // anything the application can do, or keep what was typed as a task.
  //
  // It replaced two things. Every app had a search field of its own, in its
  // own place and its own shape -- the sidebar in Mail and Notes, the header
  // in Todo and the Library, over the list in the journal, none in the
  // calendar -- so finding the search was a small hunt per app. And the
  // command palette opened in a dialog over everything, which was the right
  // shape for "do something" and the wrong one for "find something": a
  // search somebody is narrowing has to stay put beside the list it narrows.
  //
  // # Two modes, one field
  //
  // **Search** is what clicking the field, `/` or Ctrl/Cmd+F gives. The text
  // *is* the open app's query -- each store keeps its own, through
  // `apps.ts`' `search` -- so typing narrows the list as it goes, exactly as
  // the old fields did, and switching apps puts back what was typed there.
  // A short list underneath offers the commands and captures the text also
  // matches; if one of those is chosen, the app's search is put back the way
  // it was, because what was typed turned out not to be a search.
  //
  // **Command** is what Ctrl/Cmd+K gives, and what the system-wide key raises
  // the window into. The text is the bar's own: nothing is filtered while it
  // is typed, every applicable action is listed when it is empty, and the
  // app's search is one row among the rest. An app with nothing to search
  // -- the calendar, the Overview -- only ever has this mode.
  //
  // The list itself is the one action table in `shortcuts.svelte.ts`, the
  // same rows the keyboard dispatches and the tray offers, filtered by
  // whether each applies right now; and the captures are the apps' own
  // grammars (`parseQuickAdd`, `parseQuickTrack`), not a third copy.

  import { untrack } from 'svelte'
  import { appleKeyboard } from '../lib/platform'
  import { agent } from '../lib/agent.svelte'
  import { APPS } from '../lib/apps'
  import { calendar } from '../lib/calendar.svelte'
  import { headingOf, keyOf, mentionsWhen, rankActions, type Row } from '../lib/commandbar'
  import { feed } from '../lib/feed.svelte'
  import { keysLabel } from '../lib/keys'
  import { library } from '../lib/library.svelte'
  import { notes } from '../lib/notes.svelte'
  import { notify } from '../lib/notify.svelte'
  import { toWire } from '../lib/onscreen'
  import { panels } from '../lib/panels.svelte'
  import { closesOnBack, phone } from '../lib/phone.svelte'
  import { parseQuickAdd } from '../lib/quickadd'
  import { quick as quickState } from '../lib/quick.svelte'
  import { describeQuickTrack, isRecordable, parseQuickTrack } from '../lib/quicktrack'
  import { onScreenNow, searchNow } from '../lib/screen.svelte'
  import { applicableActions } from '../lib/shortcuts.svelte'
  import { app, type Section } from '../lib/state.svelte'
  import { todo } from '../lib/todo.svelte'
  import { tracking } from '../lib/tracking.svelte'
  import Icon from './Icon.svelte'

  /**
   * On a phone the bar is a round button at the end of the top bar until it
   * is wanted: a field across the whole strip, holding nothing most of the
   * time, was the screen's widest control and its least used. `folded` tells
   * the top bar which shape it is, so the player can have the room.
   */
  let {
    folded = $bindable(false),
    typing = $bindable(false),
    buttonless = false,
  }: {
    folded?: boolean
    /** The field is in use: typed in, its list open -- not only holding a
     *  search that is in effect. */
    typing?: boolean
    /** On a phone, no button while the bar is folded: the screen that is open
     *  has the room (`TopBarSpec.back` and `.search`). A kept search folds
     *  away as well, and is back with its list. */
    buttonless?: boolean
  } = $props()

  const mac = appleKeyboard

  /** `null` while the bar is not in use. See the header for the two modes. */
  let mode = $state<'search' | 'command' | null>(null)
  /** What is typed in command mode. Search mode types into the app instead. */
  let text = $state('')
  let at = $state(0)
  let open = $state(false)
  let field = $state<HTMLInputElement | null>(null)
  let wrapper = $state<HTMLDivElement | null>(null)
  let busy = false
  /** The app's query when this use of the bar began -- put back if the text
   *  turns out to have been a command rather than a search. */
  let before: string | null = null
  /**
   * What had the keyboard before the bar took it, given back when the bar is
   * dismissed -- Escape, or Ctrl/Cmd+K pressed again. Without it focus fell
   * to the page, where every letter is a shortcut: Ctrl/Cmd+K from the
   * middle of an entry, Escape, and the next word typed started a new entry
   * and opened the assistant. Not given back when a row is chosen, because
   * what the row does decides where the caret goes next.
   */
  let opener: HTMLElement | null = null

  const search = $derived(searchNow())
  const commanding = $derived(mode === 'command' || search === null)
  const value = $derived(commanding ? (mode === null ? '' : text) : search!.query)
  const needle = $derived(value.trim())
  const appName = $derived(panels.settings !== null ? 'Settings' : APPS[app.section].label)

  /**
   * Folded away on a phone: nobody is typing in it, and no search is in
   * effect. A search that narrows the list keeps the field out, so a
   * shortened list always shows what shortened it -- and the way to clear it.
   */
  const shut = $derived(phone.on && mode === null && (buttonless || !search?.query))
  $effect(() => {
    folded = shut
    typing = phone.on && mode !== null
  })

  /** A phone's Cancel: the search goes, and so does the field. */
  function cancel() {
    search?.set('')
    finish()
  }

  /**
   * Does the text read as a web address, rather than as a sentence with one
   * in it? Only a whole address is offered as something to follow.
   */
  function looksLikeAddress(text: string): boolean {
    if (!/^https?:\/\/\S+$/i.test(text)) return false
    try {
      return new URL(text).host !== ''
    } catch {
      return false
    }
  }

  /**
   * What to do with the text when it is not the name of anything.
   *
   * Ordered by the app that is open: in Notes the first offer is to keep it
   * as a note, in the Calendar to book it, and so on, because Enter takes the
   * first row and "what I am doing here" is the best guess at what a line
   * typed here is for. An address to follow stays ahead of all of them, for
   * the reason given below.
   */
  function captures(typed: string): Row[] {
    const rows: Row[] = []
    /** The app each capture belongs to, for the ordering at the end. */
    const homes = new Map<Row, Section>()
    const add = (home: Section, row: Row) => {
      homes.set(row, home)
      rows.push(row)
    }
    // First, so it is the one capture a search offers: pasting an address is
    // nearly always to follow it, and "Add a task: https://…" is the other
    // reading. A row rather than a guess -- nothing is looked up until it is
    // chosen, and the add sheet opens with the address in it to find the
    // feed at, since most pages that have one are not themselves it.
    let follow: Row | null = null
    if (app.canShow('feed') && looksLikeAddress(typed)) {
      follow = {
        kind: 'capture',
        label: `Follow ${typed}`,
        icon: 'rss',
        hint: 'finds its feed',
        run: async () => {
          if (await app.goTo('feed')) feed.follow(typed)
        },
      }
    }
    if (app.canShow('todo')) {
      const parsed = parseQuickAdd(typed)
      add('todo', {
        kind: 'capture',
        label: `Add a task: ${parsed.title || typed}`,
        icon: 'check',
        // The parsed fields, so somebody can see the grammar took effect
        // before they commit to it.
        hint: [
          parsed.tags.length > 0 ? parsed.tags.map((t) => `#${t}`).join(' ') : null,
          parsed.priority && parsed.priority !== 'none' ? `!${parsed.priority}` : null,
          parsed.dueDate ?? null,
        ]
          .filter(Boolean)
          .join('  '),
        run: () => todo.add(typed),
      })
    }
    // Kept as it is, titled with the line: a note is where a thought goes
    // that is not a task, a reading or an appointment.
    if (app.canShow('notes')) {
      add('notes', {
        kind: 'capture',
        label: `Keep as a note: ${typed}`,
        icon: 'pencil',
        hint: '',
        run: () => notes.create(typed),
      })
    }
    // A reading, when the line names a tracker -- or describes one worth
    // making. `logLine` is the one place that resolve-or-create step lives,
    // shared with the journal's strip and the Overview's pane.
    if (app.supportsTrackers) {
      const reading = parseQuickTrack(typed, tracking.trackers)
      if (isRecordable(reading)) {
        add('overview', {
          kind: 'capture',
          label: `Record: ${describeQuickTrack(reading)}`,
          icon: 'compass',
          hint: reading.target.kind === 'new' ? 'makes the tracker' : '',
          run: () => tracking.logLine(typed),
        })
      }
    }
    // An appointment written as a sentence. A row rather than a parse: no
    // request is made until somebody picks this, which is what keeps
    // "nothing is looked up unless you ask" true here too. It names the
    // calendar it will land on when that is an account's, because from
    // here it is written straight to that server -- invitations and all --
    // with no editor in between to see it in first.
    //
    // Only when the line names a day or a time: "Book: buy milk" offered for
    // every sentence is a row that can only answer "which day?".
    if (app.canShow('calendar') && quickState.enabled('calendar.parse') && mentionsWhen(typed)) {
      const target = calendar.defaultCalendar
      add('calendar', {
        kind: 'capture',
        label: target ? `Book on ${target.name}: ${typed}` : `Book: ${typed}`,
        icon: 'calendar',
        hint: 'reads the date and time from the sentence',
        run: () => calendar.bookFromSentence(typed),
      })
    }
    if (app.canShow('library') && library.kinds.length > 0) {
      const shelf = library.kind ?? library.kinds[0]!
      add('library', {
        kind: 'capture',
        label: `Add to ${shelf.name}: ${typed}`,
        icon: 'book',
        hint: 'looks it up',
        run: () => library.add(shelf.id, typed),
      })
    }
    // The open app's own first; the rest keep the order they were made in.
    const mine = rows.filter((r) => homes.get(r) === app.section)
    const rest = rows.filter((r) => homes.get(r) !== app.section)
    return [...(follow ? [follow] : []), ...mine, ...rest]
  }

  const rows = $derived.by((): Row[] => {
    if (!open) return []
    const out: Row[] = []
    const searchRow: Row[] =
      search && needle
        ? [{ kind: 'search', label: `Search ${appName.toLowerCase()} for “${needle}”` }]
        : []
    const actions = applicableActions().filter((a) => a.keys !== 'mod+k')
    if (commanding) {
      // Commands first: that is what this mode is for, and Enter takes the
      // first row. The app's search follows whatever matched by name.
      const ranked = rankActions(actions, needle)
      const named = ranked.filter((r) => r.kind === 'action' && r.score >= 3)
      out.push(...named, ...searchRow, ...ranked.slice(named.length))
      // Three at most: Enter takes the first, and a list of seven ways to
      // keep a line is a list nobody reads.
      if (needle) out.push(...captures(needle).slice(0, 3))
    } else if (needle) {
      out.push(...searchRow)
      // Under a search the list is a suggestion, not the point, and it sits
      // over the top of the very list being narrowed -- so it stays to what
      // the text plainly names: a command whose own words match, and the
      // one capture people reach for most. Ctrl/Cmd+K has the rest.
      out.push(
        ...rankActions(actions, needle, 3).filter((r) => r.kind === 'action' && r.score >= 3),
      )
      out.push(...captures(needle).slice(0, 1))
    }
    if (needle && agent.supported && app.section !== 'assistant') {
      out.push({ kind: 'ask', label: `Ask ${agent.displayName}: “${needle}”` })
    }
    return out
  })

  // `before` belongs to the app it was read from. Changing app while the bar
  // is in use -- Ctrl/Cmd+J from inside it -- re-reads it, or choosing a
  // command afterwards would put the first app's search into the second's.
  const where = $derived(panels.settings !== null ? 'settings' : app.section)
  $effect(() => {
    void where
    untrack(() => {
      if (mode !== null) before = search?.query ?? null
    })
  })

  // The "Book" row names the calendar it would write to, which the calendar
  // store only knows once it has listed them -- and the bar can be opened
  // long before the calendar app ever has been. One read per unlock.
  $effect(() => {
    if (open && app.canShow('calendar')) void calendar.loadCalendars()
  })

  // Keep the highlight inside the list as it shortens under typing; without
  // this a fourth letter leaves it past the end and Enter does nothing.
  $effect(() => {
    if (at >= rows.length) at = Math.max(0, rows.length - 1)
  })

  // Ctrl/Cmd+K, the system-wide key and the tray all say "commands" through
  // `panels.palette`; this is the one place that hears it. Closing it the
  // same way -- the same key pressed again -- ends command mode.
  $effect(() => {
    if (panels.palette) {
      if (untrack(() => mode) !== 'command') begin('command', document.activeElement)
    } else if (untrack(() => mode) === 'command') {
      finish()
    }
  })

  /**
   * Start using the bar, or change mode while using it. `from` is what had
   * focus before -- see `opener`. Only a fresh start records it and the
   * app's query: Ctrl/Cmd+K in the middle of a search is the same use of
   * the bar, and must not forget where it began.
   */
  function begin(next: 'search' | 'command', from: EventTarget | null = null) {
    const m = search === null ? 'command' : next
    if (mode === null) {
      opener =
        from instanceof HTMLElement && from !== document.body && !wrapper?.contains(from)
          ? from
          : null
      before = search?.query ?? null
    }
    mode = m
    text = ''
    at = 0
    open = m === 'command'
    if (m === 'command') panels.openPalette()
    field?.focus()
  }

  /** From command mode to search, in place -- Ctrl/Cmd+F while commanding. */
  function toSearch() {
    if (search === null || mode !== 'command') return
    mode = 'search'
    text = ''
    open = false
    at = 0
    panels.closePalette()
  }

  /**
   * Done with the bar: whatever the app's search says now, stays. `restore`
   * gives the keyboard back to `opener`; a chosen row passes `false`.
   */
  function finish(restore = true) {
    const back = restore && opener?.isConnected ? opener : null
    opener = null
    mode = null
    text = ''
    open = false
    at = 0
    before = null
    if (panels.palette) panels.closePalette()
    if (back) back.focus()
    else if (field && document.activeElement === field) field.blur()
  }

  function type(next: string) {
    if (mode === null) begin('search')
    if (commanding) text = next
    else search!.set(next)
    open = commanding || next.trim() !== ''
    at = 0
  }

  async function choose(row: Row | undefined) {
    if (!row || busy) return
    if (row.kind === 'search') {
      // In command mode the text was the bar's own until now.
      if (mode === 'command' && search) search.set(needle)
      finish()
      return
    }
    busy = true
    const typed = needle
    // What was typed was a command, so the app's list goes back to what it
    // was showing before -- not left filtered by "lock".
    if (mode === 'search' && search && before !== null) search.set(before)
    // Closed before it runs: nearly every one of these ends by putting a
    // cursor somewhere -- a capture field, an editor -- and the bar still
    // holding focus would take it straight back.
    finish(false)
    try {
      if (row.kind === 'action') await row.action.run()
      else if (row.kind === 'capture') await row.run()
      else await ask(typed)
    } catch (e) {
      notify.error(e instanceof Error ? e.message : String(e))
    } finally {
      busy = false
    }
  }

  /** Open the rail if it is shut, and say it there -- with the screen, which
   *  is the whole reason to ask from here rather than from the rail. */
  async function ask(typed: string) {
    if (!agent.open) await agent.toggle()
    await agent.ensureLoaded()
    const screen = onScreenNow()
    await agent.send(typed, toWire(screen.app, screen.showing))
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing) return
    // Ctrl/Cmd+F is "search this app" everywhere else; in command mode the
    // caret is already here, so it is the mode that has to change.
    if (mode === 'command' && search && e.key === 'f' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault()
      e.stopPropagation()
      toSearch()
      return
    }
    if (e.key === 'Escape') {
      e.preventDefault()
      // The window's own Escape -- closing a detail rail, stopping a turn --
      // is not what somebody in the bar meant.
      e.stopPropagation()
      if (open && !commanding) open = false
      else if (!commanding && needle) search!.set('')
      else finish()
      return
    }
    if (e.key === 'ArrowDown' || (e.key === 'n' && e.ctrlKey)) {
      e.preventDefault()
      if (!open) open = true
      else at = rows.length === 0 ? 0 : (at + 1) % rows.length
      return
    }
    if (e.key === 'ArrowUp' || (e.key === 'p' && e.ctrlKey)) {
      e.preventDefault()
      at = rows.length === 0 ? 0 : (at - 1 + rows.length) % rows.length
      return
    }
    if (e.key === 'Enter') {
      e.preventDefault()
      // A search with nothing else asked of it is already applied; Enter
      // hands the keyboard back to the list it narrowed.
      if (open && rows.length > 0) void choose(rows[at])
      else finish()
      return
    }
    if (e.key === 'Tab') open = false
  }

  /** Leaving the bar for anywhere but its own list ends this use of it. */
  function onFocusOut(e: FocusEvent) {
    const to = e.relatedTarget
    if (to instanceof Node && (e.currentTarget as HTMLElement).contains(to)) return
    mode = null
    text = ''
    open = false
    before = null
    opener = null
    if (panels.palette) panels.closePalette()
  }

  // A phone's field is narrower than the sentence, and nothing there is typed
  // with a key to reach it by: the shorter one fits.
  const placeholder = $derived(
    commanding
      ? phone.on
        ? 'Type a command…'
        : 'Type a command, or something to keep…'
      : `${search!.placeholder}…`,
  )

  // Back puts the list away and ends this use of the bar, as Escape does.
  closesOnBack(
    () => phone.on && mode !== null,
    () => finish(),
  )
</script>

<div
  class="bar"
  class:active={mode !== null}
  class:shut
  onfocusout={onFocusOut}
  bind:this={wrapper}
>
  {#if shut && !buttonless}
    <!-- The field stays in the page, out of sight, so `/` and Ctrl/Cmd+K
         from a keyboard still find it (`[data-search]`); this is what a
         finger presses. Focusing in the tap itself is what lets a phone
         raise its keyboard. -->
    <button
      class="unfold"
      aria-label={search ? search.placeholder : 'Find a command'}
      title={search ? search.placeholder : 'Find a command'}
      onclick={() => field?.focus()}
    >
      <Icon name="search" size={19} />
    </button>
  {/if}
  <div class="field" class:commanding={mode === 'command'}>
    <span class="lead" aria-hidden="true">
      {#if mode === 'command' || (mode !== null && search === null)}
        <span class="prompt">›</span>
      {:else}
        <Icon name="search" size={15} />
      {/if}
    </span>
    <input
      bind:this={field}
      data-search
      type="text"
      role="combobox"
      aria-expanded={open && rows.length > 0}
      aria-controls="commandbar-rows"
      aria-activedescendant={open && rows[at] ? `commandbar-row-${at}` : undefined}
      aria-label={commanding ? 'Find a command' : (search?.placeholder ?? 'Search')}
      autocomplete="off"
      spellcheck="false"
      {placeholder}
      {value}
      onfocus={(e) => {
        if (mode === null) begin('search', e.relatedTarget)
      }}
      oninput={(e) => type(e.currentTarget.value)}
      onkeydown={onKeydown}
    />
    <!-- Once a phone's search is kept, Cancel beside it does the same and the
         words need the room. -->
    {#if !shut && !commanding && search && search.query && !(phone.on && mode === null)}
      <button
        class="clear"
        aria-label="Clear the search"
        title="Clear the search"
        onmousedown={(e) => e.preventDefault()}
        onclick={() => search?.set('')}
      >
        <Icon name="close" size={13} />
      </button>
    {:else if mode === null && !phone.on}
      <kbd class="hint" aria-hidden="true" title="Commands and quick capture"
        >{keysLabel('mod+k', mac)}</kbd
      >
    {/if}
  </div>
  {#if phone.on && !shut}
    <button class="cancel" onmousedown={(e) => e.preventDefault()} onclick={cancel}>
      Cancel
    </button>
  {/if}

  {#if open && rows.length > 0}
    <!-- The rows keep the caret in the field: pressing one must not blur it
         first, or the bar would end before the click lands. -->
    <ul
      class="rows scroll"
      id="commandbar-rows"
      role="listbox"
      onmousedown={(e) => e.preventDefault()}
    >
      {#each rows as row, i (keyOf(row))}
        {#if i === 0 || headingOf(rows[i - 1]!) !== headingOf(row)}
          <li class="head" role="presentation">{headingOf(row)}</li>
        {/if}
        <li role="presentation">
          <button
            class="row"
            class:on={i === at}
            id="commandbar-row-{i}"
            role="option"
            aria-selected={i === at}
            tabindex="-1"
            onmousedown={(e) => e.preventDefault()}
            onclick={() => void choose(row)}
            onmouseenter={() => (at = i)}
          >
            {#if row.kind === 'action'}
              <span class="glyph">
                {#if row.action.icon}<Icon name={row.action.icon} size={15} />{/if}
              </span>
              <span class="label">{row.action.label}</span>
              {#if row.action.checked?.()}
                <span class="tick"><Icon name="check" size={14} /></span>
              {/if}
              {#if row.action.keys}
                <kbd>{keysLabel(row.action.keys, mac)}</kbd>
              {/if}
            {:else if row.kind === 'capture'}
              <span class="glyph"><Icon name={row.icon} size={15} /></span>
              <span class="label">{row.label}</span>
              {#if row.hint}<span class="note">{row.hint}</span>{/if}
            {:else if row.kind === 'ask'}
              <span class="glyph"><Icon name="sparkle" size={15} /></span>
              <span class="label">{row.label}</span>
              <span class="note">with what is on screen</span>
            {:else}
              <span class="glyph"><Icon name="search" size={15} /></span>
              <span class="label">{row.label}</span>
              <kbd>↵</kbd>
            {/if}
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .bar {
    position: relative;
    width: 100%;
  }

  /* The todo app's capture line, at the size of a title bar: the same
     border, radius and focus ring, so the one control in the window that
     takes typing anywhere looks like the controls that take it somewhere. */
  .field {
    position: relative;
    display: flex;
    align-items: center;
    height: 30px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: var(--fg-faint);
    transition:
      border-color var(--fast) var(--ease),
      box-shadow var(--fast) var(--ease);
  }
  .bar.active .field {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .lead {
    display: grid;
    place-items: center;
    width: 32px;
    flex: none;
  }
  .bar.active .lead {
    color: var(--accent);
  }
  .prompt {
    font-size: 17px;
    font-weight: 600;
    line-height: 1;
    translate: 0 -1px;
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0 var(--sp-2) 0 0;
    border: 0;
    background: none;
    color: var(--fg);
    font-size: var(--text-base);
    user-select: text;
  }
  input::placeholder {
    color: var(--fg-faint);
  }
  input:focus {
    outline: none;
  }
  .clear {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    margin-right: 2px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .clear:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .hint {
    margin-right: var(--sp-2);
  }

  .rows {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    right: 0;
    z-index: 60;
    max-height: min(60vh, 460px);
    margin: 0;
    padding: 4px;
    list-style: none;
    overflow-y: auto;
    /* Frosted straight on the list rather than through `.frost`: it scrolls,
       which would carry that class's pseudo-element away with the first
       screenful, and it holds nothing fixed that the filter could
       misplace. */
    background: var(--float);
    -webkit-backdrop-filter: var(--glass-blur);
    backdrop-filter: var(--glass-blur);
    border: 1px solid var(--border);
    border-radius: calc(var(--radius) + 2px);
    box-shadow: var(--edge), var(--shadow-lg);
  }
  .head {
    padding: 8px 10px 4px;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }
  .row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 10px;
    border-radius: var(--radius);
    color: var(--fg);
    font-size: var(--text-base);
    text-align: left;
  }
  .row.on {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
  }
  .glyph {
    display: inline-flex;
    width: 18px;
    justify-content: center;
    color: var(--fg-muted);
  }
  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tick {
    display: inline-flex;
    color: var(--accent);
  }
  .note,
  kbd {
    flex: none;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  kbd {
    font-family: inherit;
    border: 1px solid var(--border);
    border-radius: 4px;
    padding: 1px 5px;
  }

  /* A phone: the field is a finger tall, and the list is a sheet of the
     screen's width under the top bar -- not as wide as the field, which
     shares the bar with the sidebar's button -- with rows to match. */
  :global([data-phone]) .bar {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
  }
  :global([data-phone]) .field {
    flex: 1;
    min-width: 0;
    height: 40px;
    /* What is in it has room of its own around it. */
    padding: 0;
  }
  /* Folded: the round button, and the field kept focusable but out of
     sight and out of the way of every touch. */
  .unfold {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    color: var(--fg-muted);
  }
  .unfold:active {
    background: var(--bg-hover);
  }
  .bar.shut {
    width: auto;
  }
  .bar.shut .field {
    position: absolute;
    /* Inwards from the screen's edge, which the bar can be at. */
    right: 0;
    width: 1px;
    height: 1px;
    flex: none;
    overflow: hidden;
    opacity: 0;
    pointer-events: none;
  }
  .cancel {
    flex: none;
    height: 40px;
    padding: 0 var(--sp-2);
    color: var(--accent);
    font-size: var(--text-base);
    font-weight: 550;
  }
  :global([data-phone]) .lead {
    width: 36px;
  }
  :global([data-phone]) .clear {
    width: 40px;
    height: 40px;
    margin-right: 0;
  }
  :global([data-phone]) .rows {
    position: fixed;
    top: calc(var(--topbar-h) + var(--safe-top) + var(--sp-1));
    left: calc(var(--safe-left) + var(--sp-2));
    right: calc(var(--safe-right) + var(--sp-2));
    max-height: calc(100dvh - var(--topbar-h) - var(--safe-top) - var(--sp-3));
    overscroll-behavior: contain;
  }
  :global([data-phone]) .row {
    min-height: 44px;
    padding: var(--sp-2) var(--sp-3);
  }
  :global([data-phone]) .head {
    padding: var(--sp-3) var(--sp-3) var(--sp-1);
  }
  /* A note beside a label that has no room: under it, not squeezing it to
     nothing. */
  :global([data-phone]) .row {
    flex-wrap: wrap;
  }
  :global([data-phone]) .note {
    flex-basis: 100%;
    margin-left: calc(18px + 10px);
    white-space: normal;
  }
</style>
