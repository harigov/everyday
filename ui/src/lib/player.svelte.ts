// The one player: every podcast episode, every recording and film in Files,
// the daily podcast. One media element for the whole window, mounted once by
// `PlayerHost.svelte` in `App.svelte` and handed here with `attach`, so
// switching apps never stops what is playing.
//
// It plays files only -- `playUrl(id)`, which answers `Range`: the files
// protocol, or on Linux the shell's loopback server, since WebKitGTK plays no
// media from a custom scheme -- never a remote address: an episode is
// downloaded first. An
// article in Up Next is heard through Listen (`listen.svelte.ts`) instead,
// and the queue moves on when either ends.
//
// Progress goes to the service with `record_progress` every 15 s while
// playing, on pause, on seek and at the end, so where something was left and
// what of it was heard are remembered -- see `docs/plans/podcasts.md`. What
// is loaded is also kept on this device, as ids and a place, so that a
// reload or an unlock brings it back, paused where it was (`restore`); and a
// reading aloud writes down the sentence it is at, so the next Listen of the
// article begins there (`docs/plans/podcast-topics.md`).
//
// Three rules shape most of what is below:
//
//   1. What was *heard* is the contiguous stretch played since the last
//      report. A seek closes it, so a jump over twenty minutes is never
//      counted as twenty minutes listened to.
//   2. Reports are sent in order, one after another. A pause and a periodic
//      tick can fall within a moment of each other, and the service keeps the
//      position of whichever arrives last.
//   3. The queue moves on from what was heard to the end and from nothing
//      else. Stop, an error, a lock and a replaced session do not advance it.
//
// A conversation with the assistant out loud shares the speakers, so a voice
// session pauses whatever is playing -- this and Listen -- and, when it ends,
// picks it up where it was (`pauseForVoice`, `resumeAfterVoice`; Settings →
// Feed says whether to). `voice.svelte.ts` calls them: this file cannot
// import it, since the voice store reads the screen and the screen reads
// this. And `playingAt` is what is playing, sent with every message so
// "what did he just say?" has a place in a recording to be answered from.
//
// CONTRACT (laid by the supervisor; agent F implements the bodies, agents G1
// and G2 code against the public names): keep every public name and
// signature below.

import { api, listenAudioUrl, listenTimelineUrl, mediaUrl, playUrl } from './api'
import { pinned } from './appwindow'
import { isIOS } from './longpress'
import { isReadable } from './documents'
import { sourceLabel } from './feed'
import { feed } from './feed.svelte'
import { library } from './library.svelte'
import { listening } from './listen.svelte'
import {
  fetchTimeline,
  newStreamName,
  resumeSentence,
  sentenceAt,
  type Timeline,
} from './listen-stream'
import { notify } from './notify.svelte'
import { playRequestForEpisode, playRequestForFile } from './podcast'
import { reader } from './reader.svelte'
import { sleep } from './sleep.svelte'
import { app, errorMessage } from './state.svelte'
import {
  VaultError,
  type Consumption,
  type ContentRef,
  type EnclosureKind,
  type FileEntry,
  type FileId,
  type ListenSource,
  type NewsSource,
  type PlayingAt,
  type ProgressReport,
  type QueueItem,
  type Span,
  type Story,
} from './types'
import { upnext } from './upnext.svelte'

/** The speeds the player offers. */
export const PLAYER_SPEEDS = [0.8, 1, 1.2, 1.5, 1.75, 2, 2.5] as const

/** Where the chosen speed is kept, on this device. See `listen.svelte.ts`. */
const SPEED_KEY = 'jatayu.player.speed'

/** How much playing passes between two reports, in real time. */
const REPORT_EVERY_MS = 15_000

/**
 * How far playback may move between two clock ticks and still be one
 * stretch. A tick is a quarter of a second of real time -- up to a second of
 * the recording at the fastest speed -- and a coarser clock still is well
 * inside this; a jump the element did not announce is not.
 */
const GAP_MS = 5_000

/** The shortest stretch worth writing down. */
const MIN_HEARD_MS = 1_000

/** A start this close to the end is the end: start from the top. */
const NEAR_END_MS = 3_000

/** Fallback skips, until Settings → Feed is read. */
const SKIP_BACK_S = 15
const SKIP_FORWARD_S = 30

/** How often a reading in a browser tells the server where it is. */
const READING_REPORT_MS = 5_000

/**
 * How often a reading in a browser writes down the sentence it is at while
 * it plays, so the next Listen picks it up there. Its pauses, a stop and the
 * page going say it at once.
 */
const READING_PLACE_MS = 30_000

/** Where what is loaded is kept on this device, to be found again after a reload. */
const NOW_KEY = 'jatayu.player.now'

/** The speed kept from last time, or normal speed. */
function savedSpeed(): number {
  try {
    const kept = Number(localStorage.getItem(SPEED_KEY))
    return Number.isFinite(kept) && kept >= 0.5 && kept <= 3 ? kept : 1
  } catch {
    return 1
  }
}

/**
 * What is loaded, kept on this device so that a reload -- or an unlock --
 * finds it again (`restore`): ids and a place, and never a title or a show's
 * name. localStorage is not sealed, and what somebody listens to is theirs;
 * an id says nothing to anyone without the vault.
 */
interface Kept {
  what: ContentRef
  fileId: FileId
  kind: EnclosureKind
  fromQueue: boolean
  positionMs: number
  /** When it was at `positionMs`, in ms since the epoch: weighed against the server's `lastAt`. */
  at: number
}

/**
 * Only the main window keeps it. A window of one app has a player too, but
 * the main window is where it is looked for after a reload, and two windows
 * writing the one key would each bring back the other's.
 */
const KEEPS = pinned === null

function readKept(): Kept | null {
  if (!KEEPS) return null
  try {
    const raw = localStorage.getItem(NOW_KEY)
    return raw ? keptFrom(JSON.parse(raw)) : null
  } catch {
    return null
  }
}

/** `value` when it is what `writeKept` writes, else `null`: a key from an older build, or garbled. */
function keptFrom(value: unknown): Kept | null {
  if (!value || typeof value !== 'object') return null
  const v = value as Record<string, unknown>
  const what = v.what as Record<string, unknown> | null | undefined
  const types: unknown[] = ['story', 'file', 'item']
  if (!what || !types.includes(what.type) || typeof what.id !== 'string' || !what.id) return null
  if (typeof v.fileId !== 'string' || !v.fileId) return null
  if (v.kind !== 'audio' && v.kind !== 'video') return null
  const positionMs = Number(v.positionMs)
  const at = Number(v.at)
  if (!Number.isFinite(positionMs) || positionMs < 0 || !Number.isFinite(at)) return null
  return {
    what: { type: what.type, id: what.id } as ContentRef,
    fileId: v.fileId,
    kind: v.kind,
    fromQueue: v.fromQueue === true,
    positionMs: Math.round(positionMs),
    at,
  }
}

