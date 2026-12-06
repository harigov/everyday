// The mobile group of the launch film: the same app on a phone. Jatayu's
// phone apps are remote clients of the computer that holds the vault, and
// run the same Svelte UI laid out for a phone (docs/mobile.md). Captured from
// the mock backend in the phone layout (`?mobile`, a 390x844 screen at 3x,
// touch), in the roll call's staged world. Run from launch/video:
//
//   PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH node capture/scenes/mobile.mjs [podcast] [health] [home] [chat]
//
// Writes public/shots/mobile/* and public/shots/mobile.manifest.json. See
// ../SHOTS.md. Nothing in ui/ changes.

import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { SHOTS, installHelpers, rects as rectsAt, settle } from '../lib.mjs'
import { openPhone, closeMobile, PHONE, PHONE_DPR, EDGES, mobileBrowser } from './mobile-stage.mjs'
import { LANTERN } from './rollcall-stage.mjs'
import { lanternPng } from './rollcall-art.mjs'
import { SATURDAY_EVENTS, SATURDAY_TASKS, saturdayBrief, LISBON_SATURDAY } from './opening-data.mjs'
import { layoutPrefs, stage, refreshStores } from './opening-stage.mjs'

const SCENE = 'mobile'
const DIR = join(SHOTS, SCENE)
const MANIFEST = join(SHOTS, 'mobile.manifest.json')
const BEAT = 'On the phone too'

const only = new Set(process.argv.slice(2))
const want = (s) => only.size === 0 || only.has(s)
const manifest = []
const caveats = []
function add(entry) {
  manifest.push({ beat: BEAT, scene: SCENE, ...entry, rects: [...entry.rects, 'statusBar', 'homeIndicator'] })
  console.log(`  ${SCENE}/${entry.name} (${entry.kind}${entry.frames ? `, ${entry.frames} frames` : ''})`)
}

const W = PHONE.width * PHONE_DPR
const H = PHONE.height * PHONE_DPR
/** The phone's own strips (status bar, home indicator; see mobile-stage.mjs),
 *  in every sidecar, so the film can cover or replace them. */
const CHROME = {
  statusBar: { x: 0, y: 0, w: PHONE.width, h: EDGES.top },
  homeIndicator: { x: 0, y: PHONE.height - EDGES.bottom, w: PHONE.width, h: EDGES.bottom },
}
const rects = (page, marks) => rectsAt(page, { ...marks, ...CHROME }, PHONE_DPR)

/** One still at 3x: <name>.png + <name>.json { width, height, dpr, rects, note }. */
async function still(page, name, { marks = {}, note = '' } = {}) {
  mkdirSync(DIR, { recursive: true })
  await page.screenshot({ path: join(DIR, `${name}.png`), animations: 'disabled', caret: 'hide' })
  const meta = { width: W, height: H, dpr: PHONE_DPR, edges: EDGES, rects: await rects(page, marks), note }
  writeFileSync(join(DIR, `${name}.json`), JSON.stringify(meta, null, 2))
}

/**
 * Frames at 3x: <name>/0000.jpg ... + index.json { frames, fps, ext, width,
 * height, dpr, rects, touch, note }. `step(i)` changes the screen for frame i
 * and may return { touch: { x, y, down } } in CSS px: where a fingertip is
 * (headless has none; the film draws one).
 */
async function frames(page, name, n, step, { marks = {}, note = '' } = {}) {
  const dir = join(DIR, name)
  rmSync(dir, { recursive: true, force: true })
  mkdirSync(dir, { recursive: true })
  const touch = []
  for (let i = 0; i < n; i++) {
    const r = (await step(i, n)) ?? {}
    if (r.touch) touch.push({ i, x: Math.round(r.touch.x * PHONE_DPR), y: Math.round(r.touch.y * PHONE_DPR), down: !!r.touch.down })
    await page.waitForTimeout(40)
    await page.screenshot({ path: join(dir, `${String(i).padStart(4, '0')}.jpg`), type: 'jpeg', quality: 92, animations: 'allow', caret: 'hide' })
  }
  writeFileSync(
    join(dir, 'index.json'),
    JSON.stringify({ frames: n, fps: 30, ext: 'jpg', width: W, height: H, dpr: PHONE_DPR, edges: EDGES, rects: await rects(page, marks), touch, note }, null, 2),
  )
}

