// The friday group: scenes `friday` (Files proposals, the rail request and its
// create_routine reply, the sent mail) and `private` (Lock, the lock screen,
// unlock). Run from launch/video:
//   PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH node capture/scenes/friday.mjs [friday|private]

import { join } from 'node:path'
import { readFileSync, existsSync } from 'node:fs'
import { settle, shot, writeJson, done, SHOTS } from '../lib.mjs'
import { openStaged, stagePersona, quietBadges, stageProposals, stageSentMail, seq, closeBrowser } from './friday-stage.mjs'
import { privateScene } from './friday-private.mjs'

const ASK =
  'At three, read the three proposals in my files, check them against our budget and my calendar, and call me with what you find.'
const REPLY = 'I’ll call you at three.'
const ROUTINE = {
  name: 'Call me about the proposals',
  instructions:
    'Read the three proposals in Files → Documents → Proposals (Atelier Mar, Casa Verde Studio, Northlight). ' +
    'Check each against our budget and against my calendar, and tell me which fits, and what clashes.',
  at: '15:00',
  days: ['fri'],
  call_me: true,
}

const manifest = []
function add(entry) {
  manifest.push(entry)
  console.log(`  ${entry.kind} ${entry.scene}/${entry.name}${entry.frames ? ` (${entry.frames} frames)` : ''}`)
}

/** A CSS-px rect of the first match, or null. */
async function box(page, selector) {
  const r = await page.locator(selector).first().boundingBox().catch(() => null)
  return r ? { x: r.x, y: r.y, w: r.width, h: r.height } : null
}
function union(...rs) {
  const xs = rs.filter(Boolean)
  if (!xs.length) return null
  const x = Math.min(...xs.map((r) => r.x))
  const y = Math.min(...xs.map((r) => r.y))
  return {
    x,
    y,
    w: Math.max(...xs.map((r) => r.x + r.w)) - x,
    h: Math.max(...xs.map((r) => r.y + r.h)) - y,
  }
}
function pad(r, p) {
  return r ? { x: r.x - p, y: r.y - p, w: r.w + 2 * p, h: r.h + 2 * p } : null
}
const marksOf = (o) => Object.fromEntries(Object.entries(o).filter(([, v]) => v))

// ── friday ──────────────────────────────────────────────────────────────

