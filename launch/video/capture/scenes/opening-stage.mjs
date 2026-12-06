// Staging for the opening group, run in the page through the app's own
// modules (exact-URL imports, see lib.mjs installHelpers).
//
// The mock backend seeds a team job's calendar, a move-house task list and a
// dozen dream proposals relative to "now"; none of that is Sam's week. So the
// reads the screens make are narrowed to what this script wrote through the
// real mock commands (createEvent, newTask/saveTask, newBlock/saveBlock), and
// the briefs are the film's. Nothing in ui/ changes; reload and it is gone.

/** Every page this group opens starts from the same quiet state. */
export function prefsInit(extra = {}) {
  return `(() => {
    try {
      const set = ${JSON.stringify(extra)};
      for (const [k, v] of Object.entries(set)) localStorage.setItem(k, v);
    } catch {}
  })()`
}

/** Every card the Overview introduces once, so none is pushed on top of ours. */
export const INTRODUCED = [
  'whatsGoingOn',
  'karma',
  'todayEvents',
  'todayTasks',
  'importantMail',
  'mailFollowUps',
  'snoozedMail',
  'readingNow',
  'watchingNow',
  'playingNow',
  'brief',
  'priorities',
  'growth',
]

export function layoutPrefs(widgets) {
  return {
    'jatayu.overview.layout': JSON.stringify(
      widgets.map(([type, size], i) => ({ id: `${type}:1`, type, size, subject: null, days: null })),
    ),
    'jatayu.overview.introduced': JSON.stringify(INTRODUCED),
    'jatayu.overview.page': 'home',
  }
}

/**
 * Narrow the backend to the film's records and write them.
 * data: { events: [...], tasks: [...], briefs: [{ id, routineId, at, brief }], glance,
 *         areas: [{ id, ...fields }] (changes to the mock's own areas) }
 */
export async function stage(page, data) {
  return page.evaluate(async ({ events = [], tasks = [], briefs = [], glance = null, weather = null, areas = [] }) => {
    const mod = window.__jl.mod
    const { api } = await mod('/src/lib/api.ts')
    const { mockBriefRun } = await mod('/src/lib/mock-brief.ts')
    const film = (window.__film ??= {
      events: new Set(),
      tasks: new Set(),
      blocks: new Set(),
      ids: {},
      briefs: [],
      glance: {},
    })
    if (!film.patched) {
      film.patched = true
      const o = { ...api }
      film.orig = o
      api.proposals = async () => []
      api.unseenProposals = async () => 0
      api.unseenRuns = async () => 0
      api.unseenJobs = async () => 0
      api.memories = async () => (await o.memories()).filter((m) => m.origin !== 'inferred')
      api.events = async (q) => (await o.events(q)).filter((e) => film.events.has(e.id))
      api.blocks = async (q) => (await o.blocks(q)).filter((b) => film.blocks.has(b.id))
      api.tasks = async (q) => (await o.tasks(q)).filter((t) => film.tasks.has(t.id))
      api.briefs = async () => film.briefs
      api.glance = async () => film.glance
      // The forecast the Weather card reads, made to agree with the brief:
      // the mock's is a warm spring day whatever the month.
      api.weather = async (...args) => {
        const report = await o.weather(...args)
        const w = film.weather
        if (!w) return report
        report.current = { ...report.current, ...w.current }
        report.days = report.days.map((d, i) => {
          const over = w.days[i] ?? {}
          return {
            ...d,
            ...over,
            sunrise: over.sunrise ? `${d.date}T${over.sunrise}` : d.sunrise,
            sunset: over.sunset ? `${d.date}T${over.sunset}` : d.sunset,
          }
        })
        return report
      }
    }
    if (weather) film.weather = weather
    // The mock's own areas, renamed to the film's (saveArea, as Settings does).
    if (areas.length) {
      const have = await api.areas()
      for (const change of areas) {
        const area = have.find((a) => a.id === change.id)
        if (area) await api.saveArea({ ...area, ...change, updatedAt: new Date().toISOString() })
      }
    }
    for (const e of events) {
      const made = await api.createEvent(e.calendarId, {
        title: e.title,
        description: e.description ?? '',
        location: e.location ?? '',
        start: e.start,
        end: e.end,
        allDay: false,
        tz: 'Europe/Lisbon',
        attendees: e.attendees ?? [],
        recurrence: null,
      })
      film.events.add(made.id)
      film.ids[e.key] = made.id
    }
    for (const t of tasks) {
      const fresh = await api.newTask({ projectId: null, parentId: null, status: null })
      const task = {
        ...fresh,
        title: t.title,
        dueDate: t.dueDate ?? null,
        priority: t.priority ?? 'none',
        estimateMinutes: t.estimateMinutes ?? null,
        ...(t.purpose ? { purpose: t.purpose } : {}),
        ...(t.done ? { status: 'done', completedAt: new Date().toISOString() } : {}),
      }
      await api.saveTask(task)
      film.tasks.add(task.id)
      film.ids[t.key] = task.id
    }
    film.briefs = briefs.map((b) => mockBriefRun(b.id, b.routineId, b.brief, new Date(b.at)))
    if (glance) film.glance = glance
    return film.ids
  }, data)
}

