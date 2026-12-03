// State for the todo app.
//
// A sibling of `state.svelte.ts` rather than more of it: the two apps share
// a vault and a lock, and nothing else. Keeping them apart is what will let
// the calendar be a third file instead of a third of one very large one.
//
// The rule this file is built around: **the task list is the truth, and it
// is edited in place.** A detail panel that held its own copy would mean
// reconciling two versions of the same task on every keystroke; instead the
// panel mutates the object already in `tasks`, the list re-renders from the
// same object, and a debounced write puts it on disk.

import { api } from './api'
import { Autosave } from './autosave'
import { seen, type Showing } from './onscreen'
import { purpose } from './purpose.svelte'
import { targets } from './targets.svelte'
import { notify } from './notify.svelte'
import { pref } from './prefs'
import { proposals, recordAs } from './proposals.svelte'
import { app, handle } from './state.svelte'
import { debounce } from './store/debounce'
import { FocusRequest } from './store/focus-request'
import { latest } from './store/latest'
import { optimisticPatch } from './store/optimistic-patch'
import { optimisticRemove } from './store/optimistic-remove'
import { guardedRefresh } from './store/refresh'
import { addDays, blockKindFor, todayIso } from './time'
import { parseQuickAdd } from './quickadd'
import {
  ORDER_STEP,
  byManualOrder,
  daysLate,
  drawnAtTop,
  moveCard,
  numberOrder,
  planDrop,
  proposalBelongsInScope,
  sectionKeyOf,
  sectionPatch,
  type GroupBy,
  type ProposalScope,
  type Zone,
} from './tasklist'
import type {
  GoalId,
  Priority,
  Project,
  ProjectId,
  Purpose,
  Proposal,
  ProposalId,
  TagCount,
  Task,
  TaskId,
  TaskQuery,
  TaskStats,
  TaskStatus,
  TimeBlock,
} from './types'
import { PRIORITIES, TASK_STATUSES, isOpen, priorityRank } from './types'

/** How far ahead "Upcoming" looks. */
export const UPCOMING_DAYS = 14

/**
 * Idle delay before a keystroke in the filter box becomes a query.
 *
 * A shade longer than the journal's search debounce because this one is
 * heavier -- filtering matches against sealed titles and notes, so it is a
 * decrypt pass rather than an index lookup.
 */
const FILTER_MS = 160

/** What the sidebar has selected. */
export type Scope =
  | { kind: 'today' }
  | { kind: 'upcoming' }
  | { kind: 'inbox' }
  | { kind: 'all' }
  | { kind: 'project'; id: ProjectId }
  /**
   * Goals, grouped under the areas they belong to.
   *
   * The odd one out: it selects no tasks at all, and the pane it opens is
   * not a task list. It is here rather than in its own app because a goal is
   * the thing tasks are *for* -- it lived in the Overview, three panes away
   * from the work that makes it happen, and moving something under a goal
   * meant remembering the goal's name in another app. `refresh` skips the
   * task query for this scope entirely; see `query`.
   */
  | { kind: 'goals' }
  /**
   * One goal, and the projects filed under it.
   *
   * What a project is to its tasks, a goal is to its projects: picking one
   * in the sidebar lists the work it is for, and a project picked from that
   * list opens its own tasks. Like `goals`, it selects no tasks itself.
   */
  | { kind: 'goal'; id: GoalId }

export type View = 'list' | 'board'
export type { GroupBy }

const viewPref = pref<View | null>(
  'jatayu.todo.view',
  (raw) => (raw === 'list' || raw === 'board' ? raw : null),
  null,
)

const GROUP_BYS: GroupBy[] = ['due', 'status', 'priority', 'purpose', 'none']

// How the list is grouped, kept like the view: the next visit opens the way
// this one was left.
const groupPref = pref<GroupBy | null>(
  'jatayu.todo.group',
  (raw) => (GROUP_BYS.includes(raw as GroupBy) ? (raw as GroupBy) : null),
  null,
)

/**
 * The ways the list can be grouped, as the header select and the list's own
 * menu offer them: one list for both. Goal or area appears only where there
 * is somewhere to file things -- a grouping whose every row said "No goal or
 * area" would teach people the feature does not work.
 */
export function groupChoices(purposeEnabled: boolean): { id: GroupBy; label: string }[] {
  return [
    { id: 'due', label: 'Due date' },
    { id: 'status', label: 'Status' },
    { id: 'priority', label: 'Priority' },
    ...(purposeEnabled ? [{ id: 'purpose' as const, label: 'Goal or area' }] : []),
    { id: 'none', label: 'Nothing' },
  ]
}

/**
 * The status filter, as the filter bar offers it.
 *
 * `open` first and by default, because a todo list is about what is left --
 * but the rest of the statuses are here as their own chips rather than
 * hidden behind one "show finished" switch. Somebody looking for the thing
 * they cancelled last week, or for everything that is blocked, was
 * previously reduced to turning finished work back on and reading past it.
 *
 * The same shape as the library's `FILTERS`, deliberately: two apps with a
 * row of status chips over a list should not have two ideas of what such a
 * row is.
 */
export const TASK_FILTERS = ['open', 'all', ...TASK_STATUSES] as const
export type TaskFilter = (typeof TASK_FILTERS)[number]

/** The statuses a filter selects. Empty means "do not filter". */
export function statusesFor(filter: TaskFilter): TaskStatus[] {
  if (filter === 'all') return []
  if (filter === 'open') return TASK_STATUSES.filter(isOpen)
  return [filter]
}

/** What a filter chip says. The statuses use their own words elsewhere. */
export const FILTER_LABELS: Record<TaskFilter, string> = {
  open: 'Open',
  all: 'All',
  backlog: 'Backlog',
  todo: 'To do',
  doing: 'Doing',
  blocked: 'Blocked',
  done: 'Done',
  cancelled: 'Cancelled',
}

/** A task and the subtasks hanging off it. What the list view draws. */
export interface TaskNode {
  task: Task
  children: TaskNode[]
}

class TodoState {
  projects = $state<Project[]>([])
  /** Every task in scope, at every level. The tree is derived from it. */
  tasks = $state<Task[]>([])
  scope = $state<Scope>({ kind: 'today' })
  view = $state<View>('list')
  groupBy = $state<GroupBy>('due')
  /** Which statuses the list shows. Open work by default. */
  statusFilter = $state<TaskFilter>('open')
  /** One priority, or every priority. */
  priorityFilter = $state<Priority | null>(null)
  /** One tag, or every tag. */
  tagFilter = $state<string | null>(null)
  /** Free-text filter over titles, notes and tags. */
  filter = $state('')

