// Feedback: the assistant as mentor. What the person is working on (About
// you), today's one thing to try (the Home card), the hints where a note
// matters (replying to somebody, a meeting's note), and what came of the
// rest. How often and where are `AgentSettings.growth`, saved with the rest of
// the assistant's settings.
//
// One `growth` read carries all of it. It lives in the assistant's book, so an
// `assistantBook` change reloads it (`live.svelte.ts`) once something has read
// it -- the nightly dream offers a note while nobody is looking, and the card
// shows it without anybody pressing anything. Writes hand back what the
// backend stored. See `docs/plans/growth.md`.

import { api } from './api'
import { app, handle, isLocked } from './state.svelte'
import { latest } from './store/latest'
import { guardedRefresh } from './store/refresh'
import type { GrowthNote, GrowthResponse, GrowthView } from './types'

class GrowthState {
  view = $state<GrowthView | null>(null)
  loading = $state(false)
  /** Why the last read did not happen; writes throw to their caller instead. */
  error = $state<string | null>(null)
  /** Whether a read has landed. */
  loaded = $state(false)
  /** The note an answer is on its way for, so its buttons can wait. */
  answering = $state<string | null>(null)

  #generation = latest()
  #starting: Promise<void> | null = null

  constructor() {
    app.onLock(() => this.reset())
  }

  /** Whether this vault holds the assistant's records, which feedback is part of. */
  get supported(): boolean {
    return app.supportsAssistant
  }

  reset() {
    this.#generation.next()
    this.view = null
    this.loaded = false
    this.loading = false
    this.error = null
    this.answering = null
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
        const view = await api.growth()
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

  /** Answer a note from its buttons. Throws to the caller when it is refused. */
  async respond(id: string, response: GrowthResponse): Promise<void> {
    if (this.answering) return
    this.answering = id
    try {
      const view = await api.respondGrowthNote(id, response)
      this.#generation.next()
      this.view = view
      this.loaded = true
    } finally {
      this.answering = null
    }
  }

  /** Replace what they are working on, in their words. Throws when refused. */
  async saveFocus(texts: string[]): Promise<void> {
    await api.saveGrowthFocus(texts.map((t) => t.trim()).filter(Boolean))
    await this.refresh()
  }

  /** The notes worth a hint: today's and the ones being tried, newest first. */
  get live(): GrowthNote[] {
    const v = this.view
    if (!v || !v.on) return []
    const out: GrowthNote[] = []
    if (v.current) out.push(v.current)
    for (const n of [...v.trying].reverse()) if (!out.some((o) => o.id === n.id)) out.push(n)
    return out
  }

  /**
   * The live note about any of `emails` -- what a reply to them shows. Compared
   * without case; the newest wins.
   */
  hintFor(emails: readonly string[]): GrowthNote | null {
    const wanted = new Set(emails.map((e) => e.trim().toLowerCase()).filter(Boolean))
    if (wanted.size === 0) return null
    return (
      this.live.find(
        (n) => n.about?.type === 'person' && wanted.has(n.about.email.toLowerCase()),
      ) ?? null
    )
  }

  /** The live note about the meeting whose words are in `noteId`. */
  forMeeting(noteId: string): GrowthNote | null {
    return this.live.find((n) => n.about?.type === 'meeting' && n.about.noteId === noteId) ?? null
  }
}

export const growth = new GrowthState()