/** Clear what the app bar and the stores loaded before the narrowing. */
export async function refreshStores(page) {
  await page.evaluate(async () => {
    const mod = window.__jl.mod
    const { proposals } = await mod('/src/lib/proposals.svelte.ts')
    const { assistant } = await mod('/src/lib/assistant.svelte.ts')
    const { jobs } = await mod('/src/lib/jobs.svelte.ts')
    const { briefs } = await mod('/src/lib/brief.svelte.ts')
    const { glance: glances } = await mod("/src/lib/glance.svelte.ts")
    await proposals.refresh(true)
    proposals.pending = []
    proposals.unseen = 0
    assistant.unseen = 0
    jobs.unseen = 0
    await assistant.refreshMemories?.()
    await briefs.refresh()
    if (glances?.refresh) await glances.refresh()
  })
}

// ── A faster browser ──────────────────────────────────────────────────────
//
// lib.mjs launches Chrome with SwiftShader GL (for the rail's WebGL eaglet).
// With it every 2880x1800 screenshot of a glass theme costs 2-3 s on an idle
// machine and timed out (30 s) under load; software compositing renders the
// same pixels (mean difference 0.7/255, JPEG noise) in ~0.4 s. This group
// turns the eaglet off, so it needs no WebGL: it opens pages exactly as
// lib.open does, on a Chrome of its own without the GL flags.

import { chromium } from 'playwright-core'
import { BASE, DAYS, DPR, FILM_CSS, VIEWPORT, settle } from '../lib.mjs'

const SEED = `(() => {
  let seed = 42
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
})()`

let fastBrowser
export async function openFast(opts = {}) {
  fastBrowser ??= chromium.launch({
    executablePath: '/usr/bin/google-chrome',
    headless: true,
    args: [
      '--no-sandbox',
      '--disable-extensions',
      '--no-first-run',
      '--font-render-hinting=none',
      '--hide-scrollbars',
      '--disable-gpu',
    ],
  })
  const b = await fastBrowser
  const when = new Date(DAYS[opts.day] ?? opts.day ?? DAYS.saturday)
  const context = await b.newContext({
    viewport: opts.viewport ?? VIEWPORT,
    deviceScaleFactor: opts.dpr ?? DPR,
    timezoneId: 'Europe/Lisbon',
    locale: 'en-GB',
    colorScheme: 'dark',
    reducedMotion: 'no-preference',
  })
  await context.clock.setFixedTime(when)
  await context.addInitScript(SEED)
  const theme = opts.theme ?? 'dusk'
  await context.addInitScript((t) => {
    try {
      localStorage.setItem('jatayu.theme', t)
    } catch {}
  }, theme)
  if (opts.init) await context.addInitScript(opts.init)
  const page = await context.newPage()
  // A loaded machine can take a while over a 2x frame.
  page.setDefaultTimeout(120_000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  const q = new URLSearchParams({ theme, ...(opts.query ?? {}) })
  if (opts.section) q.set('section', opts.section)
  if (opts.unlocked !== false) q.set('unlocked', '')
  await page.goto(`${BASE}/?${q.toString().replace(/=(&|$)/g, '$1')}`, { waitUntil: 'domcontentloaded' })
  await page.addStyleTag({ content: FILM_CSS })
  await settle(page, 600)
  return { context, page, errors, close: () => context.close() }
}

export async function doneFast() {
  if (fastBrowser) await (await fastBrowser).close()
}