async function go(page, section) {
  await page.evaluate(async (s) => {
    const { app } = await window.__jl.mod('/src/lib/state.svelte.ts')
    await app.setSection(s)
  }, section)
  await settle(page, 900)
}

// ── podcast ──────────────────────────────────────────────────────────────

const PLAYER = '/src/lib/player.svelte.ts'
const FROM_MS = 12 * 60_000 + 40_000
const TO_MS = 18 * 60_000 + 40_000

async function podcast() {
  const b = await mobileBrowser()
  const art = await lanternPng(b, 800)
  const { page, errors, close } = await openPhone({ day: 'monday', section: 'feed', stage: { lantern: art.dataUrl } })
  await installHelpers(page)
  await settle(page, 900)
  // The episode, tapped in the Feed's list; it opens over the list.
  await page.locator('button.row', { hasText: LANTERN.episode }).first().tap()
  await settle(page, 900)
  const epMarks = {
    episode: 'article.story',
    artwork: 'article.story img',
    title: `article.story :text("${LANTERN.episode}")`,
    play: 'article.story button:has-text("Play")',
  }
  await still(page, 'podcast-episode', {
    marks: epMarks,
    note: 'Feed on the phone: Lantern, "Seneca and the shortness of life", opened over the list, before play.',
  })
  // Play (a real tap), then the top bar's picture opens the player.
  await page.locator('article.story').getByRole('button', { name: /^Play$|^Resume$/ }).first().tap()
  await page.waitForFunction(
    async (P) => {
      const { player } = await window.__jl.mod(P)
      return player.playing && player.durationMs > 0
    },
    PLAYER,
    { timeout: 10000 },
  )
  await settle(page, 400)
  await page.getByRole('button', { name: /^Open the player/ }).tap()
  await settle(page, 900)
  // The mock's audio is a silent stand-in (capped at 20 min) and a captured
  // frame takes longer than a frame of film, so the element is held and the
  // player's own state is driven at film speed (as the roll call does):
  // playing, where Sam had got to, and the episode's own length.
  await page.evaluate(
    async ({ P, start, dur }) => {
      const { player } = await window.__jl.mod(P)
      const el = document.querySelector('audio, video')
      if (el) {
        el.pause()
        el.currentTime = start / 1000
      }
      await new Promise((r) => setTimeout(r, 300))
      player.durationMs = dur
    },
    { P: PLAYER, start: FROM_MS, dur: LANTERN.durationMs },
  )
  const report = (ms) =>
    page.evaluate(
      async ({ ms, dur }) => {
        const { upnext } = await window.__jl.mod('/src/lib/upnext.svelte.ts')
        await upnext.report({ what: { type: 'story', id: 'st-17' }, mode: 'listen', positionMs: ms, durationMs: dur, progress: ms / dur, heard: [{ startMs: 0, endMs: ms }] })
      },
      { ms, dur: LANTERN.durationMs },
    )
  const setAt = (ms) =>
    page.evaluate(
      async ({ P, ms, dur }) => {
        const { player } = await window.__jl.mod(P)
        player.positionMs = ms
        player.durationMs = dur
        player.playing = true
        player.buffering = false
      },
      { P: PLAYER, ms, dur: LANTERN.durationMs },
    )
  await report(FROM_MS)
  await setAt(FROM_MS)
  await settle(page, 400)
  await setAt(FROM_MS)
  const pmarks = {
    panel: 'aside.panel[aria-label="Player"]',
    artwork: 'aside.panel[aria-label="Player"] .art',
    titles: 'aside.panel[aria-label="Player"] .titles',
    seek: 'aside.panel[aria-label="Player"] input.seek',
    times: 'aside.panel[aria-label="Player"] .times',
    transport: 'aside.panel[aria-label="Player"] .transport',
    queue: 'aside.panel[aria-label="Player"] section.queue',
    topbarPlayer: '.player[aria-label="Player"]',
    bottomBar: 'nav.bottombar',
  }
  await still(page, 'podcast-playing-start', { marks: pmarks, note: `Lantern playing at ${fmt(FROM_MS)} of 41:12, the phone's player page.` })

  // The scrubber: playing at film speed, a finger drags the thumb forward to
  // 18:40 (input events on the slider, as a drag makes them), and it plays on.
  const seek = await page.locator('aside.panel[aria-label="Player"] input.seek').boundingBox()
  // Chrome's thumb is 16 px across: its centre runs from 8 px in to 8 px short.
  const thumbX = (ms) => seek.x + 8 + (seek.width - 16) * (ms / LANTERN.durationMs)
  const sy = seek.y + seek.height / 2
  const N = 60
  const PRESS = 14
  const RELEASE = 40
  let at = FROM_MS
  const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2)
  const drag = (ms) =>
    page.evaluate((ms) => {
      const el = document.querySelector('aside.panel[aria-label="Player"] input.seek')
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set
      set.call(el, String(ms))
      el.dispatchEvent(new Event('input', { bubbles: true }))
    }, ms)
  await frames(
    page,
    'podcast-playing',
    N,
    async (i) => {
      if (i < PRESS) {
        at += 1000 / 30
        await setAt(Math.round(at))
        return {}
      }
      if (i <= RELEASE - 1) {
        // Down on the thumb, then along the bar.
        const t = ease((i - PRESS) / (RELEASE - 1 - PRESS))
        const ms = Math.round((at + (TO_MS - at) * t) / 1000) * 1000
        await drag(ms)
        return { touch: { x: thumbX(ms), y: sy, down: true } }
      }
      if (i === RELEASE) {
        await page.evaluate(
          async ({ P, ms }) => {
            const el = document.querySelector('aside.panel[aria-label="Player"] input.seek')
            el.dispatchEvent(new Event('change', { bubbles: true }))
            const { player } = await window.__jl.mod(P)
            player.seek(ms)
          },
          { P: PLAYER, ms: TO_MS },
        )
        at = TO_MS
        await setAt(at)
        await report(at)
        return { touch: { x: thumbX(TO_MS), y: sy, down: false } }
      }
      at += 1000 / 30
      await setAt(Math.round(at))
      return {}
    },
    {
      marks: pmarks,
      note: `Playing from ${fmt(FROM_MS)} at film speed (frames 0-${PRESS - 1}); a finger presses the scrubber's thumb at ${PRESS} and drags it forward to ${fmt(TO_MS)} (${PRESS}-${RELEASE - 1}, eased); lifts at ${RELEASE}; plays on from there (${RELEASE + 1}-${N - 1}). touch[] is the fingertip in image px.`,
    },
  )
  await settle(page, 300)
  await setAt(Math.round(at))
  await still(page, 'podcast-playing', { marks: pmarks, note: `Best frame: Lantern playing at about ${fmt(at)} of 41:12 on the phone's player page.` })
  add({
    name: 'podcast-episode',
    kind: 'still',
    shows: `Phone, Feed: Lantern by Clara Mendes, the episode "${LANTERN.episode}" opened over the list with the show artwork, Play`,
    rects: Object.keys(epMarks),
    notes: 'Monday morning. The bottom bar shows Overview, Feed (lit), Health, Assistant, More.',
  })
  add({
    name: 'podcast-playing-start',
    kind: 'still',
    shows: `Phone, the player page: Lantern artwork, "${LANTERN.episode}", scrubber at ${fmt(FROM_MS)} of 41:12, transport, speed, Up Next`,
    rects: Object.keys(pmarks),
    notes: 'First frame of the sequence, as a still.',
  })
  add({
    name: 'podcast-playing',
    kind: 'sequence',
    frames: N,
    shows: `Lantern plays on the phone; a finger drags the scrubber from ${fmt(FROM_MS)} to ${fmt(TO_MS)} and it plays on`,
    rects: Object.keys(pmarks),
    notes: `Touch track in index.json (press ${PRESS}, lift ${RELEASE}): draw a fingertip, not a pointer. Audio is silent in the mock.`,
  })
  add({
    name: 'podcast-playing',
    kind: 'still',
    shows: `Best frame: Lantern playing at about ${fmt(at)} of 41:12 on the phone's player page`,
    rects: Object.keys(pmarks),
    notes: '',
  })
  if (errors.length) caveats.push(`podcast page errors: ${errors.join(' | ')}`)
  await close()
}

