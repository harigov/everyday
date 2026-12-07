// Listening to an email or an article read aloud: the one session the player
// in the top bar draws, and the one place that listens to it.
//
// A session lives in the desktop shell -- it has the speakers -- and tells
// this window what it is doing over a channel (`listenStart`, `ListenEvent`).
// One thing is read at a time: starting another ends the one before.
//
// In a browser on web access there is no shell: the reading is an audio file
// the server sends as it makes it, played by the window's media player like
// any recording, which a phone goes on playing with its screen locked
// (`listen-stream.ts`). The player says how (`streamThrough`), and tells this
// store what it is doing (`reflect`), so everything that asks "is this being
// read?" asks here either way. The pill in the top bar is then the media
// player's, not this one's.
//
// An article read aloud picks up where it was left: the sentence being said
// is written down (`ProgressReport.sentence`) at a pause, a stop, every few
// sentences and before the window goes, and the next Listen of it begins
// there. A mail thread's briefing and a brief keep no place.
//
// See `docs/plans/listen.md`.

import { api, hasShell, isMock, isWeb, listenStart, mobileShell } from './api'
import { resumeSentence } from './listen-stream'
import { app, errorMessage, isLocked, quietly } from './state.svelte'
import { sleep } from './sleep.svelte'
import type { ListenEvent, ListenSource, ListenState, StoryId } from './types'
import { upnext } from './upnext.svelte'

/** The speeds the player offers, as multiples of the voice's own. */
export const LISTEN_SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2] as const

/**
 * Where the chosen speed is kept, on this device. Written out here rather than
 * through `prefs.ts`, whose keys are a closed list of their own.
 */
const SPEED_KEY = 'jatayu.listen.speed'

/** How long a Stop waits for the session to say it has ended before the
 *  player goes anyway. The shell answers Stop after the session is wound up,
 *  so this is only for one that never says. */
const ENDED_GRACE_MS = 3000

/** How many sentences are said between two reports of where an article is. */
const PLACE_EVERY = 5

/** The speed kept from last time, or normal speed. */
function savedSpeed(): number {
  try {
    const kept = Number(localStorage.getItem(SPEED_KEY))
    return (LISTEN_SPEEDS as readonly number[]).includes(kept) ? kept : 1
  } catch {
    return 1
  }
}

/** Whether two sources are the same thing to read. */
function sameSource(a: ListenSource, b: ListenSource): boolean {
  if (a.type === 'mailThread') return b.type === 'mailThread' && a.threadId === b.threadId
  if (a.type === 'brief') return b.type === 'brief' && a.runId === b.runId
  return b.type === 'story' && a.storyId === b.storyId
}

/** How the media player reads aloud on web access (`player.svelte.ts`). */
export interface StreamedReading {
  start(source: ListenSource, title: string): Promise<void>
  stop(): void
  pause(): void
  resume(): void
  /** Back (negative) or forward by sentences. */
  skip(by: number): void
  setSpeed(speed: number): void
}

class Listening {
  /** A session is starting or running. */
  active = $state(false)
  /** What it is doing; `null` when there is no session. */
  state = $state<ListenState | null>(null)
  /** What is being read, for the player. */
  title = $state('')
  source = $state<ListenSource | null>(null)
  /** Every sentence said so far, by index. */
  sentences = $state<string[]>([])
  /** The sentence being said now. */
  current = $state<number | null>(null)
  /** The chosen speed, kept between sessions. */
  speed = $state(savedSpeed())
  /** Why it could not start or why it ended. */
  error = $state<string | null>(null)

  /**
   * Which session events are being listened to. Bumped whenever one ends, so
   * a straggler from the session before -- or an event that lands after the
   * player has already gone -- changes nothing.
   */
  #run = 0
  /** Stop has been asked for, and the session has not said it is over. */
  #stopping = false
  #grace: ReturnType<typeof setTimeout> | null = null
  /** Told when a session is about to start, and when one ends of its own
   *  accord. See `onStart` and `onEnded`. */
  #startListeners = new Set<(source: ListenSource) => void>()
  #endListeners = new Set<(source: ListenSource) => void>()

  /** Which start is the newest: a slow look-up of where an older one was
   *  left must not start it after all. Bumped by Stop and a lock too. */
  #asked = 0
  /** Sentences said since where the article is was last written down. */
  #saidSince = 0
  /** What was last written down in this session, so the same place is not
   *  written twice -- a pause, then the Stop after it. */
  #placed: { storyId: StoryId; sentence: number } | null = null

