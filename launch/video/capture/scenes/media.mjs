// The media group of the launch film: Monday (a podcast conversation by
// voice, with the journal flash) and Tuesday (a novel in the reader, asked
// about in the rail). Run from launch/video:
//
//   PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH node capture/scenes/media.mjs
//
// ONLY=monday,journal,tuesday picks parts (the manifest keeps the others).
//
// Everything is the real UI on the mock backend, staged at capture time:
// - mock-feed.ts is rewritten in flight so its audio show is Lantern (Clara
//   Mendes) with "Seneca and the shortness of life" at 41:12, half heard;
// - mock-voice.ts is rewritten so its built-in exchange stops at Listening,
//   and the film's own exchange is driven through the real voice path
//   (mockVoiceEmit -> voice.#hear -> agent.beginSpoken/applySpoken);
// - the Tuesday reply is streamed through agent.beginSpoken/applySpoken (the
//   typed text is really typed; Enter is never pressed, which would run the
//   mock's canned reply).
// Frame sequences step every CSS/Web animation by exactly 1/30 s per frame,
// so the voice bar's breathing and the streamed words play at true speed.

import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { DPR, SHOTS, browser, done, installHelpers, rects, sequence, settle, shot, writeJson } from '../lib.mjs'
import { LANTERN_SVG, renderArtwork } from './media-art.mjs'
import { FEED_EDITS, VOICE_EDITS, openDay, rewrite } from './media-stage.mjs'

const DRAFT = Number(process.env.DRAFT || 0)
const ONLY = process.env.ONLY ? process.env.ONLY.split(',') : null
const want = (part) => !ONLY || ONLY.includes(part)
const MANIFEST = join(SHOTS, 'media.manifest.json')
const manifest = []
const add = (entry) => manifest.push(entry)

// Cosmetic only: the Assistant button's unseen-count badge ("9+") is mock
// background noise and pulls the eye in every frame.
const CSS = `.foot .barbtn .badge { display: none !important; }`

const AGENT = '/src/lib/agent.svelte.ts'
const VOICE = '/src/lib/voice.svelte.ts'
const MOCKVOICE = '/src/lib/mock-voice.ts'
const PLAYER = '/src/lib/player.svelte.ts'
const FEED = '/src/lib/feed.svelte.ts'
const API = '/src/lib/api.ts'

// ── animation stepping ───────────────────────────────────────────────────

/**
 * The rail's eaglet (Young Jatayu) is built at the window's first quiet
 * moment after the rail opens; wait for it so no shot has an empty header.
 */
async function eagletReady(page) {
  await page
    .waitForFunction(() => {
      const c = document.querySelector('aside[aria-label="Jatayu"] canvas')
      return !!c && c.width > 0
    }, null, { timeout: 20000 })
    .catch(() => console.error('[media] no eaglet canvas'))
  await page.waitForTimeout(2500)
}

/** Stop the page clock (a moment ahead of where it is: the page's clock
 *  runs on while we ask it the time). */
async function holdClock(page) {
  for (const ahead of [250, 1000, 4000]) {
    const now = await page.evaluate(() => Date.now())
    try {
      await page.clock.pauseAt(now + ahead)
      return
    } catch (e) {
      if (!String(e).includes('past')) throw e
    }
  }
  throw new Error('could not pause the page clock')
}

/**
 * A still, taken with the page clock held: nothing driven by timers or
 * requestAnimationFrame (the eaglet above all, whose WebGL redraws starve a
 * loaded machine) moves while it is taken.
 */
async function still(page, scene, name, opts) {
  await holdClock(page)
  await page.clock.runFor(34)
  try {
    return await shot(page, scene, name, opts)
  } finally {
    await page.clock.resume()
  }
}

/** Pause every running animation where it is; from now on `tick` moves them. */
async function holdAnimations(page) {
  await page.evaluate(() => {
    const seen = (window.__jlAnims ??= new WeakMap())
    for (const a of document.getAnimations()) {
      if (!seen.has(a)) {
        a.pause()
        seen.set(a, a.currentTime ?? 0)
      }
    }
  })
}

/** Move every animation on by `dt` ms; ones that just started begin at 0. */
async function tick(page, dt = 1000 / 30) {
  await page.evaluate((dt) => {
    const seen = (window.__jlAnims ??= new WeakMap())
    for (const a of document.getAnimations()) {
      if (!seen.has(a)) {
        a.pause()
        a.currentTime = 0
        seen.set(a, 0)
      } else {
        const t = seen.get(a) + dt
        seen.set(a, t)
        a.currentTime = t
      }
    }
  }, dt)
}

/** Let every animation run on its own again. */
async function releaseAnimations(page) {
  await page.evaluate(() => {
    for (const a of document.getAnimations()) if (a.playState === 'paused') a.play()
    window.__jlAnims = new WeakMap()
  })
}

/**
 * A frame sequence driven by a timeline: `beats` maps a frame number to an
 * async action (run before that frame is taken). Time is the film's: the
 * page clock (Date, timers, requestAnimationFrame -- the eaglet, the
 * streamed words, elapsed readouts) is paused and moved on 1/30 s a frame,
 * and so is every CSS/Web animation.
 */
