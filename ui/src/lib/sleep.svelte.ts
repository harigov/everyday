// The sleep timer: stop playing after a while, or when this one ends.
//
// One timer for everything that plays -- the media player (an episode, a
// recording, a film, an article saved as audio or read aloud in a browser)
// and Listen on this computer's speakers -- since what somebody falling
// asleep wants is the sound to stop, whatever is making it. Each of those
// says how to pause it (`register`) and asks the timer when one of its
// things reaches its end whether to go on to the next (`takeEnd`).
//
// It counts the wall clock, as every podcast app's does, and is checked
// both on its own second-by-second clock and on every tick of the media
// element: a phone in a pocket slows a page's timers down to nearly nothing,
// but keeps telling it where playback has got to.
//
// The last few seconds fade out where the sound can be turned down from
// here. An iPhone does not let a page set a media element's volume, so there
// it simply stops.
//
// Nothing is kept: a timer is for tonight, and goes with the lock.

import { SEP, type MenuItem } from './menu'
import { app } from './state.svelte'

/** The lengths offered, in minutes. */
export const SLEEP_MINUTES = [15, 30, 45, 60] as const
/** The longest a custom timer may be: a whole night. */
export const SLEEP_MAX_MINUTES = 12 * 60
/** How long the sound takes to fade away at the end. */
export const FADE_MS = 10_000

/** Something that plays, as the timer sees it. */
export interface Sleeper {
  pause(): void
  /** Turn the sound to `level` of what it was set to (1 is as set). */
  fade?(level: number): void
}

/** "23:41" or "1:05:00" for what is left. */
export function remainingLabel(ms: number): string {
  const total = Math.max(0, Math.ceil(ms / 1000))
  const h = Math.floor(total / 3600)
  const m = Math.floor((total % 3600) / 60)
  const s = total % 60
  const two = (n: number) => String(n).padStart(2, '0')
  return h > 0 ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`
}

/** "15 minutes", "1 hour", "1 hour 30 minutes". */
export function minutesLabel(minutes: number): string {
  const h = Math.floor(minutes / 60)
  const m = minutes % 60
  const hours = h === 0 ? '' : h === 1 ? '1 hour' : `${h} hours`
  const mins = m === 0 ? '' : m === 1 ? '1 minute' : `${m} minutes`
  return [hours, mins].filter(Boolean).join(' ') || '0 minutes'
}

class SleepTimer {
  /** When the sound stops, as a wall-clock instant; `null` when not by time. */
  endsAt = $state<number | null>(null)
  /** Stop when the thing playing now reaches its end. */
  atEnd = $state(false)
  /** The custom length is being asked for (`SleepCustom.svelte`). */
  asking = $state(false)
  /** The clock the remaining time is drawn from, moved once a second. */
  now = $state(Date.now())

  #sleepers = new Set<Sleeper>()
  #clock: ReturnType<typeof setInterval> | null = null
  #fading = false

  constructor() {
    app.onLock(() => this.cancel())
  }

  /** A timer is set, by time or to the end of this one. */
  get on(): boolean {
    return this.endsAt !== null || this.atEnd
  }

  /** Milliseconds left, or `null` when it is not set by time. */
  get remainingMs(): number | null {
    return this.endsAt === null ? null : Math.max(0, this.endsAt - this.now)
  }

  /** What a button showing the timer says: the time left, or "End". */
  get label(): string {
    if (this.endsAt !== null) return remainingLabel(this.endsAt - this.now)
    return this.atEnd ? 'End' : ''
  }

  /** Say how something that plays is paused and faded. Answers the way to stop. */
  register(sleeper: Sleeper): () => void {
    this.#sleepers.add(sleeper)
    return () => this.#sleepers.delete(sleeper)
  }

  /** Stop in `minutes`. */
  set(minutes: number): void {
    const m = Math.min(SLEEP_MAX_MINUTES, Math.max(1, Math.round(minutes)))
    this.#restore()
    this.atEnd = false
    this.now = Date.now()
    this.endsAt = this.now + m * 60_000
    this.#start()
  }

  /** Stop when what is playing now ends. */
  untilEnd(): void {
    this.#restore()
    this.endsAt = null
    this.atEnd = true
    this.#stop()
  }

  cancel(): void {
    this.#restore()
    this.endsAt = null
    this.atEnd = false
    this.asking = false
    this.#stop()
  }

  /**
   * One of the things playing reached its end. Answers whether that was the
   * end the timer was waiting for -- the caller then stops there, rather
   * than going on to the next -- and lets the timer go if so.
   */
  takeEnd(): boolean {
    if (!this.atEnd) return false
    this.atEnd = false
    return true
  }

  /** Look at the clock: fade, or stop. Safe to call as often as anything likes. */
  check(): void {
    if (this.endsAt === null) return
    const now = Date.now()
    this.now = now
    const left = this.endsAt - now
    if (left <= 0) {
      this.endsAt = null
      this.#stop()
      for (const s of this.#sleepers) s.pause()
      // Put the volume back for the next press of play, after the pause has
      // taken: a page that is woken to resume should not find it silent.
      this.#restore()
      return
    }
    if (left <= FADE_MS) {
      this.#fading = true
      const level = left / FADE_MS
      for (const s of this.#sleepers) s.fade?.(level)
    }
  }

  /** The timer's choices, as a menu. `playing` offers "when this one ends". */
  menu(playing: boolean): MenuItem[] {
    const items: MenuItem[] = [{ kind: 'heading', label: 'Stop playing' }]
    for (const m of SLEEP_MINUTES) {
      items.push({ label: `In ${minutesLabel(m)}`, run: () => this.set(m) })
    }
    if (playing) {
      items.push({
        label: 'When this one ends',
        checked: this.atEnd,
        run: () => this.untilEnd(),
      })
    }
    items.push({ label: 'Custom…', run: () => (this.asking = true) })
    if (this.on) {
      items.push(SEP, {
        label: 'Turn off the timer',
        icon: 'close',
        hint: this.endsAt !== null ? `${this.label} left` : '',
        run: () => this.cancel(),
      })
    }
    return items
  }

  #start(): void {
    this.#stop()
    this.#clock = setInterval(() => this.check(), 1000)
  }

  #stop(): void {
    if (this.#clock) clearInterval(this.#clock)
    this.#clock = null
  }

  /** Undo a fade that was under way. */
  #restore(): void {
    if (!this.#fading) return
    this.#fading = false
    for (const s of this.#sleepers) s.fade?.(1)
  }
}

export const sleep = new SleepTimer()
