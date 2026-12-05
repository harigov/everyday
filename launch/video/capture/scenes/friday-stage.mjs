// Staging for the friday group (scenes `friday` and `private`).
//
// Everything here happens at capture time, in the browser: the app's own
// stores, its mock commands, and a few in-flight rewrites of mock modules so
// their private seeds can be reached. Nothing in ui/ or crates/ is touched.
//
// Why a second `open`: lib.mjs's `open()` navigates before a caller can add
// `context.route` rewrites, and the rewrites below must be in place for the
// first module load. This is lib's `open()` with one extra step (routes) and
// the same clock, seed, theme and film CSS.

import { chromium } from 'playwright-core'
import { BASE, DAYS, FILM_CSS, VIEWPORT, DPR, SHOTS, settle, installHelpers } from '../lib.mjs'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const SEED = `(() => {
  let seed = 42
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
})()`

/** The persona's own addresses. Fictional domain, as Ana's is. */
export const SAM = { name: 'Sam Weatherby', email: 'sam@weatherby.studio' }
export const STUDIO = 'studio@weatherby.studio'
export const ANA = { name: 'Ana Ferreira', email: 'ana@ferreira.studio' }
export const INES = { name: 'Inês Duarte', email: 'ines@casaverde.studio' }

export const PROPOSALS = [
  { name: 'Atelier Mar — proposal.pdf', size: 2_184_533, at: '2026-12-07T16:42:00Z' },
  { name: 'Casa Verde Studio — proposal.pdf', size: 3_412_870, at: '2026-12-09T10:17:00Z' },
  { name: 'Northlight — proposal.pdf', size: 1_906_114, at: '2026-12-08T09:40:00Z' },
]

/**
 * In-flight edits to served mock modules. Each must apply, or the capture
 * fails loudly (Vite 8 reprints modules with oxc, so match quote-tolerantly).
 */
