<script lang="ts">
  // The Overview: a page of widgets somebody arranged themselves.
  //
  // It was four fixed panes -- Today, This week, Goals, Habits -- and each of
  // them was somebody's guess at what mattered. The guesses were not bad, but
  // they were one guess for everybody: the person keeping a medication log
  // and the person keeping a reading list were shown the same four screens,
  // and neither could put the one number they open the app for at the top.
  // The panes are widgets now and the page is a grid you fill yourself.
  //
  // Two of the four panes did not become widgets, and both left for a better
  // address rather than being dropped. Goals are edited in the todo app,
  // beside the tasks that make them happen; areas are defined in Settings,
  // under About You, with the rest of what this vault knows about its owner.
  // What is left here is the reading, which is what an overview is.
  //
  // The grid is six columns wide. Widgets span two, three or six of them, so
  // every combination tiles without a hole -- see `dashboard.ts`. Below a
  // narrow width it collapses to three columns and then to one, because a
  // two-column card in a 320px pane is not a card, it is a sliver.
  //
  // The grid is one of two pages. The other is the newest brief, written
  // out in full with its timeline and figures (`BriefView`) -- reached from
  // the switch in the header, or the brief card's Read. The week, Add and
  // Arrange are the grid's and are not drawn over the brief.

  import { dismissable } from '../lib/dismiss'
  import { fillRows, specOf, SPAN, type Widget, type WidgetType } from '../lib/dashboard'
  import { friendlyDate } from '../lib/format'
  import { menu } from '../lib/menu.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { overview, type OverviewPage } from '../lib/overview.svelte'
  import { panels } from '../lib/panels.svelte'
  import { closesOnBack, phone } from '../lib/phone.svelte'
  import { purpose } from '../lib/purpose.svelte'
  import { app } from '../lib/state.svelte'
  import { todo } from '../lib/todo.svelte'
  import { currentDay } from '../lib/today.svelte'
  import AddWidgetDialog from './AddWidgetDialog.svelte'
  import BriefView from './BriefView.svelte'
  import EmptyState from './EmptyState.svelte'
  import Icon from './Icon.svelte'
  import LogReading from './LogReading.svelte'
  import NeedsAttention from './NeedsAttention.svelte'
  import SetupChecklist from './SetupChecklist.svelte'
  import OverviewWidget from './OverviewWidget.svelte'
  import SubTabs from './SubTabs.svelte'
  import WidgetCard from './WidgetCard.svelte'

  // Loaded when the view appears rather than when the store is imported, so
  // a vault whose owner never opens this app never pays for the queries.
  // `start` is idempotent: coming back reads again only what has gone stale
  // since, and never blanks.
  void overview.start()

  let logging = $state(false)
  /** The card being dragged, and the one the pointer is over. */
  let dragging = $state<string | null>(null)
  let over = $state<string | null>(null)
  /** The catalogue dialog is open. */
  let adding = $state(false)
  /**
   * A widget picked from the catalogue that has not been put anywhere yet.
   *
   * Picking and placing are two steps on purpose. A new card appended to the
   * bottom of a long page lands where nobody is looking, and then has to be
   * dragged up past everything else -- so the page asks where it goes, and
   * every card on it becomes a place to put it in front of.
   */
  let placing = $state<WidgetType | null>(null)

  function pick(type: WidgetType) {
    adding = false
    // An empty page has only one place, so there is nothing to ask.
    if (overview.widgets.length === 0) overview.add(type)
    else placing = type
  }

  /** Put the picked widget in front of `before`, or at the end. */
  function place(before: string | null) {
    if (placing) overview.add(placing, null, before)
    placing = null
  }

  // A phone's back button closes, in turn, what is over the page: the reading
  // field, the catalogue, and a card waiting for somewhere to go.
  closesOnBack(
    () => logging,
    () => (logging = false),
  )
  closesOnBack(
    () => adding,
    () => (adding = false),
  )
  closesOnBack(
    () => placing !== null,
    () => (placing = null),
  )

  // A tray action can ask for the reading field before this view exists to
  // give it.
  $effect(() => {
    if (overview.wantsLog) {
      overview.wantsLog = false
      logging = true
    }
  })

  const PAGES: { id: OverviewPage; label: string }[] = [
    { id: 'home', label: 'Home' },
    { id: 'brief', label: 'Brief' },
  ]

  /** The grid is on screen, rather than the brief. */
  const home = $derived(overview.page === 'home')

  // A card picked from the catalogue has nowhere to go once the grid is
  // gone, so leaving Home lets go of it.
  $effect(() => {
    if (!home) placing = null
  })

  // Followed across midnight, as the cards are: a reading logged from the
  // popover after the clock turned belongs to the new day.
  const today = $derived(currentDay())
  /** Does anything on the page care which week is showing? */
  const weekly = $derived(
    home && overview.shownWidgets.some((w) => specOf(w.type).needs.includes('balance')),
  )

  const weekLabel = $derived(
    overview.thisWeek
      ? 'This week'
      : `${friendlyDate(overview.weekStart)} – ${friendlyDate(overview.weekEnd)}`,
  )

  /**
   * Whether the grid should draw each card at the size it is actually set
   * to, rather than stretched to close out its row.
   *
   * True while arranging or while a picked card is looking for a home: a
   * resize handle that reads "Half" on a card drawn full-width, or a "Put it
   * here" target sized for the row it would leave rather than the row it is
   * joining, is the layout lying to the one person who needs it to be exact.
   */
  const trueSizes = $derived(overview.editing || placing !== null)
  /**
   * How many columns the grid is drawing: the two breakpoints in the style
   * block below, read here too so `fillRows` packs the rows the browser is
   * actually laying out rather than six-column ones.
   */
  let columns = $state(6)
  $effect(() => {
    const three = matchMedia('(max-width: 1180px)')
    const one = matchMedia('(max-width: 720px)')
    const read = () => (columns = one.matches ? 1 : three.matches ? 3 : 6)
    read()
    three.addEventListener('change', read)
    one.addEventListener('change', read)
    return () => {
      three.removeEventListener('change', read)
      one.removeEventListener('change', read)
    }
  })
  /** Spans widened to fill every row, computed only when they will be used. */
  const filled = $derived(trueSizes ? null : fillRows(overview.shownWidgets, columns))
  /** What a slot's `--span` should read, given the toggle above. */
  function spanOf(w: Widget): number {
    return trueSizes ? SPAN[w.size] : (filled?.get(w.id) ?? SPAN[w.size])
  }

  /** Goals are kept in the Todo app, beside the tasks that make them happen. */
  async function openGoals() {
    if (!(await app.goTo('todo'))) return
    await todo.setScope({ kind: 'goals' })
  }

  /** The page itself, where there is no card under the pointer. */
  function pageMenu(): MenuItem[] {
    return tidyMenu([
      home && { label: 'Add a card…', icon: 'plus', run: () => (adding = true) },
      home && {
        label: overview.editing ? 'Stop arranging' : 'Arrange this page',
        icon: 'grip',
        run: () => (overview.editing = !overview.editing),
      },
      { label: 'Log a habit…', icon: 'plus', run: () => (logging = true) },
      SEP,
      { label: 'Refresh', icon: 'refresh', run: () => void overview.refresh() },
      {
        label: 'Areas…',
        icon: 'compass',
        hint: 'in Settings',
        run: () => panels.openSettings('profile'),
      },
      { label: 'Goals…', icon: 'target', hint: 'in Todo', run: () => void openGoals() },
      SEP,
      home && {
        label: 'Put the page back as it was',
        icon: 'refresh',
        danger: true,
        run: () => overview.restoreDefaults(),
      },
    ])
  }

  /**
   * A phone's one button for everything the header has no room for: the same
   * choices the page's context menu has, opened under the button, where a
   * long press is the only other way to them.
   */
  function openMore(e: MouseEvent) {
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    menu.showAt(box.right, box.bottom + 4, pageMenu())
  }

  function onDragStart(e: DragEvent, id: string) {
    if (!overview.editing) return
    dragging = id
    e.dataTransfer?.setData('text/plain', id)
    if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move'
  }

  function onDragOver(e: DragEvent, id: string) {
    if (!dragging || dragging === id) return
    e.preventDefault()
    over = id
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
  }

  function onDrop(id: string | null) {
    if (dragging) overview.reorder(dragging, id)
    dragging = null
    over = null
  }
