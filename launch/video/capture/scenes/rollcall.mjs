// Roll call (storyboard section 2): seven apps, one real human action each,
// plus a clean still of each app's best frame. Monday morning, 7 Dec 2026,
// in Lisbon, in the Dusk theme, with the world staged by rollcall-stage.mjs
// (Sam Weatherby's mail, calendar, files, feed, money and screen time; no
// real brands).
//
//   node capture/scenes/rollcall.mjs              every scene
//   node capture/scenes/rollcall.mjs mail files   just those
//
// Writes public/shots/roll-*/ and public/shots/rollcall.manifest.json
// (entries for the scenes run are replaced; the rest are kept).

import { existsSync, readFileSync, writeFileSync, mkdirSync, rmSync } from 'node:fs'
import { join } from 'node:path'
import { SHOTS, DPR, settle, installHelpers, shot, sequence, rects, done, browser } from '../lib.mjs'
import { openStaged, closeRoll, OPEN_THREAD, LANTERN, NEWSLETTER } from './rollcall-stage.mjs'
import { lanternPng, sketches, newsletterHtml } from './rollcall-art.mjs'

const MANIFEST = join(SHOTS, 'rollcall.manifest.json')
const entries = []
const caveats = []

function add(entry) {
  entries.push({ beat: '2. Roll call', ...entry })
}

// ── Motion helpers ───────────────────────────────────────────────────────

const ease = (t) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2)
const lerp = (a, b, t) => a + (b - a) * t

/** Points from a to b over n steps, eased, with a slight arc like a hand. */
function glide(a, b, n, arc = 0.06) {
  const out = []
  const dx = b.x - a.x
  const dy = b.y - a.y
  for (let i = 1; i <= n; i++) {
    const t = ease(i / n)
    const bow = Math.sin(Math.PI * t) * arc
    out.push({ x: lerp(a.x, b.x, t) - dy * bow, y: lerp(a.y, b.y, t) + dx * bow })
  }
  return out
}

/** Per-step amounts that add up to `total`, eased in and out. */
function easedSteps(total, n) {
  const out = []
  let prev = 0
  for (let i = 1; i <= n; i++) {
    const v = total * ease(i / n)
    out.push(v - prev)
    prev = v
  }
  return out
}

/** Wait until the element's scrollTop stops moving (wheel scrolls can animate). */
async function scrollSettled(page, sel) {
  await page.evaluate(async (sel) => {
    const el = document.querySelector(sel)
    if (!el) return
    let last = -1
    for (let i = 0; i < 30; i++) {
      await new Promise((r) => requestAnimationFrame(() => r()))
      if (el.scrollTop === last) return
      last = el.scrollTop
    }
  }, sel)
}

async function box(page, sel) {
  const b = await page.locator(sel).first().boundingBox()
  if (!b) throw new Error(`no box for ${sel}`)
  return b
}
const center = (b, fx = 0.5, fy = 0.5) => ({ x: b.x + b.width * fx, y: b.y + b.height * fy })

async function clickBar(page, label) {
  await page.locator('nav[aria-label="Apps"] .barbtn', { has: page.locator('.barlabel', { hasText: new RegExp(`^${label}$`) }) }).click()
  await settle(page, 700)
}

function fresh(scene, name) {
  const dir = join(SHOTS, scene, name)
  if (existsSync(dir)) rmSync(dir, { recursive: true })
}

// ── roll-mail ────────────────────────────────────────────────────────────

async function rollMail() {
  const scene = 'roll-mail'
  const { page, errors, close } = await openStaged({ day: 'monday', section: 'mail' })
  await installHelpers(page)
  await settle(page, 1200)
  const list = '.thread-rows'
  const threadId = await page.evaluate(() => globalThis.__filmOpenThread)
  const row = `[data-thread="${threadId}"]`
  const marks = { list, row, header: '.pane-title' }

  await shot(page, scene, 'inbox', {
    marks,
    note: 'All inboxes, Monday 08:15, before the scroll. Same state as frame 0 of the open sequence.',
  })

  // Scroll a little, then open Marta's note about the sketches.
  fresh(scene, 'open')
  const lb = await box(page, list)
  let cur = { x: lb.x + lb.width * 0.62, y: lb.y + lb.height * 0.62 }
  const drift = glide({ x: cur.x + 40, y: cur.y + 30 }, cur, 8, 0)
  const wheel = easedSteps(240, 30)
  let path = []
  let downAt = -1
  const N = 72
  await page.mouse.move(drift[0].x, drift[0].y)
  await sequence(
    page,
    scene,
    'open',
    N,
    async (i) => {
      if (i < 8) {
        cur = drift[i]
        await page.mouse.move(cur.x, cur.y)
      } else if (i < 38) {
        await page.mouse.wheel(0, wheel[i - 8])
        await scrollSettled(page, list)
      } else if (i === 38) {
        const rb = await box(page, row)
        path = glide(cur, center(rb, 0.36, 0.52), 16)
      } else if (i > 38 && i <= 54) {
        cur = path[i - 39]
        await page.mouse.move(cur.x, cur.y)
      } else if (i === 56) {
        await page.mouse.down()
        downAt = i
        return { cursor: { ...cur, down: true } }
      } else if (i === 57) {
        await page.mouse.up()
        await page.waitForTimeout(250)
      } else if (i === 58) {
        await page.waitForSelector('article.message.open', { timeout: 5000 }).catch(() => {})
        await settle(page, 300)
      }
      return { cursor: { ...cur, down: false } }
    },
    {
      marks: { ...marks, thread: '[data-mail-pane] article.message.open', reply: 'div.actions button.btn:has-text("Reply")' },
      note: 'Frames 0-7 still; 8-37 the inbox scrolls 240 px by wheel; 39-54 the pointer travels to "The chapter four sketches"; 56 press, 57 release (click), 58+ the thread is open.',
    },
  )
  await page.mouse.move(cur.x + 200, cur.y + 400)
  // The list from its top for the still: a section heading, not a cut row.
  await page.evaluate(() => {
    const l = document.querySelector('.thread-rows')
    if (l) l.scrollTop = 0
  })
  await settle(page, 400)
  await shot(page, scene, 'thread', {
    marks: { thread: '[data-mail-pane] article.message.open', subject: 'h1:has-text("The chapter four sketches")', list },
    note: "The thread open: Marta Quintela (Tinta Press) on the chapter four sketches. Pointer moved away (no hover).",
  })
  add({ scene, name: 'inbox', kind: 'still', shows: 'All inboxes on a Monday morning: fictional clients, an editor, family, newsletters', rects: Object.keys(marks), notes: 'Clean list, nothing selected.' })
  add({ scene, name: 'open', kind: 'sequence', frames: N, shows: 'The inbox scrolls gently, the pointer goes to Marta\'s "The chapter four sketches" and clicks; the thread opens beside the list', rects: [...Object.keys(marks), 'thread', 'reply'], notes: 'Cursor track in index.json (press at frame 56, release 57). Draw a pointer in the film; headless has none.' })
  add({ scene, name: 'thread', kind: 'still', shows: 'Best frame: the open thread, a warm note from the editor about the harbour spread', rects: ['thread', 'subject', 'list'], notes: 'Push in on the message card.' })
  if (errors.length) caveats.push(`roll-mail page errors: ${errors.join(' | ')}`)
  await close()
}

