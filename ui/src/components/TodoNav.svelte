<script lang="ts">
  // The todo app's half of the sidebar: smart lists above, projects below.
  //
  // The four smart lists are queries, not folders, which is why they sit
  // apart from the project list: "Today" is a question about every project
  // at once, and filing something into it is not a thing you can do.

  import { tick } from 'svelte'
  import { todo, type Scope } from '../lib/todo.svelte'
  import { purpose } from '../lib/purpose.svelte'
  import { targets } from '../lib/targets.svelte'
  import { describeProgress } from '../lib/tracker'
  import { panels } from '../lib/panels.svelte'
  import { app } from '../lib/state.svelte'
  import { DEFAULT_COLORS } from '../lib/colors'
  import { focusOnMount } from '../lib/focus'
  import { menu } from '../lib/menu.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { KINDS_BY_APP } from '../lib/trash.svelte'
  import {
    colourItems,
    goalAreaItems,
    goalStatusItems,
    projectStatusItems,
    purposeItems,
  } from '../lib/menus'
  import Icon from './Icon.svelte'
  import Symbol from './Symbol.svelte'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import RecentlyDeleted from './RecentlyDeleted.svelte'
  import type { IconName } from '../lib/icons'
  import type { Goal, GoalId, Project } from '../lib/types'

  let creating = $state(false)
  let draft = $state('')
  let pendingDelete = $state<Project | null>(null)

  const SMART: { scope: Scope; label: string; icon: IconName }[] = [
    { scope: { kind: 'today' }, label: 'Today', icon: 'sun' },
    { scope: { kind: 'upcoming' }, label: 'Upcoming', icon: 'calendar' },
    { scope: { kind: 'inbox' }, label: 'Inbox', icon: 'inbox' },
    { scope: { kind: 'all' }, label: 'All tasks', icon: 'layers' },
  ]

  function selected(scope: Scope): boolean {
    return scope.kind === 'project'
      ? todo.scope.kind === 'project' && todo.scope.id === scope.id
      : todo.scope.kind === scope.kind
  }

  // Areas and goals load when the pane opens; the count beside the row has
  // to be right before anybody has opened it, or the sidebar would read
  // "Goals" with nothing beside it until it was clicked once.
  // The same goes for how each goal is doing against its targets, which is
  // the meter on its row.
  $effect(() => {
    if (app.supportsOverview) void purpose.load().then(() => targets.refresh())
  })

  const openGoals = $derived(purpose.openGoals.length)

  /**
   * Every goal still being pursued, one row each, in area order.
   *
   * The count alone used to be all the sidebar said, so a goal written under
   * an area showed up nowhere you could click it -- only as a number going up
   * beside a row that opened the whole pane. Grouped by area without a
   * heading per area: the area's glyph and colour on each row say which part
   * of life it belongs to, and a sidebar with one subheading per area would
   * push the projects below the fold.
   */
  const goalRows = $derived(
    purpose.activeAreas.flatMap((area) =>
      purpose.openGoals
        .filter((g) => g.areaId === area.id)
        .sort((a, b) => a.sortOrder - b.sortOrder || a.title.localeCompare(b.title))
        .map((goal) => ({ goal, area })),
    ),
  )

  // Past a handful the sidebar would push the projects below the fold, so
  // only the first few are listed -- the open goal always among them -- and a
  // row at the foot says how many more there are and opens the whole pane.
  const GOALS_SHOWN = 5
  const shownGoalRows = $derived.by(() => {
    if (goalRows.length <= GOALS_SHOWN + 1) return goalRows
    const first = goalRows.slice(0, GOALS_SHOWN)
    const open = goalRows.find((r) => goalSelected(r.goal.id))
    return open && !first.includes(open) ? [...first, open] : first
  })

  /** Every goal, grouped under its area, with no rail open. */
  async function showAllGoals() {
    purpose.selected = null
    await todo.setScope({ kind: 'goals' })
  }

  /** To the goals pane with the new-goal line of the first area ready to type in. */
  async function newGoal() {
    await showAllGoals()
    await tick()
    document.querySelector<HTMLInputElement>('input[data-newgoal]')?.focus()
  }

  /** One goal: the projects filed under it, as a project opens its tasks. */
  async function openGoal(id: GoalId) {
    await todo.setScope({ kind: 'goal', id })
  }

  function goalSelected(id: GoalId): boolean {
    return todo.scope.kind === 'goal' && todo.scope.id === id
  }

  /**
   * What a right-click on a goal offers: where it sits and how it is going,
   * changed without opening anything.
   */
  function goalMenu(goal: Goal): MenuItem[] {
    return tidyMenu([
      {
        label: 'Open goal',
        icon: 'target',
        disabled: goalSelected(goal.id),
        run: () => openGoal(goal.id),
      },
      {
        label: 'Targets and notes…',
        icon: 'pencil',
        run: async () => {
          purpose.selected = goal.id
          await todo.setScope({ kind: 'goals' })
        },
      },
      {
        label: 'Rename…',
        icon: 'pencil',
        run: async () => {
          purpose.selected = goal.id
          await todo.setScope({ kind: 'goals' })
          await tick()
          // The rail's title is the rename field; see `GoalsPane`.
          document.querySelector<HTMLButtonElement>('.detail .titlebtn')?.click()
        },
      },
      SEP,
      { label: 'Area', icon: 'compass', items: goalAreaItems(goal) },
      { label: 'Status', icon: 'flag', items: goalStatusItems(goal) },
    ])
  }

  async function create() {
    const name = draft.trim()
    draft = ''
    creating = false
    if (!name) return
    // The id, timestamps and defaults come from the core, for the same
    // reason a journal's do: they are UUIDv7, and `crypto.randomUUID` is
    // both a different ordering and missing outside a secure context.
    await todo.newProject(name, DEFAULT_COLORS[todo.projects.length % DEFAULT_COLORS.length]!)
  }

  async function remove() {
    const p = pendingDelete
    pendingDelete = null
    if (p) await todo.removeProject(p.id)
  }

  /** The project whose name is being edited in place, if any. */
  let renaming = $state<Project | null>(null)
  let renameDraft = $state('')

  async function commitRename() {
    const p = renaming
    const name = renameDraft.trim()
    renaming = null
    if (!p || !name || name === p.name) return
    await todo.saveProject({ ...$state.snapshot(p), name })
  }

  /**
   * What a right-click on a project offers.
   *
   * Like the journal rows in the sidebar above, this used to raise the
   * delete confirmation and nothing else -- a destructive action on a
   * gesture with no menu to discover it from.
   */
  function projectMenu(p: Project): MenuItem[] {
    const open = selected({ kind: 'project', id: p.id })
    return tidyMenu([
      {
        label: 'Open project',
        icon: 'list',
        disabled: open,
        run: () => todo.setScope({ kind: 'project', id: p.id }),
      },
      {
        label: 'Add a task here',
        icon: 'plus',
        run: async () => {
          await todo.setScope({ kind: 'project', id: p.id })
          // The capture line belongs to `TodoView`, which is not an ancestor
          // of this one; reaching it by selector is what `Ctrl+F` already
          // does for the search field in `App.svelte`.
          document.querySelector<HTMLInputElement>('.quickadd .field')?.focus()
        },
      },
      SEP,
      {
        label: 'Rename…',
        icon: 'pencil',
        run: () => {
          renameDraft = p.name
          renaming = p
        },
      },
      {
        label: 'Colour',
        dot: p.color,
        items: colourItems(p.color, (color) => todo.saveProject({ ...$state.snapshot(p), color })),
      },
      {
        // The highest-value place in the whole application to set one:
        // everything under this project inherits it, so a body of work is
        // attributed once rather than task by task.
        label: 'File under…',
        icon: 'compass',
        items: purposeItems({ ...$state.snapshot(p) }.purpose, (purpose) =>
          todo.saveProject({ ...$state.snapshot(p), purpose }),
        ),
      },
      {
        label: 'Status',
        icon: 'flag',
        items: projectStatusItems(p.status, (status) =>
          todo.saveProject({ ...$state.snapshot(p), status }),
        ),
      },
      SEP,
      { label: 'Delete project…', icon: 'trash', danger: true, run: () => (pendingDelete = p) },
    ])
  }

  /** The panel itself, where there is no project under the pointer. */
  /** Recently deleted projects, tasks and time blocks, over the app. */
  let showDeleted = $state(false)

  function navMenu(): MenuItem[] {
    return tidyMenu([
      { label: 'New project', icon: 'plus', run: () => (creating = true) },
      app.supportsOverview && { label: 'New goal', icon: 'target', run: newGoal },
      app.supportsOverview && {
        label: 'All goals',
        icon: 'target',
        checked: todo.scope.kind === 'goals',
        run: () => todo.setScope({ kind: 'goals' }),
      },
      SEP,
      app.supportsOverview && {
        label: 'Edit areas in Settings',
        icon: 'compass',
        run: () => panels.openSettings('profile'),
      },
      SEP,
      { label: 'Recently deleted', icon: 'trash', run: () => (showDeleted = true) },
    ])
  }

  // Projects that are finished or archived leave the list above and wait
  // here, folded, so they can still be opened and brought back (Status ->
  // Active in the same menu) rather than vanishing.
  const finished = $derived(
    todo.projects.filter((p) => p.status === 'done' || p.status === 'archived'),
  )
  const current = $derived(todo.liveProjects.filter((p) => p.status !== 'done'))
  let showFinished = $state(false)

  const due = $derived(todo.dueTodayCount)
  const overdue = $derived(todo.stats?.overdue ?? 0)
