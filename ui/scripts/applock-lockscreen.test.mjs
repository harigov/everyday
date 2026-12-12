// `lockScreen` on a phone: with the app lock on it covers the app and asks
// for Face ID again, leaving the vault's screen alone -- no teardown, no
// password; with it off it is the lock screen it always was.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

stubBrowser({
  window: {
    addEventListener: () => {},
    removeEventListener: () => {},
    innerWidth: 400,
    matchMedia: () => ({ matches: true, addEventListener: () => {} }),
  },
  localStorage: true,
  matchMedia: true,
  document: {
    visibilityState: 'visible',
    querySelector: () => null,
    documentElement: {
      style: { setProperty: () => {} },
      classList: { toggle: () => {} },
      setAttribute: () => {},
      removeAttribute: () => {},
      toggleAttribute: () => {},
    },
    addEventListener: () => {},
  },
  location: { search: '?mobile&unlocked', href: 'http://localhost/' },
})
Object.defineProperty(globalThis, 'navigator', {
  value: { userAgent: 'node', language: 'en-GB' },
  configurable: true,
})

const {
  modules: [stateModule, lockModule],
  close,
} = await load(['/src/lib/state.svelte.ts', '/src/lib/applock.svelte.ts'], { svelte: true })
const { app } = stateModule
const { appLock } = lockModule

await app.start()
assert.equal(app.screen, 'main', 'the mock vault opens unlocked')
appLock.start()
for (let i = 0; i < 100 && appLock.view === null; i++) await new Promise((r) => setTimeout(r, 10))
assert.equal(appLock.covered, false, 'off, the first answer takes the cover down')

// Off: the screen lock, as ever.
await app.lockScreen()
assert.equal(app.screen, 'locked', 'off, lockScreen is the vault lock screen')
assert.equal(appLock.covered, false, 'and the cover is not up')

await app.start()
assert.equal(app.screen, 'main')

// On: the cover, and nothing torn down.
await appLock.set(true, 60)
assert.equal(appLock.on, true)
await app.lockScreen()
assert.equal(app.screen, 'main', 'no lock screen, no teardown')
assert.equal(appLock.covered, true)
assert.equal(appLock.locked, true)

// The Lock button, in either bar, is the same lock.
await appLock.unlock()
await app.lockNow()
assert.equal(app.screen, 'main', 'the vault is left open')
assert.equal(appLock.locked, true)

// Once it is locked, a second call is the same lock.
await app.lockScreen()
assert.equal(appLock.locked, true)
assert.equal(app.screen, 'main')

await appLock.unlock()
assert.equal(appLock.locked, false)
assert.equal(appLock.covered, false)

// The computer not answering, what is open cannot be written: the cover does
// not wait for it.
app.onFlush(() => new Promise(() => {}))
void app.lockScreen()
assert.equal(appLock.covered, true, 'covered at once')
for (let i = 0; i < 100 && !appLock.locked; i++) await new Promise((r) => setTimeout(r, 10))
assert.equal(appLock.locked, true)
await appLock.unlock()
assert.equal(appLock.covered, false)
void app.lockScreen()
assert.equal(appLock.covered, true, 'and again, while the first is still being written')

close()
console.log('applock-lockscreen: all checks passed')

// `app.start()` arms the idle-vault poll, which would hold this process open.
process.exit(0)