function writeKept(kept: Kept | null): void {
  if (!KEEPS) return
  try {
    if (kept) localStorage.setItem(NOW_KEY, JSON.stringify(kept))
    else localStorage.removeItem(NOW_KEY)
  } catch {
    // Not kept: a reload starts with nothing loaded, as it always did.
  }
}

/** The vault says the thing is not there any more. */
function isGone(e: unknown): boolean {
  return e instanceof VaultError && e.code === 'not_found'
}

/**
 * A reading aloud, played as an audio file the server is still making (web
 * access; see `listen-stream.ts`): what is read, the sentence it began at,
 * and the stream's name, to ask where its sentences begin.
 */
export interface Reading {
  source: ListenSource
  from: number
  stream: string
}

/** What to play. */
export interface PlayRequest {
  /** What it is: for progress, Up Next and "is this playing". */
  what: ContentRef
  fileId: FileId
  kind: EnclosureKind
  title: string
  /** The show, the folder. */
  source: string
  /** A picture to show beside it: an address the webview may load. */
  artwork?: string | null
  /** Where to start, in ms. Absent: where it was left, else `introMs`, else the start. */
  startMs?: number | null
  /**
   * Where to start when there is nowhere to resume from: the end of a show's
   * intro. Unlike `startMs`, never over a place it was left at -- whether
   * there is one is the server's word, asked as it is played, and not a
   * list's that may not have been read yet.
   */
  introMs?: number | null
  durationMs?: number | null
  /** The show's own speed, over the player's. */
  speed?: number | null
  /** Played from Up Next: when it ends, the next entry plays (if autoplay). */
  fromQueue?: boolean
  /** A reading aloud rather than a file: `fileId` is then empty. */
  reading?: Reading | null
}

/** What the element says went wrong, in words. */
function mediaErrorText(error: MediaError | null): string {
  switch (error?.code) {
    case 1:
      return 'Playback was stopped.'
    case 2:
      return 'The file could not be read.'
    case 3:
      return 'The file is damaged, or is not something this window can decode.'
    case 4:
      return 'This is not a kind of file this window can play.'
    default:
      return 'This could not be played.'
  }
}

class Player {
  /** What is loaded; `null` when nothing is. */
  current = $state<PlayRequest | null>(null)
  playing = $state(false)
  /** Waiting for data. */
  buffering = $state(false)
  positionMs = $state(0)
  durationMs = $state(0)
  /** The chosen speed, kept on this device. */
  speed = $state(savedSpeed())
  volume = $state(1)
  muted = $state(false)
  /** The panel is open: Up Next, the controls, and a video's picture. */
  expanded = $state(false)
  /** Why it could not play. */
  error = $state<string | null>(null)

  #el: HTMLMediaElement | null = null
  #detach: (() => void) | null = null
  /** The speed this device chose, apart from a show's own for what is loaded. */
  #deviceSpeed = savedSpeed()
  /** Where to jump once the file's length is known: set before it is. */
  #pendingStart: number | null = null
  /** Which `play` is the newest. A slow lookup for an older one must not start it. */
  #token = 0

  /** The stretch being played, in ms of the recording. `null` while none is. */
  #heardFrom: number | null = null
  #heardTo = 0
  /** Something has played, or moved, since the last report. */
  #unsent = false
  #lastSentAt = 0
  /** Reports sent and not yet answered, so a flush can wait for them. */
  #sending: Promise<unknown> = Promise.resolve()

  /**
   * What is loaded was brought back by `restore` and nobody has pressed
   * anything since: a file that will not load then is let go of without a
   * word, as if it had never come back.
   */
  #restored = false

  /**
   * The newest timeline of the reading playing (web access), as the server
   * answered the page's word on where it is (`#tellReading`) -- every few
   * seconds while it plays, and at each pause. What says which sentence it is
   * at without asking for the timeline again.
   */
  #timeline: { stream: string; line: Timeline } | null = null
  /** When the timeline was last asked for only to say where a reading is. */
  #timelineAskedAt = 0

  /** What the queue is playing aloud through Listen, so its end is the queue's. */
  #listened: ContentRef | null = null

  /**
   * What a voice session paused, to be picked up when it ends: the media
   * that was playing and the story Listen was reading, either or neither.
   */
  #held: { media: ContentRef | null; listen: ListenSource | null } | null = null
  /**
   * The second the media is at, whole. Read by `playingAt`, so what is
   * on screen is told again when the position has moved on -- once a second,
   * where `positionMs` changes four times a second -- and the position sent
   * with a typed message is never more than a second old.
   */
  #second = $state(0)

