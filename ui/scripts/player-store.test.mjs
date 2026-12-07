// Behaviour checks for `player.svelte.ts`: what it writes down, and what it
// brings back.
//
// What is pinned: that stepping over an ad reports what was played before it
// and then the ad itself as heard, in that order, and lands at the ad's end;
// that what is loaded is kept on this device as ids and a place, and a stop
// forgets it; that after a reload the player loads it again paused -- at the
// newer of this device's place and the server's, telling the server when its
// own is the newer -- and never starts it; that something finished elsewhere
// is not brought back; that a show's intro is skipped only when there is no
// place to resume from; and that Up Next's start follows the reports.
//
// The media element is a stand-in with the few properties and events the
// player uses, moved by hand; the backend is the mock, with
// `api.recordProgress` wrapped to see the reports go by.

import { load, makeCheck, stubBrowser } from './harness.mjs'

// A `localStorage` that keeps what it is given, to see what the player keeps.
const stored = new Map()
const localStorage = {
  getItem: (key) => stored.get(key) ?? null,
  setItem: (key, value) => stored.set(key, String(value)),
  removeItem: (key) => stored.delete(key),
}

stubBrowser({
  window: globalThis,
  localStorage,
  matchMedia: true,
  document: {
    querySelector: () => null,
    documentElement: {
      style: { setProperty: () => {} },
      classList: { toggle: () => {} },
      setAttribute: () => {},
      removeAttribute: () => {},
    },
    addEventListener: () => {},
  },
  navigator: { userAgent: 'node', language: 'en-GB' },
  location: new URL('http://localhost/?unlocked=1'),
  createObjectURL: () => 'blob:stub',
})

const {
  modules: [playerModule, stateModule, upnextModule, apiModule],
  close,
} = await load(
  [
    '/src/lib/player.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/upnext.svelte.ts',
    '/src/lib/api.ts',
  ],
  { svelte: true },
)
const { player } = playerModule
const { app } = stateModule
const { upnext } = upnextModule
const { api } = apiModule

const { check, ok, finish } = makeCheck()

const NOW_KEY = 'jatayu.player.now'
const kept = () => {
  const raw = stored.get(NOW_KEY)
  return raw ? JSON.parse(raw) : null
}

// Every report, as it reaches the backend.
const reports = []
const record = api.recordProgress
api.recordProgress = async (progress) => {
  reports.push(structuredClone(progress))
  return record(progress)
}
/** Wait for every report on its way: a flush waits for the player's (and sends its own). */
const settled = () => app.flushAll()
/** Let what is on its way land, without a flush of its own. */
const drain = () => new Promise((resolve) => setTimeout(resolve, 50))

/** A media element, as far as the player reaches into one. */
function fakeMedia() {
  const handlers = new Map()
  return {
    currentTime: 0,
    duration: Number.NaN,
    paused: true,
    ended: false,
    seeking: false,
    error: null,
    volume: 1,
    muted: false,
    playbackRate: 1,
    defaultPlaybackRate: 1,
    preload: 'auto',
    src: '',
    plays: 0,
    addEventListener(name, fn) {
      if (!handlers.has(name)) handlers.set(name, [])
      handlers.get(name).push(fn)
    },
    removeEventListener(name, fn) {
      handlers.set(
        name,
        (handlers.get(name) ?? []).filter((f) => f !== fn),
      )
    },
    emit(name) {
      for (const fn of handlers.get(name) ?? []) fn()
    },
    play() {
      this.plays += 1
      this.paused = false
      this.emit('play')
      this.emit('playing')
      return Promise.resolve()
    },
    pause() {
      if (this.paused) return
      this.paused = true
      this.emit('pause')
    },
    getAttribute(name) {
      return name === 'src' ? this.src || null : null
    },
    removeAttribute(name) {
      if (name === 'src') this.src = ''
    },
    load() {},
    /** The clock moving on to `seconds`, as playing does. */
    at(seconds) {
      this.currentTime = seconds
      this.emit('timeupdate')
    },
  }
}

await app.start()
check('the mock vault opens unlocked', app.screen, 'main')

const el = fakeMedia()
player.attach(el)

// ── stepping over an ad ──────────────────────────────────────────────────

const recording = {
  what: { type: 'file', id: 'file-ep-st-17' },
  fileId: 'file-ep-st-17',
  kind: 'audio',
  title: 'A recording',
  source: 'Files',
  startMs: 0,
  durationMs: 494_000,
}
await player.play(recording)
ok('it plays', player.playing && el.plays === 1)
check('what is loaded is kept, as ids and a place', kept(), {
  what: recording.what,
  fileId: 'file-ep-st-17',
  kind: 'audio',
  fromQueue: false,
  positionMs: 0,
  at: kept()?.at,
})
ok('with no title in it', !stored.get(NOW_KEY).includes('A recording'))

for (const s of [0, 4, 8, 12, 16, 20]) el.at(s)
reports.length = 0
player.jumpOver({ startMs: 20_000, endMs: 80_000 })
await drain()
check(
  'what was played, then the ad as heard, in that order',
  reports.map((r) => [r.positionMs, r.heard]),
  [
    [20_000, { startMs: 0, endMs: 20_000 }],
    [80_000, { startMs: 20_000, endMs: 80_000 }],
  ],
)
check('and it is at the end of the ad', [el.currentTime, player.positionMs], [80, 80_000])
check('which is kept', kept()?.positionMs, 80_000)