// ── health ───────────────────────────────────────────────────────────────

/**
 * Health's Today on Saturday morning, after a run before breakfast. The mock
 * persona's medicines, glucose monitor and medicine-timing alerts are not
 * Sam's (and a launch film shows no diagnoses or medicine names), so the
 * day's read is narrowed at capture time to activity, sleep, readings and
 * the run; the activity totals are the morning's (the mock's are a whole
 * day's), and the devices are named plainly.
 */
async function healthScene() {
  const { page, errors, close } = await openPhone({ day: 'saturday', section: 'journal' })
  await installHelpers(page)
  await page.evaluate(async () => {
    const { api } = await window.__jl.mod('/src/lib/api.ts')
    const orig = { healthToday: api.healthToday, dosesDue: api.dosesDue }
    const plain = (s) => (s ?? '').replace(/Apple Watch/g, 'watch').replace(/^iPhone$/, 'Phone')
    const readings = {
      blood_pressure_systolic: [118, 121],
      blood_pressure_diastolic: [76, 78],
      weight: [71.6, 71.9],
    }
    api.dosesDue = async () => []
    api.healthToday = async (date, tz) => {
      const d = await orig.healthToday(date, tz)
      d.dosesDue = []
      d.glucose = null
      d.alerts = []
      d.labsDue = []
      d.staleSources = []
      if (date === '2026-12-05') {
        // 08:10, an hour after a 6 km run: most of the move goal, the
        // exercise goal met, two hours stood.
        d.activity = { ...d.activity, activeKcal: 418, standHours: 2, steps: 7412, distanceM: 6640, flights: 3 }
      }
      d.latest = d.latest.map((l) => {
        const r = readings[l.metric]
        return { ...l, source: plain(l.source), ...(r ? { value: r[0], previous: r[1] } : {}) }
      })
      d.workouts = d.workouts.map((w) => ({ ...w, source: plain(w.source) }))
      return d
    }
  })
  await go(page, 'health')
  await page.locator('.today section[aria-labelledby="ht-move"]').waitFor({ timeout: 15000 })
  await settle(page, 900)
  const text = await page.evaluate(() => document.querySelector('.today')?.innerText ?? '')
  for (const bad of ['Metformin', 'Levothyroxine', 'Calcium', 'Medication', 'Glucose', 'diabetes', 'thyroid', 'Apple']) {
    if (text.includes(bad)) caveats.push(`health: "${bad}" is on the page`)
  }
  const marks = {
    page: '.today',
    header: '.shell-stage header, .today-head, .head',
    activity: 'section[aria-labelledby="ht-move"]',
    sleep: 'section[aria-labelledby="ht-sleep"]',
    bottomBar: 'nav.bottombar',
  }
  await still(page, 'health', {
    marks,
    note: "Health → Today on the phone, Saturday 5 Dec 08:10: activity after a morning run, last night's sleep below.",
  })
  add({
    name: 'health',
    kind: 'still',
    shows: 'Phone, Health → Today, Saturday 5 December: Activity (move 418 of 500 kcal, exercise 38 of 30 min, stand 2 of 12 h, 7,412 steps), Last night below',
    rects: Object.keys(marks),
    notes: 'No medicines, conditions or glucose on screen (narrowed at capture time). Bottom bar: Health lit.',
  })
  if (errors.length) caveats.push(`health page errors: ${errors.join(' | ')}`)
  await close()
}