  selectedTask = $state<TaskId | null>(null)
  /**
   * The task whose due date the "Custom date…" menu item is choosing, while
   * its picker is open. State here, not in a row: a menu item's `run` has no
   * component to open anything in, and `TodoView` draws the picker once for
   * the list, the board and the detail pane alike.
   */
  wantsDue = $state<TaskId | null>(null)
  /**
   * The pending task proposal open in the detail pane, by id -- not the
   * `Proposal` itself, so that accepting or declining it *anywhere* (a ghost
   * row's own buttons, the Assistant app's Proposals list, another window)
   * closes this pane too, the moment it drops out of `proposals.pending`,
   * rather than leaving it open over a proposal that no longer exists to
   * answer. The two are mutually exclusive with a real task -- opening one
   * closes the other -- because the pane is one rail, not two.
   */
  #selectedProposalId = $state<ProposalId | null>(null)
  /** Time booked against the open task. Loaded when it is opened. */
  detailBlocks = $state<TimeBlock[]>([])
  /**
   * Subtasks that have been *folded away*. Everything else is open.
   *
   * Stored as the exception rather than as the rule, which is the whole of
   * how the default was changed. A task with steps under it is a task whose
   * steps are the interesting part -- they are what is left to do, and the
   * parent is only their heading -- so a list that hides them behind a
   * disclosure is a list that has hidden the work. It cost a click per row
   * to find out what was actually outstanding, every time the app opened.
   */
  #collapsed = $state<Set<TaskId>>(new Set())

  stats = $state<TaskStats | null>(null)
  tags = $state<TagCount[]>([])
  loading = $state(false)
  saving = $state(false)

  /** Tasks edited since the last write, and the timer that writes them. */
  #saves = new Autosave<TaskId>((ids) => this.#writeTasks(ids))
  /** `patch`'s assign-stamp-queue, once. See `store/optimistic-patch.ts`. */
  #patcher = optimisticPatch<TaskId, Task>((id) => this.tasks.find((t) => t.id === id), this.#saves)
  /**
   * Tasks on screen whose first save has not landed, each with that save,
   * answering whether it went. `add` draws the row as soon as it has an id,
   * and anything else that writes about the task waits on this, so an edit
   * or a delete can never reach the vault ahead of the write that creates it.
   */
  #creating = new Map<TaskId, Promise<boolean>>()
  #started = false
  /** Which load is the current one. See `refresh`. */
  #generation = latest()
  /** Pending keystroke-debounce for the filter box. See `setFilter`. */
  #filterDebounce = debounce(() => void this.refresh(), FILTER_MS)

  /**
   * How to put the cursor in the capture line, registered by the view.
   *
   * The same shape as the editor's `bindBody` in the app store, and for the
   * same reason: the input belongs to a component, but the things that want
   * to type into it -- Ctrl/Cmd N, and now the tray -- do not have a
   * reference to that component and should not have to be handed one down
   * through the view tree.
   */
  #capture = new FocusRequest()

  constructor() {
    // A lock must leave nothing decrypted behind in here either.
    app.onLock(() => this.reset())
    // ...and must not throw away what the reset is about to drop.
    app.onFlush(() => this.flush())
    // This window's own accept does not come back as a change event -- see
    // `proposals.svelte.ts` -- so the store that just gained a row tells
    // itself to reload.
    proposals.onAccepted('task', () => this.refresh())
  }

  /** Register (or with `null`, retire) the capture line's focus. */
  bindCapture(fn: (() => void) | null) {
    this.#capture.bind(fn)
  }

  /** Put the cursor in the capture line, now or as soon as there is one. */
  focusCapture() {
    this.#capture.request()
  }

  reset() {
    this.#saves.cancel()
    this.#filterDebounce.cancel()
    this.#capture.forget()
    // Nothing loaded after a lock may land: the vault is shut and the rows
    // it would put on screen are the ones this reset exists to drop.
    this.#generation.next()
    this.projects = []
    this.tasks = []
    this.detailBlocks = []
    this.selectedTask = null
    this.wantsDue = null
    this.#selectedProposalId = null
    this.#collapsed = new Set()
    this.stats = null
    this.tags = []
    this.#creating.clear()
    this.#started = false
  }

  // ── loading ──────────────────────────────────────────────────────────