reports.length = 0
player.stop()
await drain()
check(
  'a stop reports where it was, with nothing more heard',
  reports.map((r) => [r.positionMs, r.heard]),
  [[80_000, null]],
)
check('and forgets what was kept', kept(), null)
player.jumpOver({ startMs: 0, endMs: 10_000 })
await drain()
check('with nothing loaded, stepping over is nothing', reports.length, 1)

// ── brought back after a reload ──────────────────────────────────────────
//
// Episode 40 of the mock's show is on record at 3:00, twenty hours ago.

const episode = { type: 'story', id: 'st-18' }
const keep = (over) =>
  stored.set(
    NOW_KEY,
    JSON.stringify({
      what: episode,
      fileId: 'file-ep-st-18',
      kind: 'audio',
      fromQueue: false,
      positionMs: 240_000,
      at: Date.now(),
      ...over,
    }),
  )

keep({})
reports.length = 0
const playsBefore = el.plays
await player.restore()
await settled()
ok('it is loaded again', player.isCurrent(episode))
ok('and not played', !player.playing && el.plays === playsBefore)
check('at the newer place, this device’s', player.positionMs, 240_000)
check('the server is told, since it never heard it', reports.at(-1)?.positionMs, 240_000)
ok('it has its file', el.src.startsWith('blob:'))
ok('only its header until it is played', el.preload === 'metadata')
check('its title is the story’s, looked up', player.current?.title, 'Episode 40: Night trains')
el.emit('loadedmetadata')
check('the element is put there once it can be', el.currentTime, 240)

player.resume()
ok('resume plays it, from there', player.playing && el.plays === playsBefore + 1)
player.stop()
await settled()

// The server's place is the newer: an hour after this device's.
reports.length = 0
await upnext.report({ what: episode, mode: 'listen', positionMs: 300_000, durationMs: 540_000 })
keep({ at: Date.now() - 3_600_000 })
reports.length = 0
await player.restore()
await settled()
check('the server’s newer place wins', player.positionMs, 300_000)
check('and nothing is told', reports.length, 0)
ok('still not played', !player.playing)
player.stop()

// Finished elsewhere: nothing to bring back, and nothing kept.
await upnext.report({ what: episode, mode: 'listen', finished: true })
keep({})
await player.restore()
ok('a finished one is not brought back', player.current === null)
check('and is forgotten', kept(), null)

// Nothing kept, or something kept that is not what the player writes.
await player.restore()
ok('nothing kept, nothing loaded', player.current === null)
stored.set(NOW_KEY, '{"what":{"type":"story"},"positionMs":"x"}')
await player.restore()
ok('a garbled one is ignored', player.current === null)

// Loaded and never played on: where the server or the show said to start,
// and nothing told -- a record is for what was played.
stored.set(
  NOW_KEY,
  JSON.stringify({
    what: { type: 'story', id: 'st-17' },
    fileId: 'file-ep-st-17',
    kind: 'audio',
    fromQueue: true,
    positionMs: 12_000,
    at: 0,
  }),
)
reports.length = 0
await player.restore()
await drain()
check(
  'loaded and never played on: there, from Up Next, and nothing told',
  [player.positionMs, player.current?.fromQueue, reports.length],
  [12_000, true, 0],
)
player.stop()
await drain()

// ── a show's intro ───────────────────────────────────────────────────────
//
// Episode 41 has never been played: the intro is skipped. Episode 40 is
// finished now, so it begins again past its intro too; once there is a place
// in it, that wins over the intro.

const intro = (id, file) => ({
  what: { type: 'story', id },
  fileId: file,
  kind: 'audio',
  title: id,
  source: 'The Slow Hour',
  introMs: 12_000,
  durationMs: 494_000,
})
await player.play(intro('st-17', 'file-ep-st-17'))
el.emit('loadedmetadata')
check('never played: past the intro', el.currentTime, 12)
player.stop()
await settled()

await upnext.report({ what: episode, mode: 'listen', finished: false, positionMs: 200_000 })
await player.play(intro('st-18', 'file-ep-st-18'))
el.emit('loadedmetadata')
check('begun: where it was left, not the intro', el.currentTime, 200)
player.stop()
await settled()

// ── Up Next's start follows the reports ──────────────────────────────────
//
// Episode 41 is queued, to start past its intro.

const queued = { type: 'story', id: 'st-17' }
await upnext.load()
check('the queue starts it past the intro', upnext.itemFor(queued)?.play?.startMs, 12_000)
await upnext.report({ what: queued, mode: 'listen', positionMs: 250_000, durationMs: 494_000 })
check('its start is where it was left', upnext.itemFor(queued)?.play?.startMs, 250_000)

app.lock()
finish('player-store')
await close()

// `app.start()` arms the idle-vault poll; see `editor.test.mjs`'s own note.
process.exit(process.exitCode ?? 0)
