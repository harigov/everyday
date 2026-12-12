// The phone's app lock, `applock.svelte.ts`: the cover that goes up as the page
// is put away and comes down on the shell's word, and the prompt it raises.
//
// Driven through the real mock backend (`mock-applock.ts`), which plays the
// shell: it decides whether the app is locked, and a test says how long the
// app was away. The api's own calls are wrapped only to count them -- a prompt
// raised twice, or a question asked off a phone, is what is worth catching --
// and, for the failures and the slow answer, to be replaced for one call.
//
// One store, one run through its life in order: the cover from the start, a
// quick return, a long one, a prompt cancelled and then answered, the shell
// failing, the page put away while an answer was still out or while a prompt
// was up, answers that arrive out of order, and More -> Lock.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

/** The page, as far as the store looks at it. */
const doc = new EventTarget()
doc.visibilityState = 'visible'
doc.querySelector = () => null
doc.documentElement = {
  style: { setProperty: () => {} },
  classList: { toggle: () => {} },
  setAttribute: () => {},
  removeAttribute: () => {},
  toggleAttribute: () => {},
}

stubBrowser({
  window: globalThis,
  localStorage: true,
  matchMedia: true,
  document: doc,
  location: { search: '?mobile&applock&unlocked', href: 'http://localhost/' },
})
Object.defineProperty(globalThis, 'navigator', {
  value: { userAgent: 'node', language: 'en-GB' },
  configurable: true,
})

const {
  modules: [storeModule, apiModule, mockModule],
  close,
} = await load(['/src/lib/applock.svelte.ts', '/src/lib/api.ts', '/src/lib/mock-applock.ts'], {
  svelte: true,
})
const { appLock, methodName } = storeModule
const { api } = apiModule
const { mockAppLockAway } = mockModule

const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
async function until(what, condition) {
  for (let i = 0; i < 200; i++) {
    if (condition()) return
    await sleep(10)
  }
  assert.fail(`never happened: ${what}`)
}
const search = (q) => (globalThis.location = { search: q, href: 'http://localhost/' })

/** The page goes away, or comes back. */
function hide() {
  doc.visibilityState = 'hidden'
  doc.dispatchEvent(new Event('visibilitychange'))
}
function show() {
  doc.visibilityState = 'visible'
  doc.dispatchEvent(new Event('visibilitychange'))
}

/** Count what the store asks of the shell. */
const asked = { status: 0, unlock: 0, returned: 0, now: 0, set: 0 }
const real = {
  status: api.appLockStatus,
  unlock: api.appLockUnlock,
  returned: api.appLockReturned,
  now: api.appLockNow,
  set: api.appLockSet,
}
for (const [name, key] of [
  ['status', 'appLockStatus'],
  ['unlock', 'appLockUnlock'],
  ['returned', 'appLockReturned'],
  ['now', 'appLockNow'],
  ['set', 'appLockSet'],
]) {
  api[key] = (...args) => {
    asked[name]++
    return real[name](...args)
  }
}

let uncovered = 0
appLock.onUncovered(() => uncovered++)

// ── words ────────────────────────────────────────────────────────────

assert.equal(methodName('faceId'), 'Face ID')
assert.equal(methodName('touchId'), 'Touch ID')
assert.equal(methodName('opticId'), 'Optic ID')
assert.equal(methodName('biometrics'), 'your fingerprint or face')
assert.equal(methodName('passcode'), 'your passcode')

// ── before anything is known: covered ────────────────────────────────

assert.equal(appLock.covered, true, 'covered from construction on a phone')
assert.equal(appLock.on, false)
assert.equal(appLock.locked, false)

// ── start: locked, asks once by itself, and opens ────────────────────

appLock.start()
appLock.start() // once only
await until('the first answer', () => appLock.view !== null && !appLock.asking)
assert.equal(asked.returned, 1, 'the first look is a return: the page may have been started over')
assert.equal(asked.unlock, 1, 'a prompt raised by itself, once')
assert.equal(appLock.covered, false, 'the person said yes')
assert.equal(appLock.locked, false)
assert.equal(uncovered, 1, 'the idle clock is told')

// ── a quick return: covered at once, nothing asked ───────────────────

hide()
assert.equal(appLock.covered, true, 'covered the moment the page is hidden')
show()
await until('the quick return', () => !appLock.covered)
assert.equal(asked.returned, 2)
assert.equal(asked.unlock, 1, 'a quick look away asks nothing')
assert.equal(uncovered, 2, 'and the person is back all the same')

// ── a long return, with the prompt cancelled ─────────────────────────

search('?mobile&applockdenied')
mockAppLockAway(120)
hide()
show()
await until('the long return', () => appLock.locked && !appLock.asking && asked.unlock === 2)
assert.equal(appLock.covered, true)
assert.equal(asked.unlock, 2, 'the prompt came by itself, once')
assert.equal(appLock.error, '', 'cancelled is not an error')
await sleep(50)
assert.equal(asked.unlock, 2, 'and not again')

// The button asks again, and is cancelled again.
await appLock.unlock()
assert.equal(asked.unlock, 3)
assert.equal(appLock.covered, true)
assert.equal(appLock.locked, true)

// Never two at once from the page.
search('?mobile')
const first = appLock.unlock()
const second = appLock.unlock()
await Promise.all([first, second])
assert.equal(asked.unlock, 4, 'two presses, one ask')
assert.equal(appLock.covered, false)
assert.equal(uncovered, 3)

// ── the shell failing ────────────────────────────────────────────────

