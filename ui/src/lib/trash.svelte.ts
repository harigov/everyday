// Recently deleted: what was deleted lately and can still be put back. See
// `jatayu_core::trash` for what is kept and for how long.
//
// One list for every app, read from the vault when something first asks for
// it (an app's "Recently deleted" sheet, or Settings -> Recently deleted) and
// again whenever anything is deleted or put back -- from `live.svelte.ts`,
// which hears every `deleted` change and every `trash` change. Before
// anything has asked it is not read at all: the list is never drawn by the
// apps themselves, only by those two places.
//
// The words ("deleted 3 days ago", "goes for good in 27 days") are pure
// functions below, taking the clock as an argument, so they are checked
// without drawing a row.

import { api } from './api'
import { handle } from './errors'
import { app } from './state.svelte'
import type { TrashId, TrashKind, TrashSummary } from './types'

/** What each kind is called in a row: the word under the title. */
export const KIND_LABELS: Record<TrashKind, string> = {
  note: 'Note',
  template: 'Template',
  writingAssist: 'Writing help',
  entry: 'Journal entry',
  journal: 'Journal',
  project: 'Project',
  task: 'Task',
  block: 'Time block',
  goal: 'Goal',
  area: 'Area',
  tracker: 'Tracker',
  reading: 'Reading',
  memory: 'Memory',
  skill: 'Skill',
  routine: 'Routine',
  conversation: 'Conversation',
  shelf: 'Shelf',
  item: 'Library item',
  log: 'Library log',
  album: 'Album',
  medication: 'Medication',
  dose: 'Dose',
  allergy: 'Allergy',
  condition: 'Condition',
  lab: 'Lab result',
  meal: 'Meal',
  food: 'Food',
  workout: 'Workout',
  moneyCategory: 'Money category',
  moneyRule: 'Money rule',
  event: 'Calendar event',
}

/** The kinds each app's own "Recently deleted" shows. */
export const KINDS_BY_APP = {
  notes: ['note', 'template', 'writingAssist'],
  todo: ['project', 'task', 'block'],
  journal: ['entry', 'journal'],
  library: ['shelf', 'item', 'log'],
} as const satisfies Record<string, readonly TrashKind[]>

const DAY_MS = 86_400_000

/** "today", "yesterday", "3 days ago", "2 months ago": how long ago it went. */
export function deletedAgo(deletedAt: string, now = Date.now()): string {
  const at = Date.parse(deletedAt)
  if (Number.isNaN(at)) return ''
  const days = Math.floor((now - at) / DAY_MS)
  if (days <= 0) return 'deleted today'
  if (days === 1) return 'deleted yesterday'
  return `deleted ${days} days ago`
}

/**
 * "goes for good in 27 days", or `null` when nothing is ever purged (the
 * vault keeps deleted things until they are deleted by hand).
 */
export function goesForGood(purgeAt: string | undefined, now = Date.now()): string | null {
  if (!purgeAt) return null
  const at = Date.parse(purgeAt)
  if (Number.isNaN(at)) return null
  const days = Math.ceil((at - now) / DAY_MS)
  if (days <= 0) return 'goes for good today'
  if (days === 1) return 'goes for good tomorrow'
  return `goes for good in ${days} days`
}

class TrashState {
  /** Newest first, as the backend gives them. */
  items = $state<TrashSummary[]>([])
  /** Whether the list has been read since the vault opened. */
  loaded = $state(false)
  loading = $state(false)
  /** The newest read wins: a slow older one must not put back what a newer one removed. */
  #generation = 0
  #timer: ReturnType<typeof setTimeout> | null = null

  constructor() {
    app.onLock(() => this.reset())
  }

  reset() {
    this.#generation++
    if (this.#timer !== null) clearTimeout(this.#timer)
    this.#timer = null
    this.items = []
    this.loaded = false
    this.loading = false
  }

  /** Read the list. The first call per vault shows a loading state; later ones draw what is there. */
  async refresh(): Promise<void> {
    const generation = ++this.#generation
    this.loading = !this.loaded
    try {
      const items = await api.listTrash()
      if (generation === this.#generation) {
        this.items = items
        this.loaded = true
      }
    } catch (e) {
      await handle(e)
    } finally {
      if (generation === this.#generation) this.loading = false
    }
  }

  /** Read it the first time something draws it. */
  async load(): Promise<void> {
    if (!this.loaded) await this.refresh()
  }

  /**
   * Something was deleted, here or on another machine. Only an open list is
   * kept up to date: one nobody has read yet is read when it is first drawn.
   */
  noteDeleted() {
    if (!this.loaded || this.#timer !== null) return
    // A board's worth of deletes announce themselves one by one; one read for the lot.
    this.#timer = setTimeout(() => {
      this.#timer = null
      void this.refresh()
    }, 300)
  }

  /** Put one back. Answers what was restored, or `null` if it could not be. */
  async restore(id: TrashId): Promise<TrashSummary | null> {
    try {
      const restored = await api.restoreTrash(id)
      this.items = this.items.filter((t) => t.id !== id)
      return restored
    } catch (e) {
      await handle(e)
      // It may have been purged, or restored elsewhere, since this was read.
      void this.refresh()
      return null
    }
  }

  /** Delete one for good. */
  async remove(id: TrashId): Promise<boolean> {
    try {
      await api.deleteTrash(id)
      this.items = this.items.filter((t) => t.id !== id)
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  /** Delete everything for good. Answers how many went, or `null` on a failure. */
  async empty(): Promise<number | null> {
    try {
      const n = await api.emptyTrash()
      this.items = []
      return n
    } catch (e) {
      await handle(e)
      return null
    }
  }
}

export const trash = new TrashState()