async function timeline(page, scene, name, frames, beats, opts = {}) {
  await holdClock(page)
  await holdAnimations(page)
  const step = (i) => Math.round(((i + 1) * 1000) / 30) - Math.round((i * 1000) / 30)
  try {
    if (DRAFT) {
      // Quick look: every beat runs, a few frames are kept in /tmp.
      mkdirSync('/tmp/jl-draft', { recursive: true })
      for (let i = 0; i < frames; i++) {
        if (beats[i]) await beats[i](i)
        if (opts.every) await opts.every(i)
        await page.clock.runFor(step(i))
        await tick(page, i === 0 ? 0 : step(i))
        if (i % DRAFT === 0 || i === frames - 1)
          await page.screenshot({ path: `/tmp/jl-draft/${name}-${String(i).padStart(4, '0')}.jpg`, type: 'jpeg', quality: 70 })
      }
      return null
    }
    return await sequence(
      page,
      scene,
      name,
      frames,
      async (i) => {
        let r
        if (beats[i]) r = await beats[i](i)
        if (opts.every) r = (await opts.every(i)) ?? r
        await page.clock.runFor(step(i))
        await tick(page, i === 0 ? 0 : step(i))
        return r
      },
      { settleMs: 20, ...opts },
    )
  } finally {
    await releaseAnimations(page)
    await page.clock.resume()
  }
}

/** Words of `text` as stream deltas, `per` words a delta. */
function deltas(text, per = 1) {
  const words = text.split(/(?<= )/)
  const out = []
  for (let i = 0; i < words.length; i += per) out.push(words.slice(i, i + per).join(''))
  return out
}

// ── the manifest ─────────────────────────────────────────────────────────

function writeManifest() {
  let kept = []
  if (ONLY && existsSync(MANIFEST)) {
    const made = new Set(manifest.map((e) => `${e.scene}/${e.name}`))
    kept = JSON.parse(readFileSync(MANIFEST, 'utf8')).filter((e) => !made.has(`${e.scene}/${e.name}`))
  }
  const all = [...kept, ...manifest].sort((a, b) => (a.order ?? 0) - (b.order ?? 0))
  writeJson(MANIFEST, all)
}

// ════════════════════════════════════════════════════════════════════════
// MONDAY: Lantern playing in the Feed, then voice
// ════════════════════════════════════════════════════════════════════════

const SAM_1 = 'She says the Stoics were mostly about control. Is that fair?'
const J_1 = 'Mostly. Though Seneca leans more on time than control. You wrote about Seneca and time in your journal last month.'
const SAM_2 = 'Hm. Bring that up with Ana on Thursday.'
const J_2 = 'Added. It’ll be on your brief for Thursday.'
const POINT = 'Seneca: time, not control'
/** 18:38.0 -- the film's playing shot runs up to the moment voice begins, ~18:40. */
const AT_MS = 18 * 60_000 + 38_000

const RAIL = 'aside[aria-label="Jatayu"]'
const BAR_MARKS = {
  rail: RAIL,
  voiceBar: `${RAIL} .voice`,
  pill: '.player[aria-label="Player"]',
  pillPlay: '.player[aria-label="Player"] .ctl.main',
}