  /** First entry into the todo app after an unlock. */
  async start() {
    if (this.#started) return
    this.#started = true
    const view = viewPref.get()
    if (view) this.view = view
    const group = groupPref.get()
    if (group) this.groupBy = group
    // The proposals store is loaded once, after unlock, by whichever app
    // opens first -- WP5's wiring does this too, but idempotently, so it is
    // safe to ask again here rather than hope the todo app is never first.
    // Beside the list rather than ahead of it: the ghost rows read it as it
    // lands, and the list has no reason to wait for them.
    await Promise.all([proposals.loaded ? null : proposals.refresh(), this.refresh()])
  }

  /**
   * Re-read everything the todo app draws for the current scope and filter.
   *
   * Numbered, because these overlap: a scope change and a filter keystroke
   * are two queries in the air at once, and the backend is under no
   * obligation to answer the older one last. Only the newest load is allowed
   * to land, so the list can never end up showing the results of a filter
   * that has already been typed past.
   */
  async refresh() {
    if (!app.supportsTasks) return
    await guardedRefresh(
      this.#generation,
      async (isCurrent) => {
        const [projects, tasks, stats, tags] = await Promise.all([
          api.projects(),
          this.showingTasks ? api.tasks(this.query()) : Promise.resolve([]),
          api.taskStats(),
          api.taskTags(),
        ])
        if (!isCurrent()) return
        this.projects = projects
        // A task still being created is not in the answer yet: it stays until
        // its save lands, or fails and takes it off.
        const unsaved = this.#unsavedBesides(tasks)
        const all = unsaved.length > 0 ? [...tasks, ...unsaved] : tasks
        this.tasks = all
        this.stats = stats
        this.tags = tags
        // A selection that has scrolled out of scope is not a selection.
        if (this.selectedTask && !all.some((t) => t.id === this.selectedTask)) {
          this.selectedTask = null
          this.detailBlocks = []
        }
      },
      { setLoading: (v) => (this.loading = v), onError: (e) => handle(e) },
    )
  }

  /**
   * The backend query for the current scope.
   *
   * Note what is *not* here: any filter on status. Hiding finished work is a
   * property of the view, applied in `visible` below, and it has to be --
   * otherwise a card reading "1/3 subtasks done" would have to say "0/2",
   * because the done one was never loaded to be counted. Loading everything
   * in scope and cutting it here also makes the Done toggle instant instead
   * of a round trip.
   */
  query(): TaskQuery {
    const today = todayIso()
    const base: TaskQuery = {
      // Sorting is done here rather than in the view so that paging and
      // grouping see the same order the backend chose.
      sort: this.effectiveView === 'board' ? 'manual' : 'dueAsc',
      text: this.filter.trim(),
      limit: 2000,
    }

    switch (this.scope.kind) {
      case 'today':
        // Overdue as well as due: something that slipped yesterday is more
        // today's problem than today's own work is.
        return { ...base, dueTo: today }
      case 'upcoming':
        return { ...base, dueFrom: today, dueTo: addDays(today, UPCOMING_DAYS) }
      case 'inbox':
        return { ...base, project: { scope: 'inbox' } }
      case 'project':
        return { ...base, project: { scope: 'project', id: this.scope.id } }
      case 'all':
        return base
      case 'goals':
      case 'goal':
        // Nothing. Neither goal pane draws a task list, and asking for two
        // thousand tasks to throw them away would be a query per switch to
        // a pane that never reads the answer.
        return { ...base, limit: 0 }
    }
  }

  async setScope(scope: Scope) {
    await this.flush()
    this.scope = scope
    this.selectedTask = null
    this.detailBlocks = []
    // A board only makes sense where cards have somewhere to sit -- see
    // `effectiveView`. `view` is left as the person chose it, so going
    // through Today and back to a project returns to the board.
    // The goals pane reads areas, goals and what has happened against each.
    // Loaded on the way in rather than by the component, so that arriving
    // from a widget with a goal already selected does not draw an empty
    // rail for a frame.
    if (scope.kind === 'goals') {
      await purpose.load()
      await Promise.all([purpose.refreshActivity(), targets.refresh()])
    }
    // One goal's pane draws its name, its area and the projects under it --
    // nothing of what has happened against every goal, which is a round
    // trip per goal and not worth making for a page that never reads it.
    if (scope.kind === 'goal') await purpose.load()
    await this.refresh()
  }

  /** Is the pane the list of every goal? */
  get showingGoals(): boolean {
    return this.scope.kind === 'goals'
  }

  /** The goal whose projects the pane is listing, if it is listing any. */
  get goal(): GoalId | null {
    return this.scope.kind === 'goal' ? this.scope.id : null
  }

  /** Is the pane a list of tasks at all? Neither goal pane is. */
  get showingTasks(): boolean {
    return this.scope.kind !== 'goals' && this.scope.kind !== 'goal'
  }

  /** Can this scope be shown as a board? */
  get boardable(): boolean {
    return this.scope.kind === 'project' || this.scope.kind === 'inbox' || this.scope.kind === 'all'
  }

  /**
   * The view actually drawn: the person's choice, except where the scope
   * cannot be a board. The smart lists are date queries, and dragging a card
   * between columns in one would silently change a status the list was not
   * filtered on. Kept apart from `view` so the choice survives a visit there.
   */
  get effectiveView(): View {
    return this.boardable ? this.view : 'list'
  }

  setGroupBy(groupBy: GroupBy) {
    this.groupBy = groupBy
    groupPref.set(groupBy)
  }

  setView(view: View) {
    this.view = view
    viewPref.set(view)
    void this.refresh()
  }

  /**
   * Filter the list by free text. Debounced, like the journal's search and
   * the library's.
   *
   * It was not, and a filter keystroke is not a cheap thing to repeat: each
   * one is four backend calls, one of which decrypts every task in scope to
   * match against its title and notes. Typing six characters fired that
   * twenty-four times and drew the list from whichever answer arrived last.
   */
  setFilter(text: string) {
    this.filter = text
    this.#filterDebounce.call()
  }

  // ── the task tree ────────────────────────────────────────────────────

  /**
   * The tasks the list should draw: everything in scope that the filter bar
   * has not narrowed away.
   *
   * Applied here rather than in the query, and that is not an accident --
   * see `query` for the argument. `tasks` stays complete behind this, which
   * is what keeps a card reading "1/3 subtasks done" honest while the list
   * is showing one of them, and what makes every chip in the bar instant
   * rather than a round trip.
   */
  get visible(): Task[] {
    const statuses = statusesFor(this.statusFilter)
    return this.tasks.filter(
      (t) =>
        (statuses.length === 0 || statuses.includes(t.status)) &&
        (this.priorityFilter === null || t.priority === this.priorityFilter) &&
        (this.tagFilter === null || t.tags.includes(this.tagFilter)),
    )
  }

  /** How many tasks in scope each status chip would show. */
  countFor(filter: TaskFilter): number {
    const statuses = statusesFor(filter)
    if (statuses.length === 0) return this.tasks.length
    return this.tasks.filter((t) => statuses.includes(t.status)).length
  }

  setStatusFilter(filter: TaskFilter) {
    this.statusFilter = filter
  }

  /** Is anything beyond the default narrowing the list? What "Clear" offers. */
  get narrowed(): boolean {
    return (
      this.statusFilter !== 'open' ||
      this.priorityFilter !== null ||
      this.tagFilter !== null ||
      this.filter.trim() !== ''
    )
  }

  clearFilters() {
    this.statusFilter = 'open'
    this.priorityFilter = null
    this.tagFilter = null
    if (this.filter) this.setFilter('')
  }

  /** The priorities worth offering: the ones actually in use, most first. */
  get usedPriorities(): Priority[] {
    return PRIORITIES.filter((p) => p !== 'none' && this.tasks.some((t) => t.priority === p))
      .slice()
      .sort((a, b) => priorityRank(b) - priorityRank(a))
  }

  /**
   * Top-level tasks in scope, each with its loaded subtasks nested, in manual
   * order -- the board's order, and whatever the list was dragged into.
   */
  get tree(): TaskNode[] {
    const rows = byManualOrder(this.visible)
    const byParent = new Map<TaskId, Task[]>()
    const drawn = this.#drawn()
    const roots: Task[] = []
    for (const task of rows) {
      // A subtask whose parent is not drawn -- a smart list showing one step
      // of a bigger job, or a filter hiding the job -- is drawn at the top
      // level rather than vanishing under a parent that is not there.
      if (drawnAtTop(task, drawn)) {
        roots.push(task)
      } else {
        const kids = byParent.get(task.parentId!) ?? []
        kids.push(task)
        byParent.set(task.parentId!, kids)
      }
    }
    const node = (task: Task): TaskNode => ({
      task,
      children: (byParent.get(task.id) ?? []).map(node),
    })
    // Deadlines first in the lists where they are about to arrive, each in
    // its own section and in manual order among themselves. The sort is
    // stable, so everything else keeps the order it was dragged into.
    if (this.#deadlinesFirst) {
      roots.sort((a, b) => Number(this.isFixed(b)) - Number(this.isFixed(a)))
    }
    return roots.map(node)
  }

  /** Subtask progress for a card or row: `[done, total]`. */
  progressOf(id: TaskId): [number, number] {
    const kids = this.tasks.filter((t) => t.parentId === id)
    return [kids.filter((k) => k.status === 'done').length, kids.length]
  }

  /** The task the detail panel is showing, straight out of the list. */
  get detail(): Task | null {
    return this.tasks.find((t) => t.id === this.selectedTask) ?? null
  }

  projectOf(id: ProjectId | null | undefined): Project | null {
    return this.projects.find((p) => p.id === id) ?? null
  }

  /**
   * Open tasks in a project, counted over the whole vault by the backend.
   *
   * `null` asks for the inbox. Counting the loaded rows instead would report
   * whatever happens to be on screen, which in a smart list is nearly always
   * the wrong number.
   */
  openCount(id: ProjectId | null): number {
    return this.stats?.openByProject.find((c) => (c.projectId ?? null) === id)?.open ?? 0
  }

  /**
   * Move a task to another project, taking its subtasks with it.
   *
   * A subtask left behind in the old project is a step of a job that is no
   * longer there, and it would be swept away with that project's tasks the
   * next time it was deleted -- silently, since its parent would survive.
   */
  setProject(id: TaskId, projectId: ProjectId | null) {
    for (const descendant of this.#subtree(id)) {
      this.patch(descendant, { projectId })
    }
  }

  get project(): Project | null {
    return this.scope.kind === 'project' ? this.projectOf(this.scope.id) : null
  }

  /** The accent for the current scope. */
  get accent(): string {
    return this.project?.color ?? 'var(--accent)'
  }

  /**
   * What is on screen, for the assistant -- see `onscreen.ts`.
   *
   * The goals pane is part of this app but holds no tasks, so it answers
   * with the goal whose rail is open instead. Everything that narrows the
   * list is said, because "these" means the tasks somebody can see: the
   * smart list, a status other than the default, a priority, a tag.
   */
  get showing(): Showing {
    if (this.showingGoals) {
      const goal = purpose.goal(purpose.selected)
      return {
        view: 'goals, grouped by area',
        open: seen('goal', goal?.id, goal?.title ?? ''),
      }
    }
    if (this.scope.kind === 'goal') {
      const goal = purpose.goal(this.scope.id)
      return {
        view: 'the projects filed under a goal',
        within: seen('goal', goal?.id, goal?.title ?? ''),
      }
    }
    const scope: Record<Exclude<Scope['kind'], 'project' | 'goals' | 'goal'>, string> = {
      today: 'Today',
      upcoming: 'Upcoming',
      inbox: 'the inbox, tasks in no project',
      all: 'all tasks',
    }
    const view = [
      this.scope.kind === 'project' || this.scope.kind === 'goals' ? null : scope[this.scope.kind],
      this.statusFilter === 'open' ? null : `status ${FILTER_LABELS[this.statusFilter]}`,
      this.priorityFilter ? `${this.priorityFilter} priority` : null,
      this.tagFilter ? `tagged ${this.tagFilter}` : null,
      this.view === 'board' && this.boardable ? 'as a board' : null,
    ].filter(Boolean)
    const project = this.project
    const task = this.detail
    return {
      view: view.length > 0 ? view.join(', ') : null,
      within: seen('project', project?.id, project?.name ?? ''),
      open: seen('task', task?.id, task?.title ?? ''),
      query: this.filter,
    }
  }

  /** Are this task's subtasks showing? They are, unless they were folded. */
  isExpanded(id: TaskId): boolean {
    return !this.#collapsed.has(id)
  }

  toggleExpanded(id: TaskId) {
    // Reassigned rather than mutated: a `Set` is not deeply reactive, so the
    // views watching it need a new reference to notice.
    const next = new Set(this.#collapsed)
    if (!next.delete(id)) next.add(id)
    this.#collapsed = next
  }

  // ── writing ──────────────────────────────────────────────────────────

  /**
   * Apply `changes` to a task and queue the write.
   *
   * Mutating in place is what keeps the list, the board and the detail panel
   * showing the same thing without a reconciliation pass.
   */
  patch(id: TaskId, changes: Partial<Task>, opts: { confirmed?: boolean } = {}) {
    // A deadline nobody can move is moved only by the person, in the task's
    // own panel, after being asked: that passes `confirmed`. Anything else
    // that reaches for the date -- a drag, a menu, a bulk move -- is refused
    // here, whichever door it came in by.
    if (!opts.confirmed && this.movesDeadline(id, changes)) {
      this.#refuseMove()
      return
    }
    this.#patcher.patch(id, changes)
    // Re-filing a task moves whatever time it holds from one goal to
    // another, and a goal's time target is read off exactly that. Written
    // first, so the meter reads the new filing rather than the old one.
    if ('purpose' in changes) void this.flush().then(() => targets.refresh())
  }

  /** Is this task a deadline nobody can move, and still open? */
  isFixed(task: Task): boolean {
    return !!task.timeSensitive && !!task.dueDate && isOpen(task.status)
  }

  /** Would `changes` give this time-sensitive task another day or hour? */
  movesDeadline(id: TaskId, changes: Partial<Task>): boolean {
    const task = this.tasks.find((t) => t.id === id)
    if (!task || !task.timeSensitive) return false
    // Turning the flag off in the same breath is the panel's confirmed edit.
    if (changes.timeSensitive === false) return false
    return (
      ('dueDate' in changes && (changes.dueDate ?? null) !== (task.dueDate ?? null)) ||
      ('dueTime' in changes && (changes.dueTime ?? null) !== (task.dueTime ?? null))
    )
  }

  #refuseMove() {
    notify.info('That deadline cannot be moved', {
      body: 'It is time-sensitive. Open the task to change its date.',
      reach: 'app',
      key: 'todo.fixed-deadline',
    })
  }

  /**
   * Mark a task as a deadline nobody can move, or take the mark off.
   *
   * Needs a date to hold to: the service refuses one without, so it is not
   * asked. Taking the mark off is always allowed -- the date stays, and so
   * does the reminder, now an ordinary one.
   */
  setTimeSensitive(id: TaskId, on: boolean) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return
    if (on && !task.dueDate) return
    if ((task.timeSensitive ?? false) === on) return
    // Stamped as nudged as it is turned on: a deadline marked with two days
    // to go has been seen by the person, and the sweep need not send the
    // reminder for a point already behind it.
    this.patch(
      id,
      on ? { timeSensitive: true, nudgedAt: new Date().toISOString() } : { timeSensitive: false },
    )
  }