// ── roll-calendar ────────────────────────────────────────────────────────

async function rollCalendar() {
  const scene = 'roll-calendar'
  const { page, errors, close } = await openStaged({
    day: 'monday',
    section: 'calendar',
    prefs: { 'jatayu.sidebar.folded': '["calendar"]' },
  })
  await installHelpers(page)
  await settle(page, 800)
  // Thursday's meeting with Ana (the film's big one), and the sketching
  // time Sam moves: a task with a block of time set aside for it.
  await page.evaluate(async () => {
    const { api } = await window.__jl.mod('/src/lib/api.ts')
    const { calendar } = await window.__jl.mod('/src/lib/calendar.svelte.ts')
    await api.createEvent('c-google-work', {
      title: 'Studio plans',
      description: 'Spring schedule, the new studio, and what comes after the book.',
      location: 'Ferreira Studio, Rua do Século 12',
      start: '2026-12-10T11:00:00Z',
      end: '2026-12-10T12:00:00Z',
      allDay: false,
      tz: 'Europe/Lisbon',
      attendees: [{ email: 'ana@ferreira.studio', name: 'Ana Ferreira', response: 'accepted' }],
      recurrence: null,
    })
    const task = await api.newTask({ projectId: null, parentId: null, status: null })
    task.title = 'Chapter four sketches'
    task.dueDate = '2026-12-11'
    await api.saveTask(task)
    window.__filmTask = task.id
    await calendar.refresh()
    await calendar.book({ subject: { type: 'task', id: task.id }, day: '2026-12-07', startMinutes: 15 * 60 + 30, minutes: 150, select: false })
    await calendar.refresh()
  })
  await settle(page, 800)
  const blockSel = '.slot.movable[title^="Chapter four sketches"]'
  await page.locator(blockSel).first().waitFor({ timeout: 5000 })
  const marks = { grid: '.cal .pane', block: blockSel }
  // Selected first, so the pane beside the grid shows its times before the
  // drag and the drop is seen to change them.
  await page.locator(blockSel).first().click()
  await page.mouse.move(1300, 870)
  await settle(page, 500)
  await shot(page, scene, 'week', { marks, note: 'Week of 7 Dec, Monday 08:15, before the drag. Sidebar folded; the sketching block on Monday 15:30-18:00 is selected, its times in the pane on the right.' })

  // Drag the block from Monday 15:30 to Wednesday 09:30 with real mouse events.
  fresh(scene, 'drag')
  const bb = await box(page, blockSel)
  const cols = await page.evaluate(() => [...document.querySelectorAll('.col')].map((c) => { const r = c.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height } }))
  const grab = { x: bb.x + bb.width * 0.5, y: bb.y + 18 }
  // Hour height from the grid: the block is 150 min tall.
  const hourPx = bb.height / 2.5
  const wed = cols[2]
  const target = { x: wed.x + wed.w * 0.5, y: grab.y - hourPx * 6 }
  let cur = { x: grab.x + 70, y: grab.y + 90 }
  const approach = glide(cur, grab, 12)
  const carry = glide(grab, target, 30, 0.04)
  const N = 66
  await page.mouse.move(cur.x, cur.y)
  await sequence(
    page,
    scene,
    'drag',
    N,
    async (i) => {
      if (i < 6) return { cursor: { ...cur, down: false } }
      if (i < 18) {
        cur = approach[i - 6]
        await page.mouse.move(cur.x, cur.y)
        return { cursor: { ...cur, down: false } }
      }
      if (i === 18 || i === 19) {
        if (i === 18) await page.mouse.down()
        return { cursor: { ...cur, down: true } }
      }
      if (i < 50) {
        cur = carry[i - 20]
        await page.mouse.move(cur.x, cur.y, { steps: 2 })
        return { cursor: { ...cur, down: true } }
      }
      if (i === 50) return { cursor: { ...cur, down: true } }
      if (i === 51) {
        await page.mouse.up()
        await page.waitForTimeout(200)
        return { cursor: { ...cur, down: false } }
      }
      if (i === 56) {
        cur = { x: cur.x + 60, y: cur.y + 70 }
        await page.mouse.move(cur.x, cur.y, { steps: 3 })
      }
      return { cursor: { ...cur, down: false } }
    },
    { marks: { ...marks, block: blockSel }, note: 'Frames 6-17 the pointer reaches the block; 18 press; 20-49 drag from Mon 15:30 to Wed 09:30 (snaps to 15 min); 51 release; 52+ the block sits on Wednesday morning.' },
  )
  await settle(page, 300)
  await page.mouse.move(1380, 860)
  await settle(page, 300)
  await shot(page, scene, 'moved', { marks: { grid: '.cal .pane', block: blockSel, detail: '.cal .side' }, note: 'After the drag: the sketching block on Wednesday 09:30-12:00.' })
  add({ scene, name: 'week', kind: 'still', shows: 'A freelancer\'s week: cover review, production meeting, lunch with Ana, Thursday\'s Studio plans with Ana, and a block for the chapter four sketches', rects: Object.keys(marks), notes: 'Calendar sidebar folded for width.' })
  add({ scene, name: 'drag', kind: 'sequence', frames: N, shows: 'The "Chapter four sketches" block is dragged from Monday afternoon to Wednesday morning', rects: ['grid', 'block'], notes: 'Real pointer events (press 18, release 51); the block is a time block for a task, which moves locally with no dialog. Rect "block" in index.json is its final place.' })
  add({ scene, name: 'moved', kind: 'still', shows: 'Best frame: the week after the move', rects: ['grid', 'block', 'detail'], notes: '' })
  if (errors.length) caveats.push(`roll-calendar page errors: ${errors.join(' | ')}`)
  await close()
}