async function monday() {
  const scene = 'monday'
  const artPng = await renderArtwork(await browser(), 1200)
  writeFileSync(join(SHOTS, scene, 'lantern-artwork.png'), artPng)
  writeFileSync(join(SHOTS, scene, 'lantern-artwork.svg'), LANTERN_SVG)
  add({
    order: 100,
    scene,
    name: 'lantern-artwork',
    kind: 'still',
    shows: 'Lantern show artwork: a lantern glyph in warm amber on deep indigo, "LANTERN / Old ideas for modern lives" (1200x1200 PNG + SVG).',
    beat: 'Monday (also usable by rollcall roll-podcast)',
    rects: [],
    notes: 'Made for the film (media-art.mjs); uploaded as the mock show icon, so the Feed, the player pill and the player panel draw it.',
  })

  const { page, errors, close } = await openDay({ day: 'monday', section: 'feed', css: CSS, ticking: true, prefs: { 'jatayu.sidebar.folded': '["feed"]' } }, async (ctx) => {
    await rewrite(ctx, /\/src\/lib\/mock-feed\.ts(\?|$)/, FEED_EDITS, 'mock-feed')
    await rewrite(ctx, /\/src\/lib\/mock-voice\.ts(\?|$)/, VOICE_EDITS, 'mock-voice')
  })
  await installHelpers(page)

  // Lantern's artwork as the show's icon; the Feed on Podcasts › Lantern,
  // every episode listed, the Seneca episode open; a fresh conversation
  // waiting behind the closed rail.
  await page.evaluate(
    async ({ b64, FEED, API, AGENT }) => {
      window.__jlQuietVoice = true
      const { feed } = await window.__jl.mod(FEED)
      const { api } = await window.__jl.mod(API)
      const { agent } = await window.__jl.mod(AGENT)
      const blob = await api.putBlob(Uint8Array.from(atob(b64), (c) => c.charCodeAt(0)))
      await feed.setKind('podcast')
      await feed.setFilter('all')
      const lantern = feed.sources.find((s) => s.source.id === 'src-slowhour').source
      await feed.saveSource({ ...lantern, icon: blob })
      await feed.select({ kind: 'source', id: 'src-slowhour' })
      await feed.open('st-17')
      if (agent.open) await agent.toggle()
      await agent.loadSettings()
      await agent.startThread()
    },
    { b64: artPng.toString('base64'), FEED, API, AGENT },
  )
  await settle(page, 600)

  // Play, with a real click on the episode's Play (a user gesture, so the
  // autoplay policy is satisfied). It resumes where Sam left off.
  await page.locator('[aria-label="Episode actions"] .btn.btn-primary').first().click()
  await page.waitForFunction(
    async (PLAYER) => (await window.__jl.mod(PLAYER)).player.playing,
    PLAYER,
    { timeout: 10000 },
  )
  // The film sets the time from here on: the element keeps playing (so the
  // player says playing) but its own clock no longer reaches the screen.
  await page.evaluate(
    async ({ PLAYER, at }) => {
      const { player } = await window.__jl.mod(PLAYER)
      const el = document.querySelector('video')
      el.currentTime = at / 1000
      await window.__jl.sleep(300)
      window.__jlHold = true
      el.addEventListener('timeupdate', (e) => window.__jlHold && e.stopImmediatePropagation(), true)
      player.positionMs = at
    },
    { PLAYER, at: AT_MS },
  )
  const setPos = (ms) =>
    page.evaluate(
      async ({ PLAYER, ms }) => {
        ;(await window.__jl.mod(PLAYER)).player.positionMs = Math.round(ms)
      },
      { PLAYER, ms },
    )
  await settle(page, 300)

  const episodeMarks = {
    pill: '.player[aria-label="Player"]',
    pillAsk: '.player[aria-label="Player"] [aria-label="Ask about this"]',
    pillPause: '.player[aria-label="Player"] .ctl.main',
    episodeHead: 'header.subject-block',
    pauseButton: '[aria-label="Episode actions"] .btn.btn-primary',
    episodeRow: '.row.list-row.sel',
  }

  // 1. The episode playing: the Feed on Lantern, the pill in the top bar.
  await setPos(AT_MS + 2000)
  await still(page, scene, 'player-episode', {
    marks: episodeMarks,
    note: 'Feed › Podcasts › Lantern, "Seneca and the shortness of life" open and playing (pill: pause icon, 22 min left).',
  })
  add({
    order: 110,
    scene,
    name: 'player-episode',
    kind: 'still',
    shows: 'Feed on Lantern: episode list with artwork, "Seneca and the shortness of life" open, Pause button lit, the top-bar player pill playing with the mic ("Ask about this").',
    beat: 'Monday: Lantern playing in Feed',
    rects: Object.keys(episodeMarks),
    notes: 'pillAsk is the real button that starts voice mode (voice.askAboutPlaying).',
  })

  // 2. The player opened out: artwork, scrubber at 18:40 of 41:12.
  await page.evaluate(async (PLAYER) => {
    ;(await window.__jl.mod(PLAYER)).player.expanded = true
  }, PLAYER)
  await settle(page, 900)
  await setPos(AT_MS + 2000)
  const panelMarks = {
    panel: 'aside.panel[aria-label="Player"]',
    artwork: 'aside.panel[aria-label="Player"] .art',
    scrubber: 'aside.panel[aria-label="Player"] .scrubber',
    transport: 'aside.panel[aria-label="Player"] .transport',
    askButton: 'aside.panel[aria-label="Player"] button:has-text("Ask about this")',
    pill: '.player[aria-label="Player"]',
  }
  await still(page, scene, 'player-panel', {
    marks: panelMarks,
    note: 'Now playing: Lantern artwork, Seneca and the shortness of life, 18:40, 23 min left (41:12).',
  })
  add({
    order: 120,
    scene,
    name: 'player-panel',
    kind: 'still',
    shows: 'The player panel open over the Feed: "Now playing", the Lantern artwork, the episode title, the scrubber at 18:40 with 23 min left, the big Pause, speeds, "Ask about this", and Up Next.',
    beat: 'Monday: Lantern playing',
    rects: Object.keys(panelMarks),
    notes: '',
  })

  // 2b. The same, with the time running: 18:38 -> 18:40.5 over 75 frames.
  await timeline(page, scene, 'podcast-playing', 75, {}, {
    every: (i) => setPos(AT_MS + (i * 1000) / 30),
    marks: panelMarks,
    note: 'The player panel while Lantern plays: the position counts up 18:38 -> 18:40 at real speed (scrubber moves a hair).',
  })
  add({
    order: 130,
    scene,
    name: 'podcast-playing',
    kind: 'sequence',
    frames: 75,
    shows: 'The player panel playing Lantern, the clock counting 18:38 -> 18:40 in real time.',
    beat: 'Monday: Clara speaking ("...the Stoics were all about control...")',
    rects: Object.keys(panelMarks),
    notes: 'Lay Clara\'s line over it; loop-safe only for its own length.',
  })
  await releaseAnimations(page)

  // Back to the episode, the panel put away, at 18:40.5; the element's own
  // clock lined up so the pause lands on the same second.
  await page.evaluate(
    async ({ PLAYER, at }) => {
      const { player } = await window.__jl.mod(PLAYER)
      player.expanded = false
      document.querySelector('video').currentTime = at / 1000
      player.positionMs = at
    },
    { PLAYER, at: AT_MS + 2500 },
  )
  await settle(page, 500)

  // 3. Voice mode begins: the real mic button in the pill. The rail opens on
  //    the fresh conversation, the episode pauses, the bar listens.
  const askBox = await rects(page, { pillAsk: episodeMarks.pillAsk })
  await page.evaluate(() => (window.__jlHold = false))
  await page.locator(episodeMarks.pillAsk).click()
  await page.waitForFunction(async (VOICE) => (await window.__jl.mod(VOICE)).voice.state === 'listening', VOICE, {
    timeout: 10000,
  })
  await eagletReady(page)
  const voiceState = await page.evaluate(
    async ({ PLAYER, VOICE, AGENT }) => {
      const { player } = await window.__jl.mod(PLAYER)
      const { voice } = await window.__jl.mod(VOICE)
      const { agent } = await window.__jl.mod(AGENT)
      return { playing: player.playing, pos: player.positionMs, voice: voice.state, label: voice.label, turns: agent.turns.length, open: agent.open }
    },
    { PLAYER, VOICE, AGENT },
  )
  console.log('[monday] voice started', voiceState)
  if (voiceState.playing) console.error('[monday] the player did not pause for voice!')

  await still(page, scene, 'voice-listening', {
    marks: { ...BAR_MARKS, pillAsk: episodeMarks.pillAsk },
    note: 'Voice mode on: the Jatayu rail open with the voice bar "Listening", the pill paused (play icon).',
  })
  add({
    order: 140,
    scene,
    name: 'voice-listening',
    kind: 'still',
    shows: 'Voice mode just started from the pill: the Jatayu rail beside the Feed with the voice bar "Listening" (breathing ring), an empty conversation, and the player pill now paused.',
    beat: 'Monday: voice mode starts, the episode pauses',
    rects: [...Object.keys(BAR_MARKS), 'pillAsk'],
    notes: `Before the click the pill's mic was at ${JSON.stringify(askBox.pillAsk)} (image px) -- the cursor's target; the rail appears at once (no slide).`,
  })

  const emit = (ev) =>
    page.evaluate(
      async ({ MOCKVOICE, ev }) => (await window.__jl.mod(MOCKVOICE)).mockVoiceEmit(ev),
      { MOCKVOICE, ev },
    )
  const agentEv = (event) => emit({ type: 'agent', event })

  // 4. Sam speaks (hearing loop: one cycle of the swelling dot, 33 frames).
  await emit({ type: 'state', state: 'hearing' })
  await timeline(page, scene, 'hearing-1', 33, {}, {
    marks: BAR_MARKS,
    note: 'Voice bar "Listening" with the swelling dot while Sam speaks; one animation cycle (1.1 s), loopable.',
  })
  add({
    order: 150,
    scene,
    name: 'hearing-1',
    kind: 'sequence',
    frames: 33,
    shows: 'Sam talking: the voice bar says "Listening" with the dot swelling, the conversation still empty, the pill paused.',
    beat: 'Monday: S "She says the Stoics were mostly about control. Is that fair?"',
    rects: Object.keys(BAR_MARKS),
    notes: 'Exactly one cycle of the hearing animation: loop it for the length of Sam\'s line.',
  })

  // 5. Heard -> thinking -> the journal search -> speaking, reply 1 streams.
  const reply1 = deltas(J_1, 1)
  const b1 = {
    0: () => emit({ type: 'state', state: 'understanding' }),
    8: async () => {
      await emit({ type: 'heard', text: SAM_1 })
      await emit({ type: 'state', state: 'thinking' })
      await agentEv({ type: 'started', messageId: 'film-mon-1' })
    },
    20: () => agentEv({ type: 'toolStarted', callId: 'film-s1', name: 'search', arguments: { query: 'Seneca time' } }),
    34: () => agentEv({ type: 'toolFinished', callId: 'film-s1', name: 'search', ok: true, summary: '1 result' }),
    42: () => emit({ type: 'state', state: 'speaking' }),
  }
  reply1.forEach((w, k) => {
    const f = 44 + k * 2
    const prev = b1[f]
    b1[f] = async () => {
      if (prev) await prev()
      await agentEv({ type: 'delta', text: w })
    }
  })
  const end1 = 44 + reply1.length * 2
  // the words are all in; the voice is still speaking them
  b1[end1 + 4] = () => agentEv({ type: 'finished', messageId: 'film-mon-1' })
  const turnMarks = {
    ...BAR_MARKS,
    samTurn: `${RAIL} article.turn.user`,
    reply: `${RAIL} article.turn.assistant`,
    replyText: `${RAIL} article.turn.assistant .reply`,
    toolCard: `${RAIL} article.turn.assistant .steps`,
    contextChip: `${RAIL} .seen`,
  }
  await timeline(page, scene, 'turn-1', end1 + 16, b1, {
    marks: turnMarks,
    note: 'Working it out -> Sam\'s words appear, Thinking -> "Searched · 1 result" (the journal) -> Speaking, the reply streams in.',
  })
  add({
    order: 160,
    scene,
    name: 'turn-1',
    kind: 'sequence',
    frames: end1 + 16,
    shows: 'Bar "Working it out…" -> Sam\'s turn appears ("She says the Stoics were mostly about control. Is that fair?") with "Thinking…" -> a search tool card ("Searched", 1 result) -> bar "Speaking" (bars) while the reply streams word by word: "Mostly. Though Seneca leans more on time than control. You wrote about Seneca and time in your journal last month."',
    beat: 'Monday: J reply 1 (cut to journal/flash on "your journal")',
    rects: Object.keys(turnMarks),
    notes: `Frames: 0 understanding; 8 Sam's text + Thinking; 20 search card running; 34 done; 42 Speaking; 44-${end1} words (2 frames each); ${end1 + 4} turn finished (bar still Speaking); hold.`,
  })
  await releaseAnimations(page)
  await still(page, scene, 'voice-speaking', {
    marks: turnMarks,
    note: 'Reply 1 complete, bar "Speaking".',
  })
  add({
    order: 170,
    scene,
    name: 'voice-speaking',
    kind: 'still',
    shows: 'Sam\'s question, the "Searched · 1 result" card and Jatayu\'s whole first reply, the bar "Speaking".',
    beat: 'Monday: J reply 1',
    rects: Object.keys(turnMarks),
    notes: '',
  })

  // Reply 1 spoken, back to listening.
  await emit({ type: 'state', state: 'listening' })
  // The eaglet's cheer for the answer (CHEER_MS, 2.6 s) is over before Sam
  // speaks again, so the second listening shots have a calm, listening bird.
  await settle(page, 3400)
  await still(page, scene, 'voice-listening-2', {
    marks: turnMarks,
    note: 'After reply 1: bar back to "Listening", the first exchange in the rail.',
  })
  add({
    order: 175,
    scene,
    name: 'voice-listening-2',
    kind: 'still',
    shows: 'The first exchange in the rail (Sam\'s question, search card, Jatayu\'s reply) and the bar back on "Listening".',
    beat: 'Monday: before S "Hm. Bring that up with Ana on Thursday."',
    rects: Object.keys(turnMarks),
    notes: '',
  })

  // 6. Sam's second line (hearing loop), then the talking point.
  await emit({ type: 'state', state: 'hearing' })
  await timeline(page, scene, 'hearing-2', 33, {}, {
    marks: turnMarks,
    note: 'Bar "Listening" with the swelling dot over the first exchange; one cycle, loopable.',
  })
  add({
    order: 180,
    scene,
    name: 'hearing-2',
    kind: 'sequence',
    frames: 33,
    shows: 'Sam talking again: the bar "Listening" with the swelling dot under the first exchange.',
    beat: 'Monday: S "Hm. Bring that up with Ana on Thursday."',
    rects: Object.keys(turnMarks),
    notes: 'One cycle; loop it for the line.',
  })

  const reply2 = deltas(J_2, 1)
  const b2 = {
    0: () => emit({ type: 'state', state: 'understanding' }),
    6: async () => {
      await emit({ type: 'heard', text: SAM_2 })
      await emit({ type: 'state', state: 'thinking' })
      await agentEv({ type: 'started', messageId: 'film-mon-2' })
    },
    16: () =>
      agentEv({
        type: 'toolStarted',
        callId: 'film-tp',
        name: 'add_talking_point',
        arguments: { person: 'Ana', point: POINT },
      }),
    30: () =>
      agentEv({
        type: 'toolFinished',
        callId: 'film-tp',
        name: 'add_talking_point',
        ok: true,
        summary: `created talking point ${POINT}`,
      }),
    38: () => emit({ type: 'state', state: 'speaking' }),
  }
  reply2.forEach((w, k) => {
    const f = 40 + k * 2
    const prev = b2[f]
    b2[f] = async () => {
      if (prev) await prev()
      await agentEv({ type: 'delta', text: w })
    }
  })
  const end2 = 40 + reply2.length * 2
  b2[end2 + 4] = () => agentEv({ type: 'finished', messageId: 'film-mon-2' })
  const lastMarks = {
    ...BAR_MARKS,
    samTurn2: `${RAIL} article.turn.user >> nth=1`,
    reply2: `${RAIL} article.turn.assistant >> nth=1`,
    reply2Text: `${RAIL} article.turn.assistant >> nth=1 >> .reply`,
    talkingPointCard: `${RAIL} article.turn.assistant >> nth=1 >> .steps`,
  }
  await timeline(page, scene, 'turn-2', end2 + 18, b2, {
    marks: lastMarks,
    note: 'Sam\'s second line appears -> "Adding talking point" -> "Added talking point · created talking point Seneca: time, not control" -> "Added. It’ll be on your brief for Thursday."',
  })
  add({
    order: 190,
    scene,
    name: 'turn-2',
    kind: 'sequence',
    frames: end2 + 18,
    shows: 'Bar "Working it out…" -> Sam\'s turn "Hm. Bring that up with Ana on Thursday." -> the add_talking_point card running ("Adding talking point") then done ("Added talking point", "created talking point Seneca: time, not control") -> "Speaking" while "Added. It’ll be on your brief for Thursday." streams.',
    beat: 'Monday: J "Added. It\'ll be on your brief for Thursday."',
    rects: Object.keys(lastMarks),
    notes: `Frames: 0 understanding; 6 Sam's text; 16 card running; 30 card done; 38 Speaking; 40-${end2} words; ${end2 + 4} turn finished (bar still Speaking); hold.`,
  })
  await releaseAnimations(page)
  await still(page, scene, 'talking-point-added', {
    marks: lastMarks,
    note: 'The talking point added; reply 2 complete; bar Speaking.',
  })
  add({
    order: 200,
    scene,
    name: 'talking-point-added',
    kind: 'still',
    shows: 'The whole conversation in the rail: both of Sam\'s lines, the search card, reply 1, the "Added talking point" card (created talking point Seneca: time, not control) and "Added. It’ll be on your brief for Thursday.", bar "Speaking", the episode paused in the pill.',
    beat: 'Monday: end of the voice exchange',
    rects: Object.keys(lastMarks),
    notes: 'The talking point text matches Thursday\'s "To raise".',
  })

  const pillAfter = await page.evaluate(async (PLAYER) => {
    const { player } = await window.__jl.mod(PLAYER)
    return { playing: player.playing, pos: player.positionMs }
  }, PLAYER)
  console.log('[monday] player during voice', pillAfter, 'errors', errors)
  await close()
}

