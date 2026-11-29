// Behaviour checks for `assistant-day.svelte.ts`, driven through the mock backend:
// the view loads, each write round-trips into the view the store holds,
// a change event reads it again once something has read it, and a lock drops it.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

stubBrowser({
  window: globalThis,
  localStorage: true,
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
  modules: [dayModule, stateModule, liveApply, apiModule, live],
  close,
} = await load(
  [
    '/src/lib/assistant-day.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/live-apply.ts',
    '/src/lib/api.ts',
    '/src/lib/live.svelte.ts',
  ],
  { svelte: true },
)
const { assistantDay } = dayModule
const { app } = stateModule
const { api } = apiModule

/** Wait until `done()`, a few turns of the event loop at most. */
async function until(done) {
  for (let i = 0; i < 50 && !done(); i++) await new Promise((r) => setTimeout(r, 5))
  return done()
}

await app.start()
assert.equal(app.screen, 'main', 'the mock vault should open unlocked')
assert.equal(assistantDay.view, null, 'nothing is read before it is asked for')

// A change before anything has read the day reads nothing: the store is
// refreshed only once somebody has looked at it.
const apply = liveApply.applierFor('assistant')
assert.ok(apply, 'the assistant target has appliers')
apply([])
await new Promise((r) => setTimeout(r, 20))
assert.equal(assistantDay.view, null, 'a change does not read a day nobody has asked for')
assert.equal(live.RELOADS.assistantBook, 'assistant', 'the book moves the assistant target')

// load
await assistantDay.load()
assert.equal(assistantDay.loaded, true)
assert.ok(assistantDay.view, 'the view is held')
assert.equal(assistantDay.view.on, false, 'it is proactive only while dreaming')
assert.ok(assistantDay.view.contacts.length >= 2)
assert.ok(assistantDay.view.picture?.markdown)
assert.equal('settings' in assistantDay.view, false, 'its switches are agent settings now')

// load again is no second read
const first = assistantDay.view
await assistantDay.load()
assert.equal(assistantDay.view, first, 'a loaded store does not read again')

// the switch is dreaming: turned on in the ordinary settings, seen on the next read
const settings = await api.agentSettings()
await api.saveAgentSettings({ ...settings, dreaming: true, reachOut: true, push: 'firm' })
await assistantDay.refresh()
assert.equal(assistantDay.view.on, true, 'enabled and dreaming is proactive')
const stored = await api.agentSettings()
assert.equal(stored.push, 'firm')
assert.equal(stored.reachOut, true)
assert.equal(stored.maxContacts, 8)

// a change event reads the day again, now that it has been read
const before = assistantDay.view
apply([])
assert.ok(await until(() => assistantDay.view !== before), 'a change reads the loaded day again')

// setPriority: said, then cleared
await assistantDay.setPriority('day', '  Write the scorecard  ')
assert.equal(assistantDay.view.priorities.day?.text, 'Write the scorecard')
assert.equal(assistantDay.view.priorities.day?.fresh, true)
await assistantDay.setPriority('day', '')
assert.equal(assistantDay.view.priorities.day ?? null, null)

// savePauses
const saved = await assistantDay.savePauses([
  { from: '2026-12-20', to: '2026-12-27', why: 'Holiday' },
])
assert.equal(saved.length, 1)
assert.deepEqual(assistantDay.view.pauses, [
  { from: '2026-12-20', to: '2026-12-27', why: 'Holiday' },
])
await assistantDay.savePauses([])
assert.equal(assistantDay.view.pauses.length, 0)

// thinkNow
await assistantDay.thinkNow()
assert.equal(assistantDay.thinking, false)

// reset (lock) drops everything
assistantDay.reset()
assert.equal(assistantDay.view, null)
assert.equal(assistantDay.loaded, false)
assert.equal(assistantDay.thinking, false)

// ...and a change after the lock reads nothing again
apply([])
await new Promise((r) => setTimeout(r, 20))
assert.equal(assistantDay.view, null, 'a locked store stays empty')

console.log('assistant-day-store: ok')
close()
process.exit(0)