  constructor() {
    app.onLock(() => this.#lock())
    // Before a lock or the window closing: where it is is written first.
    app.onFlush(() => this.#flush())
    // Reading aloud and playing cannot share the speakers.
    listening.onStart((source) => this.#listenStarting(source))
    listening.onEnded((source) => void this.#listenEnded(source))
    // The sleep timer pauses it, and turns it down over its last seconds.
    sleep.register({ pause: () => this.pause(), fade: (level) => this.#fade(level) })
    // In a browser, reading aloud is this player's: Listen asks it to, and
    // is told what it is doing.
    if (listening.streamed) {
      listening.streamThrough({
        start: (source, title) => this.playListen(source, title),
        stop: () => {
          if (this.current?.reading) this.stop()
        },
        pause: () => this.pause(),
        resume: () => this.resume(),
        skip: (by) => void this.#readingSkip(by),
        setSpeed: (speed) => this.setSpeed(speed),
      })
      $effect.root(() => {
        $effect(() => {
          const current = this.current
          const reading = current?.reading
          listening.reflect(
            reading && current
              ? {
                  source: reading.source,
                  title: current.title,
                  state: this.buffering ? 'preparing' : this.playing ? 'playing' : 'paused',
                }
              : null,
          )
        })
      })
    }
  }

  /** Whether what is loaded is a reading aloud, which moves by sentences. */
  get reading(): boolean {
    return !!this.current?.reading
  }

  /** This window can play: anywhere the files protocol serves files. */
  get available(): boolean {
    return true
  }

  /** What is loaded is a video. */
  get video(): boolean {
    return this.current?.kind === 'video'
  }

  /** Whether `what` is what is loaded (playing or paused). */
  isCurrent(what: ContentRef): boolean {
    const c = this.current?.what
    return !!c && c.type === what.type && c.id === what.id
  }

  /** Whether `what` is playing now. */
  isPlaying(what: ContentRef): boolean {
    return this.playing && this.isCurrent(what)
  }

  // ── the element ──────────────────────────────────────────────────────

  /** Hand over the one media element (`PlayerHost.svelte`). */
  attach(element: HTMLMediaElement): void {
    this.detach()
    this.#el = element
    element.volume = this.volume
    element.muted = this.muted

    const on: [string, () => void][] = [
      ['timeupdate', () => this.#tick()],
      ['durationchange', () => this.#measured()],
      ['loadedmetadata', () => this.#loaded()],
      ['play', () => (this.playing = true)],
      ['playing', () => this.#started()],
      ['pause', () => this.#paused()],
      ['waiting', () => (this.buffering = true)],
      ['canplay', () => (this.buffering = false)],
      ['seeking', () => this.#seeking()],
      ['seeked', () => this.#seeked()],
      ['ended', () => void this.#ended()],
      ['error', () => this.#failed()],
      ['ratechange', () => this.#rated()],
    ]
    for (const [name, handler] of on) element.addEventListener(name, handler)
    this.#detach = () => {
      for (const [name, handler] of on) element.removeEventListener(name, handler)
    }
    this.#setSessionActions()
  }

  detach(): void {
    this.#detach?.()
    this.#detach = null
    this.#clearSessionActions()
    this.#el = null
  }

  // ── playing ──────────────────────────────────────────────────────────

  /** Load `request` and play it, ending whatever was loaded (its progress reported first). */
  async play(request: PlayRequest): Promise<void> {
    const el = this.#el
    const token = ++this.#token
    this.error = null
    this.#restored = false

    // What is already loaded, and is the same: carry on rather than start over.
    const loaded = this.current
    const same = request.reading
      ? loaded?.reading?.stream === request.reading.stream
      : !loaded?.reading && loaded?.fileId === request.fileId
    if (el && loaded && this.isCurrent(request.what) && same) {
      this.#listened = null
      // Asked for again from somewhere else -- Up Next, after the Feed -- it
      // takes on the new request's say over what follows it and how fast.
      this.current = { ...loaded, ...request, startMs: loaded.startMs }
      if (request.speed != null) el.playbackRate = request.speed
      if (request.startMs != null) this.seek(request.startMs)
      this.resume()
      return
    }

    // The thing before it: where it got to is written down, and it stops.
    this.#sync()
    this.#report()
    this.#listened = null
    // A reading on the desktop's speakers ends; one in a browser is this
    // player's own, and is being replaced right here.
    if (listening.active && !listening.streamed) listening.stop()
    el?.pause()

    if (!el) {
      this.error = 'The player is not ready.'
      return
    }
    // The server's word on where it was left, unless a place was asked for.
    // Looked up before anything is changed, so a slow answer leaves the last
    // thing playing a moment longer rather than a silent player.
    // A reading begins where it was asked to, at a sentence, never at a time.
    const start = request.reading ? 0 : (request.startMs ?? (await this.#resumeAt(request)))
    const src = request.reading
      ? listenAudioUrl(request.reading.source, request.reading.from, request.reading.stream)
      : await playUrl(request.fileId)
    if (token !== this.#token) return

    this.#resetStretch()
    this.current = request
    this.positionMs = start
    this.durationMs = request.durationMs ?? 0
    this.playing = false
    this.buffering = true
    this.#unsent = false
    const speed = request.speed ?? this.#deviceSpeed
    this.speed = speed
    this.#pendingStart = start > 0 ? start : null
    this.#timeline = null
    // Kept to be found again after a reload; a reading is not (its place is
    // a sentence, kept with the article), and so what it replaced is not
    // either -- it is no longer what is loaded. As of no time: nothing has
    // been played here yet, so the server's word on it, when it has one, is
    // the newer.
    if (request.reading) writeKept(null)
    else this.#keep(request, start, 0)
    // Fetched in full again, after a restore asked for only its header.
    el.preload = 'auto'
    el.defaultPlaybackRate = speed
    el.src = src
    el.playbackRate = speed
    // Not every webview takes a start before the length is known; the
    // `loadedmetadata` handler makes sure of it.
    this.#describe(request)
    if (!upnext.settings) void upnext.loadSettings()
    try {
      await el.play()
    } catch (e) {
      // A newer load interrupting this one is not a failure.
      if (token !== this.#token || (e instanceof DOMException && e.name === 'AbortError')) return
      this.playing = false
      this.buffering = false
      this.error =
        e instanceof DOMException && e.name === 'NotAllowedError'
          ? 'Press play to start.'
          : errorMessage(e)
    }
  }

  /**
   * Read `source` aloud in this player (web access): an audio file the
   * server makes as it is played, from sentence `from` -- absent, where an
   * article was left, or its top. Asked again for what it is already
   * reading, it carries on rather than starting over.
   */
  async playListen(
    source: ListenSource,
    title: string,
    from?: number,
    fromQueue = false,
  ): Promise<void> {
    const loaded = this.current?.reading
    if (loaded && sameSource(loaded.source, source) && !from) {
      this.resume()
      return
    }
    // Only an article keeps where it was read to: a mail thread's briefing
    // and a brief are made again each time.
    if (from === undefined) {
      from =
        source.type === 'story'
          ? resumeSentence(await upnext.lookup({ type: 'story', id: source.storyId }))
          : 0
    }
    await this.play({
      what: readingRef(source),
      fileId: '',
      kind: 'audio',
      title,
      source: source.type === 'story' ? 'Read aloud' : source.type === 'brief' ? 'Brief' : 'Mail',
      startMs: 0,
      durationMs: null,
      // Up Next's only when it asked: an article started by hand does not
      // inherit the queue's claim from the reading it replaces.
      fromQueue,
      reading: { source, from, stream: newStreamName() },
    })
  }

  /**
   * Move a reading by `by` sentences: from the one playing, which the
   * stream's timeline says, start a new stream. Also how a reading whose
   * connection went during a long pause is picked up (`by` 0).
   */
  async #readingSkip(by: number): Promise<void> {
    const current = this.current
    const reading = current?.reading
    if (!current || !reading) return
    // Presses that land while the place is still being worked out, or before
    // the stream they asked for has begun to play, add up: two forwards are
    // two sentences, and one new stream.
    this.#skipBy += by
    if (this.#skipping) return
    this.#skipping = true
    let at: number
    if (this.#skipFrom !== null) {
      at = this.#skipFrom
    } else {
      const ms = Math.round((this.#el?.currentTime ?? 0) * 1000)
      const line = await fetchTimeline(reading.stream)
      at = line ? sentenceAt(line, ms) : reading.from
    }
    this.#skipping = false
    const total = this.#skipBy
    this.#skipBy = 0
    if (this.current !== current) return
    const from = Math.max(0, at + total)
    this.#skipFrom = from
    await this.play({
      ...current,
      startMs: 0,
      reading: { ...reading, from, stream: newStreamName() },
    })
  }

  /** Sentences asked to move by while the place was being worked out. */
  #skipBy = 0
  #skipping = false
  /** Where the last skip asked to begin, until its stream plays. */
  #skipFrom: number | null = null

  /**
   * Tell the server where a reading has got to, and whether it is playing:
   * what keeps it making sentences only about a minute ahead
   * (`jatayu_server::listen_stream`). Every few seconds while it plays, and
   * at once at a pause or a start.
   */
  #tellReading(force = false): void {
    const reading = this.current?.reading
    const el = this.#el
    if (!reading || !el) return
    const now = Date.now()
    if (!force && now - this.#toldAt < READING_REPORT_MS) return
    this.#toldAt = now
    const stream = reading.stream
    const url = `${listenTimelineUrl(stream)}&at=${Math.round(el.currentTime * 1000)}&playing=${el.paused ? 0 : 1}`
    // The answer is the stream's timeline, kept: what says which sentence is
    // playing when that is to be written down, with no request of its own.
    void fetch(url, { cache: 'no-store', keepalive: true })
      .then(async (res) => {
        if (!res.ok) return
        const line = (await res.json()) as Timeline
        if (this.current?.reading?.stream === stream) this.#timeline = { stream, line }
      })
      .catch(() => {})
  }
  #toldAt = 0

  /** Play an Up Next entry: its file in the player, or an article through Listen. */
  async playItem(item: QueueItem): Promise<void> {
    const entry = item.entry
    const what = entry.what

    if (item.play) {
      const { speed, artwork } = await this.#showOf(item)
      await this.play({
        what,
        fileId: item.play.fileId,
        kind: item.play.kind,
        title: entry.title,
        source: entry.source || item.sourceTitle,
        artwork,
        startMs: item.play.startMs ?? null,
        durationMs: item.play.durationMs ?? entry.durationMs ?? null,
        speed,
        fromQueue: true,
      })
      return
    }

    // An episode with no file yet cannot be played; it is fetched, not streamed.
    if (item.story?.media) {
      if (!item.downloading) void upnext.download(item.story.id)
      notify.info('That episode is being downloaded. It plays from your files when it is there.')
      return
    }

    // An article is heard through Listen, or read where Listen cannot.
    if (what.type === 'story') {
      await this.#listen(item)
      return
    }

    // What is to be read, not played: opened, and the queue stops there.
    if (what.type === 'file' && item.file) {
      if (isReadable(item.file)) await reader.openFile(item.file.id)
      else if (await app.goTo('files')) notify.info('Find that file in Files.')
      return
    }
    if (what.type === 'item') {
      if (!(await app.goTo('library'))) return
      await library.open(what.id)
    }
  }

  /**
   * Play a recording or a film from Files at `ms`, or jump there when it is
   * the one already loaded -- a transcript's time, a chapter, a `#t=` link.
   * `false` for a file with nothing to play (not a recording, or gone).
   * `play` does the seeking for the loaded file, so a click on a time in
   * what is playing does not start it over.
   */
  async playFileAt(file: FileEntry, ms: number): Promise<boolean> {
    const request = playRequestForFile(file)
    if (!request) return false
    const start = Number.isFinite(ms) ? Math.max(0, Math.round(ms)) : 0
    await this.play({ ...request, startMs: start })
    return true
  }

  /** Play what comes after the current thing in Up Next. */
  async playNext(): Promise<void> {
    const what = this.current?.what ?? this.#listened
    const next = this.#nextOf(what)
    if (next) await this.playItem(next)
    else this.stop()
  }

  pause(): void {
    this.#el?.pause()
  }

  resume(): void {
    const el = this.#el
    if (!el || !this.current) return
    this.error = null
    this.#restored = false
    // A reading whose connection went while it was paused, or that ended
    // with nothing left to send: picked up again from the sentence it was at.
    if (this.current.reading && el.error) {
      void this.#readingSkip(0)
      return
    }
    // Played to the end and pressed again: from the top.
    if (el.ended) el.currentTime = 0
    void el.play().catch((e: unknown) => {
      if (e instanceof DOMException && e.name === 'AbortError') return
      this.playing = false
      this.error = errorMessage(e)
    })
  }

  toggle(): void {
    if (this.playing) this.pause()
    else this.resume()
  }

  /** Jump to `ms`. */
  seek(ms: number): void {
    const el = this.#el
    if (!el || !this.current) return
    // A reading has no length to seek in; it moves by sentences.
    if (this.current.reading) return
    const longest = this.durationMs > 0 ? this.durationMs : Number.POSITIVE_INFINITY
    const to = Math.round(Math.min(Math.max(0, ms), longest))
    // What was heard up to here is written down before the jump, and the
    // stretch ends: where it lands is a new one.
    this.#sync()
    this.#report()
    this.#moveTo(el, to)
  }

  /** Put the element at `to` ms, and say so, once what was heard before it is reported. */
  #moveTo(el: HTMLMediaElement, to: number): void {
    // Somebody moved it -- the scrubber, a skip, a topic, Skip ad: what was
    // brought back after a reload is theirs now, and a file that will not
    // load is said, not let go of in silence.
    this.#restored = false
    // Closed whether or not the report took it: a stretch begun by the last
    // report and not yet played on is nothing, and where this lands is a new one.
    this.#resetStretch()
    el.currentTime = to / 1000
    this.positionMs = to
    this.#unsent = true
    // Not loaded far enough yet to have taken a start -- just restored, and
    // not played: this, and not the start it was waiting for, is where it
    // is to begin.
    if (this.#pendingStart !== null) this.#pendingStart = to > 0 ? to : null
  }

  /**
   * Step over `span` -- an ad -- to its end, counting it as heard: what was
   * stepped over on purpose is not what keeps an episode from being finished.
   * Nothing for a reading, or when nothing is loaded.
   */
  jumpOver(span: Span): void {
    const el = this.#el
    const current = this.current
    if (!el || !current || current.reading) return
    const longest = this.durationMs > 0 ? this.durationMs : Number.POSITIVE_INFINITY
    const to = Math.round(Math.min(Math.max(0, span.endMs), longest))
    const from = Math.round(Math.min(Math.max(0, span.startMs), to))
    // What was played up to here is written down first and the stretch ends,
    // as at any jump; then the stretch stepped over, as heard and with where
    // it ends as the place. In that order, after whatever is on its way.
    this.#sync()
    this.#report()
    if (to > from) void this.#queue(current, to, { startMs: from, endMs: to }, false)
    this.#moveTo(el, to)
  }

  /**
   * After a reload or an unlock: load what was playing when the page went,
   * paused where it was left, so the player is there to press Play on. Kept
   * on this device as ids and a position only. Nothing when nothing was, or
   * when it is gone or finished.
   */
  async restore(): Promise<void> {
    const el = this.#el
    if (!el || this.current) return
    const kept = readKept()
    if (!kept) return
    // A play, a stop or a lock while this is looking things up wins.
    const token = ++this.#token
    try {
      await this.#restore(el, kept, token)
    } catch {
      // Quietly: a player that did not come back is one somebody presses
      // Play on, as before there was any of this. What is kept stays for
      // the next try; only what is gone or finished is let go of.
    }
  }

  async #restore(el: HTMLMediaElement, kept: Kept, token: number): Promise<void> {
    const overtaken = () => token !== this.#token || this.current !== null || this.#el !== el
    // The server's word on it, which another device may have moved on.
    const stored = await upnext.lookup(kept.what)
    if (overtaken()) return
    if (stored?.finished) {
      writeKept(null)
      return
    }
    let request: PlayRequest | null
    try {
      request = await this.#requestFor(kept, stored)
    } catch (e) {
      if (isGone(e)) writeKept(null)
      throw e
    }
    if (overtaken()) return
    if (!request) {
      writeKept(null)
      return
    }

    // The newer place: this device's, when its last report never arrived --
    // the page went first -- else the server's.
    const told = stored ? Date.parse(stored.lastAt) : Number.NaN
    const mine = !stored || !Number.isFinite(told) || kept.at > told
    let position = mine ? kept.positionMs : (stored?.positionMs ?? 0)
    const length = request.durationMs ?? stored?.durationMs ?? 0
    // Left at its very end: from the top, as `#resumeAt` would start it.
    if (length > 0 && position >= length - NEAR_END_MS) position = 0

    const src = await playUrl(request.fileId)
    if (overtaken()) return

    // Loaded as `play` loads it, and not played: a page may not start sound
    // by itself, and nobody asked it to. `resume` plays it from here.
    this.#resetStretch()
    this.current = request
    this.positionMs = position
    this.#second = Math.floor(position / 1000)
    this.durationMs = request.durationMs ?? 0
    this.playing = false
    this.buffering = false
    this.error = null
    this.#unsent = false
    const speed = request.speed ?? this.#deviceSpeed
    this.speed = speed
    this.#pendingStart = position > 0 ? position : null
    this.#timeline = null
    // Only its header until it is played: a phone need not fetch an episode
    // over the network for having been reloaded.
    el.preload = 'metadata'
    el.defaultPlaybackRate = speed
    el.src = src
    el.playbackRate = speed
    this.#restored = true
    this.#describe(request)
    this.#setSessionState('paused')
    this.#updatePosition()
    this.#keep(request, position, mine ? kept.at : told)
    // This device's place was the newer, and the server never heard it. Not
    // a place it was only loaded at, where nothing was played to tell of.
    if (mine && kept.at > 0 && position > 0 && position !== stored?.positionMs) {
      void this.#queue(request, position, null, false)
    }
  }

  /**
   * What to play for what was kept, looked up afresh -- the show's speed and
   * picture now, the file the story links now. `null` when there is nothing
   * to play: the download was removed, the file trashed.
   */
  async #requestFor(kept: Kept, stored: Consumption | undefined): Promise<PlayRequest | null> {
    const what = kept.what
    let request: PlayRequest | null
    if (what.type === 'story') {
      const story = await api.story(what.id)
      const show = await this.#sourceQuietly(story)
      request = playRequestForEpisode(
        story,
        show ? sourceLabel(show) : '',
        show?.podcast,
        show?.icon ? mediaUrl(show.icon) : null,
        true,
      )
    } else if (what.type === 'file') {
      request = playRequestForFile((await api.getFile(what.id)).file)
    } else {
      // A Library item has no request of its own to make: what the record
      // says of it, with the file that was playing.
      request = stored
        ? {
            what,
            fileId: kept.fileId,
            kind: kept.kind,
            title: stored.title,
            source: stored.source,
            durationMs: stored.durationMs ?? null,
          }
        : null
    }
    return request && { ...request, fromQueue: kept.fromQueue }
  }

  /** Jump by `seconds`, back when negative. */
  skip(seconds: number): void {
    if (this.current?.reading) {
      void this.#readingSkip(Math.sign(seconds))
      return
    }
    this.seek(this.positionMs + seconds * 1000)
  }

  setSpeed(speed: number): void {
    this.#deviceSpeed = speed
    this.speed = speed
    try {
      localStorage.setItem(SPEED_KEY, String(speed))
    } catch {
      // Not kept; this session still has it.
    }
    if (this.#el) {
      this.#el.defaultPlaybackRate = speed
      this.#el.playbackRate = speed
    }
  }

  setVolume(volume: number): void {
    this.volume = Math.min(1, Math.max(0, volume))
    if (this.#el) this.#el.volume = this.volume
    // Raising it again is what somebody pressing "louder" on a muted player means.
    if (this.volume > 0 && this.muted) this.toggleMute()
  }

  toggleMute(): void {
    this.muted = !this.muted
    if (this.#el) this.#el.muted = this.muted
  }

  /** Mark what is loaded finished and move on. */
  async finish(): Promise<void> {
    const current = this.current
    if (!current) return
    const next = this.#nextOf(current.what)
    await this.#reportFinished(current, this.positionMs)
    // Asked for something else while the report was on its way: leave it be.
    if (this.current !== current) return
    if (next) await this.playItem(next)
    else this.stop()
  }

  /** Stop and unload, reporting progress first. */
  stop(): void {
    this.#token += 1
    this.#sync()
    this.#report()
    // Put away on purpose: nothing to bring back after a reload.
    writeKept(null)
    this.#unload()
  }

  // ── what the element reports ─────────────────────────────────────────

  /** The clock moved. */
  #tick(): void {
    const el = this.#el
    if (!el || !this.current) return
    // A phone slows the page's own clocks to a crawl while it is locked, but
    // keeps telling it where playback is: the sleep timer looks here too.
    sleep.check()
    this.#tellReading()
    // Not loaded far enough to have taken its start: the element's clock is
    // not where it is yet.
    if (this.#pendingStart !== null) return
    const ms = Math.round(el.currentTime * 1000)
    this.positionMs = ms
    this.#second = Math.floor(ms / 1000)
    if (this.playing && !el.seeking) {
      if (this.#heardFrom === null) {
        this.#heardFrom = ms
        this.#heardTo = ms
      } else if (ms >= this.#heardTo && ms - this.#heardTo <= GAP_MS) {
        this.#heardTo = ms
      } else {
        // A jump that was not announced: what came before it ends where it was.
        this.#unsent = true
        this.#report({ at: this.#heardTo })
        this.#heardFrom = ms
        this.#heardTo = ms
      }
      this.#unsent = true
      // A reading's place is a sentence, worth writing down less often.
      const every = this.current.reading ? READING_PLACE_MS : REPORT_EVERY_MS
      if (Date.now() - this.#lastSentAt >= every) this.#report({ carryOn: true })
    }
    this.#updatePosition()
  }

  /** Read where the element is, for a report that cannot wait for the next tick. */
  #sync(): void {
    const el = this.#el
    // Before the element has taken its start -- restored and not yet played --
    // its clock says the top, and the place is still where it was put.
    if (!el || !this.current || this.#pendingStart !== null) return
    this.positionMs = Math.round(el.currentTime * 1000)
    this.#extend(this.positionMs)
  }

  /** The recording's length became known or changed. */
  #measured(): void {
    const seconds = this.#el?.duration
    if (seconds !== undefined && Number.isFinite(seconds) && seconds > 0) {
      this.durationMs = Math.round(seconds * 1000)
    }
  }

  /** The file's header is read: now a start can be taken. */
  #loaded(): void {
    this.#measured()
    const el = this.#el
    if (el && this.#pendingStart !== null) {
      el.currentTime = this.#pendingStart / 1000
      this.#pendingStart = null
    }
  }

  /** Sound is coming out. */
  #started(): void {
    this.playing = true
    this.buffering = false
    this.#lastSentAt = Date.now()
    // Said again on every start, not only the first: an iPhone's lock screen
    // that has lost track of a page after a pause takes it up again from
    // what it is told now.
    if (this.current) this.#describe(this.current)
    this.#setSessionState('playing')
    // A skip's stream has begun: the next skip counts from where it plays.
    this.#skipFrom = null
    this.#tellReading(true)
  }

  #paused(): void {
    const el = this.#el
    this.playing = false
    this.#setSessionState('paused')
    this.#tellReading(true)
    // At the end `pause` comes first, and `ended` reports the whole of it.
    // Paused before it took its start, nothing was played and it is not where
    // the element's clock says.
    if (!el || el.ended || !this.current || this.#pendingStart !== null) return
    this.positionMs = Math.round(el.currentTime * 1000)
    this.#extend(this.positionMs)
    this.#report()
  }

  /** A jump the element made without being asked: the stretch ends where it was. */
  #seeking(): void {
    if (this.#heardFrom !== null) this.#report({ at: this.positionMs })
  }

  #seeked(): void {
    const el = this.#el
    if (el) {
      this.positionMs = Math.round(el.currentTime * 1000)
      this.#second = Math.floor(this.positionMs / 1000)
    }
    this.#updatePosition()
  }

  async #ended(): Promise<void> {
    const current = this.current
    if (!current) return
    this.playing = false
    this.#setSessionState('paused')
    const end = this.durationMs > 0 ? this.durationMs : this.positionMs
    this.positionMs = end
    // The sleep timer was waiting for this one to end: it stays where it
    // finished, and nothing after it starts.
    const asleep = sleep.takeEnd()
    const next =
      !asleep && current.fromQueue && (upnext.settings?.autoplay ?? true)
        ? this.#nextOf(current.what)
        : null
    await this.#reportFinished(current, end)
    // Something else was started while the report was on its way.
    if (this.current !== current) return
    if (next) await this.playItem(next)
    else if (current.fromQueue && !asleep) this.stop()
  }

  /** The sleep timer's fade: the element at `level` of the chosen volume. */
  #fade(level: number): void {
    if (this.#el) this.#el.volume = Math.min(1, Math.max(0, this.volume * level))
  }

  #failed(): void {
    const el = this.#el
    // Unloading a file is itself reported by some webviews, and is not a fault.
    if (!el || !this.current || !el.getAttribute('src')) return
    // Brought back after a reload, and its file will not load: let go of
    // without a word, as if it had not come back.
    if (this.#restored) {
      this.#token += 1
      writeKept(null)
      this.#unload()
      return
    }
    this.playing = false
    this.buffering = false
    this.error = mediaErrorText(el.error)
    // A reading: the server says why it could not go on, if it could not --
    // no voice, nothing to read -- and otherwise the connection went, which
    // play picks up from the sentence it was at (`resume`).
    const reading = this.current.reading
    if (reading) {
      const current = this.current
      this.error = 'The reading was interrupted. Press play to carry on.'
      void fetchTimeline(reading.stream).then((line) => {
        if (this.current === current && line?.error) this.error = line.error
      })
      return
    }
    // An episode whose file cannot be found -- trashed or deleted in Files --
    // is fetched again rather than left saying it cannot be read.
    const what = this.current.what
    if (what.type === 'story' && el.error?.code === 2) {
      this.error = 'This episode’s file is gone; it is being downloaded again.'
      void upnext.download(what.id)
    }
  }

  #rated(): void {
    const el = this.#el
    if (el && this.current && Math.abs(el.playbackRate - this.speed) > 0.001) {
      this.speed = el.playbackRate
    }
  }

  // ── progress ─────────────────────────────────────────────────────────

  #resetStretch(): void {
    this.#heardFrom = null
    this.#heardTo = 0
  }

  /** Carry the open stretch forward to `ms`, when it is where playing has got to. */
  #extend(ms: number): void {
    if (this.#heardFrom !== null && ms >= this.#heardTo && ms - this.#heardTo <= GAP_MS) {
      this.#heardTo = ms
    }
  }

  /** End the stretch at `ms` and answer it, when it was long enough to count. */
  #takeStretch(ms: number): Span | null {
    this.#extend(ms)
    const from = this.#heardFrom
    this.#heardFrom = null
    return from !== null && this.#heardTo - from >= MIN_HEARD_MS
      ? { startMs: from, endMs: this.#heardTo }
      : null
  }

  /**
   * Report where it is and what was played since the last report, when
   * anything has been played or moved. `at` is where the stretch ends when
   * that is not where the position says -- before an announced jump the
   * element has already moved on. `carryOn` starts the next stretch here, for
   * a report in the middle of playing; every other report ends it, and the
   * next tick begins one.
   */
  #report(options: { at?: number; carryOn?: boolean } = {}): void {
    const current = this.current
    if (!current || !this.#unsent) return
    // A reading's place is a sentence, not a time in one stream of it.
    if (current.reading) {
      this.#unsent = false
      this.#reportReading(current)
      return
    }
    const position = options.at ?? this.positionMs
    const heard = this.#takeStretch(position)
    if (options.carryOn && this.playing) {
      this.#heardFrom = this.positionMs
      this.#heardTo = this.positionMs
    }
    this.#unsent = false
    void this.#queue(current, position, heard, false)
  }

  /** The end, said so: from the end of the recording, or a button. */
  #reportFinished(current: PlayRequest, position: number): Promise<unknown> {
    if (current.reading) {
      this.#unsent = false
      // An article heard to the end, as Listen on the desktop reports it --
      // after any word on where it was, so the end is the last thing said.
      if (current.reading.source.type !== 'story') return Promise.resolve()
      return this.#send({ what: current.what, mode: 'listen', finished: true })
    }
    const heard = this.#takeStretch(position)
    this.#unsent = false
    return this.#queue(current, position, heard, true)
  }

  /** Send a report after the one before it, so the service sees them in order. */
  #queue(
    current: PlayRequest,
    position: number,
    heard: Span | null,
    finished: boolean,
  ): Promise<unknown> {
    const duration = this.durationMs > 0 ? this.durationMs : (current.durationMs ?? null)
    const progress: ProgressReport = {
      what: current.what,
      mode: current.kind === 'video' ? 'watch' : 'listen',
      positionMs: position,
      durationMs: duration,
      heard,
      ...(finished ? { finished: true } : {}),
    }
    // Kept on this device as it is told, so a page that goes before the
    // report arrives still comes back here. Finished, there is nothing to
    // come back to: what plays next is kept as it loads.
    if (finished) writeKept(null)
    else this.#keep(current, position, Date.now())
    return this.#send(progress)
  }

  /** One report, after every one before it. */
  #send(progress: ProgressReport): Promise<unknown> {
    this.#lastSentAt = Date.now()
    this.#sending = this.#sending.then(() => upnext.report(progress)).catch(() => {})
    return this.#sending
  }

  /** Write down what is loaded, at `position` as of `at`, for `restore`. Never a reading. */
  #keep(current: PlayRequest, position: number, at: number): void {
    if (current.reading) return
    writeKept({
      what: current.what,
      fileId: current.fileId,
      kind: current.kind,
      fromQueue: !!current.fromQueue,
      positionMs: Math.max(0, Math.round(position)),
      at,
    })
  }

  /**
   * Write down the sentence a reading of an article is at (web access), so
   * the next Listen picks it up there: the one the stream's timeline says is
   * playing. A mail thread's briefing and a brief keep no place.
   */
  #reportReading(current: PlayRequest): void {
    const reading = current.reading
    if (!reading || reading.source.type !== 'story') return
    const what = current.what
    const ms = Math.round((this.#el?.currentTime ?? 0) * 1000)
    const kept = this.#timeline?.stream === reading.stream ? this.#timeline.line : null
    if (kept || Date.now() - this.#timelineAskedAt < READING_PLACE_MS) {
      void this.#send({
        what,
        mode: 'listen',
        sentence: kept ? sentenceAt(kept, ms) : reading.from,
      })
      return
    }
    // No word from the server yet on this stream: asked once, and not again
    // for a while -- the sentence it began at will do until then.
    this.#timelineAskedAt = Date.now()
    this.#lastSentAt = Date.now()
    this.#sending = this.#sending
      .then(async () => {
        const line = await fetchTimeline(reading.stream)
        const sentence = line ? sentenceAt(line, ms) : reading.from
        await upnext.report({ what, mode: 'listen', sentence })
      })
      .catch(() => {})
  }

  /**
   * Where to start `request`: where it was left, unless it was finished or
   * nearly; else past the show's intro, when it has one to skip.
   */
  async #resumeAt(request: PlayRequest): Promise<number> {
    const intro = request.introMs && request.introMs > 0 ? request.introMs : 0
    const stored = await upnext.lookup(request.what)
    if (!stored || stored.finished) return intro
    const at = stored.positionMs ?? 0
    if (at <= 0) return intro
    const length = request.durationMs ?? stored.durationMs ?? 0
    return length > 0 && at >= length - NEAR_END_MS ? intro : at
  }

  // ── what comes next ──────────────────────────────────────────────────

  /**
   * The next thing the queue can play after `what`: past an episode still
   * being downloaded, which cannot be played yet and is not worth stopping
   * for.
   */
  #nextOf(what: ContentRef | null): QueueItem | null {
    let next = upnext.after(what)
    // Bounded by the queue's length: a ring cannot be walked forever.
    for (let i = 0; next && i < upnext.items.length; i++) {
      if (next.play || !next.story?.media) return next
      next = upnext.after(next.entry.what)
    }
    return null
  }

  /** The show an episode belongs to: its own speed, and its picture. */
  async #showOf(item: QueueItem): Promise<{ speed: number | null; artwork: string | null }> {
    const story = item.story
    if (!story) return { speed: null, artwork: null }
    const show = await this.#sourceOf(story)
    return {
      speed: show?.podcast?.speed ?? null,
      artwork: show?.icon ? mediaUrl(show.icon) : null,
    }
  }

  /** Where a story is from. The Feed may not have been opened yet, and a show's speed is in its sources. */
  async #sourceOf(story: Story): Promise<NewsSource | null> {
    if (feed.sources.length === 0) await feed.refreshSources()
    return feed.sourceOf(story)?.source ?? null
  }

  /**
   * `#sourceOf`, for what nobody pressed anything for (`restore`): read
   * without the Feed's store, which says so when it cannot, and so without a
   * word -- the show's speed and picture are then left out.
   */
  async #sourceQuietly(story: Story): Promise<NewsSource | null> {
    const known = feed.sourceOf(story)?.source
    if (known) return known
    try {
      const sources = await api.newsSources()
      return sources.find((s) => s.source.id === story.sourceId)?.source ?? null
    } catch {
      return null
    }
  }

  // ── an article, heard ────────────────────────────────────────────────

  async #listen(item: QueueItem): Promise<void> {
    const what = item.entry.what
    if (what.type !== 'story') return
    if (!listening.available) {
      // Nowhere to say it aloud: it can still be read.
      if (await app.goTo('feed')) await feed.open(what.id)
      return
    }
    // In a browser this player reads it, from where it was left, and Up
    // Next goes on after it.
    if (listening.streamed) {
      await this.playListen({ type: 'story', storyId: what.id }, item.entry.title, undefined, true)
      return
    }
    // What was playing is put down first; Listen's own start would pause it,
    // but the report should be sent and the file let go of.
    this.stop()
    this.#listened = what
    await listening.start({ type: 'story', storyId: what.id }, item.entry.title)
  }

  /** Listen is starting: the media pauses, and a session not the queue's ends the queue's claim. */
  #listenStarting(source: ListenSource): void {
    if (this.playing) this.pause()
    const mine = this.#listened
    if (mine && !(source.type === 'story' && mine.type === 'story' && source.storyId === mine.id)) {
      this.#listened = null
    }
  }

  /**
   * Listen read to the end: the article is heard -- however it was started,
   * so the next Listen of it begins at the top again rather than at the last
   * place written down -- and, when it was Up Next's, the queue goes on.
   */
  async #listenEnded(source: ListenSource): Promise<void> {
    // Whether or not it was Up Next's, a reading heard to its end is the end
    // a sleep timer set to "when this one ends" waits for.
    const asleep = sleep.takeEnd()
    const queued = this.#listened
    this.#listened = null
    if (source.type !== 'story') return
    const what: ContentRef = { type: 'story', id: source.storyId }
    const mine = queued?.type === 'story' && queued.id === source.storyId
    const next = mine && !asleep && (upnext.settings?.autoplay ?? true) ? this.#nextOf(what) : null
    await upnext.report({ what, mode: 'listen', finished: true })
    // Something was started while the report was on its way.
    if (!mine || this.current || listening.active) return
    if (next) await this.playItem(next)
  }