  /**
   * Answer a filing suggestion for a task: make the goal or area it asked
   * about (`accept`), or leave it be. The service files the task under it when
   * it is made, so the list is read again rather than patched by hand.
   */
  async answerFiling(id: TaskId, accept: boolean): Promise<boolean> {
    try {
      // Written first: the service answers about the task as saved.
      await this.flush()
      await api.answerFiling({ record: { kind: 'task', id }, accept })
      await Promise.all([this.refresh(), accept ? purpose.load(true) : null])
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  /** Put a filed task back in the inbox. Not filed again: `filed` stays as it is. */
  unfile(id: TaskId) {
    const task = this.tasks.find((t) => t.id === id)
    const outcome = task?.filed?.outcome
    if (!task || outcome?.type !== 'filed') return
    // Only what filing set: a goal chosen by hand beside a filed project stays.
    if (outcome.into.kind === 'project' || outcome.into.kind === 'newProject') {
      this.setProject(id, null)
      // A project made for this task, now with nothing in it, is not left
      // open in the sidebar.
      const made = outcome.into.kind === 'newProject' ? this.projectOf(outcome.into.id) : null
      if (
        made &&
        made.status !== 'archived' &&
        !this.tasks.some((t) => t.id !== id && t.projectId === made.id) &&
        this.openCount(made.id) - (isOpen(task.status) ? 1 : 0) <= 0
      ) {
        void this.saveProject({ ...made, status: 'archived' })
      }
    } else {
      this.patch(id, { purpose: null })
    }
  }

  /** Write every pending edit now. Safe when nothing is dirty. */
  flush(): Promise<void> {
    return this.#saves.flush()
  }

  /** Rows drawn ahead of their save that `tasks`, a fresh answer, does not have yet. */
  #unsavedBesides(tasks: Task[]): Task[] {
    if (this.#creating.size === 0) return []
    const answered = new Set(tasks.map((t) => t.id))
    return this.tasks.filter((t) => this.#creating.has(t.id) && !answered.has(t.id))
  }

  /** The save that creates `id`, if it has not landed yet; else nothing to wait for. */
  #created(id: TaskId | null | undefined): Promise<boolean> | undefined {
    return id ? this.#creating.get(id) : undefined
  }

  /** One write for however many tasks were edited. */
  async #writeTasks(ids: ReadonlySet<TaskId>) {
    // After any create still in the air: an edit to a row drawn before its
    // save landed must not arrive first. One that failed has left the list.
    if (this.#creating.size > 0) {
      const inFlight = [...ids].flatMap((id) => this.#created(id) ?? [])
      await Promise.all(inFlight)
    }
    const pending = this.tasks.filter((t) => ids.has(t.id))
    if (pending.length === 0) return
    this.saving = true
    try {
      await api.saveTasks($state.snapshot(pending))
      // Ticking something off has to move the sidebar counts with it.
      void this.refreshStats()
    } catch (e) {
      await handle(e)
      // Report it *and* rethrow. `Autosave` reads the rejection as "these
      // are still unwritten" and puts them back in the dirty set; swallowing
      // it here would leave the edits in memory only, with nothing left to
      // write them.
      throw e
    } finally {
      this.saving = false
    }
  }

  /**
   * Move a task to `status`, keeping `completedAt` honest.
   *
   * The same rule the core enforces, applied here too so the row updates the
   * instant it is clicked rather than after a round trip.
   */
  setStatus(id: TaskId, status: TaskStatus) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return
    this.patch(id, {
      status,
      completedAt: status === 'done' ? (task.completedAt ?? new Date().toISOString()) : null,
    })
  }

  /** Tick or untick. What the checkbox does. */
  toggleDone(id: TaskId) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return
    this.setStatus(id, task.status === 'done' ? 'todo' : 'done')
  }