// ════════════════════════════════════════════════════════════════════════
// MONDAY flash: the journal entry, 9 Nov, "Seneca on time"
// ════════════════════════════════════════════════════════════════════════

const ENTRY_TITLE = 'Seneca on time'
const ENTRY_LINES = [
  'Finished On the Shortness of Life on the tram home. Seneca says we guard our money and give our time away to anyone who asks, as if time were the cheap thing.',
  'Counted this week honestly: maybe nine hours of real drawing. The rest went to email and saying yes.',
  'Trying something: mornings until one are for the work, and nobody gets them by default.',
]

async function journal() {
  const scene = 'monday'
  const { page, errors, close } = await openDay({ day: 'monday', section: 'journal', css: CSS })
  await installHelpers(page)
  // In the Reading journal (no trackers under it, coloured amber), which is selected, so the
  // list is just the two reading entries; the assistant's own journal named
  // as the real app names it ("<assistant>'s journal").
  const id = await page.evaluate(
    async ({ API, title, lines }) => {
      const { api } = await window.__jl.mod(API)
      const { app } = await window.__jl.mod('/src/lib/state.svelte.ts')
      await app.ensureEntries()
      const own = (app.journals ?? []).find((j) => j.assistant)
      if (own) await api.saveJournal({ ...JSON.parse(JSON.stringify(own)), name: "Jatayu's journal" })
      // Sam's Reading journal in a warm amber (journal colours are the
      // person's to pick): the date line reads clearly on Dusk's indigo.
      const reading = (app.journals ?? []).find((j) => j.id === 'j-notes')
      if (reading) await api.saveJournal({ ...JSON.parse(JSON.stringify(reading)), color: '#f2a54a' })
      const fresh = await api.newEntry('j-notes')
      const para = (text) => ({ type: 'paragraph', content: [{ type: 'text', text }] })
      const at = '2026-11-09T21:40:00.000Z'
      const entry = {
        ...fresh,
        journalId: 'j-notes',
        title,
        body: { type: 'doc', content: lines.map(para) },
        localDate: '2026-11-09',
        tz: 'Europe/Lisbon',
        createdAt: at,
        updatedAt: at,
        tags: ['reading'],
        starred: false,
        attachments: [],
      }
      await api.saveEntryForce(entry)
      await app.refreshStatus()
      await app.refreshJournals()
      await app.selectJournal('j-notes')
      await app.refreshEntries()
      await app.openEntry(entry.id)
      return entry.id
    },
    { API, title: ENTRY_TITLE, lines: ENTRY_LINES },
  )
  await settle(page, 900)
  const marks = {
    entry: 'main.main',
    entryDate: 'main.main :text("Monday, 9 November 2026")',
    entryTitle: 'main.main .head .title',
    entryBody: 'main.main .ProseMirror',
    listRow: `:is(button, a, li):has-text("${ENTRY_TITLE}") >> nth=0`,
    calendarDay: '[aria-label^="Monday, 9 November 2026"]',
    // date line to the last line of the entry: the block the film zooms to
    entryText: await page.evaluate(() => {
      const main = document.querySelector('main.main')
      const date = [...main.querySelectorAll('*')].find((e) => e.children.length === 0 && e.textContent.includes('9 November 2026'))
      const paras = main.querySelectorAll('.ProseMirror > *')
      const top = date.getBoundingClientRect()
      const last = paras[paras.length - 1].getBoundingClientRect()
      const left = Math.min(top.left, last.left)
      return { x: left, y: top.top, w: main.querySelector('.ProseMirror').getBoundingClientRect().right - left, h: last.bottom - top.top }
    }),
  }
  await still(page, scene, 'journal-flash', {
    marks,
    note: 'Journal: Mon 9 Nov 2026, "Seneca on time" open.',
  })
  add({
    order: 300,
    scene,
    name: 'journal-flash',
    kind: 'still',
    shows: `The Journal open on Monday 9 November 2026, "${ENTRY_TITLE}": ${ENTRY_LINES.map((l) => `"${l}"`).join(' ')}`,
    beat: 'Monday: flash on "You wrote about Seneca and time in your journal last month."',
    rects: Object.keys(marks),
    notes: `Entry id ${id}. "Seneca" and "time" are both literally in it (journal search is keyword full-text).`,
  })
  console.log('[journal] errors', errors)
  await close()
}