const REWRITES = [
  {
    // The files catalog, so a staged file can carry a real size and date.
    path: /\/src\/lib\/mock-files\.ts(\?|$)/,
    edits: [[/export function mockTextFile\(/, 'globalThis.__jlFilesDb = () => db();\nexport function mockTextFile(']],
  },
  {
    // The mail seed and the "me" address every seeded message points at.
    path: /\/src\/lib\/mock-mail\.ts(\?|$)/,
    edits: [[/const seed = buildSeed\(\);?/, 'const seed = buildSeed();\nglobalThis.__jlMail = { seed, ME };']],
  },
  {
    // The vault's name, as the person named it when they made it (Setup asks
    // "What should we call it?"; the mock hard-codes "My Journal").
    path: /\/src\/lib\/mock\.ts(\?|$)/,
    edits: [[/name:\s*["']My Journal["'],(\s*recoverySet)/, `name: "Sam\u2019s vault",$1`]],
  },
]

async function addRewrites(context) {
  for (const { path, edits } of REWRITES) {
    await context.route(path, async (route) => {
      const res = await route.fetch()
      let js = await res.text()
      for (const [re, to] of edits) {
        if (!re.test(js)) throw new Error(`rewrite missed ${re} in ${route.request().url()}`)
        js = js.replace(re, to)
      }
      const headers = { ...res.headers() }
      delete headers['content-length']
      delete headers['etag']
      headers['cache-control'] = 'no-store'
      await route.fulfill({ status: res.status(), headers, body: js })
    })
  }
}

/**
 * lib's browser, launched with the same arguments but a British locale in its
 * environment: Chrome draws native time fields (the routine editor's "When")
 * in the process locale, not the context's, and lib's launch leaves it
 * en-US -- "03:00 PM" beside an app that says 15:04 everywhere else.
 */
let own
function browser() {
  own ??= chromium.launch({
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
    env: { ...process.env, LANG: 'en_GB.UTF-8', LANGUAGE: 'en_GB', LC_ALL: 'en_GB.UTF-8' },
  })
  return own
}
export async function closeBrowser() {
  if (own) await (await own).close()
}

/** lib.open() plus the rewrites above. Same options. */
export async function openStaged(opts = {}) {
  const b = await browser()
  const when = new Date(DAYS[opts.day] ?? opts.day ?? DAYS.friday)
  const context = await b.newContext({
    viewport: opts.viewport ?? VIEWPORT,
    deviceScaleFactor: opts.dpr ?? DPR,
    timezoneId: 'Europe/Lisbon',
    locale: 'en-GB',
    colorScheme: 'dark',
    reducedMotion: 'no-preference',
  })
  await addRewrites(context)
  if (opts.ticking) await context.clock.install({ time: when })
  else await context.clock.setFixedTime(when)
  await context.addInitScript(SEED)
  const theme = opts.theme ?? 'dusk'
  await context.addInitScript(
    ({ t, prefs }) => {
      try {
        localStorage.setItem('jatayu.theme', t)
        for (const [k, v] of Object.entries(prefs)) localStorage.setItem(k, v)
      } catch {}
    },
    { t: theme, prefs: opts.prefs ?? {} },
  )
  const page = await context.newPage()
  // A 2880x1800 glass screenshot can take tens of seconds on a loaded machine.
  page.setDefaultTimeout(180_000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  const q = new URLSearchParams({ theme, ...(opts.query ?? {}) })
  if (opts.section) q.set('section', opts.section)
  if (opts.unlocked !== false) q.set('unlocked', '')
  await page.goto(`${BASE}/?${q.toString().replace(/=(&|$)/g, '$1')}`, { waitUntil: 'domcontentloaded' })
  await page.addStyleTag({ content: FILM_CSS })
  await settle(page, 600)
  await installHelpers(page)
  return { context, page, errors, close: () => context.close() }
}

/**
 * The persona's mail accounts: fictional names and addresses instead of the
 * mock's "Personal Gmail" / me@gmail.com and "Fastmail" / me@fastmail.com,
 * and the seed's "Me" pointed at the same address so every seeded message
 * of Sam's still reads as Sam's own.
 */
export async function stagePersona(page) {
  await page.evaluate(
    async ({ SAM, STUDIO }) => {
      const mod = window.__jl.mod
      const { accounts } = await mod('/src/lib/accounts.svelte.ts')
      if (!accounts.list.length) await accounts.refresh()
      const mail = globalThis.__jlMail
      if (mail) Object.assign(mail.ME, SAM)
      for (const a of accounts.list) {
        const plain = JSON.parse(JSON.stringify(a))
        delete plain.hasPassword
        delete plain.signedIn
        if (a.id === 'acct-google') {
          await accounts.save({ ...plain, displayName: 'Personal', address: SAM.email })
        } else if (a.id === 'acct-fastmail') {
          await accounts.save({
            ...plain,
            displayName: 'Studio',
            address: STUDIO,
            identities: [{ name: SAM.name, address: SAM.email, signatureHtml: '' }],
            auth: { type: 'password', username: STUDIO },
          })
        }
      }
    },
    { SAM, STUDIO },
  )
}

/** Nothing waiting on the Assistant button: the badge is noise in a shot. */
export async function quietBadges(page) {
  await page.evaluate(async () => {
    const mod = window.__jl.mod
    const { proposals } = await mod('/src/lib/proposals.svelte.ts')
    const { api } = await mod('/src/lib/api.ts')
    // Answer what the mock's dreams proposed (off-persona: Ada Byron, Ravi…),
    // in the backend, so an unlock does not bring them back.
    try {
      const list = await api.proposals({})
      const rows = Array.isArray(list) ? list : (list?.proposals ?? list?.items ?? [])
      for (const p of rows) await api.declineProposal(p.id).catch(() => {})
      await proposals.refresh(true).catch(() => {})
    } catch {}
    try {
      const { assistant } = await mod('/src/lib/assistant.svelte.ts')
      // What it noticed and nobody answered yet, stood behind (the "True"
      // button's own call), so Needs attention has nothing left to ask.
      for (const m of (await api.memories().catch(() => [])) ?? []) {
        if (m.origin === 'inferred') await assistant.answerNoticed(m.id, 'confirmed')
      }
      await assistant.refreshMemories?.()
      await assistant.refresh?.().catch(() => {})
      await assistant.markSeen?.().catch(() => {})
    } catch {}
    try {
      const { jobs } = await mod('/src/lib/jobs.svelte.ts')
      await jobs.refresh?.().catch(() => {})
      await jobs.markSeen?.().catch(() => {})
    } catch {}
  })
}

/** The three proposals in Documents/Proposals, each with its own size and date. */
export async function stageProposals(page) {
  await page.evaluate(async (docs) => {
    const mod = window.__jl.mod
    const { mockTextFile } = await mod('/src/lib/mock-files.ts')
    const { files } = await mod('/src/lib/files.svelte.ts')
    const db = globalThis.__jlFilesDb?.()
    for (const d of docs) {
      if (db?.files.some((f) => f.name === d.name)) continue
      const made = mockTextFile(d.name, 'proposal', 'Documents/Proposals', 'files')
      const f = db?.files.find((x) => x.id === made.id)
      if (f) {
        f.size = d.size
        f.modifiedAt = d.at
        f.addedAt = d.at
        f.updatedAt = d.at
      }
    }
    files.setSort('name', false)
    await files.reload()
    files.openFolder('Documents/Proposals')
  }, PROPOSALS)
}

/** Lines of the reply Jatayu drafted on the call and Sam approved in the chat. */
export const SENT_HTML = [
  '<p>Hi Inês,</p>',
  '<p>Thank you for the proposal — we’d love to work with Casa Verde Studio on this. ' +
    'It fits our budget, but the timeline starts in March, when I’m away.</p>',
  '<p>Could we start in April instead? Everything after that could move by four weeks.</p>',
  '<p>I’ve copied Ana Ferreira, who’s working on this with me.</p>',
  '<p>Best,<br>Sam</p>',
].join('')

/**
 * The thread with Casa Verde Studio: Inês's proposal (Wednesday, with the PDF
 * attached) and Sam's reply at 15:04 on Friday, Cc Ana, sent by the
 * assistant after Sam's yes in the chat. Put straight into the mail seed
 * (exposed by the rewrite above): the mock files a sent message only when it
 * answers a seeded one, and no seeded thread is with Casa Verde.
 */
export async function stageSentMail(page) {
  return page.evaluate(
    async ({ SAM, ANA, INES, SENT_HTML }) => {
      // The rest of Sent, made Sam's: no automated senders filed there (one
      // is a real brand), each row named by who it went to rather than a
      // column of "Me", and the two office subjects made a freelancer's.
      function tidySent(seed, me) {
        const SENT = ['mb-g-sent', 'mb-f-sent']
        // Keyed by the bare subject and who the row names, so each reads as
        // something Sam would write to that person.
        const RENAME = {
          "Ana's birthday — thoughts?|Harold at the boat club": 'Sunday sail — still on?',
          'the leak in the utility room|Ana Ferreira': 'colour proofs for the cover',
          'renewal — a few questions|Ana Ferreira': 'the cover — a few questions',
          'Interview debrief: the 2pm candidate|Ana Ferreira': 'Chapter four sketches',
          'Design review moved to Thursday|Harold at the boat club': 'Boat club AGM — count me in',
          'Design review moved to Thursday|Ana Ferreira': 'Spring schedule — first thoughts',
        }
        for (const t of seed.threads) {
          if (t.id === 'th-film-casa') continue
          const boxes = seed.threadMailboxes.get(t.id) ?? []
          if (!boxes.some((b) => SENT.includes(b))) continue
          if (t.category === 'newsletter' || t.category === 'notification') {
            seed.threadMailboxes.set(t.id, boxes.filter((b) => !SENT.includes(b)).concat(t.accountId === 'acct-google' ? ['mb-g-archive'] : ['mb-f-archive']))
            continue
          }
          const msgs = [...seed.messages.values()].filter((m) => m.threadId === t.id)
          const people = new Map()
          for (const m of msgs) for (const a of [m.from, ...m.to, ...m.cc]) people.set(a.email, a)
          t.participants = [...people.values()]
          const who = t.participants.find((a) => a.email !== me.email)?.name ?? ''
          const bare = t.subject.replace(/^Re: /, '')
          const to = RENAME[`${bare}|${who}`]
          if (to) {
            t.subject = t.subject.startsWith('Re: ') ? `Re: ${to}` : to
            for (const m of msgs) m.subject = m.subject.startsWith('Re: ') ? `Re: ${to}` : to
          }
        }
        void me
      }
      const mail = globalThis.__jlMail
      if (!mail) throw new Error('mail seed not exposed')
      const { seed } = mail
      const threadId = 'th-film-casa'
      if (seed.threads.some((t) => t.id === threadId)) return threadId
      const account = 'acct-google'
      const pack = { account, pack: `pack-${account}`, offset: 0, len: 0 }
      const base = {
        accountId: account,
        threadId,
        bcc: [],
        replyTo: [],
        labels: [],
        category: 'important',
        pack,
        invite: null,
      }
      const theirs = {
        ...base,
        id: 'msg-film-casa-1',
        messageIdHeader: 'proposal-1@casaverde.studio',
        date: '2026-12-09T10:12:00Z',
        from: INES,
        to: [SAM],
        cc: [],
        subject: 'Our proposal for the spring series',
        snippet: 'Hi Sam, as promised, here is our proposal for the spring series — scope, schedule and fees are all in the PDF.',
        flags: { seen: true, answered: true, flagged: false, draft: false, deleted: false },
        hasAttachments: true,
        size: 3_420_000,
      }
      const reply = SENT_HTML.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ').trim()
      const ours = {
        ...base,
        id: 'msg-film-casa-2',
        messageIdHeader: 'reply-1@weatherby.studio',
        date: '2026-12-11T15:04:00Z',
        from: SAM,
        to: [INES],
        cc: [ANA],
        subject: 'Re: Your proposal — an April start?',
        snippet: reply.slice(0, 120),
        flags: { seen: true, answered: false, flagged: false, draft: false, deleted: false },
        hasAttachments: false,
        size: 5_400,
      }
      seed.messages.set(theirs.id, theirs)
      seed.messages.set(ours.id, ours)
      seed.bodies.set(
        theirs.id,
        '<p>Hi Sam,</p><p>As promised, here is our proposal for the spring series — scope, ' +
          'schedule and fees are all in the PDF. We could begin in the first week of March.</p>' +
          '<p>Warmly,<br>Inês Duarte<br>Casa Verde Studio</p>',
      )
      seed.bodies.set(ours.id, SENT_HTML)
      seed.attachments.set(theirs.id, [
        {
          index: 0,
          filename: 'Casa Verde Studio — proposal.pdf',
          mimeType: 'application/pdf',
          size: 3_412_870,
          contentId: null,
          inline: false,
          available: true,
          preview: 'pdf',
        },
      ])
      seed.threads.push({
        id: threadId,
        accountId: account,
        subject: 'Re: Your proposal — an April start?',
        participants: [INES, SAM, ANA],
        lastDate: ours.date,
        messageCount: 2,
        unreadCount: 0,
        category: 'important',
        snoozedUntil: null,
        snippet: ours.snippet,
        starred: false,
        hasAttachments: true,
        sortedAs: null,
      })
      seed.threadMailboxes.set(threadId, ['mb-g-inbox', 'mb-g-sent'])
      tidySent(seed, SAM)
      seed.recentActions.set(threadId, [
        {
          kind: { type: 'send' },
          origin: { type: 'assistant', conversation: 'film-call' },
          at: ours.date,
          state: { type: 'done' },
        },
      ])
      return threadId
    },
    { SAM, ANA, INES, SENT_HTML },
  )
}

/**
 * lib's `sequence`, or -- with JL_STILLS=1, or a JL_SEQ list that leaves it
 * out -- the same steps run without a
 * screenshot, so the state the stills after it need is still reached. For
 * iterating on stills on a loaded machine (a 2880x1800 frame costs seconds).
 */
export async function seq(page, scene, name, frames, step, opts = {}) {
  // JL_SEQ=a,b captures only those sequences (the rest run without frames).
  const only = process.env.JL_SEQ ? process.env.JL_SEQ.split(',') : null
  if (process.env.JL_STILLS !== '1' && (!only || only.includes(name))) {
    const { sequence } = await import('../lib.mjs')
    return sequence(page, scene, name, frames, step, opts)
  }
  for (let i = 0; i < frames; i++) {
    await step(i, frames)
    await page.waitForTimeout(opts.settleMs ?? 30)
  }
  return null
}

/** Eased pointer path from `a` to `b` over `n` steps (CSS px). */
export function path(a, b, n) {
  const out = []
  for (let i = 0; i <= n; i++) {
    const t = i / n
    const e = t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2
    // A slight arc, as a hand moves.
    const arc = Math.sin(Math.PI * t) * Math.min(40, Math.hypot(b.x - a.x, b.y - a.y) * 0.08)
    out.push({ x: a.x + (b.x - a.x) * e, y: a.y + (b.y - a.y) * e - arc })
  }
  return out
}

/**
 * Merge rects measured before a sequence's action into its index.json (lib's
 * `sequence` measures after the last frame, when the button that was clicked
 * may be gone). `css` = { name: {x,y,w,h} in CSS px }.
 */
export function patchRects(scene, name, css) {
  const file = join(SHOTS, scene, name, 'index.json')
  if (!existsSync(file)) return
  const meta = JSON.parse(readFileSync(file, 'utf8'))
  for (const [k, r] of Object.entries(css)) {
    if (r) meta.rects[k] = { x: r.x * DPR, y: r.y * DPR, w: r.w * DPR, h: r.h * DPR }
  }
  writeFileSync(file, JSON.stringify(meta, null, 2))
}
