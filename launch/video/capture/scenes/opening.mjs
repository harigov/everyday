// The opening group: Saturday's Home with the morning brief, Sunday's weekly
// brief, and "Keep Wednesday evening free" landing on the calendar.
//
//   cd launch/video && PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH \
//     node capture/scenes/opening.mjs [open] [sunday]
//
// Writes public/shots/open/*, public/shots/sunday/* and
// public/shots/opening.manifest.json. See ../SHOTS.md.

import { existsSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { open, installHelpers, settle, shot, sequence, rects, done, writeJson, SHOTS } from '../lib.mjs'
import {
  SATURDAY_EVENTS,
  SATURDAY_TASKS,
  WEEK_EVENTS,
  WEEK_TASKS,
  SCREEN_FREE,
  saturdayBrief,
  LISBON_SATURDAY,
  LISBON_SUNDAY,
  sundayBrief,
} from './opening-data.mjs'
import { prefsInit, layoutPrefs, stage, refreshStores, openFast, doneFast } from './opening-stage.mjs'

const only = new Set(process.argv.slice(2))
const want = (s) => only.size === 0 || only.has(s)
const manifest = []
const caveats = []

function add(entry) {
  manifest.push(entry)
  console.log(`  ${entry.scene}/${entry.name} (${entry.kind}${entry.frames ? `, ${entry.frames} frames` : ''})`)
}

async function keepReading(page) {
  await page.evaluate(async () => {
    const { api } = await window.__jl.mod('/src/lib/api.ts')
    await api.listenSkip(-99)
  })
}

async function go(page, section) {
  await page.evaluate(async (s) => {
    const { app } = await window.__jl.mod('/src/lib/state.svelte.ts')
    await app.setSection(s)
  }, section)
  await settle(page, 900)
}

// ── Saturday: Home, the brief on top ──────────────────────────────────────

async function saturday() {
  const { page, errors, close } = await openFast({
    day: 'saturday',
    section: 'journal',
    init: prefsInit({
      ...layoutPrefs([
        ['brief', 'large'],
        ['todayEvents', 'small'],
        ['todayTasks', 'small'],
        ['weather', 'small'],
      ]),
      'jatayu:assistant-open': '0',
      'jatayu.sidebar.folded': '[]',
    }),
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
  await settle(page, 1200)

  const marks = {
    briefCard: '.slot:has(.brief)',
    headline: '.brief-headline',
    listen: '.brief-actions .btn-outline',
    read: '.brief-actions .btn-primary',
    stats: '.brief .stats',
  }
  await shot(page, 'open', 'home', { marks, note: 'Saturday 08:10, Overview -> Home, Today\'s brief on top' })
  add({
    scene: 'open',
    name: 'home',
    kind: 'still',
    shows: 'Overview Home on Saturday 5 Dec 08:10: the Today\'s brief card is the hero, headline "Your morning’s clear until one — a good time to finish the chapter four sketches." with 2 meetings · 2h 30m, 5h free from 8:00, 1 due, 16° sunny',
    beat: '1. Open: the morning brief',
    rects: Object.keys(marks),
    notes: '',
  })

  // The press itself, for the film to show the click: a glide to Listen, a
  // press, and the top-bar player coming up.
  const box = await page.locator(marks.listen).boundingBox()
  const target = { x: box.x + box.width / 2, y: box.y + box.height / 2 }
  const from = { x: target.x + 300, y: target.y + 170 }
  const PRESS = 16
  const ease = (t) => 1 - Math.pow(1 - t, 3)
  await page.mouse.move(from.x, from.y)
  await sequence(
    page,
    'open',
    'listen-press',
    PRESS + 14,
    async (i) => {
      if (i < PRESS) {
        const t = ease(i / (PRESS - 1))
        const at = { x: from.x + (target.x - from.x) * t, y: from.y + (target.y - from.y) * t }
        await page.mouse.move(at.x, at.y)
        return { cursor: { ...at, down: false } }
      }
      if (i === PRESS) {
        await page.mouse.down()
        return { cursor: { ...target, down: true } }
      }
      if (i === PRESS + 1) await page.mouse.up()
      // The mock reads six short sentences and ends; a frame here can take a
      // second, so it is sent back to its first sentence (the player's own
      // "back", to the first sentence) to keep it reading for as long as the frames take.
      if (i >= PRESS + 2) await keepReading(page)
      return { cursor: { ...target, down: false } }
    },
    { marks: { ...marks, player: '.player[aria-label="Reading aloud"]' }, note: 'Cursor to Listen, press, the player comes up' },
  )
  add({
    scene: 'open',
    name: 'listen-press',
    kind: 'sequence',
    frames: PRESS + 14,
    shows: 'Home with the brief card: the pointer glides to Listen and presses it (frame 16); the button turns to Stop and the top-bar reading-aloud player appears with "Morning brief"',
    beat: '1. Open: the morning brief',
    rects: [...Object.keys(marks), 'player'],
    notes: 'Headless has no pointer: draw one from index.json cursor (image px). Press on frame 16.',
  })
  await page.mouse.move(target.x + 300, target.y + 170)
  await keepReading(page)
  await page.waitForTimeout(300)
  const listenMarks = { ...marks, player: '.player[aria-label="Reading aloud"]' }
  await shot(page, 'open', 'home-listen', { marks: listenMarks, note: 'Listen pressed: the top-bar player reads the brief' })
  add({
    scene: 'open',
    name: 'home-listen',
    kind: 'still',
    shows: 'Same as home, with Listen pressed: the card button reads "Stop" and the top bar\'s reading-aloud player shows "Morning brief" playing',
    beat: '1. Open: the morning brief',
    rects: Object.keys(listenMarks),
    notes: 'The player shows only the title; the voice is dubbed in the film.',
  })

  if (errors.length) console.log('  page errors:', errors)
  await close()
}

// ── Sunday: the weekly brief, then "Keep Wednesday evening free" ───────────

/** Scroll the week grid so `fromHour` is at the top. */
async function scrollGrid(page, fromHour) {
  await page.evaluate((h) => {
    const body = document.querySelector('.grid .body.scroll')
    if (body) body.scrollTop = h * 46
  }, fromHour)
  await page.waitForTimeout(250)
}

async function sunday() {
  const { page, errors, close } = await openFast({
    day: 'sunday',
    section: 'journal',
    init: prefsInit({
      ...layoutPrefs([
        ['brief', 'large'],
        ['todayEvents', 'small'],
        ['todayTasks', 'small'],
        ['weather', 'small'],
      ]),
      'jatayu.overview.page': 'brief',
      'jatayu:assistant-open': '0',
      'jatayu.calendar.view': 'week',
      'jatayu.sidebar.folded': JSON.stringify(['calendar']),
    }),
  })
  await installHelpers(page)
  // The composer keeps focus after a send; its caret blinks on some frames and
  // not others, which flickers on film. Cosmetic only (lib's FILM_CSS means to
  // do the same for every caret).
  await page.addStyleTag({ content: 'aside.panel textarea { caret-color: transparent !important; }' })
  const ids = await stage(page, {
    events: WEEK_EVENTS,
    tasks: WEEK_TASKS,
    briefs: [
      { id: 'run-film-weekly', routineId: 'ro-brief-weekly', at: '2026-12-06T08:00:00Z', brief: sundayBrief() },
      { id: 'run-film-sat', routineId: 'ro-brief', at: '2026-12-05T07:00:00Z', brief: saturdayBrief() },
    ],
    glance: {
      nextEvent: {
        id: 'mon-cover',
        title: 'Cover call with Inês',
        start: WEEK_EVENTS[0].start,
        end: WEEK_EVENTS[0].end,
        day: '2026-12-07',
        allDay: false,
        color: '#c2410c',
      },
      tasksToday: 0,
      unreadMail: 2,
    },
    weather: LISBON_SUNDAY,
  })
  await refreshStores(page)
  await go(page, 'overview')
  await page.evaluate(async () => {
    const { overview } = await window.__jl.mod('/src/lib/overview.svelte.ts')
    overview.page = 'brief'
  })
  await settle(page, 1500)

  // The brief page, top.
  const briefMarks = {
    headline: '#brief-headline',
    kicker: '.hero .kicker',
    stats: '.page .wide.stats',
    weekPart: 'section.part:has(figure.week)',
    weekStrip: 'figure.week',
    thursday: 'figure.week .busiest',
    insurance: 'section.part:has(figure.week) .prose p:last-child',
    screenTime: 'section.part:has(h2:has-text("One thing to try"))',
    listen: '.actions .btn-outline',
  }
  await shot(page, 'sunday', 'brief', { marks: briefMarks, note: 'Sunday 08:40, Overview -> Brief, weekly brief (top of page)' })
  add({
    scene: 'sunday',
    name: 'brief',
    kind: 'still',
    shows: 'Brief page, Weekly brief · Sunday 6 December: "Four meetings this week, and Thursday’s the big one: Studio plans with Ana at 11." with the week strip (Thursday tinted, 2h 30m) and the week in lines',
    beat: '4. Sunday -- the weekly brief',
    rects: Object.keys(briefMarks),
    notes: 'Rects below the fold (screenTime) are null or off-image here; use brief-tall for them.',
  })

  // The whole page, for a slow pan down to "One thing to try".
  const extra = await page.evaluate(() => {
    // Whatever scrolls the page: the most that is hidden below the fold.
    let most = 0
    for (const el of document.querySelectorAll('.overview *')) {
      const hidden = el.scrollHeight - el.clientHeight
      if (hidden > most && getComputedStyle(el).overflowY !== 'visible') most = hidden
    }
    return most
  })
  console.log('  brief page hidden below the fold:', extra)
  await page.setViewportSize({ width: 1440, height: Math.min(2400, 900 + extra + 24) })
  await settle(page, 600)
  await shot(page, 'sunday', 'brief-tall', { marks: briefMarks, note: 'The weekly brief page whole, for a pan' })
  add({
    scene: 'sunday',
    name: 'brief-tall',
    kind: 'still',
    shows: 'The same weekly brief page at full height: headline, stats, the week strip and lines (car insurance due Thursday), "One thing to try" (screen time above usual; Wednesday evening free, try it screen-free; I can keep it free for you), Ana waiting on the spring schedule reply, the week’s weather',
    beat: '4. Sunday -- the weekly brief',
    rects: Object.keys(briefMarks),
    notes: '1440 px wide, taller than 900: pan or crop. Same render as brief.png at the top.',
  })
  await page.setViewportSize({ width: 1440, height: 900 })
  await settle(page, 400)

  // A view nearer the middle: the week's lines and "One thing to try" together.
  await page.evaluate(() => {
    const part = document.querySelector('section.part:has(figure.week)')
    let el = part?.parentElement
    while (el && !(el.scrollHeight > el.clientHeight + 4 && getComputedStyle(el).overflowY !== 'visible')) el = el.parentElement
    if (el && part) el.scrollTop += part.getBoundingClientRect().top - el.getBoundingClientRect().top - 24
  })
  await page.waitForTimeout(400)
  await shot(page, 'sunday', 'brief-try', { marks: briefMarks, note: 'Scrolled to the week and One thing to try' })
  add({
    scene: 'sunday',
    name: 'brief-try',
    kind: 'still',
    shows: 'The weekly brief scrolled down: the week strip, the week in lines ending "Your car insurance is due on Thursday, going by last year’s payment.", and "One thing to try" (screen time above usual; Wednesday evening is free: try it screen-free; I can keep it free for you)',
    beat: '4. Sunday -- the weekly brief',
    rects: Object.keys(briefMarks),
    notes: 'Same page as brief.png, scrolled; cut or pan between them.',
  })

  // ── "Keep Wednesday evening free." ───────────────────────────────────
  // The whole calendar beat in a 1920x1080 window (the film's own frame, and
  // a real window size): at 1440 the Wednesday column cuts the block's title
  // ("Screen-free eveni…"), and with the rail open every title is cut.
  await page.setViewportSize({ width: 1920, height: 1080 })
  await go(page, 'calendar')
  await page.evaluate(async () => {
    const { calendar } = await window.__jl.mod('/src/lib/calendar.svelte.ts')
    calendar.selection = null
    if (calendar.view !== 'week') calendar.setView('week')
    calendar.goto('2026-12-09')
    await calendar.refresh()
  })
  await settle(page, 900)
  await scrollGrid(page, 8.6)

  // Where Wednesday 18:00-22:00 is on the grid, block or no block.
  const evening = () =>
    page.evaluate(() => {
      const col = document.querySelectorAll('.grid .canvas .col')[2]
      const canvas = document.querySelector('.grid .canvas')
      if (!col || !canvas) return { x: 0, y: 0, w: 0, h: 0 }
      const c = col.getBoundingClientRect()
      const top = canvas.getBoundingClientRect().top
      return { x: c.x, y: top + 18 * 46, w: c.width, h: 4 * 46 }
    })
  const calMarksNow = async () => ({
    thursday: '.slot.event[title^="Studio plans"]',
    wednesdayEvening: await evening(),
    block: '.slot.block[title^="Screen-free evening"]',
    grid: '.grid',
  })
  let calMarks = await calMarksNow()
  await shot(page, 'sunday', 'keep-free-before', { marks: calMarks, note: 'Calendar week 7-13 Dec, before the block' })
  add({
    scene: 'sunday',
    name: 'keep-free-before',
    kind: 'still',
    shows: 'Calendar, week of 7-13 Dec 2026 (Sunday 08:40): Mon 10:00 Cover call with Inês, Wed 14:00 Print proofs, Thu 11:00 Studio plans (Ana Ferreira) and 15:00 Picture-book pitch; due chips Wed and Fri; Wednesday evening empty',
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(calMarks),
    notes: '1920x1080 window (3840x2160), like every keep-free asset. block is null here (not made yet); wednesdayEvening is where it lands (Wed 18:00-22:00 on the grid).',
  })

  // The rail, on a fresh conversation.
  await page.evaluate(async () => {
    const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
    if (!agent.open) await agent.toggle()
    await agent.startThread()
    // The eaglet companion off (a real setting, Settings -> Assistant): under
    // headless SwiftShader every frame with it costs ~18 s to screenshot.
    agent.settings = { ...agent.settings, companion: null }
  })
  await settle(page, 900)
  await scrollGrid(page, 8.6)

  const ask = 'Keep Wednesday evening free.'
  const reply = 'Done — Wednesday from six is yours.'
  // Measured after the last frame; the block is there by then, so its own
  // selector stands in for the evening (the grid moves when it lands).
  const chatMarks = {
    thursday: calMarks.thursday,
    block: calMarks.block,
    grid: calMarks.grid,
    rail: 'aside.panel[aria-label="Jatayu"]',
    ask: 'article.turn.user .said',
    reply: 'article.turn.assistant .reply',
    replyTurn: 'article.turn.assistant',
    card: 'article.turn.assistant .steps',
    composer: 'aside.panel textarea',
  }
  const words = reply.split(/(?<= )/)
  const T = { ask: 4, preparing: 16, started: 24, finished: 38, words: 44, perWord: 2 }
  const end = T.words + words.length * T.perWord
  const frames = end + 16
  const emit = (ev) =>
    page.evaluate(async (ev) => {
      const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
      agent.applySpoken(ev)
    }, ev)
  await sequence(
    page,
    'sunday',
    'keep-free-land',
    frames,
    async (i) => {
      if (i === T.ask) {
        await page.evaluate(async (ask) => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          agent.beginSpoken(ask)
          agent.applySpoken({ type: 'started', messageId: 'film-keep-free' })
          const t = agent.turns.at(-1)
          t.startedAt = Date.now()
        }, ask)
      }
      if (i === T.preparing) await emit({ type: 'toolPreparing', callId: 'film-call-block', name: 'create_time_block' })
      if (i === T.started)
        await emit({
          type: 'toolStarted',
          callId: 'film-call-block',
          name: 'create_time_block',
          arguments: { date: '2026-12-09', start_time: '18:00', end_time: '22:00', label: 'Screen-free evening' },
        })
      if (i === T.finished) {
        // The block is written at the moment the card says so, as the real
        // tool does: saved, then reported.
        await page.evaluate(async (b) => {
          const mod = window.__jl.mod
          const { api } = await mod('/src/lib/api.ts')
          const { calendar } = await mod('/src/lib/calendar.svelte.ts')
          const block = await api.newBlock({ subject: { type: 'adhoc' }, start: b.start, minutes: b.minutes, kind: 'planned' })
          block.title = b.label
          await api.saveBlock(block)
          window.__film.blocks.add(block.id)
          window.__film.ids.block = block.id
          await calendar.refresh()
        }, SCREEN_FREE)
        await emit({
          type: 'toolFinished',
          callId: 'film-call-block',
          name: 'create_time_block',
          ok: true,
          summary: 'created time block Screen-free evening on 2026-12-09',
          files: [],
        })
      }
      // The status line's elapsed seconds: the pinned clock never moves, so
      // the turn's start is moved back instead, a frame's worth at a time.
      if (i > T.ask && i < end) {
        await page.evaluate(async (ms) => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          const t = agent.turns.at(-1)
          if (t) t.startedAt = Date.now() - ms
        }, Math.round(((i - T.ask) / 30) * 1000))
      }
      if (i >= T.words && i < end && (i - T.words) % T.perWord === 0) {
        await emit({ type: 'delta', text: words[(i - T.words) / T.perWord] })
      }
      if (i === end) {
        await emit({ type: 'finished', messageId: 'film-keep-free' })
        await page.evaluate(async () => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          const t = agent.turns.at(-1)
          t.endedAt = Date.now()
        })
      }
    },
    { marks: chatMarks, note: 'Sam\'s turn, the create_time_block card, the block landing on Wednesday, the reply' },
  )
  add({
    scene: 'sunday',
    name: 'keep-free-land',
    kind: 'sequence',
    frames,
    shows: `Calendar week with the Jatayu rail open: "${ask}" appears as Sam's turn (frame ${T.ask}), thinking, the real create_time_block card ("Creating time block" -> "Created time block", frame ${T.finished}) as the "Screen-free evening" block appears on Wednesday 18:00-22:00, then the reply streams in: "${reply}"`,
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(chatMarks),
    notes: `Typed look (composer, no voice bar); the storyboard has Sam saying the line, so prefer keep-free-voice. 1920x1080 window (3840x2160 frames), 30 fps. Key frames: ask ${T.ask}, card running ${T.started}, block lands ${T.finished} (the Wednesday header gains "4h" booked), reply done ${end}. Rects are from the last frame.`,
  })

  await settle(page, 400)
  await shot(page, 'sunday', 'keep-free-chat', { marks: chatMarks, note: 'Rail with the finished turn, block on the grid' })
  add({
    scene: 'sunday',
    name: 'keep-free-chat',
    kind: 'still',
    shows: `The finished state: rail open beside the week, Sam's "${ask}", the create_time_block card, "${reply}", and the Screen-free evening block on Wednesday 18:00-22:00`,
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(chatMarks),
    notes: '1920x1080 window (3840x2160), same framing as keep-free-land\'s last frame.',
  })

  // ── The same, spoken: voice mode in the rail ──────────────────────────
  // Sam says it (the film's audio has the line), so the composer is the voice
  // bar. A real mock voice session is started, its built-in exchange is let
  // run and removed, then the film's turn is played through the session's own
  // event path (mockVoiceEmit), as capture.md section 9 describes.
  await page.evaluate(async () => {
    const mod = window.__jl.mod
    const { api } = await mod('/src/lib/api.ts')
    const { calendar } = await mod('/src/lib/calendar.svelte.ts')
    const { agent } = await mod('/src/lib/agent.svelte.ts')
    const { voice } = await mod('/src/lib/voice.svelte.ts')
    const id = window.__film.ids.block
    await api.deleteBlock(id)
    window.__film.blocks.delete(id)
    await calendar.refresh()
    await agent.startThread()
    agent.settings = { ...agent.settings, companion: null }
    await voice.start()
    const sleep = (ms) => new Promise((r) => setTimeout(r, ms))
    for (let k = 0; k < 120; k++) {
      if (agent.turns.length >= 2 && voice.state === 'listening' && !agent.busy) break
      await sleep(100)
    }
    agent.turns.splice(0, agent.turns.length)
  })
  await settle(page, 600)
  await scrollGrid(page, 8.6)

  const voiceMarks = { ...chatMarks, voiceBar: 'aside.panel .voice[aria-label="Talking to the assistant"]' }
  delete voiceMarks.composer
  const V = { hearing: 6, understanding: 22, heard: 26, preparing: 34, started: 40, finished: 52, speaking: 56, words: 58, perWord: 2 }
  const vEnd = V.words + words.length * V.perWord
  const vFrames = vEnd + 18
  const vemit = (ev) =>
    page.evaluate(async (ev) => {
      const { mockVoiceEmit } = await window.__jl.mod('/src/lib/mock-voice.ts')
      mockVoiceEmit(ev)
    }, ev)
  await sequence(
    page,
    'sunday',
    'keep-free-voice',
    vFrames,
    async (i) => {
      if (i === V.hearing) await vemit({ type: 'state', state: 'hearing' })
      if (i === V.understanding) await vemit({ type: 'state', state: 'understanding' })
      if (i === V.heard) {
        await vemit({ type: 'heard', text: ask })
        await vemit({ type: 'state', state: 'thinking' })
        await vemit({ type: 'agent', event: { type: 'started', messageId: 'film-keep-free-voice' } })
      }
      if (i > V.heard && i < vEnd) {
        await page.evaluate(async (ms) => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          const t = agent.turns.at(-1)
          if (t && t.role === 'assistant') t.startedAt = Date.now() - ms
        }, Math.round(((i - V.heard) / 30) * 1000))
      }
      if (i === V.preparing)
        await vemit({ type: 'agent', event: { type: 'toolPreparing', callId: 'film-call-block-v', name: 'create_time_block' } })
      if (i === V.started)
        await vemit({
          type: 'agent',
          event: {
            type: 'toolStarted',
            callId: 'film-call-block-v',
            name: 'create_time_block',
            arguments: { date: '2026-12-09', start_time: '18:00', end_time: '22:00', label: 'Screen-free evening' },
          },
        })
      if (i === V.finished) {
        await page.evaluate(async (b) => {
          const mod = window.__jl.mod
          const { api } = await mod('/src/lib/api.ts')
          const { calendar } = await mod('/src/lib/calendar.svelte.ts')
          const block = await api.newBlock({ subject: { type: 'adhoc' }, start: b.start, minutes: b.minutes, kind: 'planned' })
          block.title = b.label
          await api.saveBlock(block)
          window.__film.blocks.add(block.id)
          window.__film.ids.block = block.id
          await calendar.refresh()
        }, SCREEN_FREE)
        await vemit({
          type: 'agent',
          event: {
            type: 'toolFinished',
            callId: 'film-call-block-v',
            name: 'create_time_block',
            ok: true,
            summary: 'created time block Screen-free evening on 2026-12-09',
            files: [],
          },
        })
      }
      if (i === V.speaking) await vemit({ type: 'state', state: 'speaking' })
      if (i >= V.words && i < vEnd && (i - V.words) % V.perWord === 0) {
        await vemit({ type: 'agent', event: { type: 'delta', text: words[(i - V.words) / V.perWord] } })
      }
      if (i === vEnd) {
        await vemit({ type: 'agent', event: { type: 'finished', messageId: 'film-keep-free-voice' } })
        await page.evaluate(async () => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          const t = agent.turns.at(-1)
          if (t) t.endedAt = Date.now()
        })
      }
      if (i === vEnd + 6) await vemit({ type: 'state', state: 'listening' })
    },
    { marks: voiceMarks, note: 'Voice mode: Sam says it, the block lands, Jatayu answers aloud' },
  )
  add({
    scene: 'sunday',
    name: 'keep-free-voice',
    kind: 'sequence',
    frames: vFrames,
    shows: `The spoken version of keep-free-land: the rail in voice mode (the voice bar where the composer was) beside the week; "Listening" (frames 0-${V.hearing}), Sam speaking (${V.hearing}-${V.understanding}), "Working it out…", "${ask}" appears as Sam's turn (frame ${V.heard}), the create_time_block card runs, the Screen-free evening block lands on Wednesday 18:00-22:00 (frame ${V.finished}), the bar turns to "Speaking" (${V.speaking}) as "${reply}" streams in, then back to "Listening"`,
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(voiceMarks),
    notes: `1920x1080 window (3840x2160 frames), 30 fps. Matches the storyboard's spoken "S: Keep Wednesday evening free." Key frames: Sam speaks ${V.hearing}, turn ${V.heard}, block ${V.finished}, speaking ${V.speaking}, reply done ${vEnd}.`,
  })
  await settle(page, 300)
  await shot(page, 'sunday', 'keep-free-voice-chat', { marks: voiceMarks, note: 'Voice mode, finished turn, block on the grid' })
  add({
    scene: 'sunday',
    name: 'keep-free-voice-chat',
    kind: 'still',
    shows: `As keep-free-chat, in voice mode: the voice bar ("Listening") under Sam's spoken "${ask}", the create_time_block card and "${reply}"; the block on Wednesday`,
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(voiceMarks),
    notes: '1920x1080 window (3840x2160).',
  })
  await page.evaluate(async () => {
    const { voice } = await window.__jl.mod('/src/lib/voice.svelte.ts')
    await voice.stop()
  })
  await page.waitForTimeout(400)

  // The calendar alone again, with the block.
  await page.evaluate(async () => {
    const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
    if (agent.open) await agent.toggle()
  })
  await settle(page, 700)
  await scrollGrid(page, 8.6)
  calMarks = await calMarksNow()
  await shot(page, 'sunday', 'keep-free-after', { marks: calMarks, note: 'Calendar week 7-13 Dec, with the block' })
  add({
    scene: 'sunday',
    name: 'keep-free-after',
    kind: 'still',
    shows: 'Same calendar week as keep-free-before, now with the "Screen-free evening" block on Wednesday 9 Dec 18:00-22:00',
    beat: '4. Sunday -- "Keep Wednesday evening free"',
    rects: Object.keys(calMarks),
    notes: '1920x1080 (3840x2160), pixel-aligned with keep-free-before: crossfade for the block landing (the Wednesday header also gains "4h" booked, and the summary "4h booked").',
  })

  if (errors.length) console.log('  page errors:', errors)
  await close()
  return ids
}

// ── main ──────────────────────────────────────────────────────────────────

try {
  if (want('open')) await saturday()
  if (want('sunday')) await sunday()
} finally {
  await doneFast()
  await done()
}
// A partial run (`opening.mjs open`) keeps the other scenes' entries.
const manifestPath = join(SHOTS, 'opening.manifest.json')
const made = new Set(manifest.map((m) => `${m.scene}/${m.name}`))
const kept = existsSync(manifestPath)
  ? JSON.parse(readFileSync(manifestPath, 'utf8')).filter((m) => !made.has(`${m.scene}/${m.name}`))
  : []
const order = ['open', 'sunday']
writeJson(
  manifestPath,
  [...kept, ...manifest].sort((a, b) => order.indexOf(a.scene) - order.indexOf(b.scene)),
)
if (caveats.length) console.log(caveats.join('\n'))