// ── roll-notes ───────────────────────────────────────────────────────────

// TipTap JSON, by hand: the note bodies the meeting pipeline writes.
const T = {
  text: (text, marks) => ({ type: 'text', text, ...(marks ? { marks: marks.map((type) => ({ type })) } : {}) }),
  p: (...runs) => ({ type: 'paragraph', content: runs.map((r) => (typeof r === 'string' ? T.text(r) : r)) }),
  h: (text, level = 2) => ({ type: 'heading', attrs: { level }, content: [T.text(text)] }),
  li: (...blocks) => ({ type: 'listItem', content: blocks.map((b) => (typeof b === 'string' ? T.p(b) : b)) }),
  ul: (...items) => ({ type: 'bulletList', content: items }),
  b: (text) => T.text(text, ['bold']),
  i: (text) => T.text(text, ['italic']),
}

const MEETING = {
  title: 'Cover review',
  when: 'Monday 7 December 2026, 11:00\u201312:00 (Europe/Lisbon)',
  calendar: 'Tinta Press',
  organizer: 'Marta Quintela',
}

function details(spoke) {
  return T.ul(
    T.li(T.p(T.b('When:'), ` ${MEETING.when}`)),
    T.li(T.p(T.b('Calendar:'), ` ${MEETING.calendar}`)),
    T.li(T.p(T.b('Organizer:'), ` ${MEETING.organizer}`)),
    spoke ? T.li(T.p(T.b('Spoke:'), ' Sam Weatherby, Marta Quintela, Lena Hart')) : T.li(T.p(T.b('Invited:'), ' Marta Quintela, Lena Hart')),
  )
}

/** The draft the pipeline writes the moment the call ends (draft.rs). */
const DRAFT_BODY = {
  type: 'doc',
  content: [
    details(false),
    T.p(T.i('Writing the summary of this call. The transcript is below; this note fills in by itself when the summary is ready.')),
  ],
}

/** The same note, filled in: the starter template's topics and next steps. */
const SUMMARY_BODY = {
  type: 'doc',
  content: [
    details(true),
    T.h('The harbour spread'),
    T.ul(
      T.li('Everyone loved the dawn light across the boats; it stays as drawn.'),
      T.li(T.p('The lighthouse sits too close to the gutter.'), T.ul(T.li('Move it about 2 cm left so it clears the fold in print.'))),
      T.li(T.p(T.b('Decided:'), ' keep the three boats; drop the gulls on the right-hand page.')),
    ),
    T.h("The girl's scarf and the cover"),
    T.ul(
      T.li('Lena wants the scarf to be the one warm colour in every spread.'),
      T.li(T.p(T.b('Decided:'), ' the same ochre as the cover, wherever she appears.')),
      T.li(T.p(T.b('Open:'), ' whether the title sits over the sky or below the horizon.')),
    ),
    T.h('Schedule'),
    T.ul(
      T.li('Chapter four pencils to Marta by Fri 11 Dec.'),
      T.li('Colour for chapters four and five in January; files to the printer on 5 Feb.'),
      T.li(T.p(T.b('Open:'), ' Lena may add a short scene at the lighthouse door; she will say by Wednesday.')),
    ),
    T.h('Next steps'),
    T.ul(
      T.li(T.p(T.b('Sam:'), ' Move the lighthouse left on the harbour spread, by Fri 11 Dec')),
      T.li(T.p(T.b('Sam:'), ' Send the chapter four pencils to Marta, by Fri 11 Dec')),
      T.li(T.p(T.b('Marta:'), ' Send two layouts for the cover title, this week')),
      T.li(T.p(T.b('Lena:'), ' Decide on the lighthouse-door scene, by Wed 9 Dec')),
    ),
  ],
}

const TRANSCRIPT = [
  [0, 1, 'Shall we start with the harbour spread? We all loved it.'],
  [6200, 2, 'The light on the boats is exactly what I had in my head when I wrote it.'],
  [14100, 0, "Thank you. I wasn't sure about the lighthouse, it feels crowded on the right."],
  [22800, 1, "It's close to the gutter. Two centimetres to the left and it clears the fold."],
  [31000, 0, "Easy. I'll move it this week."],
  [35400, 2, 'And the scarf, could it be the ochre from the cover, every time she appears?'],
  [43900, 0, 'Yes, I love that. It makes her easy to find on every page.'],
  [50200, 1, "Lovely. Pencils for chapter four by Friday, then? I'll send two title layouts."],
]

