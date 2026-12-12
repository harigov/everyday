#!/usr/bin/env node
// The app lock on an Android emulator, with the system's own prompt: turning
// it on and off, leaving the app for a moment and for long, saying no, the
// back button, Lock under More, the screen going off, and starting afresh.
//
//   adb shell locksettings set-pin 1234
//   node scripts/phone/android-applock.mjs [--pin 1234] [--out DIR] [--long]
//
// Needs a debug build installed and paired with a vault (docs/mobile.md), the
// lock off to begin with, and a PIN on the phone but no finger or face, so
// that the prompt is one a script can answer. `--long` also waits out the
// minute that "After 1 minute" lets pass. It leaves the lock off; clear the
// PIN with `adb shell locksettings clear --old 1234`.
//
// It talks to the webview's debugger itself, and not through Playwright as the
// other scripts here do: a page Playwright is attached to is told that it is
// always on screen, and the lock goes by the page being hidden and shown.
//
// Android lets nobody take a picture of its prompt, so what is looked at is
// which window has the focus. `recents.png` in --out is the app switcher
// with the lock on, for a person to look at: the app's own card in it must
// show nothing of the vault.

import assert from 'node:assert/strict'
import { execFileSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { PACKAGE, adb, back, wait } from './android.mjs'

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`)
  return i >= 0 ? process.argv[i + 1] : fallback
}
const pin = arg('pin', '1234')
const out = arg('out', join(tmpdir(), 'ky-applock'))
const long = process.argv.includes('--long')
mkdirSync(out, { recursive: true })

async function until(what, condition, ms = 8000) {
  const end = Date.now() + ms
  while (Date.now() < end) {
    if (await condition()) return
    await wait(150)
  }
  assert.fail(`never happened: ${what}`)
}

const focus = () => adb('shell', 'dumpsys', 'window').match(/mCurrentFocus=.*/)?.[0] ?? ''
/** Whether the system's prompt is on screen. */
const prompted = () => focus().includes('BiometricPrompt')
/** Whether the app itself is, with no prompt over it. */
const inFront = () => focus().includes(PACKAGE)
const promptUp = (why) => until(`the prompt, ${why}`, prompted)

async function answer() {
  // The prompt's keyboard is not there the moment its window is.
  await wait(900)
  adb('shell', 'input', 'text', pin)
  adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
  await until('the prompt taking the PIN', () => !prompted())
}

async function sayNo() {
  await wait(900)
  // Back puts the keyboard away first, where there is one.
  for (let i = 0; i < 3 && prompted(); i++) {
    back()
    await wait(700)
  }
  await until('the prompt going away', () => !prompted())
}

// ── the page, over the webview's debugger ────────────────────────────

const PORT = 9333
let socket
let asked = 0
const answers = new Map()

async function attach() {
  let target
  await until(
    "the app's webview",
    async () => {
      try {
        const pid = adb('shell', 'pidof', PACKAGE).trim()
        adb('forward', `tcp:${PORT}`, `localabstract:webview_devtools_remote_${pid}`)
        const targets = await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()
        target = targets.find((t) => t.type === 'page' && t.url.includes('tauri.localhost'))
      } catch {
        // Not up yet.
      }
      return !!target
    },
    30000,
  )
  socket = new WebSocket(target.webSocketDebuggerUrl)
  socket.onmessage = (m) => {
    const said = JSON.parse(m.data)
    answers.get(said.id)?.(said)
    answers.delete(said.id)
  }
  await new Promise((resolve) => (socket.onopen = resolve))
  await until('the page', () => evaluate(() => !!document.querySelector('#app-lock .cover')))
}

/** `fn(...args)` in the page. Both must be writable as text. */
async function evaluate(fn, ...args) {
  const id = ++asked
  const said = await new Promise((resolve) => {
    answers.set(id, resolve)
    const expression = `(${fn})(...${JSON.stringify(args)})`
    const params = { expression, returnByValue: true, awaitPromise: true }
    socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params }))
  })
  if (said.error || said.result.exceptionDetails) {
    throw new Error(JSON.stringify(said.error ?? said.result.exceptionDetails))
  }
  return said.result.result.value
}

/** A finger's tap on the first `css` in sight whose text has `text` in it. */
async function tap(css, text = '') {
  let at = null
  await until(`${css} "${text}" to tap`, async () => {
    at = await evaluate(
      (css, text) => {
        const el = [...document.querySelectorAll(css)].find(
          (e) => e.getClientRects().length > 0 && e.innerText.includes(text),
        )
        if (!el) return null
        el.scrollIntoView({ block: 'nearest' })
        const box = el.getBoundingClientRect()
        const scale = window.devicePixelRatio
        return [(box.x + box.width / 2) * scale, (box.y + box.height / 2) * scale]
      },
      css,
      text,
    )
    return at !== null
  })
  // The one place may be on its way to another, as a sheet slides in.
  await wait(400)
  adb('shell', 'input', 'tap', ...at.map((v) => String(Math.round(v))))
}

/** What the page shows: whether it is covered, what the cover says, and that
 *  the app is still there under it. */
const look = () =>
  evaluate(() => {
    const cover = document.querySelector('#app-lock .cover')
    return {
      covered: !cover.hidden,
      says: cover.innerText.replace(/\s+/g, ' ').trim(),
      inert: document.getElementById('app').hasAttribute('inert'),
      app: !!document.querySelector('.shell'),
      // The list of sections, or on a phone the one that was opened from it.
      settings: !!document.querySelector('nav[aria-label="Settings sections"], .check-row'),
      password: !!document.querySelector('input[type=password]'),
    }
  })
const isOpen = async () => !(await look()).covered
const isLocked = async () => {
  const at = await look()
  return at.covered && at.says.includes('Jatayu is locked')
}
const toHome = async () => {
  adb('shell', 'input', 'keyevent', 'KEYCODE_HOME')
  await wait(1500)
}
const toApp = () =>
  execFileSync('adb', ['shell', 'am', 'start', '-n', `${PACKAGE}/.MainActivity`], {
    stdio: 'ignore',
  })
/** Nothing is asked: give the prompt the time it would take to come. */
async function notAsked(why) {
  await until(`open, ${why}`, isOpen)
  await wait(1500)
  assert.equal(prompted(), false, `asked, ${why}`)
  assert.equal(await isOpen(), true, `covered again, ${why}`)
}

/** The app ended and started again. */
async function startAfresh() {
  socket?.close()
  adb('shell', 'am', 'force-stop', PACKAGE)
  toApp()
  await attach()
}

async function toVaultSettings() {
  await tap('[data-bottom-bar] button', 'More')
  await wait(800)
  await tap('[role=dialog] button', 'Settings')
  await wait(800)
  await tap('nav[aria-label="Settings sections"] .tab', 'Vault')
  await wait(800)
}
const toggle = () => tap('.check-row', 'to open Jatayu')
const checked = () =>
  evaluate(
    () =>
      [...document.querySelectorAll('.check-row')]
        .find((row) => row.innerText.includes('to open Jatayu'))
        ?.querySelector('input').checked ?? null,
  )
const after = (label) => tap('[aria-label="Ask again"] button', label)

const did = (what) => console.log(`ok   ${what}`)

// ── on ───────────────────────────────────────────────────────────────

await startAfresh()
await until('the app, paired and open, with the lock off', async () => {
  const at = await look()
  return at.app && !at.covered
})
await toVaultSettings()
assert.equal(await checked(), false, 'the lock is off to begin with')

await toggle()
await promptUp('turning it on')
await sayNo()
await wait(500)
assert.equal(await checked(), false, 'no is no: still off')
assert.equal(await isOpen(), true)
did('turning it on and saying no leaves it off')

await toggle()
await promptUp('turning it on again')
await answer()
await until('the box', checked)
assert.equal(await isOpen(), true)
did('turned on with the PIN')

// ── a moment away, and every time ────────────────────────────────────

await toHome()
toApp()
await notAsked('back within the minute')
did('a moment in another app asks nothing')

await after('Every time')
await wait(800)
await toHome()
toApp()
await promptUp('back, with "every time"')
assert.equal((await look()).inert, true, 'nothing under the cover can be reached')
await sayNo()
await until('the cover with its button', isLocked)
await wait(1500)
assert.equal(prompted(), false, 'no is not asked again by itself')
// Back leaves the app, and closes nothing under the cover on its way.
back()
await until('back leaving the app', () => !inFront())
toApp()
await promptUp('back in the app, still locked')
await sayNo()
await until('the cover with its button', isLocked)
await tap('#app-lock button')
await promptUp('from the button')
await answer()
await until('open', isOpen)
const at = await look()
assert.equal(at.settings, true, 'the screen that was open still is')
assert.equal(at.inert, false)
assert.equal(at.password, false, 'the vault password was not asked for')
did('every time: asked on return, no keeps it locked, back leaves, the PIN opens it')
// And what back closes is as it was: the settings, a layer at a time.
for (let i = 0; i < 4 && (await look()).settings; i++) {
  back()
  await wait(700)
}
assert.equal((await look()).settings, false, 'back closes the settings again')
assert.equal(inFront(), true, 'and does not leave the app to do it')
await toVaultSettings()
did('back is itself again once it is open')

// Left with the prompt up: the system takes it away, and it is asked again.
await toHome()
toApp()
await promptUp('back, with "every time", to be left at')
await wait(900)
await toHome()
assert.equal(prompted(), false, 'the prompt does not follow to the home screen')
toApp()
await until(
  'the cover with its button, or the prompt',
  async () => prompted() || (await isLocked()),
)
await wait(1500)
if (!prompted()) await tap('#app-lock button')
await promptUp('after one that was left')
await answer()
await until('open', isOpen)
did('leaving at the prompt keeps it locked, and the next one opens it')

// The page thrown away and started over while the app is out of sight, as
// Android does with a webview it needs the memory of.
await toHome()
await evaluate(() => location.reload())
await wait(3000)
toApp()
await promptUp('back in a page that was started over')
assert.equal(await isLocked(), true)
await answer()
await until('open', isOpen)
await until('the app', async () => (await look()).app)
await toVaultSettings()
did('a page started over in the background is locked')

// The app switcher, from the home screen: opened straight from the app its
// card is the app itself, still running, and not a picture of it.
await toHome()
adb('shell', 'input', 'keyevent', 'KEYCODE_APP_SWITCH')
await wait(2000)
writeFileSync(
  join(out, 'recents.png'),
  execFileSync('adb', ['exec-out', 'screencap', '-p'], { maxBuffer: 1 << 26 }),
)
await toHome()
toApp()
await promptUp('back from the app switcher')
await answer()
await until('open', isOpen)
did(`the app switcher, to be looked at: ${join(out, 'recents.png')}`)

// The screen off and on again: the phone's own lock first, then the app's.
adb('shell', 'input', 'keyevent', 'KEYCODE_SLEEP')
await wait(2500)
adb('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP')
await wait(1000)
adb('shell', 'wm', 'dismiss-keyguard')
await wait(1500)
adb('shell', 'input', 'text', pin)
adb('shell', 'input', 'keyevent', 'KEYCODE_ENTER')
await promptUp('after the screen was off')
await answer()
await until('open', isOpen)
did('the screen going off counts as leaving')

// ── after a minute ───────────────────────────────────────────────────

await after('After 1 minute')
await wait(800)
if (long) {
  await toHome()
  await wait(62000)
  toApp()
  await promptUp('back after more than a minute')
  await answer()
  await until('open', isOpen)
  did('more than a minute away asks')
}

// ── Lock, under More ─────────────────────────────────────────────────

for (let i = 0; i < 4 && (await look()).settings; i++) {
  back()
  await wait(700)
}
await tap('[data-bottom-bar] button', 'More')
await wait(800)
await tap('[role=dialog] .row', 'Lock')
await until('locked', isLocked)
await wait(1000)
assert.equal(prompted(), false, 'Lock does not ask at once')
assert.equal((await look()).app, true, 'the app is still there under the cover')
// Away and back, however briefly: what is locked stays locked, and asks.
await toHome()
toApp()
await promptUp('back while locked')
await answer()
await until('open', isOpen)
assert.equal((await look()).password, false)
did('Lock covers the app, and the PIN opens it')

// ── started afresh ───────────────────────────────────────────────────

await startAfresh()
await promptUp('as the app starts')
assert.equal(await isLocked(), true)
await answer()
await until('open', isOpen)
did('started afresh, it is locked')

// ── off ──────────────────────────────────────────────────────────────

await until('the app', async () => (await look()).app)
await toVaultSettings()
await toggle()
await promptUp('turning it off')
await sayNo()
await wait(500)
assert.equal(await checked(), true, 'no is no: still on')
await toggle()
await promptUp('turning it off again')
await answer()
await until('the box', async () => !(await checked()))
await toHome()
toApp()
await notAsked('with the lock off')
did('turned off with the PIN, and it asks nothing any more')

console.log('android-applock: all checks passed')
process.exit(0)