// ════════════════════════════════════════════════════════════════════════
// TUESDAY: the Hound in the reader, Mortimer asked about in the rail
// ════════════════════════════════════════════════════════════════════════

const ASK = 'Remind me who Mortimer is.'
const ANSWER =
  'Dr James Mortimer — the country doctor from Devonshire who brings Holmes the old Baskerville legend, and asks him to look into Sir Charles’s death.'

/** Where the first "Mortimer" in view is on the page, and its paragraph (CSS px). */
async function mortimerOnPage(page) {
  return page.evaluate(() => {
    const column = document.querySelector('.reader-flow, .flow, article.doc') ?? document.querySelector('main')
    const root = column ?? document.body
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
    const vh = window.innerHeight
    const rail = document.querySelector('aside[aria-label="Jatayu"]')?.getBoundingClientRect()
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const at = n.textContent.indexOf('Mortimer')
      if (at < 0) continue
      const el = n.parentElement
      if (el.closest('aside, nav, .outline, header')) continue
      const range = document.createRange()
      range.setStart(n, at)
      range.setEnd(n, at + 'Mortimer'.length)
      const r = range.getBoundingClientRect()
      if (r.top < 90 || r.bottom > vh - 10 || (rail && r.left >= rail.left)) continue
      const p = el.closest('p, blockquote, li') ?? el
      const pr = p.getBoundingClientRect()
      return {
        word: { x: r.left, y: r.top, w: r.width, h: r.height },
        paragraph: { x: pr.left, y: pr.top, w: pr.width, h: pr.height },
      }
    }
    return null
  })
}