async function rollNotes() {
  const scene = 'roll-notes'
  // Just after the 11:00 cover review with Marta and Lena.
  const { page, errors, close } = await openStaged({ day: '2026-12-07T12:03:00Z', section: 'notes' })
  await installHelpers(page)
  await settle(page, 800)
  const noteId = await page.evaluate(
    async ({ m, draft, transcript }) => {
      const { api } = await window.__jl.mod('/src/lib/api.ts')
      const { notes } = await window.__jl.mod('/src/lib/notes.svelte.ts')
      const { meetings } = await window.__jl.mod('/src/lib/meetings.svelte.ts')
      const ended = '2026-12-07T12:00:40Z'
      const note = await api.newNote(null)
      Object.assign(note, { title: m.title, body: draft, tags: ['meeting'], origin: 'meeting', createdAt: ended, updatedAt: ended })
      await api.saveNote(note, null)
      // The call's recording, still being summarised into that note.
      const event = {
        calendarId: 'c-work',
        uid: 'ev-cover-review@example.com',
        title: m.title,
        start: '2026-12-07T11:00:00Z',
        end: '2026-12-07T12:00:00Z',
        tz: 'Europe/Lisbon',
        organizer: 'marta@tintapress.pt',
        attendees: ['marta@tintapress.pt', 'lena@lenahart.com'],
        joinUrl: '',
        calendarName: m.calendar,
      }
      const rec = {
        id: 'rec-cover-review',
        event,
        title: m.title,
        startedAt: '2026-12-07T11:00:20Z',
        endedAt: ended,
        stage: { type: 'summarising' },
        templateId: 'tpl-default',
        automatic: false,
        chunks: [],
        partial: [],
        noteId: note.id,
        updatedAt: ended,
      }
      const fm = globalThis.__filmMeetings
      fm.setRecordings([rec, ...fm.recordings()])
      const speakers = [
        { key: 0, label: 'Sam Weatherby', how: { type: 'owner' } },
        { key: 1, label: 'Marta Quintela', email: 'marta@tintapress.pt', how: { type: 'matched', score: 0.93 } },
        { key: 2, label: 'Lena Hart', email: 'lena@lenahart.com', how: { type: 'matched', score: 0.9 } },
      ]
      fm.setTranscript(note.id, {
        id: 'tr-cover-review',
        noteId: note.id,
        recordingId: rec.id,
        language: 'en',
        backend: 'local',
        speakers,
        segments: transcript.map(([at, speaker, text], i) => ({ startMs: at, endMs: (transcript[i + 1]?.[0] ?? at + 6000) - 100, speaker, text })),
        createdAt: ended,
        updatedAt: ended,
      })
      await meetings.refreshRecordings()
      await notes.refresh?.()
      await notes.openNote(note.id)
      return note.id
    },
    { m: MEETING, draft: DRAFT_BODY, transcript: TRANSCRIPT },
  )
  await settle(page, 900)
  await page.mouse.move(1430, 890)
  const marks = { note: '.shell-stage', body: '.shell-stage .ProseMirror', status: '.draft', recording: 'button.card.open:has-text("Cover review")' }
  await shot(page, scene, 'draft', { marks, note: 'The note the call left behind at 12:00: details, "Writing the summary of this call…", the transcript below; "Writing the summary…" above it.' })

  // The summary arrives in one write, then the reader scrolls down it.
  fresh(scene, 'fill')
  const N = 66
  const SWAP = 18
  const wheel = easedSteps(330, 36)
  let cur = { x: 1010, y: 560 }
  await page.mouse.move(cur.x, cur.y)
  await sequence(
    page,
    scene,
    'fill',
    N,
    async (i) => {
      if (i === SWAP) {
        await page.evaluate(
          async ({ id, body }) => {
            const { api } = await window.__jl.mod('/src/lib/api.ts')
            const { meetings } = await window.__jl.mod('/src/lib/meetings.svelte.ts')
            const { mockRaiseChange } = await window.__jl.mod('/src/lib/mock-jobs.ts')
            const fm = globalThis.__filmMeetings
            fm.setRecordings(fm.recordings().map((r) => (r.id === 'rec-cover-review' ? { ...r, stage: { type: 'done' }, updatedAt: '2026-12-07T12:03:00Z' } : r)))
            const note = await api.note(id)
            await api.saveNote({ ...note, body, updatedAt: '2026-12-07T12:03:00Z' }, null)
            mockRaiseChange({ kind: 'note', op: 'updated', id, origin: 'capture' })
            await meetings.refreshRecordings()
          },
          { id: noteId, body: SUMMARY_BODY },
        )
        await page.waitForTimeout(400)
      }
      if (i >= 28 && i < 64) {
        await page.mouse.wheel(0, wheel[i - 28])
        await page.waitForTimeout(40)
      }
      return { cursor: { ...cur, down: false } }
    },
    { marks: { note: '.shell-stage' }, note: `Frames 0-${SWAP - 1}: the draft, "Writing the summary…"; frame ${SWAP}: the summary lands in one write (as the real pipeline does, no word-by-word typing); ${28}-63 the note scrolls down to the next steps.` },
  )
  await page.evaluate(() => { const s = [...document.querySelectorAll('*')].find((e) => e.scrollTop > 0 && e.closest('.shell-stage')); if (s) s.scrollTop = 0 })
  await settle(page, 400)
  await shot(page, scene, 'summary', { marks: { note: '.shell-stage', body: '.shell-stage .ProseMirror' }, note: 'Best frame: the filled-in meeting note, top of the note.' })
  add({ scene, name: 'draft', kind: 'still', shows: 'A meeting note just after the call: the details, and the line saying the summary is being written', rects: Object.keys(marks), notes: 'Real draft wording (draft.rs MARKER). The recording card in the list says the summary is being written.' })
  add({ scene, name: 'fill', kind: 'sequence', frames: N, shows: 'The draft fills in: the summary arrives with topics, decisions and next steps, and the note scrolls down', rects: ['note'], notes: `Swap at frame ${SWAP} (one write, no streaming). A cross-fade over 4-6 frames in the edit is honest; a typing effect is not.` })
  add({ scene, name: 'summary', kind: 'still', shows: 'Best frame: the finished note for the cover review with Marta and Lena', rects: ['note', 'body'], notes: '' })
  if (errors.length) caveats.push(`roll-notes page errors: ${errors.join(' | ')}`)
  await close()
}

// ── roll-podcast ─────────────────────────────────────────────────────────

let lanternArt = null
async function lantern() {
  if (lanternArt) return lanternArt
  const b = await browser()
  lanternArt = await lanternPng(b, 800)
  mkdirSync(join(SHOTS, 'roll-podcast'), { recursive: true })
  writeFileSync(join(SHOTS, 'roll-podcast', 'lantern-artwork.png'), lanternArt.png)
  return lanternArt
}

const START_MS = 12 * 60_000 + 40_000

