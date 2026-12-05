// Superseded by film-shots.py (the launch film's stills); kept for the record.
// Placeholder stills for site/assets/shots/, captured from the interface's
// in-browser mock backend (no Rust, sample content) in the Dusk theme at
// 1440x900, device scale 2. Not deployed (the Pages workflow leaves _build/ out).
//
//   cd ui && npx vite --port 5461 --strictPort      # the mock, if not running
//   node site/_build/shots.mjs [home,mail,calendar,podcast,reader,meeting]
//   python3 site/_build/shots.py                     # PNGs -> 1600px WebP
//
// Nothing in the product changes: state is staged through the app's own
// stores at capture time, and the few real third-party names in the mock's
// sample data are swapped for fictional ones in the DOM before each shot.
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { tmpdir } from 'node:os'

const { chromium } = await import(new URL('../../ui/node_modules/playwright-core/index.mjs', import.meta.url))
const BASE = process.env.UI_URL || 'http://127.0.0.1:5461'
const SEED = `(() => { let seed = 42; Math.random = () => { seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296 } })()`
const CSS = `.lock .demo{display:none!important} *::-webkit-scrollbar{width:0!important;height:0!important} *{scrollbar-width:none!important}`
// Real third-party names in the mock's sample data, swapped for fictional ones
// in these placeholder stills only (DOM text, after render).
const RENAMES = [
  [/The Economist/g, 'The Weekly Ledger'], [/Personal Gmail/g, 'Personal'], [/Fastmail/g, 'Studio'],
  [/ME@FASTMAIL\.COM/gi, 'SAM@WEATHERBY.STUDIO'], [/ME@GMAIL\.COM/gi, 'SAM@LANTERN.PT'],
  [/me@fastmail\.com/g, 'sam@weatherby.studio'], [/me@gmail\.com/g, 'sam@lantern.pt'],
  [/GitHub/g, 'Workbench'], [/Amazon/g, 'Parcelhouse'], [/MIT Technology Review/g, 'The Review'],
  [/The Download/g, 'Morning Notes'], [/The Algorithm/g, 'Margins'], [/TLDR/g, 'Briefly'],
  [/Hacker News/g, 'Workshop Notes'], [/Netflix/g, 'Cinemateca'], [/Spotify/g, 'Listening Room'],
  [/Blue Bottle/g, 'Café Lume'], [/Google/g, 'Calendar'], [/Gmail/g, 'Mail'],
]
let br
async function browser() {
  br ??= chromium.launch({ executablePath: '/usr/bin/google-chrome', headless: true,
    args: ['--no-sandbox','--disable-extensions','--no-first-run','--hide-scrollbars','--use-angle=swiftshader','--enable-unsafe-swiftshader','--autoplay-policy=no-user-gesture-required','--font-render-hinting=none'] })
  return br
}
async function open({ section = 'overview', when = '2026-12-05T08:10:00Z', dpr = 2, viewport = { width: 1440, height: 900 }, entry = '/', extra = '' } = {}) {
  const b = await browser()
  const ctx = await b.newContext({ viewport, deviceScaleFactor: dpr, timezoneId: 'Europe/Lisbon', locale: 'en-GB', colorScheme: 'dark' })
  await ctx.clock.setFixedTime(new Date(when))
  await ctx.addInitScript(SEED)
  await ctx.addInitScript(() => { try { localStorage.setItem('jatayu.theme', 'dusk') } catch {} })
  const page = await ctx.newPage()
  page.on('pageerror', e => console.error('pageerror', e.message))
  const url = entry === '/' ? `${BASE}/?theme=dusk&unlocked&section=${section}${extra}` : `${BASE}${entry}`
  await page.goto(url, { waitUntil: 'domcontentloaded' })
  await page.addStyleTag({ content: CSS })
  await settle(page, 1200)
  await page.evaluate(() => {
    window.__jl = { async mod(path) { const used = performance.getEntriesByType('resource').map(e => e.name).find(n => new URL(n).pathname === path); return import(used ?? path) }, sleep: ms => new Promise(r => setTimeout(r, ms)) }
  })
  return { ctx, page }
}
async function settle(page, ms = 400) {
  await page.waitForFunction(() => !document.querySelector('.stage-loading'), null, { timeout: 15000 }).catch(() => {})
  await page.evaluate(() => document.fonts?.ready).catch(() => {})
  await page.waitForTimeout(ms)
}
async function rename(page) {
  await page.evaluate((pairs) => {
    const res = pairs.map(([s, f, t]) => [new RegExp(s, f), t])
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
    let n; while ((n = walk.nextNode())) { let v = n.nodeValue; for (const [re, t] of res) v = v.replace(re, t); if (v !== n.nodeValue) n.nodeValue = v }
    for (const el of document.querySelectorAll('[title],[aria-label]')) for (const a of ['title','aria-label']) { const v = el.getAttribute(a); if (v) { let w = v; for (const [re, t] of res) w = w.replace(re, t); if (w !== v) el.setAttribute(a, w) } }
  }, RENAMES.map(([re, t]) => [re.source, re.flags, t]))
}
async function close() { if (br) await (await br).close() }