// ── home ─────────────────────────────────────────────────────────────────

/** Overview → Home on Saturday morning, the same brief as the desktop film. */
async function home() {
  const { page, errors, close } = await openPhone({
    day: 'saturday',
    section: 'journal',
    prefs: {
      ...layoutPrefs([
        ['brief', 'large'],
        ['todayEvents', 'small'],
        ['todayTasks', 'small'],
        ['weather', 'small'],
      ]),
      'jatayu:assistant-open': '0',
    },
  })
  await installHelpers(page)
  await stage(page, {
    events: SATURDAY_EVENTS,
    tasks: SATURDAY_TASKS,
    briefs: [{ id: 'run-film-sat', routineId: 'ro-brief', at: '2026-12-05T07:00:00Z', brief: saturdayBrief() }],
    glance: {
      nextEvent: {
        id: 'sat-lunch',
        title: 'Lunch with Rui',
        start: SATURDAY_EVENTS[0].start,
        end: SATURDAY_EVENTS[0].end,
        day: '2026-12-05',
        allDay: false,
        color: '#9333ea',
      },
      tasksToday: 1,
      unreadMail: 3,
    },
    weather: LISBON_SATURDAY,
  })
  await refreshStores(page)
  await go(page, 'overview')
  await page.locator('.brief-headline').first().waitFor({ timeout: 15000 })
  await settle(page, 1200)
  const marks = {
    briefCard: '.slot:has(.brief)',
    headline: '.brief-headline',
    listen: '.brief-actions .btn-outline',
    read: '.brief-actions .btn-primary',
    stats: '.brief .stats',
    bottomBar: 'nav.bottombar',
  }
  await still(page, 'home', { marks, note: "Saturday 08:10, Overview → Home on the phone, Today's brief on top." })
  const headline = await page.evaluate(() => document.querySelector('.brief-headline')?.innerText ?? '')
  add({
    name: 'home',
    kind: 'still',
    shows: `Phone, Overview → Home on Saturday 5 Dec 08:10: Today's brief on top, headline "${headline.trim()}"`,
    rects: Object.keys(marks),
    notes: 'Same brief, events, task and weather as the desktop opening (opening-data.mjs). Bottom bar: Overview lit.',
  })
  if (errors.length) caveats.push(`home page errors: ${errors.join(' | ')}`)
  await close()
}

