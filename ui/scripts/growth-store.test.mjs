// Behaviour checks for `growth.svelte.ts`, driven through the mock backend:
// the view loads, an answer round-trips into the view the store holds, focus
// over five is refused, the hints find their note, and a change event reads
// the view again once something has read it.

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
  modules: [growthModule, stateModule, liveApply, apiModule],
  close,
} = await load(
  [
    '/src/lib/growth.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/live-apply.ts',
    '/src/lib/api.ts',
    '/src/lib/live.svelte.ts',
  ],
  { svelte: true },
)
const { growth } = growthModule
const { app } = stateModule
const { api } = apiModule

async function until(done) {
  for (let i = 0; i < 50 && !done(); i++) await new Promise((r) => setTimeout(r, 5))
  return done()
}

await app.start()
assert.equal(app.screen, 'main', 'the mock vault should open unlocked')
assert.equal(growth.view, null, 'nothing is read before it is asked for')

// A change before anything has read it reads nothing.
const apply = liveApply.applierFor('assistant')
apply([])
await new Promise((r) => setTimeout(r, 20))
assert.equal(growth.view, null, 'a change does not read what nobody asked for')

// With the assistant off or not dreaming, nothing is live and no hint shows.
await growth.load()
assert.equal(growth.loaded, true)
assert.ok(growth.view, 'the view is held')
assert.equal(growth.view.on, false, 'feedback needs the assistant dreaming')
assert.equal(growth.live.length, 0, 'nothing is live while it is off')
assert.equal(growth.hintFor(['priya@example.com']), null, 'no hint while it is off')

const first = growth.view
await growth.load()
assert.equal(growth.view, first, 'a loaded store does not read again')

// Turn the assistant on, dreaming, as the settings do.
const settings = await api.agentSettings()
await api.saveAgentSettings({ ...settings, enabled: true, dreaming: true })
await growth.refresh()
assert.equal(growth.view.on, true)
assert.equal(growth.view.current.id, 'g-3')
assert.equal(growth.view.focus.length, 2)

// hintFor: case-insensitive, nothing for an unknown address or none at all.
assert.equal(growth.hintFor(['PRIYA@Example.com'])?.id, 'g-3')
assert.equal(growth.hintFor(['sam@example.com'])?.id, 'g-2', 'a note being tried is live too')
assert.equal(growth.hintFor(['nobody@example.com']), null)
assert.equal(growth.hintFor([]), null)
assert.equal(growth.hintFor(['  ']), null)

// forMeeting: by the note of the meeting, nothing for another.
assert.equal(growth.forMeeting('n-meeting-done')?.id, 'g-4', 'the note about that meeting')
assert.equal(growth.forMeeting('n-other'), null, 'nothing for another meeting')

// respond: trying sets a look back; not for me closes it.
await growth.respond('g-3', 'try')
const tried = growth.view.trying.find((n) => n.id === 'g-3')
assert.equal(tried?.status, 'trying')
assert.ok(tried?.checkOn, 'trying sets a look back')
assert.equal(growth.view.current ?? null, null, 'an answered note is no longer today’s')
assert.equal(growth.answering, null, 'the buttons are free again')
await growth.respond('g-3', 'notForMe')
assert.equal(growth.view.recent.find((n) => n.id === 'g-3')?.status, 'dismissed')
assert.equal(growth.hintFor(['priya@example.com']), null, 'a dismissed note is no hint')

// newest wins: two live notes about one person.
await growth.respond('g-2', 'stillTrying')
assert.equal(growth.hintFor(['sam@example.com'])?.id, 'g-2')

// saveFocus: trimmed, blanks dropped; over five refused and the view unchanged.
await growth.saveFocus(['  Ask first  ', '', 'Write less'])
assert.deepEqual(
  growth.view.focus.map((f) => f.text),
  ['Ask first', 'Write less'],
)
await assert.rejects(
  growth.saveFocus(['a', 'b', 'c', 'd', 'e', 'f']),
  /at most 5/,
  'six things are refused',
)
assert.equal(growth.view.focus.length, 2, 'a refused save changes nothing')

// The writing review rides the view only while writing is a source.
assert.ok(growth.view.writing, 'the review is carried while writing is on')
assert.equal(growth.view.writing.patterns.length, 2)
const sources = growth.view.settings.sources
await api.saveGrowthSettings({ ...growth.view.settings, sources: { ...sources, writing: false } })
await growth.refresh()
assert.equal(growth.view.settings.sources.writing, false)
assert.equal(growth.view.writing ?? null, null, 'no review once writing is off')
await api.saveGrowthSettings({ ...growth.view.settings, sources: { ...sources, writing: true } })
await growth.refresh()
assert.ok(growth.view.writing, 'and it is back when switched on')

// addSendCheck: appended once, then already there; a note with none is refused.
const withCheck = growth.view.recent.find((n) => n.id === 'g-2')
assert.ok(withCheck?.sendCheck)
const checksBefore = ((await api.mailWriting()).sendChecks ?? []).length
assert.equal(await growth.addSendCheck(withCheck), 'added')
const afterAdd = (await api.mailWriting()).sendChecks
assert.equal(afterAdd.length, checksBefore + 1)
assert.deepEqual(afterAdd.at(-1), { text: withCheck.sendCheck, on: true })
assert.equal(growth.checks['g-2'], 'added', 'the store remembers it for the buttons')
assert.equal(
  await growth.addSendCheck({ ...withCheck, sendCheck: `  ${withCheck.sendCheck.toUpperCase()} ` }),
  'already',
  'the same words, trimmed and any case, are not added again',
)
assert.equal((await api.mailWriting()).sendChecks.length, checksBefore + 1)
await assert.rejects(
  growth.addSendCheck({ ...withCheck, sendCheck: null }),
  /no check to add/,
  'a note without a check is refused',
)
assert.equal(growth.adding, null, 'the button is free again')

// At the limit of twelve a new check is refused and nothing is saved.
const full = await api.mailWriting()
const filler = Array.from({ length: 12 - full.sendChecks.length }, (_, i) => ({
  text: `Filler check ${i}`,
  on: true,
}))
await api.saveMailWriting({ ...full, sendChecks: [...full.sendChecks, ...filler] })
await assert.rejects(
  growth.addSendCheck({ ...withCheck, id: 'g-x', sendCheck: 'A thirteenth check' }),
  /12 checks/,
  'a full list refuses another',
)
assert.equal((await api.mailWriting()).sendChecks.length, 12)
assert.equal(growth.checks['g-x'], undefined)
// One already there still answers, even when the list is full.
assert.equal(await growth.addSendCheck(withCheck), 'already')

// a change event reads the view again, now that it has been read
const before = growth.view
apply([])
assert.ok(await until(() => growth.view !== before), 'a change reads the loaded view again')

// reset (lock) drops everything
growth.reset()
assert.equal(growth.view, null)
assert.equal(growth.loaded, false)
assert.equal(growth.answering, null)
assert.deepEqual(growth.checks, {}, 'what was added is forgotten on lock')
apply([])
await new Promise((r) => setTimeout(r, 20))
assert.equal(growth.view, null, 'a locked store stays empty')

console.log('growth-store: ok')
close()
process.exit(0)
