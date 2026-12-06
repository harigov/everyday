// Behaviour checks for `sleep.svelte.ts`, the sleep timer.
//
// What is pinned: that a timer pauses everything registered when it runs
// out, and fades them over its last seconds first; that the volume is put
// back once it has stopped, and when it is turned off mid-fade; that "when
// this one ends" is taken by the first end and only once; that setting one
// kind of timer replaces the other; that the lengths are kept in bounds; and
// that a lock takes the timer with it.

import { load, makeCheck, stubBrowser } from './harness.mjs'

stubBrowser({
  window: globalThis,
  localStorage: { getItem: () => null, setItem: () => {}, removeItem: () => {} },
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
  modules: [sleepModule, stateModule],
  close,
} = await load(['/src/lib/sleep.svelte.ts', '/src/lib/state.svelte.ts'], { svelte: true })
const { sleep, remainingLabel, minutesLabel, FADE_MS, SLEEP_MAX_MINUTES } = sleepModule
const { app } = stateModule

const { check, ok, finish } = makeCheck()

// The wall clock, moved by hand.
let clock = 1_000_000
const realNow = Date.now
Date.now = () => clock

const paused = []
const levels = []
const off = sleep.register({
  pause: () => paused.push('media'),
  fade: (level) => levels.push(Math.round(level * 100) / 100),
})
sleep.register({ pause: () => paused.push('listen') })

check('labels: under an hour', remainingLabel(23 * 60_000 + 41_000), '23:41')
check('labels: over an hour', remainingLabel(65 * 60_000), '1:05:00')
check('labels: minutes', minutesLabel(90), '1 hour 30 minutes')
check('labels: one minute', minutesLabel(1), '1 minute')

// ── by time ──────────────────────────────────────────────────────────────
sleep.set(15)
ok('a timer by time is on', sleep.on)
check('it ends fifteen minutes from now', sleep.endsAt, clock + 15 * 60_000)
check('the button says what is left', sleep.label, '15:00')

clock += 14 * 60_000
sleep.check()
check('nothing is paused or faded with a minute to go', [paused.length, levels.length], [0, 0])

clock += 60_000 - FADE_MS / 2
sleep.check()
check('half way through the fade, the sound is at half', levels.at(-1), 0.5)
check('still nothing paused', paused.length, 0)

clock += FADE_MS
sleep.check()
check('at the end everything registered is paused', paused, ['media', 'listen'])
check('and the volume is put back for the next play', levels.at(-1), 1)
ok('and the timer is gone', !sleep.on && sleep.endsAt === null)

paused.length = 0
sleep.check()
check('checking again does nothing', paused.length, 0)

// ── turned off in the middle of a fade ──────────────────────────────────
levels.length = 0
sleep.set(1)
clock += 60_000 - FADE_MS / 4
sleep.check()
ok('fading', levels.length === 1 && levels[0] < 1)
sleep.cancel()
check('turning it off puts the volume back', levels.at(-1), 1)
ok('and nothing was paused', paused.length === 0)

// ── when this one ends ──────────────────────────────────────────────────
sleep.untilEnd()
ok('"when this one ends" is on', sleep.on && sleep.atEnd)
check('and is not a time', sleep.endsAt, null)
check('its button says so', sleep.label, 'End')
ok('the first end is the one it waited for', sleep.takeEnd())
ok('and only that one', !sleep.takeEnd())
ok('after which the timer is off', !sleep.on)

// One kind replaces the other.
sleep.untilEnd()
sleep.set(30)
ok('a time replaces "when this one ends"', !sleep.atEnd && sleep.endsAt !== null)
sleep.untilEnd()
ok('and the other way about', sleep.atEnd && sleep.endsAt === null)
sleep.cancel()

// ── bounds ──────────────────────────────────────────────────────────────
sleep.set(0)
check('a length under a minute is a minute', sleep.endsAt, clock + 60_000)
sleep.set(100_000)
check('and over a night is a night', sleep.endsAt, clock + SLEEP_MAX_MINUTES * 60_000)
sleep.cancel()

// ── the menu ────────────────────────────────────────────────────────────
const labels = (items) => items.filter((i) => 'label' in i).map((i) => i.label)
check('the menu while something plays', labels(sleep.menu(true)), [
  'Stop playing',
  'In 15 minutes',
  'In 30 minutes',
  'In 45 minutes',
  'In 1 hour',
  'When this one ends',
  'Custom…',
])
ok(
  'no "when this one ends" with nothing playing',
  !labels(sleep.menu(false)).includes('When this one ends'),
)
sleep.set(45)
ok('a set timer can be turned off from it', labels(sleep.menu(true)).includes('Turn off the timer'))
sleep
  .menu(true)
  .find((i) => i.label === 'Custom…')
  .run()
ok('"Custom…" asks for a length', sleep.asking)

// ── the lock ────────────────────────────────────────────────────────────
await app.start()
await app.lock()
ok('a lock takes the timer', !sleep.on && !sleep.asking)

off()
Date.now = realNow
finish('sleep-store')
await close()

// `app.start()` arms the idle-vault poll; see `editor.test.mjs`'s own note.
process.exit(process.exitCode ?? 0)