  constructor() {
    // Gone with the key: a session reads the vault aloud.
    app.onLock(() => this.#lock())
    // Before a lock or the window going: where an article is, written down.
    app.onFlush(() => this.#reportPlace())
    // The sleep timer pauses a reading as it pauses the player.
    sleep.register({ pause: () => this.pause() })
  }

  /** How the media player reads aloud, on web access. */
  #streams: StreamedReading | null = null

  /** This window can play aloud: the desktop app, on a vault of its own or on
   *  a server, or a browser on web access, through its media player. */
  get available(): boolean {
    return isMock || (hasShell && !mobileShell) || isWeb
  }

  /** A reading here is the media player's: it draws it, and this store only
   *  mirrors it. */
  get streamed(): boolean {
    return isWeb && !isMock
  }

  /** Say how the media player reads aloud. Called once, by the player. */
  streamThrough(streams: StreamedReading): void {
    this.#streams = streams
  }

  /**
   * What the media player is reading now, or `null` when it is not reading
   * anything: kept in this store's own fields so the buttons that start and
   * stop a reading, and the screen, see it as they see a desktop session.
   */
  reflect(reading: { source: ListenSource; title: string; state: ListenState } | null): void {
    if (!this.streamed) return
    if (!reading) {
      if (this.active) this.#reset(this.error)
      return
    }
    this.active = true
    this.source = reading.source
    this.title = reading.title
    this.state = reading.state
  }

  /**
   * Be told when a session is about to start, with what it will read, before
   * whatever is being read is ended. Answers the way to stop being told.
   *
   * A registry rather than an import because the media player
   * (`player.svelte.ts`) imports this file -- it hands an article in Up Next
   * to it -- and Listen has to make the player pause when it starts.
   */
  onStart(listener: (source: ListenSource) => void): () => void {
    this.#startListeners.add(listener)
    return () => this.#startListeners.delete(listener)
  }

  /**
   * Be told when a session reaches its end on its own: the last sentence was
   * said, and nobody pressed Stop. Not for Stop, an error, a lock, or another
   * session replacing it -- the player moves on to the next thing in Up Next
   * only for a thing that was heard to the end.
   */
  onEnded(listener: (source: ListenSource) => void): () => void {
    this.#endListeners.add(listener)
    return () => this.#endListeners.delete(listener)
  }

  /** Whether `source` is what is being read now. */
  isReading(source: ListenSource): boolean {
    return this.active && this.source !== null && sameSource(this.source, source)
  }

  /** Start reading `source` aloud, ending whatever was being read. */
  async start(source: ListenSource, title: string): Promise<void> {
    this.error = null
    if (!this.available) {
      this.error = 'Listening needs the desktop app, on this computer.'
      return
    }
    if (this.streamed) {
      if (this.#streams) await this.#streams.start(source, title)
      else this.error = 'The player is not ready.'
      return
    }
    // An article begins where it was left; anything else at its top.
    const asked = ++this.#asked
    const from = source.type === 'story' ? await this.#leftAt(source.storyId) : 0
    if (asked !== this.#asked) return
    this.#tell(this.#startListeners, source)
    if (this.active) {
      // Where the one before had got to is written down first.
      void this.#reportPlace()
      // The shell would replace it anyway. Ending it here first means its
      // last events cannot land in the session about to begin.
      const before = this.#run
      this.#reset(null)
      try {
        await api.listenStop()
      } catch (e) {
        await quietly(e)
      }
      // Another start got in while that was being asked.
      if (before + 1 !== this.#run) return
    }

    const run = ++this.#run
    this.active = true
    this.state = 'preparing'
    this.title = title
    this.source = source
    this.sentences = []
    this.current = null
    this.#saidSince = 0
    this.#placed = null
    try {
      await listenStart(source, this.speed, (event) => this.#hear(run, event), from)
    } catch (e) {
      // It may already have ended, and said why, on the channel.
      if (run === this.#run) this.#reset(isLocked(e) ? null : errorMessage(e))
      await quietly(e)
    }
  }

  pause(): void {
    if (!this.active || this.state === 'paused') return
    if (this.streamed) return this.#streams?.pause()
    void this.#reportPlace()
    this.#send(() => api.listenPause())
  }

  resume(): void {
    if (!this.active || this.state !== 'paused') return
    if (this.streamed) return this.#streams?.resume()
    this.#send(() => api.listenResume())
  }

  /** Pause when playing, resume when paused. */
  toggle(): void {
    if (this.state === 'paused') this.resume()
    else this.pause()
  }

  /** Back a sentence. */
  back(): void {
    if (!this.active) return
    if (this.streamed) return this.#streams?.skip(-1)
    this.#send(() => api.listenSkip(-1))
  }

  /** Forward a sentence. */
  forward(): void {
    if (!this.active) return
    if (this.streamed) return this.#streams?.skip(1)
    this.#send(() => api.listenSkip(1))
  }

  setSpeed(speed: number): void {
    this.speed = speed
    try {
      localStorage.setItem(SPEED_KEY, String(speed))
    } catch {
      // Not kept; this session still has it.
    }
    if (this.streamed) this.#streams?.setSpeed(speed)
    else if (this.active) this.#send(() => api.listenSpeed(speed))
  }

  stop(): void {
    // A start still looking up where to begin does not begin.
    this.#asked += 1
    if (this.streamed) {
      if (this.active) this.#streams?.stop()
      return
    }
    if (!this.active || this.#stopping) return
    void this.#reportPlace()
    this.#stopping = true
    const run = this.#run
    void api.listenStop().then(
      () => {
        if (run !== this.#run) return
        // The session answers Stop with `ended`, which is what puts
        // everything back. Should it not, the player does not stay up over a
        // session that is over.
        if (this.#grace) clearTimeout(this.#grace)
        this.#grace = setTimeout(() => {
          if (run === this.#run) this.#reset(null)
        }, ENDED_GRACE_MS)
      },
      async (e: unknown) => {
        if (run === this.#run) this.#reset(isLocked(e) ? null : errorMessage(e))
        await quietly(e)
      },
    )
  }

  /** One control, sent to the shell; a refusal is shown and the session goes on. */
  #send(call: () => Promise<void>) {
    const run = this.#run
    void call().catch(async (e: unknown) => {
      if (run === this.#run && !isLocked(e)) this.error = errorMessage(e)
      await quietly(e)
    })
  }

  /** One thing the session reported. */
  #hear(run: number, event: ListenEvent) {
    if (run !== this.#run || !this.active) return
    switch (event.type) {
      case 'state':
        this.state = event.state
        break
      case 'saying':
        // Counted over the whole text, wherever the session began, so the
        // number is a place to begin again from.
        this.sentences[event.index] = event.text
        this.current = event.index
        if (++this.#saidSince >= PLACE_EVERY) void this.#reportPlace()
        break
      case 'trouble':
        // The session carries on, so the player stays.
        this.error = event.message
        break
      case 'ended': {
        // Read before the reset, which clears both. A Stop is also answered
        // with `ended`, and with no error: only `#stopping` tells it from
        // the end of the text.
        const source = this.source
        const ofItsOwn = !this.#stopping && event.error === null
        // Cut short: where it got to is written down, as at a Stop. Heard to
        // the end, the player says it was (`onEnded`), and the next Listen
        // starts at the top.
        if (!ofItsOwn) void this.#reportPlace()
        this.#reset(event.error)
        if (ofItsOwn && source) this.#tell(this.#endListeners, source)
        break
      }
    }
  }

  /** The sentence to begin an article at: where it was left, or its top. */
  async #leftAt(storyId: StoryId): Promise<number> {
    return resumeSentence(await upnext.lookup({ type: 'story', id: storyId }))
  }

  /**
   * Write down the sentence an article being read aloud is at, so the next
   * Listen picks it up there. Nothing for a mail thread or a brief, before
   * the first sentence, or when it is where it was last written down.
   */
  #reportPlace(): Promise<unknown> {
    const source = this.source
    const sentence = this.current
    this.#saidSince = 0
    if (this.streamed || !this.active || source?.type !== 'story' || sentence === null) {
      return Promise.resolve()
    }
    const placed = this.#placed
    if (placed?.storyId === source.storyId && placed.sentence === sentence) {
      return Promise.resolve()
    }
    this.#placed = { storyId: source.storyId, sentence }
    return upnext.report({ what: { type: 'story', id: source.storyId }, mode: 'listen', sentence })
  }

  /** Call each listener. One that throws must not stop the session, or the rest. */
  #tell(listeners: Set<(source: ListenSource) => void>, source: ListenSource) {
    for (const listener of [...listeners]) {
      try {
        listener(source)
      } catch {
        // A listener's trouble is its own.
      }
    }
  }

  /** Back to nothing, keeping `error` for the player to show. */
  #reset(error: string | null) {
    this.#run += 1
    this.#stopping = false
    if (this.#grace) clearTimeout(this.#grace)
    this.#grace = null
    this.active = false
    this.state = null
    this.title = ''
    this.source = null
    this.sentences = []
    this.current = null
    this.error = error
  }

  #lock() {
    this.#asked += 1
    if (this.active && !this.streamed) void api.listenStop().catch(() => {})
    this.#reset(null)
  }
}

export const listening = new Listening()
