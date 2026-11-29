// Behaviour checks for `coach.svelte.ts`, driven through the mock backend:
// the view loads, and each write round-trips into the view the store holds.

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
  modules: [coachModule, stateModule, liveApply],
  close,
} = await load(['/src/lib/coach.svelte.ts', '/src/lib/state.svelte.ts', '/src/lib/live-apply.ts'], {
  svelte: true,
})
const { coach } = coachModule
const { app } = stateModule

await app.start()
assert.equal(app.screen, 'main', 'the mock vault should open unlocked')
assert.equal(coach.view, null, 'nothing is read before it is asked for')

// load
await coach.load()
assert.equal(coach.loaded, true)
assert.ok(coach.view, 'the view is held')
assert.equal(coach.view.settings.on, true)
assert.ok(coach.view.contacts.length >= 2)
assert.ok(coach.view.picture?.markdown)

// load again is no second read
const first = coach.view
await coach.load()
assert.equal(coach.view, first, 'a loaded store does not read again')

// setPriority: said, then cleared
await coach.setPriority('day', '  Write the scorecard  ')
assert.equal(coach.view.priorities.day?.text, 'Write the scorecard')
assert.equal(coach.view.priorities.day?.fresh, true)
await coach.setPriority('day', '')
assert.equal(coach.view.priorities.day ?? null, null)

// savePauses
const saved = await coach.savePauses([{ from: '2026-12-20', to: '2026-12-27', why: 'Holiday' }])
assert.equal(saved.length, 1)
assert.deepEqual(coach.view.pauses, [{ from: '2026-12-20', to: '2026-12-27', why: 'Holiday' }])
await coach.savePauses([])
assert.equal(coach.view.pauses.length, 0)

// saveSettings
const next = { ...coach.view.settings, push: 'firm', maxContacts: 5, reachOut: true }
const stored = await coach.saveSettings(next)
assert.equal(stored.push, 'firm')
assert.equal(coach.view.settings.push, 'firm')
assert.equal(coach.view.settings.maxContacts, 5)
assert.equal(coach.view.settings.reachOut, true)

// thinkNow
await coach.thinkNow()
assert.equal(coach.thinking, false)

// refresh on a change: the live router has a coach applier registered by live.svelte.ts
// (not loaded here), so only the store's own refresh is exercised.
await coach.refresh()
assert.ok(coach.view)
void liveApply

// reset (lock) drops everything
coach.reset()
assert.equal(coach.view, null)
assert.equal(coach.loaded, false)

console.log('coach-store: ok')
close()
process.exit(0)