</script>

<svelte:window
  onkeydown={(e: KeyboardEvent) => {
    if (e.key === 'Escape' && placing && !adding) placing = null
  }}
/>

{#if adding}
  <AddWidgetDialog onpick={pick} onclose={() => (adding = false)} />
{/if}

<div class="overview">
  <header class="bar">
    <div class="pane-titles">
      <h1 class="pane-title">Overview</h1>
      <span class="pane-sub">
        {#if weekly}{weekLabel}{/if}
        {#if home && overview.loading}
          {#if weekly}·{/if}
          <span role="status"><span class="spinner" aria-hidden="true"></span> Loading…</span>
        {/if}
      </span>
    </div>

    <!-- Between the title and the tools, with as much room on each side, so
         it stays put when the tools on its right come and go with the page. -->
    <div class="pages">
      <SubTabs
        tabs={PAGES}
        bind:value={() => overview.page, (v: OverviewPage) => (overview.page = v)}
        label="Overview pages"
      />
    </div>

    <div class="tools">
      <div class="logwrap">
        <!-- A phone has this in its "more" menu, with the page's other tools. -->
        <button
          class="btn desktop-only"
          aria-haspopup="dialog"
          aria-expanded={logging}
          onclick={() => (logging = !logging)}
        >
          <Icon name="plus" size={14} /> Log a habit
        </button>
        {#if logging}
          <div
            class="logpop"
            role="dialog"
            aria-label="Log a habit"
            use:dismissable={{ onaway: () => (logging = false), within: '.logwrap .btn' }}
          >
            <!-- No journal and no entry: this was ticked on no page at all,
                 which is exactly what a nullable journal pointer on a reading
                 is for. -->
            <LogReading date={today} onclose={() => (logging = false)} />
          </div>
        {/if}
      </div>

      {#if weekly}
        <div class="week-nav">
          <button
            class="step"
            aria-label="The week before"
            title="The week before"
            onclick={() => overview.goWeek(-1)}
          >
            <span class="prev"><Icon name="chevron" size={14} /></span>
          </button>
          <button onclick={() => overview.goWeek(0)} disabled={overview.thisWeek}>Today</button>
          <button
            class="step"
            aria-label="The week after"
            title="The week after"
            onclick={() => overview.goWeek(1)}
          >
            <span class="next"><Icon name="chevron" size={14} /></span>
          </button>
        </div>
      {/if}

      {#if home}
        <button
          class="btn add"
          class:arranging={overview.editing}
          aria-haspopup="dialog"
          onclick={() => (adding = true)}
        >
          <Icon name="plus" size={14} /> Add
        </button>

        <button
          class="btn desktop-only"
          class:on={overview.editing}
          aria-pressed={overview.editing}
          onclick={() => (overview.editing = !overview.editing)}
        >
          <Icon name="grip" size={14} />
          {overview.editing ? 'Done' : 'Arrange'}
        </button>
      {/if}

      <!-- Where a phone's header has no room for the rest. While arranging,
           Done is the way out of it, as the Arrange button is on a desktop. -->
      {#if home && overview.editing}
        <button class="btn btn-primary phone-only done" onclick={() => (overview.editing = false)}>
          Done
        </button>
      {/if}
      <button
        class="btn icon-only phone-only more"
        aria-label="Page options"
        title="Page options"
        aria-haspopup="menu"
        onclick={openMore}
      >
        <Icon name="more" size={18} />
      </button>
    </div>
  </header>

  {#if placing}
    <div class="placing" role="status">
      <span>
        Choose where <b>{specOf(placing).label}</b> goes: {phone.on ? 'tap' : 'click'} a card to put it
        in front of it, or the space at the end.
      </span>
      <button class="btn" onclick={() => (placing = null)}>Cancel</button>
    </div>
  {/if}

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="scroll body"
    class:brief={!home}
    oncontextmenu={(e) => {
      if (home) menu.show(e, pageMenu())
    }}
    ondragover={(e) => {
      if (dragging) e.preventDefault()
    }}
    ondrop={() => onDrop(null)}
  >
    <!-- Above the arranged page and not part of it: drawn only while the
         assistant is waiting on an answer. Not above the brief: a brief is
         read top to bottom, and what is waiting on you is in it already. -->
    {#if home}
      <SetupChecklist />
      <NeedsAttention />
    {/if}
    {#if !home}
      <BriefView />
    {:else if overview.shownWidgets.length === 0}
      <EmptyState lead="This page is empty, which is a thing you are allowed to do.">
        {#snippet icon()}<Icon name="compass" size={28} />{/snippet}
        {#snippet note()}
          Everything the Overview can show is behind <b>Add</b>, filed under what it is about. Add
          the two or three you would actually look at.
        {/snippet}
        {#snippet action()}
          <button class="btn btn-primary" onclick={() => (adding = true)}>Add a card</button>
          <button class="btn" onclick={() => overview.restoreDefaults()}>
            Start me off with a few
          </button>
        {/snippet}
      </EmptyState>
    {:else}
      <div class="grid">
        {#each overview.shownWidgets as w, i (w.id)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            class="slot"
            style="--span: {spanOf(w)}"
            draggable={overview.editing && !phone.on}
            ondragstart={(e) => onDragStart(e, w.id)}
            ondragend={() => {
              dragging = null
              over = null
            }}
            ondragover={(e) => onDragOver(e, w.id)}
            ondragleave={() => {
              if (over === w.id) over = null
            }}
            ondrop={(e) => {
              e.stopPropagation()
              onDrop(w.id)
            }}
          >
            <WidgetCard
              widget={w}
              index={i}
              count={overview.shownWidgets.length}
              dragOver={over === w.id}
            >
              <OverviewWidget widget={w} />
            </WidgetCard>
            {#if placing}
              <!-- Over the card rather than between cards: a gap in a grid
                   is a sliver nobody can hit, and a card is a target. -->
              <button
                class="target"
                aria-label="Put {specOf(placing).label} in front of {specOf(w.type).label}"
                onclick={() => place(w.id)}
              >
                <span><Icon name="plus" size={14} /> Put it here</span>
              </button>
            {/if}
          </div>
        {/each}
        {#if placing}
          <!-- The end of the page, drawn at the width the card will arrive
               at, so this is also a preview of what it will take up. -->
          <button
            class="slot ghost"
            style="--span: {SPAN[specOf(placing).size]}"
            onclick={() => place(null)}
          >
            <Icon name="plus" size={14} /> At the end
          </button>
        {/if}
      </div>

      {#if purpose.areas.length === 0 && overview.needs.has('purpose')}
        <!-- Areas are never seeded unasked: a list of what a life is made of
             is a claim, and writing one for somebody would be this
             application telling them who they are. Said once, under the
             cards that cannot fill themselves without it. -->
        <p class="hint">
          Some of these are about <em>areas</em> — the parts of your life — and nothing has said
          what yours are.
          <button class="link" onclick={() => panels.openSettings('profile')}>
            Set them up in About you
          </button>
        </p>
      {/if}
    {/if}
  </div>
</div>

<style>
  /* The page colour, unlike the other apps: its cards are raised and need it to stand on. */
  .overview {
    /* As tall as the stage by a stated height, not stretched: see
       `.shell-stage` in app.css. */
    height: 100%;
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
    background: var(--bg);
  }

  .bar {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    flex: none;
    min-height: var(--header-h);
    padding: 0 var(--sp-4);
    border-bottom: 1px solid var(--border);
  }

  /* As wide as the titles on the other side of the page switch, so the
     switch sits in the middle of the bar whatever is drawn here. */
  .tools {
    flex: 1 1 0;
    min-width: 0;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--sp-2);
  }

  .pages {
    flex: none;
  }
  /* The tabs end a settings page's heading with room under them; in a bar
     they are one more control on its line. */
  .bar .pages :global(.subtabs) {
    margin-bottom: 0;
  }

  .btn.on {
    background: var(--bg-active);
    color: var(--fg);
  }

  .body {
    flex: 1;
    padding: var(--sp-5) var(--sp-5) var(--fab-clear);
  }

  /* Six columns, so a two-, three- or six-wide card always tiles. The
     `minmax(0, 1fr)` matters: a plain `1fr` is `minmax(auto, 1fr)`, and a
     chart with a long label in it would then push its column wider than its
     share and knock the row out of alignment. */
  .grid {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: var(--sp-4);
  }

  /* Stretched, which is the grid's default, so every slot in a row is the
     height of the tallest -- and a flex column, so the card inside grows to
     fill it. A row of cards with ragged bottoms reads as a page half-loaded. */
  .slot {
    position: relative;
    display: flex;
    flex-direction: column;
    grid-column: span var(--span);
    min-width: 0;
  }

  .placing {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    flex: none;
    padding: var(--sp-2) var(--sp-4);
    border-bottom: 1px solid var(--border);
    background: color-mix(in oklab, var(--accent) 8%, var(--bg));
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .placing span {
    flex: 1;
  }

  .target {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    border: 2px dashed var(--accent);
    border-radius: var(--radius-lg);
    background: color-mix(in oklab, var(--bg-raised) 55%, transparent);
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: 600;
    opacity: 0.55;
    transition: opacity var(--fast) var(--ease);
  }
  .target span {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
  }
  .target:hover,
  .target:focus-visible {
    opacity: 1;
  }

  .ghost {
    align-items: center;
    justify-content: center;
    flex-direction: row;
    gap: var(--sp-1);
    min-height: 120px;
    border: 2px dashed var(--border-strong);
    border-radius: var(--radius-lg);
    color: var(--fg-subtle);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .ghost:hover,
  .ghost:focus-visible {
    border-color: var(--accent);
    color: var(--accent);
  }

  /* A narrow window is a single column of cards rather than six slivers.
     Two steps, because three-across is still readable at tablet widths and
     dropping straight to one wastes a lot of a 900px pane. */
  @media (max-width: 1180px) {
    .grid {
      grid-template-columns: repeat(3, minmax(0, 1fr));
    }
    .slot {
      grid-column: span min(var(--span), 3);
    }
  }
  @media (max-width: 720px) {
    .grid {
      grid-template-columns: minmax(0, 1fr);
    }
    .slot {
      grid-column: span 1;
    }
  }

  .logwrap {
    position: relative;
  }

  .logpop {
    position: absolute;
    top: calc(100% + var(--sp-2));
    right: 0;
    z-index: 20;
    width: min(420px, 80vw);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--float);
    box-shadow: var(--shadow-lg);
  }

  .week-nav {
    display: flex;
    gap: 2px;
  }
  .week-nav button {
    display: grid;
    place-items: center;
    height: 28px;
    padding: 0 var(--sp-3);
    border-radius: var(--radius-pill);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  /* The two arrows are round, as an icon on its own is everywhere; Today
     beside them is a pill like every other worded button. */
  .week-nav .step {
    width: 28px;
    padding: 0;
  }
  .week-nav button:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .week-nav button:disabled {
    opacity: 0.4;
  }
  .prev {
    display: grid;
    place-items: center;
    rotate: 180deg;
  }
  .next {
    display: grid;
    place-items: center;
  }

  .hint {
    margin: var(--sp-4) 0 0;
    color: var(--fg-subtle);
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
  }

  .link {
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: 550;
  }
  .link:hover {
    text-decoration: underline;
  }

  /* ── A phone ────────────────────────────────────────────────────────
     The header is two rows rather than one: the title with the page's one
     tool and its "more" button, then the page switch with the week's arrows.
     In one row, the title ran under the tabs and the tools were cut off by
     the screen's edge. The tools folded into "more" are the page's own
     context menu -- see `openMore`. */
  :global([data-phone]) .bar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--sp-1) var(--sp-2);
    min-height: 0;
    padding: var(--sp-2) var(--sp-3);
  }
  :global([data-phone]) .bar .pane-titles {
    grid-column: 1;
    grid-row: 1;
    min-width: 0;
  }
  /* The tools are the grid's own cells, so each can be put in its place. */
  :global([data-phone]) .bar .tools,
  :global([data-phone]) .bar .logwrap {
    display: contents;
  }
  :global([data-phone]) .bar .add,
  :global([data-phone]) .bar .done {
    grid-column: 2;
    grid-row: 1;
  }
  /* Done takes Add's place while arranging. */
  :global([data-phone]) .bar .add.arranging {
    display: none;
  }
  :global([data-phone]) .bar .more {
    grid-column: 3;
    grid-row: 1;
    width: 40px;
    padding: 0;
  }
  :global([data-phone]) .bar .pages {
    grid-column: 1;
    grid-row: 2;
    min-width: 0;
  }
  :global([data-phone]) .bar .pages :global(.filter) {
    min-height: 38px;
  }
  :global([data-phone]) .bar .week-nav {
    grid-column: 2 / span 2;
    grid-row: 2;
    justify-self: end;
  }
  :global([data-phone]) .week-nav button {
    height: 38px;
    padding: 0 var(--sp-3);
  }
  :global([data-phone]) .week-nav .step {
    width: 38px;
    padding: 0;
  }

  /* The reading field, under the top bar and as wide as the screen. */
  :global([data-phone]) .logpop {
    position: fixed;
    top: calc(var(--safe-top) + var(--topbar-h) + var(--sp-2));
    right: var(--sp-3);
    left: var(--sp-3);
    width: auto;
  }
  :global([data-phone]) .logpop :global(.log) {
    min-width: 0;
    max-width: none;
  }
  /* The field and its tick, and the trackers beneath it, a finger's size. */
  :global([data-phone]) .logpop :global(.line) {
    height: 46px;
  }
  :global([data-phone]) .logpop :global(.line input) {
    align-self: stretch;
  }
  :global([data-phone]) .logpop :global(.go) {
    width: 38px;
    height: 38px;
  }
  :global([data-phone]) .logpop :global(.chip) {
    min-height: 40px;
    padding-right: var(--sp-3);
  }

  :global([data-phone]) .placing {
    flex-wrap: wrap;
    padding: var(--sp-2) var(--sp-3);
  }
  :global([data-phone]) .placing span {
    flex: 1 1 200px;
  }

  :global([data-phone]) .body {
    padding: var(--sp-3) var(--sp-3) var(--fab-clear);
  }
  :global([data-phone]) .grid {
    gap: var(--sp-3);
  }
  /* The brief has margins of its own: a second set is a reading column
     narrower by a thumb's width on each side. */
  :global([data-phone]) .body.brief {
    padding: 0;
  }
</style>