// ── chat ─────────────────────────────────────────────────────────────────

const AGENT = '/src/lib/agent.svelte.ts'
const ASK = 'Remind me who Mortimer is.'
const ANSWER =
  'Dr James Mortimer — the country doctor from Devonshire who brings Holmes the old Baskerville legend, and asks him to look into Sir Charles’s death.'

/**
 * The Assistant app on the phone, Tuesday evening: "New conversation" tapped
 * (it opens over the list), and the film's exchange streamed through the
 * agent store's own fold (beginSpoken/applySpoken), as the media group does.
 */
async function chat() {
  const { page, errors, close } = await openPhone({ day: 'tuesday', section: 'assistant', ticking: true })
  await installHelpers(page)
  await settle(page, 900)
  await page.evaluate(async (A) => {
    const { agent } = await window.__jl.mod(A)
    await agent.loadSettings?.()
  }, AGENT)
  await page.getByRole('button', { name: 'New conversation' }).first().tap()
  await settle(page, 900)
  await page.evaluate(
    async ({ A, ASK, ANSWER }) => {
      const { agent } = await window.__jl.mod(A)
      const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
      agent.beginSpoken(ASK)
      agent.applySpoken({ type: 'started', messageId: 'film-phone-1' })
      await sleep(200)
      // No book is open on the phone, so it looks through Sam's documents
      // (search_documents; the card's line is the service's own summary
      // shape, summary.rs: '{n} places for "{query}"').
      agent.applySpoken({ type: 'toolStarted', callId: 'film-phone-sd', name: 'search_documents', arguments: { query: 'Mortimer' } })
      await sleep(400)
      agent.applySpoken({ type: 'toolFinished', callId: 'film-phone-sd', name: 'search_documents', ok: true, summary: '10 places for "Mortimer"' })
      await sleep(200)
      for (const w of ANSWER.split(/(?<= )/)) {
        agent.applySpoken({ type: 'delta', text: w })
        await sleep(15)
      }
      agent.applySpoken({ type: 'finished', messageId: 'film-phone-1' })
      await sleep(200)
      const end = Date.now()
      const [u, a] = agent.turns.slice(-2)
      if (u) {
        u.startedAt = end - 6000
        u.endedAt = end - 6000
      }
      if (a) {
        a.startedAt = end - 5600
        a.endedAt = end - 1800
      }
    },
    { A: AGENT, ASK, ANSWER },
  )
  await page
    .waitForFunction(() => {
      const c = document.querySelector('.main canvas, header canvas')
      return !c || c.width > 0
    }, null, { timeout: 15000 })
    .catch(() => {})
  // Nothing focused: a focused box on a phone means the keyboard is up.
  await page.evaluate(() => document.activeElement?.blur?.())
  await settle(page, 2000)
  const marks = {
    header: 'main.main header.head',
    toolCard: 'article.turn.assistant .steps',
    question: 'article.turn.user',
    reply: 'article.turn.assistant',
    replyText: 'article.turn.assistant .reply',
    composer: 'main.main .compose',
    bottomBar: 'nav.bottombar',
  }
  await still(page, 'chat', { marks, note: 'The Assistant app on the phone, Tuesday 21:30: "Remind me who Mortimer is." and Jatayu\'s answer.' })
  add({
    name: 'chat',
    kind: 'still',
    shows: `Phone, Assistant → a conversation, Tuesday evening: "${ASK}" and Jatayu's answer "${ANSWER}"`,
    rects: Object.keys(marks),
    notes: 'Streamed through the agent store (beginSpoken/applySpoken), with a real search_documents step (no book open on the phone; the Tuesday desktop beat uses search_document from the reader). Bottom bar: Assistant lit.',
  })
  if (errors.length) caveats.push(`chat page errors: ${errors.join(' | ')}`)
  await close()
}

function fmt(ms) {
  const s = Math.floor(ms / 1000)
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
}

// ════════════════════════════════════════════════════════════════════════

function writeManifest() {
  let old = []
  if (existsSync(MANIFEST)) {
    try {
      old = JSON.parse(readFileSync(MANIFEST, 'utf8'))
    } catch {}
  }
  const made = new Set(manifest.map((m) => `${m.name}|${m.kind}`))
  const keep = old.filter((m) => !made.has(`${m.name}|${m.kind}`))
  const order = ['podcast-episode', 'podcast-playing-start', 'podcast-playing', 'health', 'home', 'chat']
  const all = [...keep, ...manifest].sort((a, b) => order.indexOf(a.name) - order.indexOf(b.name) || (a.kind === 'sequence' ? -1 : 1))
  writeFileSync(MANIFEST, JSON.stringify(all, null, 2))
}

try {
  if (want('podcast')) await podcast()
  if (want('health')) await healthScene()
  if (want('home')) await home()
  if (want('chat')) await chat()
  writeManifest()
  if (caveats.length) console.log('caveats:\n  ' + caveats.join('\n  '))
} finally {
  await closeMobile()
}