  /**
   * Tick or untick a task another page read for itself -- the Overview's
   * "Tasks for today" -- and answer the task as written, or `null` if the
   * write did not go.
   *
   * `toggleDone` when the task is in this store's scope, so the list here
   * and the card there move from one mutation, and the write goes through
   * the same queue every other edit does (flushed at once: the caller wants
   * to know it landed). When it is not -- the todo app not opened since the
   * unlock, or opened on a project this task is not in -- the same change
   * `setStatus` makes, stamped the way `optimisticPatch` stamps one, and
   * written directly: there is no row here to patch, and adopting the task
   * into `tasks` would draw it in whatever list happened to be open.
   */
  async toggleDoneOf(task: Task): Promise<Task | null> {
    if (this.tasks.some((t) => t.id === task.id)) {
      this.toggleDone(task.id)
      try {
        await this.flush()
      } catch {
        // `#writeTasks` has already reported it, and the queue kept it.
        return null
      }
      const written = this.tasks.find((t) => t.id === task.id)
      return written ? $state.snapshot(written) : null
    }
    try {
      // Read again rather than written back from the copy the card holds:
      // that copy is as old as the page, and the task may have been edited
      // since -- in another window, or by the assistant -- and saving it
      // whole would quietly undo those edits. The direction is still the
      // card's -- a tick on an open row means done, even if it was ticked
      // somewhere else meanwhile.
      const status: TaskStatus = task.status === 'done' ? 'todo' : 'done'
      const current = await api.task(task.id)
      const now = new Date().toISOString()
      const next: Task = {
        ...current,
        status,
        completedAt: status === 'done' ? (current.completedAt ?? now) : null,
        updatedAt: now,
      }
      await api.saveTask(next)
      void this.refreshStats()
      return next
    } catch (e) {
      await handle(e)
      return null
    }
  }

  // ── capture ──────────────────────────────────────────────────────────

  /**
   * Add a task from a quick-add line.
   *
   * Returns the new task so the caller can keep focus and go straight into
   * the next one, which is the entire point of the input this comes from.
   */
  /**
   * A task made from something in another app -- a mail's subject, an
   * event's title -- kept exactly as written and put in the inbox with no
   * date. Not `add`: that reads `#`, `!` and `@` in the line as tags, a
   * priority and a date, which in somebody else's subject they are not, and
   * files the task under whatever project or list Todo last showed, due today
   * when that was Today. The list is refreshed rather than added to, so a
   * project left open in Todo does not show an inbox task until it reloads.
   */
  async addFrom(title: string): Promise<Task | null> {
    const clean = title.trim()
    if (!clean) return null
    try {
      const task = await api.newTask({ projectId: null, parentId: null, status: null })
      task.title = clean
      task.sortOrder = this.#nextSortOrder(null)
      await api.saveTask($state.snapshot(task))
      void this.refresh()
      void this.refreshStats()
      return task
    } catch (e) {
      await handle(e)
      return null
    }
  }