async function tuesday() {
  const scene = 'tuesday'
  const { page, errors, close } = await openDay({
    day: 'tuesday',
    section: 'library',
    css: CSS,
    ticking: true,
    // The Library's own sidebar folded away: the book and the rail have the window.
    prefs: { 'jatayu.sidebar.folded': '["library"]' },
  })
  await installHelpers(page)
  // The Hound on the Books shelf (as Add to library does), opened from it in
  // the reader at Chapter II with the contents put away; a fresh
  // conversation; the rail opened by the reader's Ask.
  const opened = await page.evaluate(
    async ({ API, AGENT }) => {
      const { api } = await window.__jl.mod(API)
      const { reader } = await window.__jl.mod('/src/lib/reader.svelte.ts')
      const { agent } = await window.__jl.mod(AGENT)
      const { library } = await window.__jl.mod('/src/lib/library.svelte.ts')
      const listed = await api.listFiles({ text: 'Hound', kinds: ['document'] })
      const file = (listed.files ?? listed)[0]
      const item = await api.createItemFromFile(file.id)
      await library.refresh?.()
      await reader.openFile(file.id, { item: item.id, section: 2 })
      reader.panel = null
      await agent.loadSettings()
      await agent.startThread()
      const hits = await api.searchDocument(file.id, 'Mortimer')
      const count = (hits.hits ?? hits).length
      return { file: file.id, name: file.name, item: item.id, hits: count }
    },
    { API, AGENT },
  )
  console.log('[tuesday] opened', opened)
  await settle(page, 1200)
  await page.evaluate(async () => {
    const { reader } = await window.__jl.mod('/src/lib/reader.svelte.ts')
    reader.ask()
  })
  await settle(page, 600)
  await eagletReady(page)

  const composer = `${RAIL} textarea`
  const where = await mortimerOnPage(page)
  const readerMarks = {
    rail: RAIL,
    composer,
    contextChip: `${RAIL} .seen`,
    readerHeader: 'header:has-text("The Hound of the Baskervilles")',
    ...(where ? { mortimerWord: where.word, mortimerParagraph: where.paragraph } : {}),
  }
  await still(page, scene, 'reader-rail', {
    marks: readerMarks,
    note: 'The Hound of the Baskervilles in the reader at Chapter II, the Jatayu rail beside it, composer empty and focused.',
  })
  add({
    order: 400,
    scene,
    name: 'reader-rail',
    kind: 'still',
    shows: 'Tuesday evening: The Hound of the Baskervilles (Arthur Conan Doyle) open in the reader at Chapter II, "The Curse of the Baskervilles", with "said Dr. James Mortimer" on the page; the Jatayu rail beside it (eaglet, "Ask about anything in Jatayu", the context chip "Library › The Hound of the Baskervilles.epub"), the composer empty.',
    beat: 'Tuesday: the novel, the rail beside it',
    rects: Object.keys(readerMarks),
    notes: 'mortimerWord / mortimerParagraph are the first "Mortimer" on screen in the book text.',
  })

  // Typing "Remind me who Mortimer is." for real, ~1.5 s.
  const chars = [...ASK]
  const at = chars.map((_, k) => Math.round(k * 1.72 + ((k * 7) % 3) * 0.4))
  const typeBeats = {}
  chars.forEach((ch, k) => {
    const f = at[k]
    const prev = typeBeats[f]
    typeBeats[f] = async () => {
      if (prev) await prev()
      await page.keyboard.type(ch)
    }
  })
  const box = await rects(page, { composer })
  const cursorAt = box.composer
    ? { x: (box.composer.x + box.composer.w * 0.3) / DPR, y: (box.composer.y + box.composer.h * 0.5) / DPR, down: false }
    : null
  await page.locator(composer).click()
  const typeFrames = at.at(-1) + 10
  await timeline(page, scene, 'typing', typeFrames, typeBeats, {
    every: () => (cursorAt ? { cursor: cursorAt } : undefined),
    marks: readerMarks,
    note: 'Sam types "Remind me who Mortimer is." into the rail composer (real keystrokes).',
  })
  add({
    order: 410,
    scene,
    name: 'typing',
    kind: 'sequence',
    frames: typeFrames,
    shows: 'The composer filling as Sam types "Remind me who Mortimer is." (real keystrokes, caret visible), the book beside it.',
    beat: 'Tuesday: typed "Remind me who Mortimer is."',
    rects: Object.keys(readerMarks),
    notes: 'Cursor (if drawn) rests in the composer, where Sam clicked. Not sent with Enter: the reply is streamed by the next sequence.',
  })
  await still(page, scene, 'typed', {
    marks: readerMarks,
    note: 'The question typed, not yet sent.',
  })
  add({
    order: 415,
    scene,
    name: 'typed',
    kind: 'still',
    shows: 'The composer holding "Remind me who Mortimer is.", the book at Chapter II beside it.',
    beat: 'Tuesday: typed question',
    rects: Object.keys(readerMarks),
    notes: '',
  })

  // Sent: the composer empties, the question lands, search_document runs,
  // the reply streams.
  const places = Math.min(10, opened.hits || 0)
  const summary = places === 1 ? `1 place in ${opened.name} for "Mortimer"` : `${places} places in ${opened.name} for "Mortimer"`
  const sendNow = async () => {
    await page.evaluate(
      async ({ AGENT, ASK, composer }) => {
        const box = document.querySelector(composer)
        const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set
        set.call(box, '')
        box.dispatchEvent(new Event('input', { bubbles: true }))
        const { agent } = await window.__jl.mod(AGENT)
        agent.beginSpoken(ASK)
        agent.applySpoken({ type: 'started', messageId: 'film-tue-1' })
      },
      { AGENT, ASK, composer },
    )
  }
  const ap = (event) =>
    page.evaluate(async ({ AGENT, event }) => (await window.__jl.mod(AGENT)).agent.applySpoken(event), { AGENT, event })
  const words = deltas(ANSWER, 1)
  const replyBeats = {
    0: sendNow,
    9: () => ap({ type: 'toolStarted', callId: 'film-sd', name: 'search_document', arguments: { query: 'Mortimer' } }),
    24: () => ap({ type: 'toolFinished', callId: 'film-sd', name: 'search_document', ok: true, summary }),
  }
  words.forEach((w, k) => {
    const f = 30 + k
    const prev = replyBeats[f]
    replyBeats[f] = async () => {
      if (prev) await prev()
      await ap({ type: 'delta', text: w })
    }
  })
  const endWords = 30 + words.length
  replyBeats[endWords + 2] = () => ap({ type: 'finished', messageId: 'film-tue-1' })
  const replyFrames = endWords + 20
  const replyMarks = {
    ...readerMarks,
    question: `${RAIL} article.turn.user`,
    reply: `${RAIL} article.turn.assistant`,
    replyText: `${RAIL} article.turn.assistant .reply`,
    toolCard: `${RAIL} article.turn.assistant .steps`,
  }
  await timeline(page, scene, 'reply', replyFrames, replyBeats, {
    marks: replyMarks,
    note: `Sent: the question lands, "Searching document" -> "Searched document · ${summary}", then the answer streams word by word.`,
  })
  add({
    order: 420,
    scene,
    name: 'reply',
    kind: 'sequence',
    frames: replyFrames,
    shows: `The composer empties and "Remind me who Mortimer is." lands in the thread; a search_document card runs ("Searching document") and finishes ("Searched document", ${summary}); then the reply streams: "${ANSWER}"`,
    beat: 'Tuesday: the reply streams',
    rects: Object.keys(replyMarks),
    notes: `Frames: 0 sent; 9 card running; 24 card done; 30-${endWords} one word a frame; ${endWords + 2} finished; hold.`,
  })
  await settle(page, 600)
  const whereAfter = await mortimerOnPage(page)
  const finalMarks = {
    ...replyMarks,
    ...(whereAfter ? { mortimerWord: whereAfter.word, mortimerParagraph: whereAfter.paragraph } : {}),
  }
  await still(page, scene, 'answered', {
    marks: finalMarks,
    note: 'Final state: question, search_document card, the answer; the book beside it.',
  })
  add({
    order: 430,
    scene,
    name: 'answered',
    kind: 'still',
    shows: `The finished exchange in the rail beside the book: "Remind me who Mortimer is.", the "Searched document" card (${summary}) and "${ANSWER}"`,
    beat: 'Tuesday: final state',
    rects: Object.keys(finalMarks),
    notes: 'No spoiler-safety claim: the answer only uses chapters I-II.',
  })
  console.log('[tuesday] errors', errors)
  await close()
}

// ════════════════════════════════════════════════════════════════════════

try {
  if (want('monday')) await monday()
  if (want('journal')) await journal()
  if (want('tuesday')) await tuesday()
  writeManifest()
} finally {
  await done()
}