async function rollPodcast() {
  const scene = 'roll-podcast'
  const art = await lantern()
  const { page, errors, close } = await openStaged({ day: 'monday', section: 'feed', stage: { lantern: art.dataUrl } })
  await installHelpers(page)
  await settle(page, 900)
  await page.locator('button.filter', { hasText: 'Podcasts' }).click()
  await settle(page, 500)
  await page.locator('button.side-row', { hasText: LANTERN.show }).first().click()
  await settle(page, 500)
  await page.locator(`text=${LANTERN.episode}`).first().click()
  await settle(page, 900)
  await page.mouse.move(1430, 890)
  await settle(page, 200)
  await shot(page, scene, 'episode', {
    marks: { artwork: 'article.story img', play: 'button.btn.btn-primary:has-text("Play")', list: '.shell-stage' },
    note: 'Feed → Podcasts → Lantern: the episode "Seneca and the shortness of life", show artwork, before play.',
  })
  // Play it with a real click, 12:40 in, then open the player.
  await page.evaluate(async (start) => {
    const { player } = await window.__jl.mod('/src/lib/player.svelte.ts')
    window.__filmStart = start
    void player
  }, START_MS)
  await page.locator('button.btn.btn-primary', { hasText: 'Play' }).first().click()
  await page.waitForFunction(async () => {
    const { player } = await window.__jl.mod('/src/lib/player.svelte.ts')
    return player.playing && player.durationMs > 0
  }, null, { timeout: 8000 })
  // The mock's audio is a silent stand-in (capped at 20 min) and a frame
  // here takes longer than a frame of film, so once the player is open the
  // element is held and the player's own state is driven at film speed:
  // playing, where Sam had got to, and the episode's own length.
  await page.locator('button[aria-label="Up Next and the picture"]').click()
  await settle(page, 900)
  await page.evaluate(async ({ start, dur }) => {
    const { player } = await window.__jl.mod('/src/lib/player.svelte.ts')
    player.durationMs = dur
    const el = document.querySelector('audio, video')
    if (el) {
      el.pause()
      el.currentTime = start / 1000
    }
    await new Promise((r) => setTimeout(r, 500))
  }, { start: START_MS, dur: LANTERN.durationMs })
  // What the rest of the app knows of where it is (Up Next, the Feed row).
  const report = async (ms) =>
    page.evaluate(async ({ ms, dur }) => {
      const { upnext } = await window.__jl.mod('/src/lib/upnext.svelte.ts')
      await upnext.report({ what: { type: 'story', id: 'st-17' }, mode: 'listen', positionMs: ms, durationMs: dur, heard: null })
    }, { ms, dur: LANTERN.durationMs })
  await report(START_MS)
  const setAt = async (ms) =>
    page.evaluate(async ({ ms, dur }) => {
      const { player } = await window.__jl.mod('/src/lib/player.svelte.ts')
      player.positionMs = ms
      player.durationMs = dur
      player.playing = true
      player.buffering = false
    }, { ms, dur: LANTERN.durationMs })
  await setAt(START_MS)
  await page.mouse.move(1180, 860)
  await settle(page, 300)
  await setAt(START_MS)
  const pmarks = { panel: 'aside.panel[aria-label="Player"]', artwork: 'aside.panel[aria-label="Player"] img', seek: 'input.seek', queue: 'section.queue', pill: 'button[aria-label="Up Next and the picture"]' }
  await shot(page, scene, 'playing', { marks: pmarks, note: 'Lantern playing, 12:40 of 41:12, the player opened out: artwork, scrubber, Up Next.' })

  // The scrubber: playing at film speed, then dragged forward, then playing on.
  fresh(scene, 'scrub')
  const sb = await box(page, 'input.seek')
  const thumbX = (ms) => sb.x + 9 + (sb.width - 18) * (ms / LANTERN.durationMs)
  const sy = sb.y + sb.height / 2
  const TO_MS = 18 * 60_000 + 20_000
  let cur = { x: 1180, y: 860 }
  const toThumb = glide(cur, { x: thumbX(START_MS + 600), y: sy }, 9)
  const drag = glide({ x: thumbX(START_MS + 600), y: sy }, { x: thumbX(TO_MS), y: sy }, 20, 0)
  let at = START_MS
  const N = 72
  await sequence(
    page,
    scene,
    'scrub',
    N,
    async (i) => {
      const tick = async () => {
        at += 1000 / 30
        await setAt(Math.round(at))
      }
      if (i < 17) {
        await tick()
        return { cursor: { ...cur, down: false } }
      }
      if (i < 26) {
        await tick()
        cur = toThumb[i - 17]
        await page.mouse.move(cur.x, cur.y)
        return { cursor: { ...cur, down: false } }
      }
      if (i === 26) {
        await page.mouse.down()
        return { cursor: { ...cur, down: true } }
      }
      if (i < 47) {
        cur = drag[i - 27]
        await page.mouse.move(cur.x, cur.y)
        return { cursor: { ...cur, down: true } }
      }
      if (i === 47) {
        await page.mouse.up()
        await page.waitForTimeout(150)
        at = await page.evaluate(async () => (await window.__jl.mod('/src/lib/player.svelte.ts')).player.positionMs)
        await setAt(at)
        await report(at)
        return { cursor: { ...cur, down: false } }
      }
      await tick()
      if (i === 54) {
        // Out along the scrubber and off the panel, clear of the speed chips.
        await page.mouse.move(sb.x - 40, sy, { steps: 3 })
        cur = { x: sb.x - 230, y: sy + 330 }
        await page.mouse.move(cur.x, cur.y, { steps: 2 })
      }
      return { cursor: { ...cur, down: false } }
    },
    { marks: pmarks, note: `Playing from 12:40 at film speed (frames 0-25), pointer to the scrubber (17-25), press 26, drag forward to ~18:20 (27-46), release 47, playing on from there (48-71). Episode length 41:12 (as in the media group's Monday beat, which resumes at 18:40).` },
  )
  await page.mouse.move(1180, 870)
  await setAt(at)
  await settle(page, 300)
  await setAt(at)
  await shot(page, scene, 'player', { marks: pmarks, note: 'Best frame: Lantern playing at about 18:20 of 41:12, the player opened out.' })
  add({ scene, name: 'episode', kind: 'still', shows: 'Feed, Podcasts: Lantern by Clara Mendes, "Seneca and the shortness of life", with the show artwork', rects: ['artwork', 'play', 'list'], notes: 'Artwork: public/shots/roll-podcast/lantern-artwork.png (the media group\'s drawing).' })
  add({ scene, name: 'playing', kind: 'still', shows: 'Lantern playing, the player opened out over Feed: artwork, scrubber at 12:40 of 41:12, Up Next', rects: Object.keys(pmarks), notes: '' })
  add({ scene, name: 'scrub', kind: 'sequence', frames: N, shows: 'Lantern plays; the pointer drags the scrubber forward from 12:40 to about 18:20 and it plays on', rects: Object.keys(pmarks), notes: 'Time readout advances at film speed outside the drag. Audio is silent in the mock: lay Clara\'s voice in the edit.' })
  add({ scene, name: 'player', kind: 'still', shows: 'Best frame: Lantern playing at about 18:20, player opened out', rects: Object.keys(pmarks), notes: '' })
  if (errors.length) caveats.push(`roll-podcast page errors: ${errors.join(' | ')}`)
  await close()
}