  async add(
    line: string,
    opts: { parentId?: TaskId; status?: TaskStatus } = {},
  ): Promise<Task | null> {
    const parsed = parseQuickAdd(line)
    if (!parsed.title) return null

    // Where a new task lands: inside the project being viewed, or -- in a
    // smart list, where there is no project to speak of -- the inbox.
    const parent = opts.parentId ? this.tasks.find((t) => t.id === opts.parentId) : null
    const projectId = parent?.projectId ?? (this.scope.kind === 'project' ? this.scope.id : null)

    /** The row put on screen ahead of its save, once there is one. */
    let drawn: TaskId | null = null
    try {
      const task = await api.newTask({
        projectId,
        parentId: opts.parentId ?? null,
        status: opts.status ?? parsed.status ?? null,
      })
      task.title = parsed.title
      task.tags = parsed.tags
      task.priority = parsed.priority
      task.estimateMinutes = parsed.estimateMinutes
      task.dueTime = parsed.dueTime
      task.dueDate = parsed.dueDate ?? this.defaultDueDate()
      // Only ever with a date from the line itself: see `parseQuickAdd`.
      if (parsed.timeSensitive && task.dueDate) {
        task.timeSensitive = true
        task.nudgedAt = new Date().toISOString()
      }
      // New work goes to the end of whatever it is joining, not the top: a
      // list that reorders itself as you fill it in is impossible to type
      // into.
      task.sortOrder = this.#nextSortOrder(opts.parentId ?? null)

      // A step under a task whose own save is still in the air goes after it,
      // and nowhere if that was refused, which has been said already.
      if ((await this.#created(opts.parentId)) === false) return null
      let refused: unknown = null
      const created = api.saveTask($state.snapshot(task)).then(
        () => true,
        (e: unknown) => {
          // Off the screen before anything waiting on the create runs, so an
          // edit's write cannot bring it back.
          this.#dropUnsaved(task.id)
          refused = e
          return false
        },
      )
      this.#creating.set(task.id, created)
      drawn = task.id
      // Show it immediately rather than after the save's round trip, and
      // leave it there until the next refresh even if it does not match the
      // current filter -- adding a task in "Upcoming" and watching it
      // disappear because it has no date reads as a failure, where a list
      // that is briefly broader than its query does not. Answered only once
      // the save has landed, so what the caller does next is about a task
      // that exists.
      this.tasks = [...this.tasks, task]
      if (!(await created)) {
        await handle(refused)
        return null
      }
      void this.refreshStats()
      void this.refreshTags()
      return task
    } catch (e) {
      await handle(e)
      return null
    } finally {
      if (drawn) this.#creating.delete(drawn)
    }
  }

  /** Take back a row whose create failed, and anything that was hanging off it. */
  #dropUnsaved(id: TaskId) {
    const doomed = this.#subtree(id)
    this.tasks = this.tasks.filter((t) => !doomed.has(t.id))
    for (const gone of doomed) this.#saves.forget(gone)
    if (doomed.has(this.selectedTask ?? '')) {
      this.selectedTask = null
      this.detailBlocks = []
    }
  }

  /**
   * The due date a task should get when the line did not say.
   *
   * Only the Today list infers one. Adding to "Today" and having it land in
   * a list you are not looking at is the single most annoying thing a todo
   * app can do.
   */
  private defaultDueDate(): string | null {
    return this.scope.kind === 'today' ? todayIso() : null
  }

  /**
   * After every task it joins, whatever their status: the end of the list,
   * and so the end of whichever board column it lands in too.
   */
  #nextSortOrder(parentId: TaskId | null): number {
    const siblings = this.tasks.filter((t) => (t.parentId ?? null) === parentId)
    if (siblings.length === 0) return 0
    return Math.max(...siblings.map((t) => t.sortOrder)) + ORDER_STEP
  }

  async remove(id: TaskId) {
    await optimisticRemove({
      // Drop it locally first: the subtree goes with it on disk, so waiting
      // would leave orphaned children on screen for a round trip.
      optimistic: () => {
        const doomed = this.#subtree(id)
        this.tasks = this.tasks.filter((t) => !doomed.has(t.id))
        if (doomed.has(this.selectedTask ?? '')) {
          this.selectedTask = null
          this.detailBlocks = []
        }
        for (const gone of doomed) this.#saves.forget(gone)
      },
      // After its create, if that is still in the air: a delete arriving first
      // would find nothing, and the save behind it would bring the task back.
      // A create that was refused left nothing to delete.
      call: async () => {
        if ((await this.#created(id)) === false) return
        return api.deleteTask(id)
      },
      onSuccess: () => {
        void this.refreshStats()
        void this.refreshTags()
      },
      rollback: () => this.refresh(),
    })
  }

  #subtree(root: TaskId): Set<TaskId> {
    const out = new Set<TaskId>([root])
    let grew = true
    while (grew) {
      grew = false
      for (const t of this.tasks) {
        if (t.parentId && out.has(t.parentId) && !out.has(t.id)) {
          out.add(t.id)
          grew = true
        }
      }
    }
    return out
  }

  // ── the board ────────────────────────────────────────────────────────

  /**
   * Top-level cards in one column, in manual order.
   *
   * Read from `tasks` rather than from `tree`: a board's Done column is the
   * point of having a board, so it is never subject to the list's Done
   * toggle.
   */
  column(status: TaskStatus): Task[] {
    return byManualOrder(this.tasks.filter((t) => !t.parentId && t.status === status))
  }

  /** Which columns the board draws: every status that is used, plus the
   *  working ones, so an empty board still has somewhere to drop a card. */
  get columns(): TaskStatus[] {
    return TASK_STATUSES.filter(
      (s) => s !== 'cancelled' || this.tasks.some((t) => t.status === 'cancelled'),
    )
  }

  /**
   * Drop a card into `status` at `index`.
   *
   * The order is the list's too, so the card is placed among every top-level
   * task rather than only its column's. Whatever has to be renumbered is
   * written in one call, because half a reorder on disk is a board that
   * reshuffles itself on next load.
   */
  async move(id: TaskId, status: TaskStatus, index: number) {
    const moved = this.tasks.find((t) => t.id === id)
    if (!moved) return
    if (moved.status !== status) this.setStatus(id, status)
    this.#renumber(moveCard(this.tasks, id, status, index), id)
    await this.flush()
    void this.refreshStats()
  }

  /** Write the `sortOrder`s that make `order` read in order. */
  #renumber(order: TaskId[], moved: TaskId) {
    const current = new Map(this.tasks.map((t) => [t.id, t.sortOrder]))
    for (const [id, sortOrder] of numberOrder(order, current, moved)) {
      this.patch(id, { sortOrder })
    }
  }

  /**
   * Every task, with `sortOrder` standing for the order they are *drawn* in:
   * what `tree` does to put fixed deadlines first, done here too so that a
   * drop or a move lands where the list showed it. Read by the placement
   * arithmetic only; nothing here is written back as it is.
   */
  #drawnOrder(): Task[] {
    if (!this.#deadlinesFirst) return this.tasks
    const ordered = byManualOrder(this.tasks)
    const first = ordered.filter((t) => !t.parentId && this.isFixed(t))
    const rest = ordered.filter((t) => t.parentId || !this.isFixed(t))
    return [...first, ...rest].map((t, i) => ({ ...t, sortOrder: i }))
  }