mockAppLockAway(120)
hide()
search('?mobile&applockdenied')
const unlockWas = api.appLockUnlock
api.appLockUnlock = async () => {
  asked.unlock++
  throw new Error('The prompt could not be shown.')
}
show()
await until('the prompt failed', () => appLock.error !== '')
assert.equal(appLock.error, 'The prompt could not be shown.')
assert.equal(appLock.covered, true, 'an error leaves it covered')
api.appLockUnlock = unlockWas
search('?mobile')
await appLock.unlock()
assert.equal(appLock.error, '')
assert.equal(appLock.covered, false)

// The shell cannot say whether it is locked at all: covered, with a way to try again.
const returnedWas = api.appLockReturned
api.appLockReturned = async () => {
  throw new Error('The phone did not answer.')
}
hide()
show()
await until('the failed return', () => appLock.error !== '')
assert.equal(appLock.covered, true)
assert.equal(appLock.stuck, true, 'the cover offers another try')
api.appLockReturned = returnedWas
await appLock.tryAgain()
assert.equal(appLock.covered, false)
assert.equal(appLock.error, '')
assert.equal(appLock.stuck, false)

// ── away again while an answer is out ────────────────────────────────

/** Hold back one call until `release`: its answer on the way (`late`), or the
 *  call itself, as a prompt nobody has answered yet. */
function held(key, { late = false } = {}) {
  const was = api[key]
  let release
  const gate = new Promise((resolve) => (release = resolve))
  api[key] = async (...args) => {
    if (!late) await gate
    const view = await was(...args)
    await gate
    return view
  }
  return () => {
    api[key] = was
    release()
  }
}

let release = held('appLockReturned', { late: true })
hide()
show()
hide() // the answer for the first visit is still out
release()
await sleep(30)
assert.equal(appLock.covered, true, 'an answer for a visit that is over does not uncover')
show()
await until('the next return', () => !appLock.covered)

// ── the prompt puts the page away itself ─────────────────────────────

// An older Android asks for the passcode on a screen of its own, over the
// app: the page goes away as the prompt comes up, and is back once it is
// answered -- perhaps before the answer is.
await appLock.lock()
release = held('appLockUnlock')
let opened = appLock.unlock()
hide()
const returns = asked.returned
show()
await until('the return', () => asked.returned === returns + 1)
await sleep(300)
assert.equal(appLock.covered, true, 'back, but the answer is not here yet')
release()
await opened
assert.equal(appLock.covered, false, 'the answer opens it, whichever came first')

// Said no to there, the page comes back still locked, and must not raise the
// prompt again by itself: the person would never get past it.
search('?mobile&applockdenied')
await appLock.lock()
release = held('appLockUnlock')
opened = appLock.unlock()
hide()
release()
await opened
const asks = asked.unlock
show()
await sleep(300)
assert.equal(appLock.locked, true)
assert.equal(asked.unlock, asks, 'the button asks, not the return')
// That holds for the one return. The next one asks again.
hide()
show()
await until('the prompt on the next return', () => asked.unlock === asks + 1)
search('?mobile')
await appLock.unlock()
assert.equal(appLock.covered, false)

// A prompt that is never answered is given up on when the page is back, and
// the button asks again. Should its answer come after all, it counts for
// nothing more than any other.
await appLock.lock()
release = held('appLockUnlock')
void appLock.unlock()
assert.equal(appLock.asking, true)
hide()
show()
await until('the button', () => appLock.locked && !appLock.asking)
const reask = api.appLockUnlock
api.appLockUnlock = real.unlock
await appLock.unlock()
assert.equal(appLock.covered, false)
api.appLockUnlock = reask
release()
await sleep(300)
assert.equal(appLock.covered, false)
assert.equal(appLock.asking, false)

// ── answers out of order ─────────────────────────────────────────────

// "Not locked", said before the app was locked, arrives after it was.
release = held('appLockReturned', { late: true })
hide()
show()
await sleep(300)
await appLock.lock()
release()
await sleep(30)
assert.equal(appLock.locked, true, 'an older view is dropped')
assert.equal(appLock.covered, true)
await appLock.unlock()
assert.equal(appLock.covered, false)

// ── More -> Lock ─────────────────────────────────────────────────────

const asksBefore = asked.unlock
const locksBefore = asked.now
await appLock.lock()
assert.equal(appLock.covered, true)
assert.equal(appLock.locked, true)
assert.equal(asked.now, locksBefore + 1)
assert.equal(asked.unlock, asksBefore, 'locking raises no prompt by itself')
await appLock.unlock()
assert.equal(appLock.covered, false)

// ── the setting ──────────────────────────────────────────────────────

await appLock.set(true, 300)
assert.equal(appLock.view.afterSeconds, 300)
assert.equal(appLock.view.on, true)
search('?mobile&applockdenied')
await appLock.set(false, 300)
assert.equal(appLock.on, true, 'cancelled, it is as it was')
search('?mobile')
// It fails: what went wrong is said, and what is true is asked for again.
const setWas = api.appLockSet
api.appLockSet = async () => {
  throw new Error('The setting was not saved.')
}
const statusBefore = asked.status
await appLock.set(false, 300)
assert.equal(appLock.error, 'The setting was not saved.')
assert.equal(asked.status, statusBefore + 1)
assert.equal(appLock.on, true)
api.appLockSet = setWas
await appLock.set(false, 300)
assert.equal(appLock.error, '')
assert.equal(appLock.on, false)
hide()
assert.equal(appLock.covered, false, 'off, a hidden page is not covered')
show()
await appLock.lock()
assert.equal(asked.now, locksBefore + 1, 'locking while off asks nothing')

close()
console.log('applock-store: all checks passed')
