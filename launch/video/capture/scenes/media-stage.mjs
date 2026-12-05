// Staging for the media group (Monday podcast + voice, Tuesday reader + chat):
// capture-time rewrites of the mock's seed modules and small in-page helpers.
// Nothing here touches product code; the rewrites change the served module
// text in flight, and every edit is asserted so a drift in the mock fails
// loudly instead of quietly leaving the old names on screen.

/** Rewrite a served module's text. `edits` = [[from (string|RegExp), to]]. */
export async function rewrite(context, pathRe, edits, name = String(pathRe)) {
  await context.route(pathRe, async (route) => {
    const res = await route.fetch()
    let js = await res.text()
    for (const [from, to] of edits) {
      const hit = typeof from === 'string' ? js.includes(from) : from.test(js)
      if (!hit) {
        console.error(`[media] rewrite missed in ${name}: ${from}`)
        continue
      }
      js = typeof from === 'string' ? js.split(from).join(to) : js.replace(from, to)
    }
    await route.fulfill({ response: res, body: js, headers: { ...res.headers(), 'cache-control': 'no-store' } })
  })
}

const MIN = 'MINUTE'

/**
 * The Feed's audio show becomes Lantern (Clara Mendes, "Old ideas for modern
 * lives"); its four seeded episodes become Lantern's, the newest being
 * "Seneca and the shortness of life" at 41:12. The silent recording the mock
 * plays is allowed to be that long (it caps at 20 min). The real-brand
 * newsletters and Hacker News are renamed to fictional ones in case they
 * show anywhere.
 */
