// The counts beside the search field: which are chosen, and what they say now.
//
// Which are chosen is remembered on this machine, like the tray's switches --
// it is about this window's chrome, not about the vault. What they say is one
// `glance` command, asked for only the chosen few, so a bar showing three
// counts costs three cheap reads rather than a refresh of every app.
//
// The answer goes stale three ways, and each has its own prompt: the minute
// turning (the next event moves from "in 13 min" to "in 12"), the window
// coming back to the front after being hidden, and the vault changing under
// it. The last is the router in `live.svelte.ts`'s kind of problem and is
// answered the same way: changes are gathered over a short window and read
// once, not once per row of a sync. This listens on its own rather than being
// one more line in that router because nothing here is a list to patch.
//
// A count is a convenience. A failed read leaves what is drawn as it was and
// says nothing; only a vault that locked is acted on, by `quietly`.

import { api, onChange } from './api'
import { quietly } from './errors'
import {
  DEFAULT_GLANCE,
  GLANCE_STATS,
  MAX_GLANCE,
  glanceKind,
  parseGlance,
  toggleGlance,
} from './glance'
import type { MenuItem } from './menu'
import { pref } from './prefs'
import { app } from './state.svelte'
import { debounce } from './store/debounce'
import { isoDate, localeWeekStart, startOfWeek } from './time'
import type { ChangeKind, Glance, GlanceStat } from './types'

/** How often the bar reads again while somebody can see it. */
const POLL_MS = 60_000

/** How long to gather a burst of changes -- a sync writes hundreds -- into one read. */
const CHANGE_MS = 400

/**
 * The records any count is made of: tasks and what they sit under, events
 * and the calendars they come from, mail, the trackers and readings Karma
 * is scored from, and the journal entries and blocks that earn it.
 */
const WATCHED: ReadonlySet<ChangeKind> = new Set([
  'task',
  'project',
  'goal',
  'area',
  'event',
  'calendar',
  'thread',
  'draft',
  'account',
  'tracker',
  'reading',
  'entry',
  'block',
  'log',
])

const chosenPref = pref<GlanceStat[]>(
  'jatayu.topbar.glance',
  parseGlance,
  [...DEFAULT_GLANCE],
  (list) => JSON.stringify(list),
)

class Glances {
  /** What the person chose to see, in the order it is drawn. */
  chosen = $state<GlanceStat[]>(chosenPref.get())
  /** The latest answer, or `null` before the first and while locked. */
  data = $state<Glance | null>(null)
  /** The clock the readings are worked out against, moved on each minute. */
  now = $state(new Date())

  #started = false
  #timer: ReturnType<typeof setInterval> | null = null
  /** Numbered, so a slow answer to an older question never overwrites a newer one. */
  #asked = 0
  #soon = debounce(() => void this.refresh(), CHANGE_MS)

  /** Begin. Once, from the top bar. */
  start() {
    if (this.#started) return
    this.#started = true
    onChange((change) => {
      if (WATCHED.has(change.kind)) this.#soon.call()
    })
    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState === 'visible') void this.refresh()
      this.#poll()
    })
    $effect.root(() => {
      $effect(() => {
        // Read here so the effect re-runs when either moves: a vault opening or
        // locking, and the person changing what is shown.
        const open = app.screen === 'main'
        const wanted = this.shown.length > 0
        if (!open || !wanted) {
          this.#asked++
          this.#soon.cancel()
          this.data = null
          this.#stop()
          return
        }
        void this.refresh()
        this.#poll()
      })
    })
  }

  /** The chosen counts whose app is on: a switched-off app's count is not read or drawn. */
  get shown(): GlanceStat[] {
    return this.chosen.filter((s) => app.canShow(glanceKind(s).app))
  }

  /** Read the counts again. Safe to call at any time and as often as wished. */
  async refresh() {
    if (app.screen !== 'main' || this.shown.length === 0) return
    const asked = ++this.#asked
    const now = new Date()
    try {
      const data = await api.glance({
        stats: $state.snapshot(this.shown),
        weekStart: startOfWeek(isoDate(now), localeWeekStart()),
      })
      if (asked !== this.#asked) return
      this.data = data
      this.now = new Date()
    } catch (e) {
      await quietly(e)
    }
  }

  /**
   * The menu for choosing what shows: every count with a tick beside the
   * chosen ones, the rest disabled with a hint once four are, and the two
   * ways of starting over.
   */
  chooserItems(): MenuItem[] {
    const full = this.chosen.length >= MAX_GLANCE
    const rows: MenuItem[] = GLANCE_STATS.filter((k) => app.canShow(k.app)).map((k) => {
      const on = this.chosen.includes(k.stat)
      return {
        label: k.label,
        icon: k.icon,
        checked: on,
        disabled: !on && full,
        hint: !on && full ? `Up to ${MAX_GLANCE}` : undefined,
        run: () => this.toggle(k.stat),
      }
    })
    return [
      { kind: 'heading', label: 'Show in the top bar' },
      ...rows,
      { kind: 'separator' },
      { label: 'Show the usual ones', run: () => this.reset() },
      { label: 'Show none', run: () => this.clear() },
    ]
  }

  /** Put a count on the bar, or take it off. Past four, the pick is ignored. */
  toggle(stat: GlanceStat) {
    this.#set(toggleGlance(this.chosen, stat))
  }

  /** Back to the usual three. */
  reset() {
    this.#set([...DEFAULT_GLANCE])
  }

  /** Nothing on the bar at all. */
  clear() {
    this.#set([])
  }

  #set(list: GlanceStat[]) {
    this.chosen = list
    chosenPref.set(list)
  }

  /** Tick each minute while the window can be seen, and not while it is hidden. */
  #poll() {
    this.#stop()
    if (document.visibilityState === 'hidden' || app.screen !== 'main') return
    this.#timer = setInterval(() => {
      this.now = new Date()
      void this.refresh()
    }, POLL_MS)
  }

  #stop() {
    if (this.#timer) clearInterval(this.#timer)
    this.#timer = null
  }
}

export const glance = new Glances()
