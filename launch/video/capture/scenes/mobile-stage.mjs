// Staging for the mobile group: the same world the roll call stages (Sam
// Weatherby in Lisbon, Lantern by Clara Mendes, no real brands), opened in
// the phone layout. Nothing in ui/ changes.
//
// The phone app is a remote client running the same Svelte UI, laid out for
// a phone by one breakpoint (lib/phone.svelte.ts: under 640 px wide). The
// mock stands in for the phone shell with `?mobile` (api.ts MOBILE_SHELL),
// and the screen's edges -- status bar and home indicator -- reach the page
// the way the Android shell hands them over: `window.JatayuInsets.get()`,
// read once at start-up into --edge-* (phone.svelte.ts applyEdges). So the
// frame pads itself exactly as it does on a phone, and the status bar's
// strip is left for the phone's own status bar.

import { chromium } from 'playwright-core'
import { BASE, DAYS, FILM_CSS, settle } from '../lib.mjs'
import { stageWorld } from './rollcall-stage.mjs'

/** An iPhone 14/15-size screen: 390x844 CSS px at 3x (1170x2532 images). */
export const PHONE = { width: 390, height: 844 }
export const PHONE_DPR = 3
/** The screen's edges, as an iPhone of that size reports them. */
export const EDGES = { top: 47, right: 0, bottom: 34, left: 0, keyboard: 0 }

const SEED = `(() => {
  let seed = 42
  Math.random = () => {
    seed = (seed + 0x6d2b79f5) | 0
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
})()`

/** The phone's four apps along the bottom (Edit bar, kept on the device). */
export const PHONE_BAR = ['overview', 'feed', 'health', 'assistant']

/** Film CSS plus the Assistant's unseen-count badge (mock jobs: noise). */
export const MOBILE_CSS = `${FILM_CSS}
  .bottombar .badge { display: none !important; }
  .foot .badge { display: none !important; }
`

let phoneBrowser
export async function mobileBrowser() {
  // As the roll call's: headless Chrome on the GPU (fast glass frames), the
  // process locale en-GB so form controls read 24-hour, autoplay allowed.
  // MOBILE_SWIFTSHADER=1 renders in software instead.
  const gpu = process.env.MOBILE_SWIFTSHADER
    ? ['--use-angle=swiftshader', '--enable-unsafe-swiftshader']
    : ['--use-angle=vulkan', '--enable-features=Vulkan', '--ignore-gpu-blocklist', '--enable-gpu-rasterization']
  phoneBrowser ??= chromium.launch({
    executablePath: '/usr/bin/google-chrome',
    headless: true,
    args: [
      '--no-sandbox',
      '--disable-extensions',
      '--no-first-run',
      '--font-render-hinting=none',
      '--hide-scrollbars',
      ...gpu,
      '--autoplay-policy=no-user-gesture-required',
      '--lang=en-GB',
    ],
    env: { ...process.env, LANG: 'en_GB.UTF-8', LANGUAGE: 'en_GB:en', LC_ALL: 'en_GB.UTF-8' },
  })
  return phoneBrowser
}

export async function closeMobile() {
  if (phoneBrowser) await (await phoneBrowser).close()
  phoneBrowser = null
}

/**
 * Open the app on a phone, pinned to one film day, with the roll call's world
 * staged. opts: { day, section, prefs, stage: { lantern }, init, css,
 * ticking, edges }
 */
