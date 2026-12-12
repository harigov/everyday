<script lang="ts">
  // The todo app's main pane: a header, the capture line, and either view.
  //
  // The quick-add bar sits *above* the list rather than at the bottom of it,
  // because it is the thing you came here to use and it should not move when
  // the list grows.

  import { untrack } from 'svelte'
  import {
    FILTER_LABELS,
    TASK_FILTERS,
    groupChoices,
    todo,
    type TaskFilter,
  } from '../lib/todo.svelte'
  import { SEP, type MenuItem } from '../lib/menu'
  import { menu } from '../lib/menu.svelte'
  import { details, phone } from '../lib/phone.svelte'
  import { purpose, UNATTRIBUTED } from '../lib/purpose.svelte'
  import { PRIORITY_LABELS } from '../lib/labels'
  import { inTopBar } from '../lib/topbar.svelte'
  import { formatMinutes, plural } from '../lib/format'
  import { api } from '../lib/api'
  import { handle } from '../lib/state.svelte'
  import Icon from './Icon.svelte'
  import ProgressPie from './ProgressPie.svelte'
  import GoalsPane from './GoalsPane.svelte'
  import GoalProjects from './GoalProjects.svelte'
  import QuickAdd from './QuickAdd.svelte'
  import TaskList from './TaskList.svelte'
  import TaskBoard from './TaskBoard.svelte'
  import TaskDetail from './TaskDetail.svelte'
  import DueDatePicker from './DueDatePicker.svelte'
  import TaskProposalDetail from './TaskProposalDetail.svelte'
  import type { GroupBy } from '../lib/tasklist'
  import type { Priority } from '../lib/types'

  void todo.start()

  // ── On a phone ───────────────────────────────────────────────────────
  //
  // The list is the page, and what is opened from it -- a task, a proposed
  // task, a goal in the goals pane -- is a page laid over it, with a way back
  // (in the top bar; see `details` in `phone.svelte.ts`).
  // Whatever opens something here -- a row, a card, a menu's "Open details",
  // the goals pane -- only says which one is selected; this keeps the flag
  // true to that, and the selection true to the flag when back closes it.

  /** What is open over the list, if anything: a task, a proposal or a goal. */
  const selection = $derived(
    todo.showingGoals
      ? purpose.selected
      : todo.goal
        ? null
        : (todo.selectedTask ?? todo.selectedProposal?.id ?? null),
  )

  $effect(() => {
    const open = selection !== null
    untrack(() => (open ? details.open('todo') : details.close('todo')))
  })

  // Back, by the button or Android's: the page goes, and the selection with
  // it -- a row left selected under a closed page would be "Close details" in
  // its menu and a toggle off on its next tap.
  let wasOpen = false
  $effect(() => {
    const open = details.isOpen('todo')
    if (wasOpen && !open) {
      untrack(() => {
        if (todo.showingGoals) purpose.selected = null
        else void todo.open(null)
      })
    }
    wasOpen = open
  })

  let capture = $state<ReturnType<typeof QuickAdd> | null>(null)
  /** The capture line has something in it, so a phone leaves it out. */
  let capturing = $state(false)

  // ── What filing did with this project ────────────────────────────────
  //
  // A new project is put under a goal or an area a second after it is saved.
  // Said here, once, where the person is looking at the project: where it
  // went, with a way back -- and, when it belongs under a goal or area that
  // does not exist yet, the question, since those are only made with a yes.

  const mark = $derived(todo.scope.kind === 'project' ? (todo.project?.filed ?? null) : null)

  /** Where filing put it, while the project still sits there. */
  const filedUnder = $derived.by(() => {
    const p = todo.project
    const o = mark?.outcome
    if (!p || o?.type !== 'filed') return null
    const into = o.into
    if (into.kind !== 'goal' && into.kind !== 'area') return null
    if (p.purpose?.type !== into.kind || p.purpose.id !== into.id) return null
    const label = purpose.describe(p.purpose)
    return label === UNATTRIBUTED ? null : label.name
  })

  const asked = $derived(mark?.outcome.type === 'ask' ? mark.outcome.new : null)

  let answering = $state(false)

  /** Take it back: the project is left unfiled, and `filed` stops it being filed again. */
  async function undoFiling() {
    const p = todo.project
    if (p) await todo.saveProject({ ...$state.snapshot(p), purpose: null })
  }

  async function answerAsk(accept: boolean) {
    const p = todo.project
    if (!p || answering) return
    answering = true
    try {
      await api.answerFiling({ record: { kind: 'project', id: p.id }, accept })
      // Accepting makes a goal or an area and files the project under it.
      await Promise.all([todo.refresh(), purpose.load(true)])
    } catch (e) {
      await handle(e)
    } finally {
      answering = false
    }
  }

  const HEADINGS: Record<string, string> = {
    today: 'Today',
    upcoming: 'Upcoming',
    inbox: 'Inbox',
    all: 'All tasks',
    goals: 'Goals',
  }

  const heading = $derived(
    todo.scope.kind === 'project'
      ? (todo.project?.name ?? 'Project')
      : (HEADINGS[todo.scope.kind] ?? 'Tasks'),
  )

  const GROUPS = $derived(groupChoices(purpose.enabled))

  // Three chips for what people look for, the rest behind one. Eight chips
  // in a row read as a wall of equal choices, and four of them are rare. A
  // rare status that is the active filter takes the "More" chip's place so
  // the bar still says what the list is showing.
  const MAIN_FILTERS: TaskFilter[] = ['open', 'done', 'all']
  const MORE_FILTERS = TASK_FILTERS.filter((f) => !MAIN_FILTERS.includes(f))
  const FILTER_HINTS: Record<TaskFilter, string> = {
    open: 'Everything not finished or cancelled',
    all: 'Every task, whatever its status',
    backlog: 'Ideas and someday tasks',
    todo: 'Ready to start',
    doing: 'In progress',
    blocked: 'Waiting on something',
    done: 'Finished',
    cancelled: 'Dropped, not done',
  }
  const moreOn = $derived(MORE_FILTERS.includes(todo.statusFilter))

  const statusItems = (filters: TaskFilter[]): MenuItem[] =>
    filters.map((f) => ({
      label: FILTER_LABELS[f],
      hint: String(todo.countFor(f)),
      checked: todo.statusFilter === f,
      run: () => todo.setStatusFilter(f),
    }))

  function moreMenu(e: MouseEvent) {
    menu.show(e, statusItems(MORE_FILTERS))
  }

  /** The one-line summary in the header: what is left, and what it cost. */
  const left = $derived.by(() => {
    const open = todo.tasks.filter((t) => t.status !== 'done' && t.status !== 'cancelled').length
    const overdue = todo.tasks.filter((t) => todo.overdue(t)).length
    return overdue > 0 ? [`${open} open`, `${overdue} overdue`] : [`${open} open`]
  })
  const summary = $derived.by(() => {
    const bits = [...left]
    const estimated = todo.tasks
      .filter((t) => t.status !== 'done' && t.status !== 'cancelled')
      .reduce((sum, t) => sum + (t.estimateMinutes ?? 0), 0)
    if (estimated > 0) bits.push(`${formatMinutes(estimated)} estimated`)
    return bits.join(' · ')
  })

  /**
   * How much of what is in scope is finished, as a dial beside the heading.
   *
   * Over every loaded task rather than over what the filter is showing: the
   * point of the dial is to answer "how far through this am I", and a filter
   * set to "Done" would otherwise report every project as complete.
   */
  const done = $derived(todo.tasks.filter((t) => t.status === 'done').length)
  const counted = $derived(todo.tasks.filter((t) => t.status !== 'cancelled').length)

  /** The tags in scope, most used first, for the tag filter. */
  const tags = $derived(
    [...new Set(todo.tasks.flatMap((t) => t.tags))].sort((a, b) => a.localeCompare(b)),
  )

  // ── A phone's top bar ────────────────────────────────────────────────
  //
  // The header, the capture line and the filters were three bands over the
  // list, and half the screen. On a phone they are the top bar's: the name
  // and the summary, a + that brings the capture line out, and one button
  // for everything that narrows the list, marked while something does.

  /** What is narrowing the list besides the search, in the header's words. */
  const narrowing = $derived(
    [
      todo.statusFilter === 'open' ? null : FILTER_LABELS[todo.statusFilter],
      todo.priorityFilter ? `${PRIORITY_LABELS[todo.priorityFilter]} priority` : null,
      todo.tagFilter ? `#${todo.tagFilter}` : null,
    ].filter((n) => n !== null),
  )

  const filterMenu = (): MenuItem[] => [
    ...statusItems(MAIN_FILTERS),
    { label: 'More', checked: moreOn, items: statusItems(MORE_FILTERS) },
    SEP,
    {
      label: 'Priority',
      icon: 'flag',
      checked: todo.priorityFilter !== null,
      items: [
        {
          label: 'Any priority',
          checked: todo.priorityFilter === null,
          run: () => (todo.priorityFilter = null),
        },
        ...todo.usedPriorities.map((p) => ({
          label: PRIORITY_LABELS[p],
          checked: todo.priorityFilter === p,
          run: () => (todo.priorityFilter = p),
        })),
      ],
    },
    ...(tags.length > 0
      ? [
          {
            label: 'Tag',
            icon: 'tag' as const,
            checked: todo.tagFilter !== null,
            items: [
              {
                label: 'Any tag',
                checked: todo.tagFilter === null,
                run: () => (todo.tagFilter = null),
              },
              ...tags.map((tag) => ({
                label: tag,
                checked: todo.tagFilter === tag,
                run: () => (todo.tagFilter = tag),
              })),
            ],
          },
        ]
      : []),
    SEP,
    {
      label: 'Clear the filters',
      icon: 'close',
      disabled: !todo.narrowed,
      run: () => todo.clearFilters(),
    },
  ]

  // Goals have a bar of their own: `GoalsPane` and `GoalProjects`.
  inTopBar(() =>
    todo.showingGoals || todo.goal
      ? null
      : {
          title: heading,
          detail: (narrowing.length > 0
            ? [...narrowing, plural(todo.visible.length, 'task')]
            : [...left, ...(counted > 0 && todo.project ? [`${done}/${counted} done`] : [])]
          ).join(' · '),
          mark: todo.project?.icon,
          actions: [
            {
              id: 'add',
              label: todo.project ? `Add to ${todo.project.name}` : 'Add a task',
              icon: 'plus',
              primary: true,
              run: () => todo.focusCapture(),
            },
            {
              id: 'filter',
              label: 'Filter',
              icon: 'filter',
              on: narrowing.length > 0,
              menu: filterMenu,
            },
            todo.boardable && {
              id: 'view',
              label: todo.effectiveView === 'board' ? 'Show as a list' : 'Show as a board',
              icon: todo.effectiveView === 'board' ? 'list' : 'board',
              run: () => todo.setView(todo.effectiveView === 'board' ? 'list' : 'board'),
            },
            todo.effectiveView === 'list' && {
              id: 'group',
              label: 'Group by',
              icon: 'layers',
              menu: () =>
                GROUPS.map((g) => ({
                  label: g.label,
                  checked: todo.groupBy === g.id,
                  run: () => todo.setGroupBy(g.id),
                })),
            },
          ],
        },
  )

  // Lend the capture line to the store, so Ctrl/Cmd N and the tray's "add a
  // task" can put the cursor in it without holding a reference to this
  // component. Retired on unmount: a request that arrives while the journal
  // is on screen has to wait for the next mount, not focus a dead input.
  $effect(() => {
    todo.bindCapture(() => {
      // A `bind:this` component instance is `any` to typescript-eslint,
      // which cannot resolve types through a `.svelte` import the way
      // svelte-check does -- and that checker does verify this call.
      // eslint-disable-next-line @typescript-eslint/no-unsafe-call
      capture?.focus()
    })
    return () => todo.bindCapture(null)
  })