  // ── a conversation ───────────────────────────────────────────────────

  /**
   * What is being heard or watched, for the screen the assistant is told
   * about: the media's thing with where it has got to and whether it is
   * paused, or -- when Listen is reading a story aloud and nothing is
   * playing -- the story and whether it is paused, with no position. `null`
   * when there is nothing, and for what Listen reads that is not content: a
   * mail thread, a brief.
   *
   * Reads the media element for the position rather than `positionMs`, which
   * moves four times a second and would have every screen redrawn with it;
   * `#second` is what asks to be asked again.
   */
  playingAt(): PlayingAt | null {
    void this.#second
    const current = this.current
    // A reading in this player (web access): an article, with no position
    // in it to give; an email's briefing or a brief is not anything the
    // assistant could look up by what it is.
    if (current?.reading) {
      if (current.reading.source.type !== 'story') return null
      return { what: current.what, paused: !this.playing }
    }
    const source = listening.active ? listening.source : null
    const story = source?.type === 'story' ? source : null
    // Whatever is making a sound is what is playing: each starting pauses the
    // other, so only a story Listen has paused or been paused can be beside
    // media that is loaded.
    if (current && (this.playing || !story)) {
      const el = this.#el
      const duration = this.durationMs > 0 ? this.durationMs : (current.durationMs ?? null)
      return {
        what: current.what,
        positionMs: el ? Math.round(el.currentTime * 1000) : this.positionMs,
        durationMs: duration,
        // `pause()` is answered at once by the element and a moment later by
        // the `pause` event that clears `playing`.
        paused: !this.playing || !!el?.paused,
      }
    }
    if (story) {
      // Paused for a conversation: the shell is told, and says so a moment later.
      const held = this.#held?.listen
      const paused = listening.state === 'paused' || (!!held && listening.isReading(held))
      return { what: { type: 'story', id: story.storyId }, paused }
    }
    return null
  }