// ── roll-read ────────────────────────────────────────────────────────────

async function rollRead() {
  const scene = 'roll-read'
  // The book: the Hound in the reader, scrolled like a page being read.
  {
    const { page, errors, close } = await openStaged({ day: 'monday', section: 'library', prefs: { 'jatayu.sidebar.folded': '["library"]' } })
    await installHelpers(page)
    await settle(page, 800)
    await page.evaluate(async () => {
      const { api } = await window.__jl.mod('/src/lib/api.ts')
      const { reader } = await window.__jl.mod('/src/lib/reader.svelte.ts')
      const { files: found } = await api.listFiles({ text: 'Hound', kinds: ['document'] })
      await reader.openFile(found[0].id)
    })
    await settle(page, 1200)
    if (await page.locator('button[aria-label="Contents"][aria-pressed="true"]').count()) {
      await page.locator('button[aria-label="Contents"]').click()
      await settle(page, 500)
    }
    // Chapter I at the top of the column.
    await page.evaluate(() => {
      const flow = document.querySelector('.flow')
      const h = [...flow.querySelectorAll('h1, h2, h3')].find((e) => /Chapter I\./.test(e.textContent))
      if (h) flow.scrollTop += h.getBoundingClientRect().top - flow.getBoundingClientRect().top - 48
    })
    await page.mouse.move(1380, 860)
    await settle(page, 500)
    const marks = { reader: '.flow', title: '.pane-title' }
    await shot(page, scene, 'book', { marks, note: 'The Hound of the Baskervilles in the reader (opened from the Library), Chapter I at the top. Library sidebar folded, contents closed.' })
    fresh(scene, 'book-scroll')
    const fb = await box(page, '.flow')
    const cur = { x: fb.x + fb.width * 0.82, y: fb.y + fb.height * 0.55 }
    await page.mouse.move(cur.x, cur.y)
    const wheel = easedSteps(560, 44)
    const N = 54
    await sequence(
      page,
      scene,
      'book-scroll',
      N,
      async (i) => {
        if (i >= 5 && i < 49) {
          await page.mouse.wheel(0, wheel[i - 5])
          await scrollSettled(page, '.flow')
        }
        return { cursor: { ...cur, down: false } }
      },
      { marks, note: 'Frames 5-48: the column scrolls 560 px by wheel (smooth, eased). The reader is one scrolling column; there is no page curl.' },
    )
    add({ scene, name: 'book', kind: 'still', shows: 'The Hound of the Baskervilles open in the reader, Chapter I', rects: Object.keys(marks), notes: '' })
    add({ scene, name: 'book-scroll', kind: 'sequence', frames: N, shows: 'The novel scrolls smoothly under the reader\'s hand', rects: Object.keys(marks), notes: 'Pointer rests over the column (wheel scrolling).' })
    if (errors.length) caveats.push(`roll-read (book) page errors: ${errors.join(' | ')}`)
    await close()
  }
  // The newsletter: Feed, Newsletters, The Margin's latest issue opens.
  {
    const { page, errors, close } = await openStaged({ day: 'monday', section: 'feed', stage: { letterHtml: newsletterHtml } })
    await installHelpers(page)
    await settle(page, 800)
    await page.locator('button.filter', { hasText: 'Newsletters' }).click()
    await settle(page, 700)
    const item = page.locator(`text=${NEWSLETTER.title}`).first()
    await item.waitFor({ timeout: 5000 })
    await page.mouse.move(1380, 860)
    await settle(page, 300)
    await shot(page, scene, 'newsletters', { marks: { list: '.shell-stage' }, note: 'Feed → Newsletters: The Margin, Lisbon Letter, Small Print (all fictional), before one is opened.' })
    fresh(scene, 'letter-open')
    const ib = await item.boundingBox()
    let cur = { x: ib.x + ib.width * 0.6, y: ib.y + 330 }
    const path = glide(cur, { x: ib.x + ib.width * 0.42, y: ib.y + ib.height * 0.5 }, 16)
    const wheel = easedSteps(260, 24)
    const N = 66
    await page.mouse.move(cur.x, cur.y)
    await sequence(
      page,
      scene,
      'letter-open',
      N,
      async (i) => {
        if (i >= 4 && i < 20) {
          cur = path[i - 4]
          await page.mouse.move(cur.x, cur.y)
        } else if (i === 21) {
          await page.mouse.down()
          return { cursor: { ...cur, down: true } }
        } else if (i === 22) {
          await page.mouse.up()
          await page.waitForSelector('text=Last January I made a promise', { timeout: 5000 }).catch(() => {})
          await settle(page, 300)
        } else if (i === 32) {
          cur = { x: 1110, y: 620 }
          await page.mouse.move(cur.x, cur.y, { steps: 4 })
        } else if (i >= 38 && i < 62) {
          await page.mouse.wheel(0, wheel[i - 38])
          await page.waitForTimeout(40)
        }
        return { cursor: { ...cur, down: false } }
      },
      { marks: { list: '.shell-stage' }, note: 'Frames 4-19 pointer to "Drawing the same tree for a year"; 21 press, 22 release: the issue opens (drawing at the top); 38-61 the issue scrolls a little.' },
    )
    await page.evaluate(() => { for (const e of document.querySelectorAll('*')) if (e.scrollTop > 0 && e.closest('.shell-stage')) e.scrollTop = 0 })
    await page.mouse.move(1380, 880)
    await settle(page, 400)
    await shot(page, scene, 'letter', { marks: { list: '.shell-stage', story: 'article.story', body: 'article.story iframe' }, note: "Best frame: The Margin's issue open, Odile Brandt's cork-oak drawing at the top." })
    add({ scene, name: 'newsletters', kind: 'still', shows: 'Feed, Newsletters: fictional letters found in Mail', rects: ['list'], notes: '' })
    add({ scene, name: 'letter-open', kind: 'sequence', frames: N, shows: 'A newsletter opens in Feed: The Margin, "Drawing the same tree for a year", with a pencil drawing', rects: ['list'], notes: 'Press 21, release 22.' })
    add({ scene, name: 'letter', kind: 'still', shows: 'Best frame: the newsletter issue open in Feed', rects: ['list', 'story', 'body'], notes: '' })
    if (errors.length) caveats.push(`roll-read (letter) page errors: ${errors.join(' | ')}`)
    await close()
  }
}

