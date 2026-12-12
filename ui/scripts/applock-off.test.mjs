// The app lock off a phone: everything in `applock.svelte.ts` is inert -- the
// page is never covered, nothing is listened to and the shell is never asked.
// `mobileShell` is decided when `api.ts` loads, so this is a file of its own.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

let listeners = 0
stubBrowser({
  window: globalThis,
  localStorage: true,
  matchMedia: true,
  document: {
    visibilityState: 'visible',
    querySelector: () => null,
    documentElement: { style: { setProperty: () => {} }, classList: { toggle: () => {} } },
    addEventListener: () => listeners++,
  },
  location: { search: '?unlocked', href: 'http://localhost/' },
})

const {
  modules: [storeModule, apiModule],
  close,
} = await load(['/src/lib/applock.svelte.ts', '/src/lib/api.ts'], { svelte: true })
const { appLock, guardKeys } = storeModule
const { api } = apiModule

let calls = 0
for (const key of [
  'appLockStatus',
  'appLockUnlock',
  'appLockReturned',
  'appLockNow',
  'appLockSet',
]) {
  api[key] = async () => {
    calls++
    throw new Error('asked')
  }
}

assert.equal(appLock.covered, false)
assert.equal(appLock.on, false)
assert.equal(appLock.locked, false)
appLock.start()
await appLock.unlock()
await appLock.lock()
await appLock.set(true, 60)
assert.equal(listeners, 0, 'nothing listened to')
assert.equal(calls, 0, 'nothing asked')
assert.equal(appLock.covered, false)
assert.equal(appLock.error, '')
guardKeys(() => null)
assert.equal(listeners, 0, 'no key guard off a phone')

close()
console.log('applock-off: all checks passed')