const out = process.env.OUT || join(tmpdir(), 'jatayu-site-shots')
mkdirSync(out, { recursive: true })
const dpr = Number(process.env.DPR || 2)
const only = (process.argv[2] || 'home,mail,calendar,podcast,reader,meeting').split(',')

if (only.includes('home')) { const { ctx, page } = await open({ section: 'overview', dpr })
  await page.getByText('Brief', { exact: true }).first().click({ timeout: 5000 })
  await settle(page, 1500); await rename(page)
  await page.screenshot({ path: `${out}/home.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }

if (only.includes('mail')) { const { ctx, page } = await open({ section: 'mail', dpr })
  await page.getByText('Can you confirm the Saturday booking by tonight?', { exact: false }).first().click({ timeout: 5000 })
  await settle(page, 4000); await rename(page)
  await page.screenshot({ path: `${out}/mail.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }

if (only.includes('calendar')) { const { ctx, page } = await open({ section: 'calendar', dpr })
  await settle(page, 800); await rename(page)
  await page.screenshot({ path: `${out}/calendar.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }

if (only.includes('podcast')) { const { ctx, page } = await open({ section: 'feed', dpr })
  await page.getByText('Podcasts', { exact: true }).first().click({ timeout: 5000 })
  await settle(page, 600)
  await page.evaluate(async () => {
    const { player } = await window.__jl.mod('/src/lib/player.svelte.ts')
    await player.play({ what: { type: 'story', id: 'st-17' }, fileId: 'file-ep-st-17', kind: 'audio', title: 'Episode 41: The people who wind the clocks', source: 'The Slow Hour', startMs: 3 * 60_000 })
  })
  await page.getByText('Episode 41: The people who wind', { exact: false }).nth(1).click({ timeout: 5000 })
  await settle(page, 1500); await rename(page)
  await page.screenshot({ path: `${out}/podcast.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }

if (only.includes('reader')) { const { ctx, page } = await open({ section: 'files', dpr, when: '2026-12-08T21:30:00Z' })
  await page.evaluate(async () => {
    const { api } = await window.__jl.mod('/src/lib/api.ts')
    const { reader } = await window.__jl.mod('/src/lib/reader.svelte.ts')
    const { files: found } = await api.listFiles({ text: 'Hound', kinds: ['document'] })
    await reader.openFile(found[0].id)
  })
  await settle(page, 2000)
  // Scroll the book to chapter I so a paragraph naming Mortimer is in view.
  await page.getByText('Chapter I. Mr. Sherlock Holmes', { exact: true }).first().click({ timeout: 5000 }).catch(e => console.log('toc', e.message))
  await settle(page, 1200)
  await page.locator('button[aria-label="Hide this pane"]').first().click({ timeout: 3000 }).catch(e => console.log('toc close', e.message))
  await settle(page, 500)
  await page.getByRole('button', { name: /^Ask/ }).first().click({ timeout: 5000 }).catch(e => console.log('ask', e.message))
  await settle(page, 1200)
  await page.evaluate(async ({ ask, answer }) => {
    const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
    if (!agent.open) await agent.toggle?.()
    await agent.ensureLoaded?.()
    agent.turns.splice(0)
    agent.beginSpoken(ask)
    agent.applySpoken({ type: 'started', messageId: 'site-t1' })
    for (const w of answer.split(/(?<= )/)) agent.applySpoken({ type: 'delta', text: w })
    agent.applySpoken({ type: 'finished', messageId: 'site-t1' })
    const t = agent.turns.at(-1); if (t) { t.endedAt = Date.now(); t.startedAt = t.endedAt - 4000 }
  }, { ask: 'Remind me who Mortimer is.', answer: 'Dr James Mortimer — the country doctor from Devonshire who brings Holmes the old Baskerville legend, and asks him to look into Sir Charles’s death.' })
  await page.keyboard.press('Control+Backslash').catch(() => {})
  await settle(page, 1500); await rename(page)
  await page.screenshot({ path: `${out}/reader.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }

if (only.includes('meeting')) {
  { const { ctx, page } = await open({ section: 'calendar', dpr, when: '2026-12-04T09:55:00Z' })
    await settle(page, 800); await rename(page)
    await page.screenshot({ path: `${out}/meeting-bg.png`, animations: 'disabled', caret: 'hide' }); await ctx.close() }
  { const { ctx, page } = await open({ entry: '/panel.html?cards=meeting&theme=dusk', dpr, viewport: { width: 440, height: 900 }, when: '2026-12-04T09:55:00Z' })
    await settle(page, 1500)
    await page.evaluate(() => document.body.classList.remove('mock'))
    await page.evaluate(() => {
      const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); let n
      while ((n = walk.nextNode())) { n.nodeValue = n.nodeValue.replace(/Zoom/g, 'Video call').replace(/Meeting in 5 min/g, 'Meeting · in 5 min') }
    })
    await page.waitForTimeout(300)
    const box = await page.locator('.card, [class*=card]').first().boundingBox().catch(() => null)
    console.log('card box', JSON.stringify(box))
    await page.screenshot({ path: `${out}/meeting-card-raw.png`, omitBackground: true, animations: 'disabled', caret: 'hide' }); await ctx.close() }
}
await close()
