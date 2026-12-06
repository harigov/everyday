// Shared capture toolkit for the launch film.
//
// Drives the UI's in-browser mock backend (vite dev server, no Rust) in
// headless Chrome through playwright-core, with the clock pinned per film day,
// Math.random seeded, the Dusk theme and the demo-only hint hidden. Every
// screenshot is taken at deviceScaleFactor 2 so the film can push in without
// going soft, and every shot writes a JSON sidecar with the on-image rects of
// the elements the film needs to zoom to or move a cursor to.
//
// Never changes product code: state is staged through the app's own stores
// (exact-URL dynamic imports) and mock commands, at capture time only.

import { chromium } from 'playwright-core'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const HERE = dirname(fileURLToPath(import.meta.url))
export const PUBLIC = join(HERE, '..', 'public')
export const SHOTS = join(PUBLIC, 'shots')
export const BASE = process.env.JL_URL || 'http://127.0.0.1:5461'

// The film's week (Lisbon is UTC+0 in December).
export const DAYS = {
  saturday: '2026-12-05T08:10:00Z', // the opening morning brief
  sunday: '2026-12-06T08:40:00Z', // weekly brief (after the 08:00 run)
  monday: '2026-12-07T08:15:00Z', // podcast on the morning walk/coffee
  tuesday: '2026-12-08T21:30:00Z', // reading in the evening
  wednesday: '2026-12-09T18:00:00Z',
  thursday: '2026-12-10T10:59:00Z', // a minute before Ana at 11:00
  thursdayAfter: '2026-12-10T12:02:00Z',
  thursdayLate: '2026-12-10T16:20:00Z',
  friday: '2026-12-11T11:30:00Z',
}

export const VIEWPORT = { width: 1440, height: 900 }
export const DPR = 2

const SEED = `(() => {
  let seed = 42
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
})()`

// CSS applied to every page: hide the mock-only hint, the text caret's blink
// (deterministic frames) and scrollbars (they read as noise on film).
export const FILM_CSS = `
  .lock .demo { display: none !important; }
  *::-webkit-scrollbar { width: 0 !important; height: 0 !important; }
  * { scrollbar-width: none !important; }
`

let browserPromise
export async function browser() {
  browserPromise ??= chromium.launch({
    executablePath: '/usr/bin/google-chrome',
    headless: true,
    args: [
      '--no-sandbox',
      '--disable-extensions',
      '--no-first-run',
      '--font-render-hinting=none',
      '--use-angle=swiftshader',
      '--enable-unsafe-swiftshader',
      '--hide-scrollbars',
    ],
  })
  return browserPromise
}

/**
 * Open the app pinned to one film day.
 * opts: { day: keyof DAYS | ISO string, theme='dusk', section, unlocked=true,
 *         viewport, entry='/' (or '/panel.html?cards=meeting'), query: {..},
 *         ticking=false (true: clock.install so time flows; default freezes) }
 */
export async function open(opts = {}) {
  const b = await browser()
  const when = new Date(DAYS[opts.day] ?? opts.day ?? DAYS.saturday)
  const context = await b.newContext({
    viewport: opts.viewport ?? VIEWPORT,
    deviceScaleFactor: opts.dpr ?? DPR,
    timezoneId: 'Europe/Lisbon',
    locale: 'en-GB',
    colorScheme: 'dark',
    reducedMotion: 'no-preference',
  })
  if (opts.ticking) await context.clock.install({ time: when })
  else await context.clock.setFixedTime(when)
  await context.addInitScript(SEED)
  const theme = opts.theme ?? 'dusk'
  await context.addInitScript((t) => {
    try {
      localStorage.setItem('jatayu.theme', t)
    } catch {}
  }, theme)
  if (opts.init) await context.addInitScript(opts.init)
  const page = await context.newPage()
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  const q = new URLSearchParams({ theme, ...(opts.query ?? {}) })
  if (opts.section) q.set('section', opts.section)
  if (opts.unlocked !== false) q.set('unlocked', '')
  const entry = opts.entry ?? '/'
  const sep = entry.includes('?') ? '&' : '?'
  await page.goto(`${BASE}${entry}${sep}${q.toString().replace(/=(&|$)/g, '$1')}`, {
    waitUntil: 'domcontentloaded',
  })
  await page.addStyleTag({ content: FILM_CSS })
  await settle(page, 600)
  return { context, page, errors, close: () => context.close() }
}

/** Wait for lazy views and fonts, then a little more. */
export async function settle(page, ms = 300) {
  await page
    .waitForFunction(() => !document.querySelector('.stage-loading'), null, { timeout: 15000 })
    .catch(() => {})
  await page.evaluate(() => document.fonts?.ready).catch(() => {})
  await page.waitForTimeout(ms)
}