// ── roll-life ────────────────────────────────────────────────────────────

async function rollLife() {
  const scene = 'roll-life'
  // Health: last week's sleep.
  {
    const { page, errors, close } = await openStaged({ day: 'monday', section: 'health' })
    await installHelpers(page)
    await settle(page, 900)
    await page.locator('.side-row, button', { hasText: /^\s*Sleep\s*$/ }).first().click()
    await settle(page, 900)
    await page.mouse.move(1430, 890)
    await settle(page, 200)
    await shot(page, scene, 'health', { marks: { pane: '.shell-stage', nights: 'section[aria-labelledby="hs-nights"]', lastNight: 'section[aria-labelledby="hs-night"]' }, note: 'Health → Sleep, the last seven nights and last night hour by hour.' })
    add({ scene, name: 'health', kind: 'still', shows: 'Health: a week of sleep, and last night by stage', rects: ['pane', 'nights', 'lastNight'], notes: 'Conditions are emptied in the staged world (the mock persona\'s diagnoses are not Sam\'s).' })
    if (errors.length) caveats.push(`roll-life (health) page errors: ${errors.join(' | ')}`)
    await close()
  }
  // Money: the month at a glance, in euros.
  {
    const { page, errors, close } = await openStaged({ day: 'monday', section: 'money' })
    await installHelpers(page)
    await settle(page, 900)
    await page.mouse.move(1430, 890)
    await settle(page, 200)
    await shot(page, scene, 'money', { marks: { pane: '.shell-stage', upcoming: 'section[aria-labelledby="ov-upcoming"]', budgets: 'section[aria-labelledby="ov-budgets"]', attention: 'section[aria-labelledby="ov-attention"]' }, note: 'Money → Overview, December 2026: net worth, in and out, coming up. Euros; Caixa Tejo and Tejo Card are fictional banks; merchants are fictional.' })
    await page.locator('.side-row, button', { hasText: /^\s*Budget\s*$/ }).first().click()
    await settle(page, 800)
    await page.mouse.move(1430, 890)
    await shot(page, scene, 'money-budget', { marks: { pane: '.shell-stage' }, note: 'Money → Budget, December 2026 (alternative glance).' })
    add({ scene, name: 'money', kind: 'still', shows: 'Money: the month at a glance in euros, what is coming up', rects: ['pane', 'upcoming', 'budgets', 'attention'], notes: '' })
    add({ scene, name: 'money-budget', kind: 'still', shows: 'Money: the budget by category (alternative)', rects: ['pane'], notes: '' })
    if (errors.length) caveats.push(`roll-life (money) page errors: ${errors.join(' | ')}`)
    await close()
  }
  // Screen time: last week (the week the Sunday brief says ran high).
  {
    const { page, errors, close } = await openStaged({ day: 'monday', section: 'screentime' })
    await installHelpers(page)
    await settle(page, 900)
    await page.locator('button', { hasText: /^\s*Week\s*$/ }).first().click()
    await settle(page, 600)
    await page.locator('button[aria-label="The one before"]').first().click()
    await settle(page, 900)
    await page.mouse.move(1430, 890)
    await settle(page, 200)
    await shot(page, scene, 'screentime', { marks: { pane: '.shell-stage', byDay: 'section[aria-labelledby="st-when"]', byCategory: 'section[aria-labelledby="st-cats"]', topApps: 'section[aria-labelledby="st-top"]' }, note: 'Screen time → Summary, last week (30 Nov - 6 Dec), all devices: an illustrator\'s apps and sites (fictional names).' })
    add({ scene, name: 'screentime', kind: 'still', shows: 'Screen time: last week by day, by category, and the top apps and sites', rects: ['pane', 'byDay', 'byCategory', 'topApps'], notes: 'Last week, matching the Sunday brief ("screen time ran high last week").' })
    if (errors.length) caveats.push(`roll-life (screen time) page errors: ${errors.join(' | ')}`)
    await close()
  }
}

// ── roll-files ───────────────────────────────────────────────────────────

const PROJECT = 'Lighthouse book'