  /**
   * A voice session is starting: whatever is playing -- the media, a story
   * Listen reads aloud -- is paused, and remembered so that it can be picked
   * up. Asked before the screen is described to the session, so it says
   * paused.
   */
  pauseForVoice(): void {
    const media = this.playing && this.current ? this.current.what : null
    const reading = listening.active && listening.state !== 'paused' ? listening.source : null
    if (media) this.pause()
    if (reading) listening.pause()
    this.#held = media || reading ? { media, listen: reading } : null
  }

  /**
   * The voice session is over: pick up what it paused, if Settings → Feed
   * says to and nothing else has taken its place -- not what was stopped
   * meanwhile, nor what somebody started or restarted by hand. `pickUp` is
   * false when there is to be nothing to carry on, as at a lock.
   */
  resumeAfterVoice(pickUp = true): void {
    const held = this.#held
    this.#held = null
    if (!held || !pickUp || !(upnext.settings?.resumeAfterVoice ?? true)) return
    if (held.media && this.current && this.isCurrent(held.media) && !this.playing) this.resume()
    const reading = held.listen
    if (reading && listening.isReading(reading) && listening.state === 'paused') listening.resume()
  }

  // ── lifetime ─────────────────────────────────────────────────────────

  /** Write down where it is, and wait for every report on its way. */
  async #flush(): Promise<void> {
    this.#sync()
    this.#report()
    await this.#sending
  }

  /**
   * The vault locked: nothing can be written, and nothing is held. What was
   * loaded stays written down on this device (`restore`) -- ids and a place,
   * nothing the lock exists to put away -- so the unlock brings it back.
   */
  #lock(): void {
    this.#token += 1
    this.#unsent = false
    this.#listened = null
    this.#held = null
    this.#unload()
    this.#sending = Promise.resolve()
  }

  /** Let go of the file and put everything back to nothing. */
  #unload(): void {
    this.#skipFrom = null
    this.#skipBy = 0
    this.#restored = false
    this.#timeline = null
    const el = this.#el
    if (el) {
      el.pause()
      // Not `src = ''`, which some webviews answer with an error.
      el.removeAttribute('src')
      el.load()
    }
    this.#resetStretch()
    this.#unsent = false
    this.#pendingStart = null
    this.current = null
    this.playing = false
    this.buffering = false
    this.positionMs = 0
    this.durationMs = 0
    this.expanded = false
    this.error = null
    this.speed = this.#deviceSpeed
    this.#clearSession()
  }

  // ── the system's media controls ──────────────────────────────────────

  #session(): MediaSession | null {
    return typeof navigator !== 'undefined' && 'mediaSession' in navigator
      ? navigator.mediaSession
      : null
  }

  /** What the lock screen and the keyboard's media keys show. */
  #describe(request: PlayRequest): void {
    const session = this.#session()
    if (!session || typeof MediaMetadata === 'undefined') return
    try {
      session.metadata = new MediaMetadata({
        title: request.title,
        artist: request.source,
        artwork: request.artwork ? [{ src: request.artwork }] : [],
      })
    } catch {
      // A picture the system will not take is not a reason not to play.
    }
  }

  #setSessionActions(): void {
    const session = this.#session()
    if (!session) return
    const set = (action: MediaSessionAction, handler: MediaSessionActionHandler | null) => {
      try {
        session.setActionHandler(action, handler)
      } catch {
        // An action this webview does not know.
      }
    }
    set('play', () => this.resume())
    // An iPhone's lock screen can miss a change and still show Pause on
    // something paused; pressing it then means play. Only there: elsewhere
    // a second Pause -- a headset's as it disconnects -- must not start it.
    const staleLockScreen = isIOS()
    set('pause', () => {
      if (staleLockScreen && this.#el?.paused) this.resume()
      else this.pause()
    })
    set('stop', () => this.stop())
    set('seekbackward', () => this.skip(-(upnext.settings?.skipBackS ?? SKIP_BACK_S)))
    set('seekforward', () => this.skip(upnext.settings?.skipForwardS ?? SKIP_FORWARD_S))
    set('seekto', (details) => {
      if (details.seekTime !== undefined && details.seekTime !== null) {
        this.seek(details.seekTime * 1000)
      }
    })
    set('nexttrack', () => void this.playNext())
  }

  #clearSessionActions(): void {
    const session = this.#session()
    if (!session) return
    for (const action of [
      'play',
      'pause',
      'stop',
      'seekbackward',
      'seekforward',
      'seekto',
      'nexttrack',
    ] as const) {
      try {
        session.setActionHandler(action, null)
      } catch {
        // As above.
      }
    }
  }

  #setSessionState(state: MediaSessionPlaybackState): void {
    const session = this.#session()
    if (session) session.playbackState = state
  }

  #updatePosition(): void {
    const session = this.#session()
    if (!session || this.durationMs <= 0 || this.positionMs > this.durationMs) return
    try {
      session.setPositionState({
        duration: this.durationMs / 1000,
        position: this.positionMs / 1000,
        playbackRate: this.speed,
      })
    } catch {
      // Refused for a length the system does not believe yet.
    }
  }

  #clearSession(): void {
    const session = this.#session()
    if (!session) return
    session.metadata = null
    session.playbackState = 'none'
  }
}

export const player = new Player()

/** Whether two readings are of the same thing. */
function sameSource(a: ListenSource, b: ListenSource): boolean {
  if (a.type === 'story') return b.type === 'story' && a.storyId === b.storyId
  if (a.type === 'mailThread') return b.type === 'mailThread' && a.threadId === b.threadId
  return b.type === 'brief' && a.runId === b.runId
}

/**
 * What a reading is, as the player's other things are: an article is its
 * story, so Up Next and "is this playing" find it. An email's briefing or a
 * brief has no place there; it is a story nobody has, which matches nothing.
 */
function readingRef(source: ListenSource): ContentRef {
  if (source.type === 'story') return { type: 'story', id: source.storyId }
  const id = source.type === 'mailThread' ? source.threadId : source.runId
  return { type: 'story', id: `reading-${id}` }
}
