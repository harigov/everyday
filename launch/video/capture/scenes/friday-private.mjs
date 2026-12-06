// Scene `private`: the Overview, a click on Lock in the app bar's foot, the
// lock screen ("Sam's vault is locked."), the password typed and Unlock, and
// the app back.
//
// Viewport 1536x960 rather than lib's 1440x900: the same 16:10 shape, but at
// 900 px tall the app bar's foot is cut off below Settings and Lock is not on
// screen at all (the bar has no overflow handling). At 960 it is.

import { settle, shot } from '../lib.mjs'
import { openStaged, stagePersona, quietBadges, seq, path, patchRects } from './friday-stage.mjs'

const VIEWPORT = { width: 1536, height: 960 }
const PASSWORD = 'jatayu'

async function box(page, selector) {
  const r = await page.locator(selector).first().boundingBox().catch(() => null)
  return r ? { x: r.x, y: r.y, w: r.width, h: r.height } : null
}
const centre = (r) => ({ x: r.x + r.w / 2, y: r.y + r.h / 2 })
const marksOf = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => v))

export async function privateScene(add) {
  const scene = 'private'
  const { page, errors, close } = await openStaged({
    day: '2026-12-11T18:10:00Z',
    section: 'overview',
    viewport: VIEWPORT,
  })
  await stagePersona(page)
  await quietBadges(page)
  // Home, arranged to what is Sam's: Karma, today's habits, the book on the go.
  await page.evaluate(async () => {
    const { overview } = await window.__jl.mod('/src/lib/overview.svelte.ts')
    const { widget } = await window.__jl.mod('/src/lib/dashboard.ts')
    overview.page = 'home'
    overview.widgets = ['karma', 'habitsToday', 'readingNow'].map((t) => widget(t))
    // The unlock waits for the film: a gate opened on a chosen frame, so the
    // button's own "Unlocking…" (Argon2id takes a moment on a real machine)
    // holds for a set number of frames however slowly frames are captured.
    const { api } = await window.__jl.mod('/src/lib/api.ts')
    const unlock = api.unlock
    window.__jlGate = { open: null }
    api.unlock = async (...args) => {
      await new Promise((r) => (window.__jlGate.open = r))
      return unlock(...args)
    }
  })
  await settle(page, 2500)

  const lockBtn = 'button.barbtn[title^="Lock now"]'
  const lockBox = await box(page, lockBtn)
  if (!lockBox || lockBox.y + lockBox.h > VIEWPORT.height) throw new Error(`Lock button not on screen: ${JSON.stringify(lockBox)}`)
  const overviewMarks = marksOf({ lockButton: lockBox, appBar: await box(page, 'nav') })
  await shot(page, scene, 'overview', {
    marks: overviewMarks,
    note: 'Overview → Home, Friday 18:10, before locking. 1536x960 so the app bar shows Lock.',
  })
  add({
    scene,
    name: 'overview',
    kind: 'still',
    shows: 'Overview → Home (Karma, today’s habits, Reading now) with Lock at the foot of the app bar',
    beat: 'Private: before the click on Lock',
    rects: ['lockButton', 'appBar'],
    notes: '3072x1920 (viewport 1536x960, same 16:10 shape as the other scenes) so Lock is on screen.',
  })

  // (a) The pointer travels to Lock and clicks it.
  const start = { x: 820, y: 520 }
  const target = centre(lockBox)
  const travel = path(start, target, 25)
  const HOLD = 4
  const PRESS = HOLD + travel.length + 4
  const LOCK_FRAMES = PRESS + 2 + 22
  let at = start
  await page.mouse.move(start.x, start.y)
  await seq(
    page,
    scene,
    'lock',
    LOCK_FRAMES,
    async (i) => {
      const m = i - HOLD
      if (m >= 0 && m < travel.length) {
        at = travel[m]
        await page.mouse.move(at.x, at.y)
      }
      if (i === PRESS) await page.mouse.down()
      if (i === PRESS + 1) {
        await page.mouse.up()
        await page.waitForFunction(() => document.querySelector('.lock input[type=password]'), null, { timeout: 15000 })
        await settle(page, 150)
      }
      return { cursor: { x: at.x, y: at.y, down: i === PRESS } }
    },
    {
      marks: { lockButton: lockBtn },
      note: `Pointer from the page to Lock (frames ${HOLD}-${HOLD + travel.length - 1}), press at ${PRESS}, click at ${PRESS + 1}; the lock screen holds to ${LOCK_FRAMES - 1}.`,
      settleMs: 30,
    },
  )
  patchRects(scene, 'lock', overviewMarks)
  add({
    scene,
    name: 'lock',
    kind: 'sequence',
    frames: LOCK_FRAMES,
    shows: 'Pointer moves to Lock in the app bar foot and clicks; the lock screen replaces the app',
    beat: 'Private: click Lock → the lock screen',
    rects: ['lockButton', 'appBar'],
    notes: `Cursor track in index.json (down on frame ${PRESS}). Lock is instant in the app (no sealing animation): one frame app, next frame lock screen.`,
  })

  // (c) The lock screen alone.
  const lockMarks = async () =>
    marksOf({
      card: await box(page, '.lock .card'),
      mark: await box(page, '.lock .card .mark > *'),
      title: await box(page, '.lock .card h1'),
      vaultLine: await box(page, '.lock .card .sub'),
      passwordField: await box(page, '.lock input[type=password]'),
      unlockButton: await box(page, '.lock button[type=submit]'),
    })
  await settle(page, 400)
  await shot(page, scene, 'lock-screen', {
    marks: await lockMarks(),
    note: 'The lock screen: frosted card, Jatayu mark, "Sam\'s vault is locked.", password field, Unlock. Demo hint hidden.',
  })
  add({
    scene,
    name: 'lock-screen',
    kind: 'still',
    shows: 'Lock screen: frosted card, Jatayu mark, “Sam’s vault is locked.”, empty password field, Unlock',
    beat: 'Private: the lock screen (caption cards over it)',
    rects: ['card', 'mark', 'title', 'vaultLine', 'passwordField', 'unlockButton'],
    notes: 'Vault named “Sam’s vault” (the name Setup asks for; the mock hard-codes “My Journal”). Mock-only demo hint hidden.',
  })

  // (b) The password, dot by dot, then Unlock, "Unlocking…", and the app back.
  const unlockBox = await box(page, '.lock button[type=submit]')
  const lockCard = await lockMarks()
  const toButton = path(at, centre(unlockBox), 20)
  const TYPE_FROM = 4
  const PER_CHAR = 3
  const MOVE_FROM = TYPE_FROM + PASSWORD.length * PER_CHAR + 2
  const CLICK = MOVE_FROM + toButton.length + 3
  const OPEN = CLICK + 12
  const UNLOCK_FRAMES = OPEN + 24
  await seq(
    page,
    scene,
    'unlock',
    UNLOCK_FRAMES,
    async (i) => {
      const c = i - TYPE_FROM
      if (c >= 0 && c % PER_CHAR === 0 && c / PER_CHAR < PASSWORD.length) await page.keyboard.type(PASSWORD[c / PER_CHAR])
      const m = i - MOVE_FROM
      if (m >= 0 && m < toButton.length) {
        at = toButton[m]
        await page.mouse.move(at.x, at.y)
      }
      if (i === CLICK) await page.mouse.down()
      if (i === CLICK + 1) await page.mouse.up()
      if (i === OPEN) {
        await page.evaluate(() => window.__jlGate.open?.())
        await page.waitForFunction(() => !document.querySelector('.lock'), null, { timeout: 15000 })
        await settle(page, 300)
      }
      return { cursor: { x: at.x, y: at.y, down: i === CLICK } }
    },
    {
      marks: { appBar: 'nav' },
      note: `Typed ${PASSWORD.length} characters (frames ${TYPE_FROM}-${TYPE_FROM + PASSWORD.length * PER_CHAR - 1}), pointer to Unlock, click at ${CLICK + 1}, "Unlocking…" until ${OPEN}, the app from ${OPEN}.`,
      settleMs: 30,
    },
  )
  patchRects(scene, 'unlock', lockCard)
  add({
    scene,
    name: 'unlock',
    kind: 'sequence',
    frames: UNLOCK_FRAMES,
    shows: 'Password dots appear one by one, pointer clicks Unlock, the button reads “Unlocking…”, the Overview returns',
    beat: 'Private: the password typed → Unlock',
    rects: ['card', 'passwordField', 'unlockButton', 'appBar'],
    notes: `Card rects as before the click (same layout as lock-screen). “Unlocking…” held frames ${CLICK + 1}-${OPEN - 1} (staged: the real Argon2id derivation takes a moment; the mock answers in 40 ms). Real unlock goes straight back to the app: no boot screen.`,
  })

  // Typed state as a still too, for a push-in on the dots.
  // (Re-lock, type, and hold before Unlock.)
  await page.evaluate(async () => {
    const { app } = await window.__jl.mod('/src/lib/state.svelte.ts')
    await app.lock()
  })
  await page.waitForFunction(() => document.querySelector('.lock input[type=password]'), null, { timeout: 15000 })
  await page.locator('.lock input[type=password]').pressSequentially(PASSWORD, { delay: 20 })
  await page.mouse.move(VIEWPORT.width - 4, VIEWPORT.height - 4)
  await settle(page, 400)
  await shot(page, scene, 'lock-typed', {
    marks: await lockMarks(),
    note: 'The password typed (six dots), Unlock ready.',
  })
  add({
    scene,
    name: 'lock-typed',
    kind: 'still',
    shows: 'Lock screen with the password typed as six dots, Unlock enabled',
    beat: 'Private: the password typed',
    rects: ['card', 'mark', 'title', 'vaultLine', 'passwordField', 'unlockButton'],
    notes: 'For a push-in on the field.',
  })

  // The boot screen, for the editor's choice only: what opening the app shows
  // ("Opening your vault…"), not part of an unlock.
  await page.evaluate(async () => {
    const { app } = await window.__jl.mod('/src/lib/state.svelte.ts')
    app.screen = 'loading'
  })
  await page.addStyleTag({ content: '.boot .mark { animation-play-state: paused !important; animation-delay: -0.8s !important; }' })
  await settle(page, 300)
  await shot(page, scene, 'boot', {
    marks: marksOf({ mark: await box(page, '.boot .mark'), text: await box(page, '.boot .boot-text') }),
    note: 'App launch: "Opening your vault…" with the Jatayu mark (its pulse held at full strength).',
  })
  add({
    scene,
    name: 'boot',
    kind: 'still',
    shows: '“Opening your vault…” boot screen with the Jatayu mark',
    beat: 'Private (optional): the app opening',
    rects: ['mark', 'text'],
    notes: 'TRUE ONLY AS APP LAUNCH: the real unlock never shows this screen (it goes lock → Unlocking… → app). Do not cut it between Unlock and the app.',
  })

  if (errors.length) console.log('  page errors:', errors)
  await close()
}