</script>

<nav class="scroll side-nav" oncontextmenu={(e) => menu.show(e, navMenu())}>
  {#each SMART as item (item.label)}
    <button
      class="side-row"
      class:sel={selected(item.scope)}
      onclick={() => todo.setScope(item.scope)}
    >
      <span class="side-icon" class:today={item.icon === 'sun'}
        ><Symbol name={item.icon} size={16} /></span
      >
      <span class="side-text">{item.label}</span>
      {#if item.scope.kind === 'today' && due > 0}
        <span class="side-count strong" class:late={overdue > 0}>{due}</span>
      {:else if item.scope.kind === 'inbox' && todo.openCount(null) > 0}
        <span class="side-count">{todo.openCount(null)}</span>
      {:else if item.scope.kind === 'all' && todo.stats}
        <span class="side-count">{todo.stats.openTasks}</span>
      {/if}
    </button>
  {/each}

  <!-- Goals sit under the four queries and above the projects, because that
       is the order of the answers they give: what is on today, what is left
       this week, and then what any of it is for. They came from the Overview,
       which was a report on the work rather than the place it is done. -->
  {#if app.supportsOverview}
    <div class="side-head">
      <span class="eyebrow">Goals</span>
      <button
        class="side-add"
        title="Edit areas in Settings"
        aria-label="Edit areas in Settings"
        onclick={() => panels.openSettings('profile')}
      >
        <Icon name="settings" size={14} />
      </button>
      <button class="side-add" title="New goal" aria-label="New goal" onclick={newGoal}>
        <Icon name="plus" size={15} />
      </button>
    </div>
    <button class="side-row" class:sel={todo.scope.kind === 'goals'} onclick={showAllGoals}>
      <span class="side-icon"><Symbol name="target" size={16} /></span>
      <span class="side-text">All goals</span>
      {#if openGoals > 0}<span class="side-count">{openGoals}</span>{/if}
    </button>
    {#each shownGoalRows as { goal, area } (goal.id)}
      {@const measure = targets.headline(goal.id)}
      {@const words = measure ? describeProgress(measure.tracker, measure.progress) : null}
      <!-- The area's colour is set on the whole row rather than on its dot,
           because the meter in place of the dot is drawn in it too. -->
      <button
        class="side-row"
        class:sel={goalSelected(goal.id)}
        class:paused={goal.status === 'paused'}
        style:--dot={area.color}
        onclick={() => openGoal(goal.id)}
        oncontextmenu={(e) => menu.show(e, goalMenu(goal))}
        title="{area.name} · {goal.title}"
      >
        <span class="side-icon">
          {#if area.icon}{area.icon}{:else}<Symbol name="target" size={15} />{/if}
        </span>
        <span class="side-text">{goal.title}</span>
        {#if words}
          <!-- Its first target, this period: a fill in the area's colour and
               the numbers beside it, so the bar is never the only reading.
               Past a limit is the one state drawn in the danger colour, and
               it says so in the tooltip as well. -->
          <span
            class="gmeter"
            class:over={words.over}
            title="{words.line}{words.status ? ` — ${words.status}` : ''}"
          >
            <span class="gtrack"
              ><span class="gfill" style="width: {Math.min(1, words.ratio) * 100}%"></span></span
            >
            <span class="side-count">{words.short}</span>
          </span>
        {:else}
          <span class="side-dot" aria-hidden="true"></span>
        {/if}
      </button>
    {/each}
    {#if goalRows.length > shownGoalRows.length}
      <button class="side-row quiet" onclick={showAllGoals}>
        <span class="side-icon"></span>
        <span class="side-text">Show all {goalRows.length} goals</span>
      </button>
    {/if}
  {/if}

  <div class="side-head">
    <span class="eyebrow">Projects</span>
    <button
      class="side-add"
      title="New project"
      aria-label="New project"
      onclick={() => (creating = true)}
    >
      <Icon name="plus" size={15} />
    </button>
  </div>

  {#each current as p (p.id)}
    {#if renaming?.id === p.id}
      <input
        class="side-new"
        aria-label="Project name"
        bind:value={renameDraft}
        use:focusOnMount
        onblur={commitRename}
        onkeydown={(e) => {
          if (e.key === 'Enter') void commitRename()
          if (e.key === 'Escape') renaming = null
        }}
      />
    {:else}
      <button
        class="side-row"
        class:sel={selected({ kind: 'project', id: p.id })}
        class:paused={p.status === 'paused'}
        onclick={() => todo.setScope({ kind: 'project', id: p.id })}
        oncontextmenu={(e) => menu.show(e, projectMenu(p))}
        title={p.notes || p.name}
      >
        <span class="side-icon">{p.icon}</span>
        <span class="side-text">{p.name}</span>
        {#if todo.openCount(p.id) > 0}<span class="side-count">{todo.openCount(p.id)}</span>{/if}
        <span class="side-dot" style:--dot={p.color} aria-hidden="true"></span>
      </button>
    {/if}
  {/each}

  {#if finished.length > 0}
    <button
      class="side-row quiet"
      aria-expanded={showFinished}
      onclick={() => (showFinished = !showFinished)}
    >
      <span class="side-icon fold" class:open={showFinished}><Icon name="chevron" size={12} /></span
      >
      <span class="side-text">Finished</span>
      <span class="side-count">{finished.length}</span>
    </button>
    {#if showFinished}
      {#each finished as p (p.id)}
        <button
          class="side-row paused"
          class:sel={selected({ kind: 'project', id: p.id })}
          onclick={() => todo.setScope({ kind: 'project', id: p.id })}
          oncontextmenu={(e) => menu.show(e, projectMenu(p))}
          title={p.status === 'archived' ? `${p.name} (archived)` : p.notes || p.name}
        >
          <span class="side-icon">{p.icon}</span>
          <span class="side-text">{p.name}</span>
        </button>
      {/each}
    {/if}
  {/if}

  {#if current.length === 0 && finished.length === 0 && !creating}
    <p class="blank">No projects yet. Tasks go to the inbox until you make one.</p>
  {/if}

  {#if creating}
    <input
      class="side-new"
      placeholder="Project name"
      bind:value={draft}
      use:focusOnMount
      onblur={create}
      onkeydown={(e) => {
        if (e.key === 'Enter') void create()
        if (e.key === 'Escape') {
          draft = ''
          creating = false
        }
      }}
    />
  {/if}

  {#if todo.stats && todo.stats.loggedMinutes > 0}
    <div class="side-head"><span class="eyebrow">Time</span></div>
    <p class="logged">
      {Math.round(todo.stats.loggedMinutes / 60)}h logged across
      {todo.stats.blocks}
      {todo.stats.blocks === 1 ? 'block' : 'blocks'}
    </p>
  {/if}

  <button class="side-row quiet" onclick={() => (showDeleted = true)}>
    <span class="side-icon"><Icon name="trash" size={14} /></span>
    <span class="side-text">Recently deleted</span>
  </button>
</nav>

{#if showDeleted}
  <RecentlyDeleted sheet kinds={KINDS_BY_APP.todo} onclose={() => (showDeleted = false)} />
{/if}

{#if pendingDelete}
  <ConfirmDialog
    title={'Delete “' + pendingDelete.name + '”?'}
    detail="Its tasks, their subtasks and every block of time booked against them will be removed too. It goes to Recently deleted first, where it can be put back."
    confirmLabel="Delete project"
    onconfirm={remove}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

<style>
  /* The rows, headings, counts and the new-project field are the shared
     sidebar's -- see "Sidebars" in app.css. Deliberately: every app shares
     the one sidebar, and a row that changed height when you switched would
     read as two applications rather than one. What is the todo app's own:
     the sun's colour, an overdue count, a goal's meter, a paused row and
     the time tally at the foot. */

  .side-icon.today {
    color: var(--star);
  }
  /* Something has already slipped, which is worth a colour -- and the
     danger colour wins over the accent the badge would otherwise wear, open
     or not. */
  .side-count.strong.late {
    background: color-mix(in oklab, var(--danger) 14%, transparent);
    color: var(--danger);
  }
  /* A paused project or goal is still there, just not shouting. */
  .side-row.paused .side-text {
    opacity: 0.6;
  }

  .side-row.quiet .side-text {
    color: var(--fg-subtle);
  }

  /* The chevron turns down when the Finished group is open. */
  .side-icon.fold {
    rotate: -90deg;
    transition: rotate var(--fast) var(--ease);
  }
  .side-icon.fold.open {
    rotate: 0deg;
  }

  .gmeter {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex: none;
  }
  /* The track is a lighter step of the fill's own hue, as in `Meter`, so the
     state reads across the whole bar. */
  .gtrack {
    position: relative;
    width: 28px;
    height: 4px;
    border-radius: 2px;
    background: color-mix(in oklab, var(--dot) 22%, transparent);
    overflow: hidden;
  }
  .gfill {
    display: block;
    height: 100%;
    border-radius: 2px;
    background: var(--dot);
  }
  .gmeter.over .gfill {
    background: var(--danger);
  }
  .gmeter.over .gtrack {
    background: color-mix(in oklab, var(--danger) 22%, transparent);
  }

  /* Set in by the rows' own padding, so the lines start where the rows'
     icons do. */
  .blank {
    padding: var(--sp-2) var(--sp-3);
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-faint);
  }
  .logged {
    padding: 0 var(--sp-3);
    font-size: var(--text-sm);
    color: var(--fg-faint);
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */
  :global([data-phone]) .side-new {
    height: 44px;
  }
</style>
