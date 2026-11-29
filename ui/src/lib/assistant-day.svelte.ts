// The assistant's day: the person's priorities and pauses (About you), the
// picture it keeps (What it remembers), and today's contacts, its next look and
// "think now" (What it did). Its switches are `AgentSettings` fields, saved
// with the rest of the assistant's settings.
//
// One `assistantDay` read carries all of it, so there is one read and one place
// a change lands. An `assistantBook`, `routine` or `routineRun` change reloads
// it (the `assistant` target in `live.svelte.ts`) once something has read it --
// the assistant wakes on its own, so a contact it makes appears without anybody
// pressing anything. Writes hand back what the backend stored; the view is
// read again after each so the derived parts (today's priorities, the next
// wake) are the service's word, not a guess made here. See
// `docs/plans/behaviour-change.md`.

import { api } from './api'
import { app, handle, isLocked } from './state.svelte'
import { latest } from './store/latest'
import { guardedRefresh } from './store/refresh'
import type { AssistantDay, Pause, PriorityHorizon } from './types'

class AssistantDayState {
  view = $state<AssistantDay | null>(null)
  loading = $state(false)
  /** Why the last read did not happen; writes throw to their caller instead. */
  error = $state<string | null>(null)
  /** Whether a read has landed. */
  loaded = $state(false)
  /** A "Think now" asked for and not yet answered. */
  thinking = $state(false)

  #generation = latest()
  #starting: Promise<void> | null = null

  constructor() {
    app.onLock(() => this.reset())
  }

  /** Whether this vault holds the assistant's records, which its day is part of. */
  get supported(): boolean {
    return app.supportsAssistant
  }

  reset() {
    // Retire any read in flight, so an answer for a vault just locked cannot land.
    this.#generation.next()
    this.view = null
    this.loaded = false
    this.loading = false
    this.error = null
    this.thinking = false
    this.#starting = null
  }

  /** Read once; asking again while the first is out waits for it. */
  load(): Promise<void> {
    if (!this.supported) return Promise.resolve()
    if (this.loaded) return Promise.resolve()
    this.#starting ??= this.refresh().finally(() => (this.#starting = null))
    return this.#starting
  }

  /** Read the whole view again. What a change from elsewhere asks for. */
  async refresh(): Promise<void> {
    if (!this.supported) return
    await guardedRefresh(
      this.#generation,
      async (isCurrent) => {
        const view = await api.assistantDay()
        if (!isCurrent()) return
        this.view = view
        this.loaded = true
        this.error = null
      },
      {
        setLoading: (on) => (this.loading = on),
        onError: async (e) => {
          if (isLocked(e)) return
          this.error = e instanceof Error ? e.message : String(e)
          await handle(e)
        },
      },
    )
  }

  /** Say a priority, or clear it with empty text. */
  async setPriority(horizon: PriorityHorizon, text: string): Promise<void> {
    await api.setPriority(horizon, text.trim())
    await this.refresh()
  }

  /** Replace the days when habits are not expected. */
  async savePauses(pauses: Pause[]): Promise<Pause[]> {
    const saved = await api.savePauses(pauses)
    await this.refresh()
    return saved
  }

  /** Have it think the day through now: a daytime run of the nightly dream. */
  async thinkNow(): Promise<void> {
    if (this.thinking) return
    this.thinking = true
    try {
      await api.thinkNow()
      await this.refresh()
    } finally {
      this.thinking = false
    }
  }
}

export const assistantDay = new AssistantDayState()