</script>

<!-- Goals are not tasks, so what they get is not a task list: no capture line
     for a task, no status chips, no board, and a detail rail of their own. It
     replaces the whole of this app's pane rather than being a branch inside
     it, because `.pane` is a *column* -- a rail rendered in there would sit
     under the list rather than beside it. -->
{#if todo.showingGoals}
  <main class="todo" class:layered={phone.on && details.isOpen('todo')}><GoalsPane /></main>
{:else if todo.goal}
  <!-- One goal: the projects filed under it, as a project is its tasks. -->
  <main class="todo"><GoalProjects id={todo.goal} /></main>
{:else}
  <main class="todo" class:layered={phone.on && details.isOpen('todo')}>
    <div class="pane">
      <!-- A phone has these in its top bar: `inTopBar`, above. -->
      {#if !phone.on}
        <header class="top">
          <div class="pane-titles">
            <h1 class="pane-title">
              {#if todo.project}<span class="mark">{todo.project.icon}</span>{/if}
              {#if counted > 0 && (todo.scope.kind === 'project' || todo.scope.kind === 'all')}
                <ProgressPie
                  {done}
                  total={counted}
                  size={15}
                  color={todo.accent}
                  title="{done} of {counted} done"
                />
              {/if}
              {heading}
            </h1>
            <span class="pane-sub">{summary}</span>
          </div>

          <div class="tools">
            {#if todo.boardable}
              <div class="views" role="group" aria-label="View">
                <button
                  class="view"
                  class:on={todo.effectiveView === 'list'}
                  title="List"
                  aria-label="List view"
                  aria-pressed={todo.effectiveView === 'list'}
                  onclick={() => todo.setView('list')}
                >
                  <Icon name="list" size={15} />
                </button>
                <button
                  class="view"
                  class:on={todo.effectiveView === 'board'}
                  title="Board"
                  aria-label="Board view"
                  aria-pressed={todo.effectiveView === 'board'}
                  onclick={() => todo.setView('board')}
                >
                  <Icon name="board" size={15} />
                </button>
              </div>
            {/if}

            {#if todo.effectiveView === 'list'}
              <label class="group">
                <span class="sr-only">Group by</span>
                <select
                  class="select"
                  value={todo.groupBy}
                  onchange={(e) => todo.setGroupBy(e.currentTarget.value as GroupBy)}
                >
                  {#each GROUPS as g (g.id)}<option value={g.id}>Group: {g.label}</option>{/each}
                </select>
              </label>
            {/if}
          </div>
        </header>
      {/if}

      {#if filedUnder}
        <p class="filing">
          <span>Filed for you under {filedUnder}.</span>
          <button class="linkbtn" onclick={() => void undoFiling()}>Undo</button>
        </p>
      {:else if asked}
        <div class="filing ask" role="group" aria-label="Where this project could go">
          <span>
            {#if asked.kind === 'goal'}
              This project could go under a new goal, “{asked.title}”, in {purpose.area(
                asked.areaId,
              )?.name ?? 'one of your areas'}.
            {:else if asked.kind === 'goalInNewArea'}
              This project could go under a new goal, “{asked.title}”, in a new area, “{asked.areaName}”.
            {:else if asked.kind === 'area'}
              This project could go under a new area, “{asked.name}”.
            {/if}
          </span>
          <button
            class="btn btn-sm btn-primary"
            disabled={answering}
            onclick={() => answerAsk(true)}
            >{asked.kind === 'area' ? 'Create area' : 'Create goal'}</button
          >
          <button class="btn btn-sm" disabled={answering} onclick={() => answerAsk(false)}
            >No thanks</button
          >
        </div>
      {/if}

      <div class="bar tucked" class:out={capturing}>
        <QuickAdd
          bind:this={capture}
          bind:holding={capturing}
          placeholder={todo.project ? `Add to ${todo.project.name}` : 'Add a task'}
        />
      </div>

      {#if !phone.on}
        <!-- The chips are centred on the pane and the two dropdowns are pushed to
           its edges, so the row reads the same as the library's. See `.toolbar`
           in `app.css` for why the ends are separate elements. -->
        <div class="toolbar" style="--tint: {todo.accent}">
          <div class="toolbar-end">
            <select
              class="select"
              aria-label="Priority"
              value={todo.priorityFilter ?? ''}
              onchange={(e) =>
                (todo.priorityFilter = (e.currentTarget.value || null) as Priority | null)}
            >
              <option value="">Any priority</option>
              {#each todo.usedPriorities as p (p)}
                <option value={p}>{p[0]!.toUpperCase() + p.slice(1)}</option>
              {/each}
            </select>
            {#if tags.length > 0}
              <select
                class="select"
                aria-label="Tag"
                value={todo.tagFilter ?? ''}
                onchange={(e) => (todo.tagFilter = e.currentTarget.value || null)}
              >
                <option value="">Any tag</option>
                {#each tags as tag (tag)}<option value={tag}>{tag}</option>{/each}
              </select>
            {/if}
          </div>

          <div class="filters" role="tablist" aria-label="Status">
            {#each MAIN_FILTERS as filter (filter)}
              {@const n = todo.countFor(filter)}
              <button
                class="filter"
                class:on={todo.statusFilter === filter}
                role="tab"
                aria-selected={todo.statusFilter === filter}
                title={FILTER_HINTS[filter]}
                onclick={() => todo.setStatusFilter(filter)}
              >
                {FILTER_LABELS[filter]}
                {#if n > 0}<span class="n">{n}</span>{/if}
              </button>
            {/each}
            <button
              class="filter"
              class:on={moreOn}
              role="tab"
              aria-selected={moreOn}
              aria-haspopup="menu"
              title={moreOn
                ? FILTER_HINTS[todo.statusFilter]
                : 'Backlog, to do, doing, blocked, cancelled'}
              onclick={moreMenu}
            >
              {moreOn ? FILTER_LABELS[todo.statusFilter] : 'More'}
              {#if moreOn}<span class="n">{todo.countFor(todo.statusFilter)}</span>{/if}
              <Icon name="chevron" size={11} />
            </button>
          </div>

          <div class="toolbar-end right">
            {#if todo.narrowed}
              <button class="clear" onclick={() => todo.clearFilters()}>Clear</button>
            {/if}
          </div>
        </div>
      {/if}

      {#if todo.effectiveView === 'board' && todo.boardable}
        <TaskBoard />
      {:else}
        <TaskList />
      {/if}
    </div>

    {#if todo.selectedProposal}
      <!-- Its own header carries its close; a phone puts it over the list. -->
      <div class="proposalpage">
        <TaskProposalDetail proposal={todo.selectedProposal} />
      </div>
    {:else}
      <TaskDetail />
    {/if}
  </main>
{/if}

{#if todo.wantsDue}
  <DueDatePicker taskId={todo.wantsDue} onclose={() => (todo.wantsDue = null)} />
{/if}

<style>
  .todo {
    /* As tall as the stage by a stated height, not stretched: see
       `.shell-stage` in app.css. */
    height: 100%;
    flex: 1;
    min-width: 0;
    display: flex;
  }
  .pane {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    height: var(--header-h);
    padding: 0 var(--sp-4);
    flex: none;
  }
  /* The heading's size is the shared `.pane-title`'s; on its line, before
     the name, sit a project's own mark and the dial of how much is done. */
  .pane-title {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .mark {
    font-size: var(--text-base);
    line-height: 1;
  }

  .tools {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    flex: none;
  }

  /* Round, like every other small control in a header now, and a pill
     around them like the filter chips'. */
  .views {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-pill);
    background: var(--bg-active);
  }
  .view {
    width: 26px;
    height: 22px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-pill);
    color: var(--fg-subtle);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .view:hover {
    color: var(--fg);
  }
  .view.on {
    background: var(--bg-raised);
    color: var(--fg);
    box-shadow: var(--shadow-sm);
  }

  .select {
    height: 26px;
    padding: 0 var(--sp-2);
    border: none;
    border-radius: var(--radius-pill);
    background: none;
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    cursor: pointer;
  }
  .select:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  /* `.toolbar`'s ends carry more than most of the shared filter bar's other
     callers: two `<select>`s on the left, and a Clear button on the right
     while anything is narrowed. Its `.toolbar-end` sets `min-width: 0` so
     the centred chips always win any argument over space, which at a
     narrow window left the selects with nowhere to shrink to -- they
     painted straight over the filter chips instead of wrapping below them.
     Restoring a real minimum on both ends and letting the row wrap is what
     lets each one drop to a line of its own instead. */
  .toolbar {
    flex-wrap: wrap;
  }
  .toolbar-end {
    min-width: max-content;
  }

  .bar {
    padding: 0 var(--sp-4) var(--sp-2);
    flex: none;
  }

  .clear {
    height: 26px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-pill);
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    white-space: nowrap;
  }
  .clear:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* The page for what is opened is laid over the list, which is hidden, not
     taken away, so it is as it was -- scrolled to the same place -- when the
     page is put away. */
  :global([data-phone]) .todo {
    position: relative;
  }
  :global([data-phone]) .todo.layered > :global(.pane) {
    visibility: hidden;
  }
  /* Not a box of its own on a desktop: the rail stays the flex item it was. */
  .proposalpage {
    display: contents;
  }
  :global([data-phone]) .proposalpage {
    position: absolute;
    inset: 0;
    z-index: 3;
    display: flex;
    background: var(--bg-panel);
  }
  :global([data-phone]) .proposalpage > :global(.detail) {
    flex: 1;
    width: auto;
    min-width: 0;
    border-left: none;
  }
  :global([data-phone]) .proposalpage :global(.close) {
    width: 44px;
    height: 44px;
  }

  :global([data-phone]) .pane {
    padding-top: var(--sp-2);
  }
  :global([data-phone]) .bar {
    padding: var(--sp-1) var(--sp-4) var(--sp-2);
  }

  /* A phone on its side: what filing said about a project, and the line to
     add a task while it is out, would fill most of a short screen, so they
     scroll away with the tasks rather than standing over them. */
  @media (max-height: 500px) {
    :global([data-phone]) .pane {
      overflow-y: auto;
    }
    :global([data-phone]) .pane > :global(*) {
      flex: none;
    }
    :global([data-phone]) .pane :global(.scroll.list) {
      overflow: visible;
      min-height: auto;
    }
  }

  .filing {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
    margin: 0;
    padding: var(--sp-1) var(--sp-4);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .filing.ask {
    padding-block: var(--sp-2);
    background: var(--bg-raised);
    border-bottom: 1px solid var(--border);
  }
  .linkbtn {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .linkbtn:hover {
    text-decoration: underline;
  }
</style>