export const FEED_EDITS = [
  // the show
  ['"The Slow Hour"', '"Lantern"'],
  ['"Nadia Frost"', '"Clara Mendes"'],
  ['slowhour.example', 'lantern.example'],
  ['speed: 1.2,', 'speed: 1,'],
  // Seneca (st-17)
  ['"Episode 41: The people who wind the clocks"', '"Seneca and the shortness of life"'],
  [
    '"A cathedral clock, a ship’s chronometer and the retired watchmaker who still visits both on Sundays."',
    '"Life is long enough, Seneca wrote, if you know how to use it. Clara reads On the Shortness of Life and asks where our hours actually go."',
  ],
  [`durationMs: 8 * ${MIN} + 14e3`, `durationMs: 41 * ${MIN} + 12e3`],
  ['length: 79e5', 'length: 395e5'],
  // Epictetus (st-18)
  ['"Episode 40: Night trains"', '"Epictetus and what is up to us"'],
  [
    '"Eight minutes on the last sleeper out of the city, and who is awake on it."',
    '"A freed slave’s handbook for a calm mind: what we can change, what we cannot, and the trouble with telling them apart."',
  ],
  [/durationMs: 9 \* MINUTE,(\s*)episode: 40/, 'durationMs: 38 * MINUTE + 5e3,$1episode: 40'],
  [/positionMs: 3 \* MINUTE,(\s*)durationMs: 9 \* MINUTE,/, 'positionMs: 12 * MINUTE,$1durationMs: 38 * MINUTE + 5e3,'],
  // Marcus (st-19)
  ['"Episode 39: A listening walk"', '"Marcus Aurelius before dawn"'],
  [
    '"Seven minutes of a street, recorded on foot. What there is to hear when you stop talking."',
    '"An emperor’s notes to himself, written by lamplight on campaign, and why they still read like a diary."',
  ],
  [/durationMs: 7 \* MINUTE,(\s*)episode: 39/, 'durationMs: 36 * MINUTE + 40e3,$1episode: 39'],
  // Epicurus (st-20)
  ['"Episode 38: What the sea archive holds"', '"Epicurus and the art of enough"'],
  [
    '"A cellar of logbooks, a volunteer with a lamp, and a storm nobody wrote down."',
    '"A garden outside Athens, a few friends and bread and water: the most misunderstood pleasure-seeker in philosophy."',
  ],
  [`durationMs: 9 * ${MIN} + 45e3`, `durationMs: 44 * ${MIN} + 10e3`],
  // what arrives on a refresh, and the history
  ['"Episode 42: The lamplighter’s apprentice"', '"Montaigne on changing your mind"'],
  [
    '"Nine minutes with the last person trained to light a street by hand."',
    '"The essayist who weighed everything, himself included, and found it all a little lighter than expected."',
  ],
  ['"Episode 43: A year of quiet mornings"', '"Boethius and the wheel of fortune"'],
  ['"Listeners write in about the hour before everybody wakes."', '"Written in a prison cell: what is still yours when everything is taken."'],
  ['"Episode 36: The harbour at night"', '"Diogenes in the marketplace"'],
  ['"Episode 35: Tide tables, read aloud"', '"Zeno and the painted porch"'],
  // Seneca's show notes (the generic list stays for every other episode)
  [
    '<ul><li>Opening, and what the week held</li><li>The main piece</li>',
    '<ul>${item.title.startsWith("Seneca") ? "<li>A letter to a friend who was always busy</li><li>Why life only feels short</li>" : "<li>Opening, and what the week held</li><li>The main piece</li>"}',
  ],
  // Sam is part-way through the Seneca episode (heard on the walk to the
  // studio), so Play resumes at 18:40 and every readout agrees.
  [
    /seedConsumption\(\{\s*type: "story",\s*id: "st-19"\s*\}/,
    'seedConsumption({ type: "story", id: "st-17" }, "Seneca and the shortness of life", "Lantern", "listen", { lastAt: ago(0.5), progress: .45, positionMs: 18 * MINUTE + 38e3, durationMs: 41 * MINUTE + 12e3, heard: [{ startMs: 0, endMs: 18 * MINUTE + 38e3 }], url: "https://lantern.example/41", mediaFile: episodeFileOf("st-17") });\n$&',
  ],
  // Up Next leads with what is playing
  [/id: "st-18"(\s*\}, "show"\],\s*\[\{\s*type: "story",\s*)id: "st-17"/, 'id: "st-17"$1id: "st-18"'],
  // the silent recording may be as long as the episode
  ['Math.min(1200,', 'Math.min(3000,'],
  // what a Lantern transcript says, should one be opened
  [
    '"Welcome back. This one is a short one, and it begins somewhere cold."',
    '"Welcome to Lantern -- old ideas for modern lives. I’m Clara Mendes."',
  ],
  // real brands that must not be legible anywhere
  ['"Hacker News', '"The Front Page'],
  ['newsletters@technologyreview.com', 'letters@morningledger.example'],
  ['dan@tldrnewsletter.com', 'hello@fivelines.example'],
  ['"The Download', '"The Morning Ledger'],
  ['"The Algorithm', '"Signal and Noise'],
  ['"TLDR', '"Five Lines'],
]

/**
 * The mock voice session's built-in exchange ("What's on my calendar
 * today?") stops at Listening when the page sets `__jlQuietVoice`, so the
 * film's own exchange is the only one in the thread.
 */
export const VOICE_EDITS = [
  ['at(t += 200, () => state("listening"));', 'at(t += 200, () => state("listening")); if (globalThis.__jlQuietVoice) return;'],
]

/** Uint8Array of a base64 string, inside the page. */
export const B64 = `(b64) => Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))`

// ── opening a film day with routes in place ──────────────────────────────
//
// lib.open() navigates as soon as the context exists, so a module rewrite
// (context.route) cannot be in place for the first load. This mirrors it --
// same clock, zone, seed, theme, viewport and film CSS -- with a hook that
// runs before navigation.

import { BASE, DAYS, DPR, FILM_CSS, VIEWPORT, browser, settle } from '../lib.mjs'

const SEED = `(() => {
  let seed = 42
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
})()`

export async function openDay(opts = {}, before = async () => {}) {
  const b = await browser()
  const when = new Date(DAYS[opts.day] ?? opts.day)
  const context = await b.newContext({
    viewport: opts.viewport ?? VIEWPORT,
    deviceScaleFactor: DPR,
    timezoneId: 'Europe/Lisbon',
    locale: 'en-GB',
    colorScheme: 'dark',
    reducedMotion: 'no-preference',
  })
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
  await before(context)
  const page = await context.newPage()
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  const q = new URLSearchParams({ theme, ...(opts.query ?? {}) })
  if (opts.section) q.set('section', opts.section)
  q.set('unlocked', '')
  await page.goto(`${BASE}/?${q.toString().replace(/=(&|$)/g, '$1')}`, { waitUntil: 'domcontentloaded' })
  await page.addStyleTag({ content: FILM_CSS + (opts.css ?? '') })
  await page.locator('.shell').first().waitFor({ timeout: 30000 }).catch(() => {})
  await settle(page, 800)
  return { context, page, errors, close: () => context.close() }
}