function projectFiles() {
  // Dated back from Monday 7 Dec: the newest work first in the grid.
  const day = (d, h, m = 0) => `2026-${d < 7 ? '12' : '11'}-${String(d < 7 ? d : d).padStart(2, '0')}T${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:00Z`
  const when = {
    'Ch 4 — harbour.png': day(4, 17, 20),
    'Ch 4 — lighthouse.png': day(4, 15, 5),
    'Ch 4 — boats.png': day(3, 11, 40),
    'Ch 3 — final.png': day(3, 9, 10),
    'Cover, rough 2.png': day(2, 16, 30),
    'Palette.png': day(2, 10, 15),
  }
  // Under a megabyte, so a tile draws the picture itself (FileThumb's SMALL_ORIGINAL).
  const kb = { 'Ch 4 — harbour.png': 912, 'Ch 4 — lighthouse.png': 804, 'Ch 4 — boats.png': 768, 'Ch 3 — final.png': 986, 'Cover, rough 2.png': 742, 'Palette.png': 418 }
  return [
    ...sketches.map((s) => ({ name: s.name, svg: s.svg, w: s.w, h: s.h, dir: PROJECT, size: kb[s.name] * 1000, at: when[s.name] })),
    {
      name: 'Author call.md',
      dir: PROJECT,
      size: 2_610,
      at: day(1, 12, 30),
      text: '# Notes from the author call\n\n- The girl is braver in chapter four than she knows.\n- Lena wants the lighthouse to feel like a person.\n- Keep the sea quiet until the storm in chapter six.\n',
    },
    {
      name: 'Schedule.md',
      dir: PROJECT,
      size: 1_840,
      at: '2026-11-30T09:00:00Z',
      text: "# The Keeper's Daughter — schedule\n\n- Chapter 3: colour, done\n- **Chapter 4: pencils to Marta by Fri 11 Dec**\n- Chapter 5: roughs by Fri 18 Dec\n- Cover: final by 15 Jan\n- Files to the printer: 5 Feb\n",
    },
    { name: 'Manuscript.pdf', dir: PROJECT, size: 1_284_000, at: '2026-11-26T10:00:00Z' },
    { name: 'Contract.pdf', dir: PROJECT, size: 412_000, at: '2026-11-18T16:00:00Z' },
  ]
}

async function rollFiles() {
  const scene = 'roll-files'
  const { page, errors, close } = await openStaged({ day: 'monday', section: 'files' })
  await installHelpers(page)
  await settle(page, 800)
  await page.evaluate(async (list) => {
    globalThis.__filmFiles.add(list)
    const { files } = await window.__jl.mod('/src/lib/files.svelte.ts')
    await files.reload()
  }, projectFiles())
  await settle(page, 900)
  const folder = `.folder:has(.name:text-is("${PROJECT}"))`
  await page.locator(folder).first().waitFor({ timeout: 5000 })
  const marks = { folder, grid: '.shell-stage' }
  await shot(page, scene, 'root', { marks, note: 'Files at the root, Monday 08:15: the project folder among the others.' })

  fresh(scene, 'open')
  const fb = await box(page, folder)
  let cur = { x: fb.x + 90, y: fb.y + 330 }
  const path = glide(cur, center(fb, 0.42, 0.55), 18)
  const N = 54
  await page.mouse.move(cur.x, cur.y)
  await sequence(
    page,
    scene,
    'open',
    N,
    async (i) => {
      if (i < 6) return { cursor: { ...cur, down: false } }
      if (i < 24) {
        cur = path[i - 6]
        await page.mouse.move(cur.x, cur.y)
        return { cursor: { ...cur, down: false } }
      }
      if (i === 26) {
        await page.mouse.down()
        return { cursor: { ...cur, down: true } }
      }
      if (i === 27) {
        await page.mouse.up()
        await page.waitForSelector('.tile', { timeout: 5000 }).catch(() => {})
        await settle(page, 250)
      }
      if (i === 34) {
        cur = { x: cur.x + 30, y: cur.y + 380 }
        await page.mouse.move(cur.x, cur.y, { steps: 4 })
      }
      return { cursor: { ...cur, down: false } }
    },
    { marks: { grid: '.shell-stage', first: '.tile' }, note: "Frames 6-23 the pointer goes to the project folder; 26 press, 27 release (a single click opens a folder); 28+ the folder's sketches, colour work and documents." },
  )
  await page.mouse.move(1430, 890)
  await settle(page, 600)
  await shot(page, scene, 'folder', { marks: { grid: '.shell-stage', first: '.tile', cover: '.tile:has-text("Cover, rough 2")', colour: '.tile:has-text("Ch 3 — final")' }, note: "Inside 'Lighthouse book' (the picture book The Keeper's Daughter): pencil sketches, a coloured spread, the cover rough, the palette, notes, the manuscript and contract." })
  add({ scene, name: 'root', kind: 'still', shows: 'Files at the root: Sam\'s folders, the picture-book project among them', rects: Object.keys(marks), notes: '' })
  add({ scene, name: 'open', kind: 'sequence', frames: N, shows: "A single click opens the 'Lighthouse book' folder, revealing the illustration project's files", rects: ['grid', 'first'], notes: 'Press 26, release 27. Sketches are drawn for the film (rollcall-art.mjs).' })
  add({ scene, name: 'folder', kind: 'still', shows: "Best frame: the open project folder, thumbnails of the sketches and colour work", rects: ['grid', 'first', 'cover', 'colour'], notes: 'Push in on the thumbnails.' })
  if (errors.length) caveats.push(`roll-files page errors: ${errors.join(' | ')}`)
  await close()
}

// ── Runner ───────────────────────────────────────────────────────────────

const SCENES = {
  mail: rollMail,
  calendar: rollCalendar,
  files: rollFiles,
  notes: rollNotes,
  podcast: rollPodcast,
  read: rollRead,
  life: rollLife,
}

const want = process.argv.slice(2)
const run = want.length ? want : Object.keys(SCENES)
for (const name of run) {
  const t0 = Date.now()
  try {
    await SCENES[name]()
    console.log(`${name}: ${Math.round((Date.now() - t0) / 1000)} s`)
  } catch (e) {
    console.error(`${name} failed:`, e)
    caveats.push(`${name} failed: ${e.message}`)
  }
}
await closeRoll()
await done()

// Merge into the manifest: replace this run's scenes, keep the others.
const ran = new Set(run.map((n) => `roll-${n}`))
const old = existsSync(MANIFEST) ? JSON.parse(readFileSync(MANIFEST, 'utf8')) : []
const merged = [...old.filter((e) => !ran.has(e.scene)), ...entries]
const order = ['roll-mail', 'roll-calendar', 'roll-notes', 'roll-files', 'roll-podcast', 'roll-read', 'roll-life']
merged.sort((a, b) => order.indexOf(a.scene) - order.indexOf(b.scene))
mkdirSync(SHOTS, { recursive: true })
writeFileSync(MANIFEST, JSON.stringify(merged, null, 2))
if (caveats.length) console.log('caveats:\n' + caveats.join('\n'))