async function fridayScene() {
  const scene = 'friday'
  const { page, errors, close } = await openStaged({ day: 'friday', section: 'files' })
  await stagePersona(page)
  await quietBadges(page)
  await page.evaluate(async () => {
    const { files } = await window.__jl.mod('/src/lib/files.svelte.ts')
    files.setLayout('list')
  })
  await stageProposals(page)
  await settle(page, 1200)

  // (a) The folder.
  const row = (name) => `.list-row:has-text("${name}")`
  const rows = {
    fileAtelier: await box(page, row('Atelier Mar')),
    fileCasaVerde: await box(page, row('Casa Verde Studio')),
    fileNorthlight: await box(page, row('Northlight')),
  }
  const head = await box(page, '.pane-titles')
  const folder = pad(union(head, rows.fileAtelier, rows.fileCasaVerde, rows.fileNorthlight), 12)
  await shot(page, scene, 'files-proposals', {
    marks: marksOf({ folder, ...rows, breadcrumb: head, sidebarFolder: await box(page, 'nav a:has-text("Proposals"), button:has-text("Proposals")') }),
    note: 'Files → Documents → Proposals, list view, sorted A to Z. Three fictional PDFs (Tue, Wed, Thu).',
  })
  add({
    scene,
    name: 'files-proposals',
    kind: 'still',
    shows: 'Files app, folder Documents › Proposals with Atelier Mar, Casa Verde Studio and Northlight proposal PDFs',
    beat: 'Friday: the three proposals in my files',
    rects: ['folder', 'fileAtelier', 'fileCasaVerde', 'fileNorthlight', 'breadcrumb', 'sidebarFolder'],
    notes: 'Real Files list view; PDFs have no thumbnail in the real app either (icon tiles).',
  })

  // (b) The rail beside the folder: Files' own sidebar folded so the folder
  // keeps its whole breadcrumb at the rail's default width.
  await page.evaluate(async () => {
    const { sidebar } = await window.__jl.mod('/src/lib/sidebar.svelte.ts')
    if (!sidebar.folded('files')) sidebar.toggle('files')
    const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
    if (!agent.open) await agent.toggle()
    await agent.startThread()
  })
  await settle(page, 1500)
  const composer = page.getByPlaceholder('Ask, or tell it what to do…')
  await composer.click()
  await settle(page, 200)

  const railSel = 'aside[aria-label="Jatayu"]'
  const chunks = []
  for (let i = 0; i < ASK.length; i += 2) chunks.push(ASK.slice(i, i + 2))
  const LEAD = 6
  const TAIL = 10
  await seq(
    page,
    scene,
    'rail-typing',
    LEAD + chunks.length + TAIL,
    async (i) => {
      const c = i - LEAD
      if (c >= 0 && c < chunks.length) await page.keyboard.type(chunks[c])
    },
    {
      marks: { rail: railSel, composer: 'textarea[placeholder="Ask, or tell it what to do…"]', send: 'button[aria-label="Send"]' },
      note: `Sam types the request in the rail, two characters a frame (${chunks.length} frames of typing), not sent.`,
      settleMs: 20,
    },
  )
  add({
    scene,
    name: 'rail-typing',
    kind: 'sequence',
    frames: LEAD + chunks.length + TAIL,
    shows: 'Jatayu rail beside the Proposals folder; the request typed into the composer',
    beat: 'Friday: typed in the rail before leaving',
    rects: ['rail', 'composer', 'send'],
    notes: `Typing runs frames ${LEAD}-${LEAD + chunks.length - 1} (2 chars/frame); holds at both ends. Ends unsent.`,
  })
  await shot(page, scene, 'rail-typed', {
    marks: marksOf({
      rail: await box(page, railSel),
      composer: await box(page, 'textarea[placeholder="Ask, or tell it what to do…"]'),
      send: await box(page, 'button[aria-label="Send"]'),
      folder: pad(union(await box(page, '.pane-titles'), await box(page, row('Atelier Mar')), await box(page, row('Northlight'))), 12),
    }),
    note: 'The request typed in full, about to be sent.',
  })
  add({
    scene,
    name: 'rail-typed',
    kind: 'still',
    shows: 'The full request in the composer, before Send',
    beat: 'Friday: typed in the rail before leaving',
    rects: ['rail', 'composer', 'send', 'folder'],
    notes: 'Last frame of rail-typing as a clean PNG.',
  })

  // The reply: the user's turn, thinking, a real create_routine card, the words.
  await composer.fill('')
  const T = { prepare: 10, start: 16, finish: 30, words: 36 }
  const words = REPLY.split(/(?<= )/)
  const END = T.words + words.length * 2 + 2
  const FRAMES = END + 18
  await seq(
    page,
    scene,
    'rail-reply',
    FRAMES,
    async (i) => {
      await page.evaluate(
        async ({ i, T, words, END, ASK, ROUTINE }) => {
          const { agent } = await window.__jl.mod('/src/lib/agent.svelte.ts')
          const ev = (e) => agent.applySpoken(e)
          if (i === 0) {
            agent.beginSpoken(ASK)
            ev({ type: 'started', messageId: 'film-fri-1' })
          }
          if (i === T.prepare) ev({ type: 'toolPreparing', name: 'create_routine' })
          if (i === T.start) ev({ type: 'toolStarted', callId: 'film-call-routine', name: 'create_routine', arguments: ROUTINE })
          if (i === T.finish)
            ev({
              type: 'toolFinished',
              callId: 'film-call-routine',
              name: 'create_routine',
              ok: true,
              // What summary.rs says for a mutating tool: "{action} {kind} {name}".
              summary: `created routine ${ROUTINE.name}`,
              mailLink: null,
              files: [],
            })
          const w = i - T.words
          if (w >= 0 && w % 2 === 0 && w / 2 < words.length) ev({ type: 'delta', text: words[w / 2] })
          // The clock beside "Thinking…" counts up as the frames go (the page's
          // clock is pinned, so the turn's start is moved back instead): a
          // second for every ten frames, the film's time-lapse of the wait.
          const live = agent.turns.at(-1)
          if (live && live.role === 'assistant' && live.phase !== 'done') live.startedAt = Date.now() - Math.floor(i / 10) * 1000
          if (i === END) {
            const t = agent.turns.at(-1)
            ev({ type: 'finished', messageId: 'film-fri-1' })
            if (t) {
              t.endedAt = Date.now()
              t.startedAt = t.endedAt - 6_000
            }
          }
        },
        { i, T, words, END, ASK, ROUTINE },
      )
    },
    {
      marks: {
        rail: railSel,
        userTurn: 'article.turn.user',
        toolCard: 'article.turn.assistant .card',
        reply: 'article.turn.assistant .reply',
        composer: 'textarea[placeholder="Ask, or tell it what to do…"]',
      },
      note: 'Sent: thinking, "Getting ready to create routine", the create_routine card running then done, then the reply.',
      settleMs: 40,
    },
  )
  add({
    scene,
    name: 'rail-reply',
    kind: 'sequence',
    frames: FRAMES,
    shows: 'The request as a sent turn; Jatayu thinks, runs create_routine ("Created routine … Call me about the proposals"), replies "I’ll call you at three."',
    beat: 'Friday: "I’ll call you at three." (create_routine, call_me)',
    rects: ['rail', 'userTurn', 'toolCard', 'reply', 'composer'],
    notes: `Frame 0 = sent (composer cleared). Preparing at ${T.prepare}, card running ${T.start}, done ${T.finish}, words from ${T.words}, finished ${END}, hold to ${FRAMES - 1}. Card arguments carry call_me: true, at 15:00, days fri.`,
  })
  await settle(page, 400)
  await shot(page, scene, 'rail-done', {
    marks: marksOf({
      rail: await box(page, railSel),
      userTurn: await box(page, 'article.turn.user'),
      toolCard: await box(page, 'article.turn.assistant .card'),
      reply: await box(page, 'article.turn.assistant .reply'),
      exchange: pad(union(await box(page, 'article.turn.user'), await box(page, 'article.turn.assistant')), 10),
    }),
    note: 'The finished exchange.',
  })
  add({
    scene,
    name: 'rail-done',
    kind: 'still',
    shows: 'Finished exchange in the rail: the request, the Created routine card, "I’ll call you at three."',
    beat: 'Friday: "I’ll call you at three."',
    rects: ['rail', 'userTurn', 'toolCard', 'reply', 'exchange'],
    notes: 'Clean PNG of the end state of rail-reply.',
  })
  // The routine create_routine saved, as the person finds it: Settings →
  // Routines, open in the editor, "Call me with it" on. Saved through the
  // mock's own save_routine with what the card's arguments said.
  await page.evaluate(async (R) => {
    const mod = window.__jl.mod
    const { api } = await mod('/src/lib/api.ts')
    const { assistant } = await mod('/src/lib/assistant.svelte.ts')
    const { panels } = await mod('/src/lib/panels.svelte.ts')
    // Sam's chat link: the Matrix room the calls come through (fictional
    // homeserver). The mock starts with none, and "Call me with it" is only
    // offered once there is a chat to call on.
    let links = await api.chatLinks()
    if (!links.length) {
      const link = await api.newChatLink()
      link.service = {
        kind: 'matrix',
        homeserver: 'https://matrix.weatherby.studio',
        userId: '@jatayu:weatherby.studio',
        owner: '@sam:weatherby.studio',
        trustedDevices: [],
      }
      await api.saveChatLink(link, 'film')
      links = await api.chatLinks()
    }
    const routine = await api.newRoutine()
    await api.saveRoutine({
      ...routine,
      name: R.name,
      instructions: R.instructions,
      trigger: { type: 'schedule', at: R.at, days: R.days },
      graceMinutes: 60,
      delivery: { chat: links[0]?.link?.id ?? null, ask: false, call: true },
    })
    panels.openSettings('routines')
    await assistant.refresh()
    const info = assistant.routines.find((r) => r.name === R.name)
    if (info) assistant.edit(info)
  }, ROUTINE)
  await settle(page, 1500)
  const callToggle = 'label.toggle:has-text("Call me with it")'
  // Scrolled so the delivery choices sit mid-pane: Chrome draws the time
  // field in the browser's locale (03:00 PM), unlike the app's own 24-hour
  // times, so the shot is framed below it.
  await page.evaluate(() => {
    // Only the settings pane's own scroller moves (scrollIntoView would drag
    // the whole shell up with it): "In your chat" a third of the way down.
    const label = [...document.querySelectorAll('label.toggle')].find((l) => l.textContent.includes('In your chat'))
    let el = label?.parentElement
    while (el && !(el.scrollHeight > el.clientHeight + 4 && /(auto|scroll)/.test(getComputedStyle(el).overflowY))) el = el.parentElement
    if (el && label) el.scrollTop += label.getBoundingClientRect().top - el.getBoundingClientRect().top - 250
    for (const s of [document.scrollingElement, document.documentElement, document.body]) if (s) s.scrollTop = 0
  })
  await settle(page, 600)
  await shot(page, scene, 'routine', {
    marks: marksOf({
      callToggle: await box(page, callToggle),
      delivery: pad(
        union(
          await box(page, 'label.toggle:has-text("In your chat")'),
          await box(page, 'label.toggle:has-text("Ask me there")'),
          await box(page, callToggle),
        ),
        10,
      ),
    }),
    note: 'Settings → Routines: the routine create_routine made, 15:00 Fridays, "Call me with it" on.',
  })
  add({
    scene,
    name: 'routine',
    kind: 'still',
    shows: 'Settings → Routines with “Call me about the proposals” open: 15:00 on Fridays, “Call me with it” ticked',
    beat: 'Friday: proof of call_me (optional insert after "I’ll call you at three.")',
    rects: ['callToggle', 'delivery'],
    notes: 'The routine as create_routine (call_me: true) would save it; its chat is the mock’s Matrix link.',
  })

  if (errors.length) console.log('  page errors:', errors)
  await close()

  // (c) Sent, at 15:06: the reply Jatayu drafted on the call, sent after Sam's yes.
  const m = await openStaged({ day: '2026-12-11T15:06:00Z', section: 'mail' })
  await stagePersona(m.page)
  await quietBadges(m.page)
  await stageSentMail(m.page)
  await m.page.getByRole('button', { name: /^Sent$/ }).first().click()
  await settle(m.page, 1200)
  await m.page.locator('[data-thread="th-film-casa"]').first().click()
  await settle(m.page, 1500)
  await m.page.getByRole('button', { name: 'Who this was sent to' }).last().click().catch(() => {})
  await settle(m.page, 800)
  await shot(m.page, scene, 'sent-mail', {
    marks: marksOf({
      threadRow: await box(m.page, '[data-thread="th-film-casa"]'),
      message: await box(m.page, 'article.message.open'),
      details: await box(m.page, 'article.message.open dl.details'),
      recentActions: await box(m.page, '.recent-actions'),
      subject: await box(m.page, '[data-mail-pane] h1'),
    }),
    note: 'Mail → Sent at 15:06: "Re: Your proposal — an April start?" to Inês Duarte (Casa Verde Studio), Cc Ana Ferreira, 15:04, "Sent by the assistant".',
  })
  add({
    scene,
    name: 'sent-mail',
    kind: 'still',
    shows: 'Mail → Sent with the reply to Casa Verde Studio open: Cc Ana Ferreira, sent 15:04, marked "Sent by the assistant"',
    beat: 'Friday: the sent email (after the yes in the chat)',
    rects: ['threadRow', 'message', 'details', 'recentActions', 'subject'],
    notes: 'Clock 15:06 Friday. Account renamed to Sam’s fictional addresses (no Gmail/Fastmail on screen).',
  })
  if (m.errors.length) console.log('  page errors:', m.errors)
  await m.close()
}

// ── run ─────────────────────────────────────────────────────────────────

const only = process.argv[2]
try {
  if (!only || only === 'friday') await fridayScene()
  if (!only || only === 'private') await privateScene(add)
} finally {
  await closeBrowser()
  await done()
}
// The manifest covers both scenes; a partial run keeps the other scene's entries.
const path = join(SHOTS, 'friday.manifest.json')
const old = existsSync(path) ? JSON.parse(readFileSync(path, 'utf8')) : []
const ran = new Set(manifest.map((e) => e.scene))
// Each entry's rects as its sidecar has them: only names with a rect.
for (const e of manifest) {
  const side = e.kind === 'still' ? join(SHOTS, e.scene, `${e.name}.json`) : join(SHOTS, e.scene, e.name, 'index.json')
  if (!existsSync(side)) continue
  const meta = JSON.parse(readFileSync(side, 'utf8'))
  e.rects = Object.entries(meta.rects ?? {}).filter(([, v]) => v).map(([k]) => k)
  e.size = { width: meta.width, height: meta.height }
}
writeJson(path, [...old.filter((e) => !ran.has(e.scene)), ...manifest])
console.log(`manifest: ${path}`)