export async function openPhone(opts = {}) {
  const b = await mobileBrowser()
  const when = new Date(DAYS[opts.day] ?? opts.day ?? DAYS.saturday)
  const context = await b.newContext({
    viewport: PHONE,
    screen: PHONE,
    deviceScaleFactor: PHONE_DPR,
    isMobile: true,
    hasTouch: true,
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
    ({ t, prefs, edges }) => {
      try {
        localStorage.setItem('jatayu.theme', t)
        for (const [k, v] of Object.entries(prefs)) localStorage.setItem(k, v)
      } catch {}
      // The shell's insets bridge (MainActivity.kt -> phone.svelte.ts).
      window.JatayuInsets = { get: () => JSON.stringify(edges) }
    },
    {
      t: theme,
      prefs: { 'jatayu.phone.bar': JSON.stringify(PHONE_BAR), ...(opts.prefs ?? {}) },
      edges: opts.edges ?? EDGES,
    },
  )
  if (opts.init) await context.addInitScript(opts.init)
  await stageWorld(context, opts.stage ?? {})
  if (opts.before) await opts.before(context)
  const page = await context.newPage()
  page.setDefaultTimeout(60_000)
  const errors = []
  page.on('pageerror', (e) => errors.push(e.message))
  page.on('console', (m) => {
    if (m.type() === 'error' && /film stage/.test(m.text())) errors.push(m.text())
  })
  const q = new URLSearchParams({ theme, mobile: '', ...(opts.query ?? {}) })
  if (opts.section) q.set('section', opts.section)
  q.set('unlocked', '')
  await page.goto(`${BASE}/?${q.toString().replace(/=(&|$)/g, '$1')}`, { waitUntil: 'domcontentloaded' })
  await page.addStyleTag({ content: MOBILE_CSS + (opts.css ?? '') })
  await page.locator('.shell').first().waitFor({ timeout: 30000 }).catch(() => {})
  if (opts.statusBar !== false && process.env.STATUSBAR !== '0') await statusBar(page, when, opts.edges ?? EDGES)
  await settle(page, 800)
  return { context, page, errors, close: () => context.close() }
}

// ── The phone's own chrome ───────────────────────────────────────────────
//
// The app leaves the status bar's strip and the home indicator's strip clear
// (--safe-top / --safe-bottom); on a phone the system draws into them. A
// screenshot without them reads as a browser, not a phone, so a neutral
// status bar (the film day's time on the left; signal, Wi-Fi and battery on
// the right; the middle left clear for a camera cut-out the film may draw)
// and the gesture bar's pill are laid over those strips. Cosmetic only, over
// nothing of the app's; STATUSBAR=0 leaves them out.

const SIGNAL = `<svg width="18" height="12" viewBox="0 0 18 12" fill="currentColor"><rect x="0" y="8" width="3" height="4" rx="1"/><rect x="5" y="5.5" width="3" height="6.5" rx="1"/><rect x="10" y="3" width="3" height="9" rx="1"/><rect x="15" y="0" width="3" height="12" rx="1"/></svg>`
const WIFI = `<svg width="16" height="12" viewBox="0 0 16 12" fill="currentColor"><path d="M8 2.2c2.4 0 4.6.9 6.3 2.5l1.2-1.3C13.5 1.5 10.9.4 8 .4S2.5 1.5.5 3.4l1.2 1.3C3.4 3.1 5.6 2.2 8 2.2Z"/><path d="M8 5.6c1.5 0 2.8.5 3.9 1.5l1.2-1.3C11.7 4.5 9.9 3.8 8 3.8s-3.7.7-5.1 2l1.2 1.3c1.1-1 2.4-1.5 3.9-1.5Z"/><path d="M8 9c.6 0 1.1.2 1.5.6L8 11.6 6.5 9.6C6.9 9.2 7.4 9 8 9Z"/></svg>`
const BATTERY = `<svg width="27" height="13" viewBox="0 0 27 13" fill="none"><rect x=".5" y=".5" width="23" height="12" rx="3.6" stroke="currentColor" stroke-opacity=".4"/><rect x="2" y="2" width="16.5" height="9" rx="2.2" fill="currentColor"/><path d="M25 4.4v4.2c.8-.3 1.4-1.1 1.4-2.1s-.6-1.8-1.4-2.1Z" fill="currentColor" fill-opacity=".45"/></svg>`

export async function statusBar(page, when, edges = EDGES) {
  const time = new Intl.DateTimeFormat('en-GB', { hour: '2-digit', minute: '2-digit', timeZone: 'Europe/Lisbon' }).format(when)
  await page.evaluate(
    ({ time, edges, icons }) => {
      document.getElementById('film-statusbar')?.remove()
      document.getElementById('film-homebar')?.remove()
      const top = document.createElement('div')
      top.id = 'film-statusbar'
      top.setAttribute('aria-hidden', 'true')
      top.style.cssText = `position:fixed;left:0;right:0;top:0;height:${edges.top}px;z-index:2147483647;pointer-events:none;display:flex;align-items:center;justify-content:space-between;padding:${Math.round(edges.top * 0.2)}px 26px 0 34px;box-sizing:border-box;color:#fff;font:600 16.5px/1 -apple-system,'SF Pro Text',Inter,system-ui,sans-serif;letter-spacing:-0.01em;font-variant-numeric:tabular-nums;`
      top.innerHTML = `<span>${time}</span><span style="display:flex;align-items:center;gap:6px">${icons.join('')}</span>`
      const foot = document.createElement('div')
      foot.id = 'film-homebar'
      foot.setAttribute('aria-hidden', 'true')
      foot.style.cssText = `position:fixed;left:50%;bottom:8px;width:134px;height:5px;margin-left:-67px;border-radius:3px;background:#fff;opacity:.92;z-index:2147483647;pointer-events:none;`
      document.body.append(top, foot)
    },
    { time, edges, icons: [SIGNAL, WIFI, BATTERY] },
  )
}
