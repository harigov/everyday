// Behaviour checks for `mirror.svelte.ts`: the copy of a server's files on this
// computer, as Settings → Files draws it.
//
// Through the real mock (`mock-server.ts`): off until asked, a first pass that
// is syncing and then idle, the folder with files already in it that must be
// agreed to before anything is uploaded, and the timer that starts with the
// panel and stops with it.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

const doc = {
  visibilityState: 'visible',
  querySelector: () => null,
  documentElement: {
    style: { setProperty: () => {} },
    classList: { toggle: () => {} },
    setAttribute: () => {},
    removeAttribute: () => {},
  },
  addEventListener: () => {},
}

stubBrowser({
  window: globalThis,
  localStorage: true,
  matchMedia: true,
  document: doc,
  navigator: { userAgent: 'node', language: 'en-US' },
  location: new URL('http://localhost/?unlocked=1&multiuser'),
  createObjectURL: () => 'blob:stub',
})

const {
  modules: [storeModule, mirrorModule],
  close,
} = await load(['/src/lib/mirror.svelte.ts', '/src/lib/mirror.ts'], { svelte: true })
const { mirror } = storeModule
const { mirrorState } = mirrorModule

await mirror.load()
assert.equal(mirror.error, null)
assert.equal(mirror.status.available, true)
assert.equal(mirror.status.includesSealed, true, 'a shared server’s sealed files come down')
assert.equal(mirrorState(mirror.status.state).kind, 'off', 'off until asked')
assert.deepEqual(mirror.status.settings.exclude, ['Feed'], 'the Feed’s downloads are left out')

assert.equal(await mirror.change({ enabled: true }), true)
assert.equal(mirrorState(mirror.status.state).kind, 'syncing', 'the first pass is under way')
assert.equal(mirror.status.files, 0, 'nothing is counted until it is done')

// A folder with files in it is not adopted without a yes.
const root = await mirror.pickRoot()
assert.ok(root, 'the picker answered')
assert.equal(await mirror.change({ root }), false)
assert.ok(mirror.adopting, 'the person is asked')
assert.ok(mirror.adopting.message.includes('already in that folder'))
assert.equal(mirror.status.settings.root, null, 'nothing was saved yet')
mirror.cancelAdopt()
assert.equal(mirror.adopting, null)
assert.equal(await mirror.change({ root }), false)
assert.equal(await mirror.confirmAdopt(), true)
assert.equal(mirror.status.settings.root, root, 'agreed, so it is saved')
assert.equal(mirror.adopting, null)

// Leaving a folder out is a settings change like any other.
assert.equal(await mirror.change({ include: ['Docs'] }), true)
assert.deepEqual(mirror.status.settings.include, ['Docs'])

// The timer starts with the first panel and stops with the last.
assert.equal(mirror.polling, false)
const stop = mirror.watch()
assert.equal(mirror.polling, true)
stop()
assert.equal(mirror.polling, false)

mirror.reset()
assert.equal(mirror.status, null)

await close()
console.log('mirror-store: all checks passed')