  get #deadlinesFirst(): boolean {
    return (
      this.scope.kind === 'today' || this.scope.kind === 'upcoming' || this.scope.kind === 'inbox'
    )
  }

  /** The tasks the list has on screen, for deciding what is top level. */
  #drawn(): Set<TaskId> {
    return new Set(this.visible.map((t) => t.id))
  }

  // ── the list ─────────────────────────────────────────────────────────

  /**
   * Can `id` be dropped here? What the list asks on every `dragover`, so the
   * cursor refuses a drop before the pointer is released rather than after.
   *
   * `section` is the grouping key of the row dropped on; it only matters
   * when the drop leaves the task at the top level, since a subtask is
   * drawn in its parent's section whatever its own fields say.
   */
  canDrop(
    id: TaskId,
    target: { id: TaskId; zone: Zone; parentId: TaskId | null },
    section: string,
  ) {
    const plan = planDrop(this.#drawnOrder(), this.#drawn(), id, target)
    if (!plan) return false
    return plan.parentId !== null || this.#sectionPatchFor(id, section) !== null
  }

  /**
   * Drop a row in the list, beside another or onto it.
   *
   * What has to be renumbered is written in one call, for the reason `move`
   * gives. A task that becomes a subtask takes its new
   * parent's project, because a subtask filed somewhere other than its
   * parent is the thing `setProject` exists to prevent.
   */
  async place(
    id: TaskId,
    target: { id: TaskId; zone: Zone; parentId: TaskId | null },
    section: string,
  ) {
    const task = this.tasks.find((t) => t.id === id)
    const plan = planDrop(this.#drawnOrder(), this.#drawn(), id, target)
    if (!task || !plan) return
    const joining = plan.parentId === null ? this.#sectionPatchFor(id, section) : {}
    if (!joining) {
      // Refused because of a deadline, not because the section takes nothing
      // there: say so, since the drop only did nothing.
      if (
        plan.parentId === null &&
        task.timeSensitive &&
        this.#sectionPatchFor(id, section, true)
      ) {
        this.#refuseMove()
      }
      return
    }

    if ((task.parentId ?? null) !== plan.parentId) {
      const parent = plan.parentId ? this.tasks.find((t) => t.id === plan.parentId) : null
      this.patch(id, {
        parentId: plan.parentId,
        ...(parent && (parent.projectId ?? null) !== (task.projectId ?? null)
          ? { projectId: parent.projectId ?? null }
          : {}),
      })
      // Dropped onto a folded task, it would vanish into the fold.
      if (parent && !this.isExpanded(parent.id)) this.toggleExpanded(parent.id)
    }

    const { status, ...rest } = joining
    if (status) this.setStatus(id, status)
    if (Object.keys(rest).length > 0) this.patch(id, rest)

    this.#renumber(plan.order, id)

    await this.flush()
  }

  // ── moving without dragging ───────────────────────────────────────────
  //
  // The same placements the list's drag makes, reached from a menu: a phone
  // has no drag, and a keyboard never did. Each is a drop planned by
  // `planDrop` beside or onto a neighbour, with the task's own section as
  // the section "dropped on" so that nothing but the order (and the parent)
  // changes.

  #ownSection(task: Task): string {
    return sectionKeyOf(this.groupBy, task, {
      today: todayIso(),
      projectPurpose: this.projectOf(task.projectId)?.purpose ?? null,
    })
  }

  /** The tasks drawn beside `task`: its siblings, in manual order, in its section. */
  #neighbours(task: Task): Task[] {
    const drawn = this.#drawn()
    const top = drawnAtTop(task, drawn)
    const mine = top ? this.#ownSection(task) : null
    const shown = new Map(this.#drawnOrder().map((t) => [t.id, t]))
    return byManualOrder(
      this.visible
        .map((t) => shown.get(t.id) ?? t)
        .filter((t) =>
          top ? drawnAtTop(t, drawn) && this.#ownSection(t) === mine : t.parentId === task.parentId,
        ),
    )
  }

  #moveTarget(
    id: TaskId,
    how: 'top' | 'up' | 'down',
  ): { id: TaskId; zone: Zone; parentId: TaskId | null } | null {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return null
    const row = this.#neighbours(task)
    const at = row.findIndex((t) => t.id === id)
    if (at < 0) return null
    // A subtask whose parent is not on screen -- a done parent under the Open
    // filter -- is drawn among the top-level tasks, but it is still a step of
    // that parent. Moving it among those strangers would quietly take it out
    // of its parent, so these only reorder siblings; leaving a parent is
    // "Make top-level", said in so many words.
    if (task.parentId && drawnAtTop(task, this.#drawn())) return null
    const parentId = task.parentId ?? null
    if (how === 'down') {
      const next = row[at + 1]
      return next ? { id: next.id, zone: 'after', parentId } : null
    }
    const before = how === 'top' ? row[0] : row[at - 1]
    return before && before.id !== id ? { id: before.id, zone: 'before', parentId } : null
  }

  /** Is there somewhere for "Move to top / up / down" to take this task? */
  canMoveBy(id: TaskId, how: 'top' | 'up' | 'down'): boolean {
    return this.#moveTarget(id, how) !== null
  }

  /** Move a task among its siblings. */
  async moveBy(id: TaskId, how: 'top' | 'up' | 'down') {
    const target = this.#moveTarget(id, how)
    const task = this.tasks.find((t) => t.id === id)
    if (!target || !task) return
    await this.place(id, target, this.#ownSection(task))
  }

  /** The tasks `id` could become a subtask of: top-level, drawn, not itself. */
  subtaskParents(id: TaskId): Task[] {
    const task = this.tasks.find((t) => t.id === id)
    if (!task || this.tasks.some((t) => t.parentId === id)) return []
    const drawn = this.#drawn()
    return byManualOrder(
      this.visible.filter((t) => t.id !== id && !t.parentId && drawnAtTop(t, drawn)),
    ).filter((t) => t.id !== task.parentId)
  }

  /** Make `id` a subtask of `parentId`, as dropping it onto that row would. */
  async makeSubtaskOf(id: TaskId, parentId: TaskId) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return
    await this.place(id, { id: parentId, zone: 'into', parentId: null }, this.#ownSection(task))
  }

  /** Can `id` be lifted out of its parent? */
  canMakeTopLevel(id: TaskId): boolean {
    const task = this.tasks.find((t) => t.id === id)
    return !!task?.parentId && this.#drawn().has(task.parentId)
  }

  /** Lift a subtask out to the top level, just after the task it came from. */
  async makeTopLevel(id: TaskId) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task?.parentId) return
    await this.place(
      id,
      { id: task.parentId, zone: 'after', parentId: null },
      this.#ownSection(task),
    )
  }

  /**
   * What dropping `id` into `section` would change. `ignoringDeadline` asks
   * what it would be were the task not a fixed deadline -- how `place` tells
   * a refusal for that reason from one the section makes itself.
   */
  #sectionPatchFor(id: TaskId, section: string, ignoringDeadline = false) {
    const task = this.tasks.find((t) => t.id === id)
    if (!task) return null
    const patch = sectionPatch(this.groupBy, section, task, {
      today: todayIso(),
      projectPurpose: this.projectOf(task.projectId)?.purpose ?? null,
    })
    // A time-sensitive task stays on its day: a drop into another due-date
    // section would be a reschedule.
    if (
      !ignoringDeadline &&
      patch &&
      task.timeSensitive &&
      ('dueDate' in patch || 'dueTime' in patch)
    ) {
      return null
    }
    return patch
  }

  // ── the detail panel ─────────────────────────────────────────────────

  async open(id: TaskId | null) {
    this.selectedTask = id
    this.#selectedProposalId = null
    this.detailBlocks = []
    if (!id) return
    try {
      this.detailBlocks = await api.blocks({ taskId: id })
    } catch (e) {
      await handle(e)
    }
  }

  /**
   * The pending task proposal open in the detail pane, or `null` once it has
   * been answered from anywhere -- see `#selectedProposalId`'s own doc.
   */
  get selectedProposal(): Proposal | null {
    return this.#selectedProposalId
      ? (proposals.pending.find((p) => p.id === this.#selectedProposalId) ?? null)
      : null
  }

  /** Open a pending task proposal in the detail pane, in place of a real task. */
  openProposal(p: Proposal) {
    this.selectedTask = null
    this.detailBlocks = []
    this.#selectedProposalId = p.id
  }

  closeProposal() {
    this.#selectedProposalId = null
  }

  // ── proposals ────────────────────────────────────────────────────────
  //
  // Ghosts: pending task proposals drawn where the task they would create
  // would land, at the foot of the section it would join. See
  // `tasklist.ts`'s `proposalBelongsInScope` and `sectionKeyOf` for the
  // pure arithmetic; this is just the scope this view is currently showing.

  /** This view's scope, reduced to what a ghost's placement needs. */
  get proposalScope(): ProposalScope {
    switch (this.scope.kind) {
      case 'upcoming':
        return { kind: 'upcoming', to: addDays(todayIso(), UPCOMING_DAYS) }
      case 'project':
        return { kind: 'project', id: this.scope.id }
      case 'goal':
        // A goal's pane draws projects, not tasks, so no ghost lands on it.
        return { kind: 'goals' }
      default:
        return { kind: this.scope.kind }
    }
  }

  /**
   * Pending `create` proposals for a task that would land in what is on
   * screen right now -- the inbox, this project, or (in a date-based smart
   * list) on a due date within it.
   */
  get ghostTasks(): Proposal[] {
    const today = todayIso()
    const scope = this.proposalScope
    return proposals.forKind('task').filter((p) => {
      if (p.payload.type !== 'create') return false
      const rec = recordAs(p, 'task')
      return !!rec && proposalBelongsInScope(scope, rec, today)
    })
  }

  /** The pending `replace` proposal for a task, drawn beneath its row. */
  replaceProposalFor(id: TaskId): Proposal | null {
    return (
      proposals
        .forKind('task')
        .find((p) => p.payload.type === 'replace' && recordAs(p, 'task')?.id === id) ?? null
    )
  }

  /** The pending `delete` proposal for a task, drawn as a chip on its row. */
  deleteProposalFor(id: TaskId): Proposal | null {
    return (
      proposals.forKind('task').find((p) => p.payload.type === 'delete' && p.payload.id === id) ??
      null
    )
  }

  /** Minutes booked against the open task, split by plan and record. */
  get detailMinutes(): { planned: number; logged: number } {
    let planned = 0
    let logged = 0
    for (const b of this.detailBlocks) {
      const mins = Math.max(0, Math.round((Date.parse(b.end) - Date.parse(b.start)) / 60_000))
      if (b.kind === 'actual') logged += mins
      else planned += mins
    }
    return { planned, logged }
  }

  /**
   * Book time against the open task.
   *
   * `start` is a local `YYYY-MM-DDTHH:MM` as an `<input type=datetime-local>`
   * produces it; the core resolves the zone and the day it is filed under,
   * and whether it is a plan or time spent -- by the clock, the same as
   * every block.
   */
  async addBlock(start: string, minutes: number) {
    const id = this.selectedTask
    if (!id) return
    try {
      const block = await api.newBlock({
        subject: { type: 'task', id },
        start: new Date(start).toISOString(),
        minutes,
        kind: blockKindFor(new Date(start).toISOString(), minutes),
      })
      // After the task's own create, if that is still in the air; nothing to
      // book against if it was refused, which has been said already.
      if ((await this.#created(id)) === false) return
      await api.saveBlock(block)
      this.detailBlocks = [...this.detailBlocks, block].sort((a, b) =>
        a.start.localeCompare(b.start),
      )
      void this.refreshStats()
      // An hour logged against a task under a goal is that goal's time.
      void targets.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  async removeBlock(id: string) {
    this.detailBlocks = this.detailBlocks.filter((b) => b.id !== id)
    try {
      await api.deleteBlock(id)
      void this.refreshStats()
      void targets.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  // ── projects ─────────────────────────────────────────────────────────

  /**
   * Make a project and open it -- or, given a purpose, file it there and stay
   * where the caller is: a project added from a goal's pane belongs in that
   * goal's list, which is what somebody adding it is looking at.
   */
  async newProject(name: string, color: string, filedUnder?: Purpose): Promise<boolean> {
    try {
      const project = await api.newProject(name)
      project.color = color
      project.sortOrder = this.projects.length
      if (filedUnder) project.purpose = filedUnder
      await api.saveProject($state.snapshot(project))
      this.projects = [...this.projects, project]
      if (filedUnder) {
        void targets.refresh()
        void this.refreshStats()
      } else {
        await this.setScope({ kind: 'project', id: project.id })
      }
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  async saveProject(project: Project) {
    const i = this.projects.findIndex((p) => p.id === project.id)
    if (i >= 0) this.projects[i] = project
    try {
      await api.saveProject($state.snapshot(project))
      // Filing a project files every hour under it, so this is the one
      // save in the app most likely to move a goal's time target.
      void targets.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  async removeProject(id: ProjectId) {
    try {
      await api.deleteProject(id)
    } catch (e) {
      await handle(e)
      return
    }
    this.projects = this.projects.filter((p) => p.id !== id)
    void targets.refresh()
    if (this.scope.kind === 'project' && this.scope.id === id) {
      await this.setScope({ kind: 'today' })
    } else {
      await this.refresh()
    }
  }

  /** Projects worth showing in the sidebar: everything not archived. */
  get liveProjects(): Project[] {
    return this.projects.filter((p) => p.status !== 'archived')
  }

  /**
   * The projects filed directly under one goal, in sidebar order.
   *
   * Directly: a project filed under the goal's area, or under nothing, is
   * not this goal's work however its tasks are filed.
   */
  projectsUnder(goal: GoalId): Project[] {
    return this.projects.filter((p) => p.purpose?.type === 'goal' && p.purpose.id === goal)
  }

  /**
   * Re-read the counts the sidebar draws.
   *
   * Cheap enough to run after every write: the backend answers it entirely
   * from clear index columns and decrypts nothing. Public because booking
   * time in the calendar moves these numbers too -- `blocks` and
   * `loggedMinutes` are in here -- and the sidebar is shared.
   */
  async refreshStats() {
    try {
      this.stats = await api.taskStats()
    } catch {
      /* the header counts are not worth failing a save over */
    }
  }

  /**
   * Re-read the tag list behind the tag field's autocomplete.
   *
   * Kept apart from the counts because this one *is* a decrypt-and-count
   * pass over the vault -- tags are sealed -- so it runs when a tag can have
   * appeared or gone, not on every autosave.
   */
  private async refreshTags() {
    try {
      this.tags = await api.taskTags()
    } catch {
      /* autocomplete is not worth failing a save over */
    }
  }

  // ── derived counts for the sidebar ───────────────────────────────────

  /**
   * Open tasks due today or already overdue, across the whole vault.
   *
   * From the backend rather than from the loaded rows, so the badge is there
   * -- and right -- while you are looking at some other list, which is
   * exactly when it is worth having.
   */
  get dueTodayCount(): number {
    return this.stats?.dueToday ?? 0
  }

  /** Is this task past its deadline? */
  overdue(task: Task): boolean {
    return isOpen(task.status) && !!task.dueDate && task.dueDate < todayIso()
  }

  /** How many days past its deadline this task is; zero when it is not late. */
  daysLate(task: Task): number {
    return daysLate(task, todayIso())
  }
}

export const todo = new TodoState()