/** Unlock from the lock screen by typing the demo password. */
export async function unlock(page, { typeDelay = 60 } = {}) {
  const input = page.locator('input[type=password]')
  await input.waitFor({ timeout: 20000 })
  await input.pressSequentially('jatayu', { delay: typeDelay })
  await page.getByRole('button', { name: /unlock/i }).click()
  await settle(page, 800)
}

/**
 * Import one of the app's own modules by the exact URL the page used (after a
 * hot reload the app imports `...?t=<stamp>`; a bare import would hand back a
 * second copy whose state is not on screen). Call inside page.evaluate:
 *   const agent = (await window.__jl.mod('/src/lib/agent.svelte.ts')).agent
 */
export async function installHelpers(page) {
  await page.evaluate(() => {
    window.__jl = {
      async mod(path) {
        const used = performance
          .getEntriesByType('resource')
          .map((e) => e.name)
          .find((n) => new URL(n).pathname === path)
        return import(used ?? path)
      },
      sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
    }
  })
}

function sceneDir(scene) {
  const dir = join(SHOTS, scene)
  mkdirSync(dir, { recursive: true })
  return dir
}

/**
 * Rects (in screenshot pixels, i.e. CSS px * DPR) of named selectors, for the
 * film's zooms and cursor paths. `marks` = { name: selector | {x,y,w,h} css }.
 */
export async function rects(page, marks = {}, dpr = DPR) {
  const out = {}
  for (const [name, sel] of Object.entries(marks)) {
    if (typeof sel === 'object') {
      out[name] = { x: sel.x * dpr, y: sel.y * dpr, w: sel.w * dpr, h: sel.h * dpr }
      continue
    }
    const r = await page
      .locator(sel)
      .first()
      .boundingBox()
      .catch(() => null)
    if (r) out[name] = { x: r.x * dpr, y: r.y * dpr, w: r.width * dpr, h: r.height * dpr }
    else out[name] = null
  }
  return out
}

/**
 * One still: public/shots/<scene>/<name>.png plus <name>.json
 * { width, height, dpr, rects: {...}, note }.
 */
export async function shot(page, scene, name, { marks = {}, note = '', clip } = {}) {
  const dir = sceneDir(scene)
  const file = join(dir, `${name}.png`)
  await page.screenshot({ path: file, clip, animations: 'disabled', caret: 'hide' })
  const vp = page.viewportSize()
  const meta = {
    width: (clip?.width ?? vp.width) * DPR,
    height: (clip?.height ?? vp.height) * DPR,
    dpr: DPR,
    rects: await rects(page, marks),
    note,
  }
  writeFileSync(join(dir, `${name}.json`), JSON.stringify(meta, null, 2))
  return file
}

/**
 * A frame sequence for a real on-screen action: public/shots/<scene>/<name>/
 * 0000.jpg (or .png) ... plus index.json { frames, fps, width, height, rects, cursor }.
 * `step(i, frames)` performs frame i's change (scroll, a keystroke, a drag
 * step) and may return { cursor: {x, y, down} } in CSS px for the film's
 * pointer. Captured frames play back at `fps` in the film.
 */
export async function sequence(page, scene, name, frames, step, { fps = 30, marks = {}, note = '', settleMs = 30, png = false } = {}) {
  const dir = join(sceneDir(scene), name)
  mkdirSync(dir, { recursive: true })
  const cursor = []
  for (let i = 0; i < frames; i++) {
    const r = (await step(i, frames)) ?? {}
    if (r.cursor) cursor.push({ i, x: r.cursor.x * DPR, y: r.cursor.y * DPR, down: !!r.cursor.down })
    if (settleMs) await page.waitForTimeout(settleMs)
    // JPEG q92 by default: at 2x the text stays crisp and a 60-frame action
    // is ~40 MB instead of ~120 MB. png: true for frames with fine gradients.
    await page.screenshot({
      path: join(dir, `${String(i).padStart(4, '0')}.${png ? 'png' : 'jpg'}`),
      ...(png ? {} : { type: 'jpeg', quality: 92 }),
      animations: 'allow',
      caret: 'initial',
    })
  }
  const vp = page.viewportSize()
  writeFileSync(
    join(dir, 'index.json'),
    JSON.stringify(
      { frames, fps, ext: png ? 'png' : 'jpg', width: vp.width * DPR, height: vp.height * DPR, dpr: DPR, rects: await rects(page, marks), cursor, note },
      null,
      2,
    ),
  )
  return dir
}

export function writeJson(path, data) {
  mkdirSync(dirname(path), { recursive: true })
  writeFileSync(path, JSON.stringify(data, null, 2))
}

export async function done() {
  if (browserPromise) await (await browserPromise).close()
}
