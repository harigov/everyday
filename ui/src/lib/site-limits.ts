// Limits (Settings → Screen time): the words for a limit, and the editor's
// form turned into one. What a limit *means* is `SiteLimit`'s doc comment in
// the core; the vault checks and tidies every limit on save and refuses a
// bad one in plain words, which the editor shows as they come.
//
// A limit names websites, which the browser extension keeps to, and apps,
// which the phone app keeps to on Android. On an iPhone it covers what was
// chosen for it there instead -- Apple hands back tokens only that iPhone
// can read, so the vault never sees them -- which is why a limit may name
// nothing at all. See docs/plans/phone.md.

import type { ScreenAppRow, ScreenItem, SiteLimit } from './types'

export type LimitKind = 'minutes' | 'sessions' | 'block'

/** What the editor holds while a limit is being made or changed. */
export interface LimitDraft {
  id: string
  name: string
  /** One per line, or separated by commas; pasted addresses are fine. */
  sites: string
  /** App ids as the vault keeps them (`com.instagram.android`), each chosen
   *  from the apps Screen time has seen or typed -- already tidied by
   *  `cleanApp`, so the chips show what will be saved. */
  apps: string[]
  enabled: boolean
  kind: LimitKind
  dailyMinutes: number
  sessionMinutes: number
  sessionsPerDay: number | null
  cooldownMinutes: number | null
  /** Sessions only: the day's minutes as well, which a limit may have with
   *  its sessions (the sites then close when either runs out). Kept through
   *  an edit so saving a renamed limit never drops it. */
  sessionDailyMinutes: number | null
  days: number[]
  useWindow: boolean
  windowStart: string
  windowEnd: string
}

/** Monday first, as the core numbers them. */
export const WEEKDAYS: { n: number; short: string; long: string }[] = [
  { n: 1, short: 'Mon', long: 'Monday' },
  { n: 2, short: 'Tue', long: 'Tuesday' },
  { n: 3, short: 'Wed', long: 'Wednesday' },
  { n: 4, short: 'Thu', long: 'Thursday' },
  { n: 5, short: 'Fri', long: 'Friday' },
  { n: 6, short: 'Sat', long: 'Saturday' },
  { n: 7, short: 'Sun', long: 'Sunday' },
]

/** The most apps one limit names: the core's `limits::MAX_APPS`. */
export const MAX_APPS = 50

/** The longest app id: the core's `limits::MAX_APP_ID`, which is what a
 *  collector's app id is cut to on arrival, so any app Screen time has kept
 *  can be named. */
export const MAX_APP_ID = 200

/** What a limit that names neither websites nor apps covers: whatever was
 *  chosen for it on an iPhone, which this vault never sees. */
export const IPHONE_ONLY = 'Apps chosen on an iPhone'

/** A short id of `[A-Za-z0-9_-]` for a new limit. */
export function newLimitId(): string {
  const raw = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}${Math.random()}`
  return raw.replace(/[^A-Za-z0-9]/g, '').slice(0, 12)
}

/** Sites as typed: split on lines, commas and spaces; blanks and repeats go. */
export function parseSites(text: string): string[] {
  const out: string[] = []
  for (const part of text.split(/[\s,]+/)) {
    const site = part.trim()
    if (site && !out.some((s) => s.toLowerCase() === site.toLowerCase())) out.push(site)
  }
  return out
}

/**
 * An app as a limit keeps it, or `null` for what is not an app id: the
 * core's `limits::clean_app`, so the editor refuses what the vault would.
 * Trimmed, an `app:` prefix dropped (Screen time's item keys spell an app
 * `app:com.whatsapp`), lower case, and 1 to 200 of `a`-`z`, digits, `.`,
 * `_` and `-` -- what an Android package or an iOS bundle id may hold, so a
 * website address typed into the wrong box is refused rather than kept as
 * an app nothing will ever report.
 */
export function cleanApp(raw: string): string | null {
  const trimmed = raw.trim()
  // ASCII first, as the core does: lower-casing could make one letter from
  // elsewhere (the Kelvin sign) into one that passes.
  if (/[^\p{ASCII}]/u.test(trimmed)) return null
  const lower = trimmed.toLowerCase()
  const id = (lower.startsWith('app:') ? lower.slice(4) : lower).trim()
  if (id.length === 0 || id.length > MAX_APP_ID) return null
  return /^[a-z0-9._-]+$/.test(id) ? id : null
}

/**
 * Apps as typed into the Apps field's box: split on spaces and commas, each
 * through `cleanApp`, repeats dropped. What is not an app id comes back in
 * `bad`, as typed, to be shown. `app: com.whatsapp`, with a space after the
 * colon, is one app, not a stray `app:` and an id.
 */
export function parseApps(text: string): { apps: string[]; bad: string[] } {
  const apps: string[] = []
  const bad: string[] = []
  for (const part of text.replace(/app:\s+/gi, 'app:').split(/[\s,]+/)) {
    if (!part) continue
    const id = cleanApp(part)
    if (id === null) bad.push(part)
    else if (!apps.includes(id)) apps.push(id)
  }
  return { apps, bad }
}

/** The kind a saved limit is shown as. */
export function kindOf(limit: SiteLimit): LimitKind {
  if (limit.sessionMinutes) return 'sessions'
  return limit.dailyMinutes === 0 ? 'block' : 'minutes'
}

/** A blank form for a new limit. */
export function blankDraft(): LimitDraft {
  return {
    id: newLimitId(),
    name: '',
    sites: '',
    apps: [],
    enabled: true,
    kind: 'minutes',
    dailyMinutes: 30,
    sessionMinutes: 15,
    sessionsPerDay: 3,
    cooldownMinutes: null,
    sessionDailyMinutes: null,
    days: [],
    useWindow: false,
    windowStart: '09:00',
    windowEnd: '17:00',
  }
}

/** The form for changing a saved limit. */
export function draftOf(limit: SiteLimit): LimitDraft {
  const blank = blankDraft()
  const kind = kindOf(limit)
  return {
    ...blank,
    id: limit.id,
    name: limit.name,
    sites: limit.sites.join('\n'),
    apps: [...(limit.apps ?? [])],
    enabled: limit.enabled,
    kind,
    dailyMinutes:
      kind === 'minutes' ? (limit.dailyMinutes ?? blank.dailyMinutes) : blank.dailyMinutes,
    sessionMinutes: limit.sessionMinutes ?? blank.sessionMinutes,
    sessionsPerDay: kind === 'sessions' ? limit.sessionsPerDay : blank.sessionsPerDay,
    cooldownMinutes: limit.cooldownMinutes,
    sessionDailyMinutes: kind === 'sessions' ? limit.dailyMinutes : null,
    days: [...limit.days],
    useWindow: limit.windowStart != null && limit.windowEnd != null,
    windowStart: limit.windowStart ?? blank.windowStart,
    windowEnd: limit.windowEnd ?? blank.windowEnd,
  }
}

function whole(n: number | null): number | null {
  return n !== null && Number.isFinite(n) && n > 0 ? Math.round(n) : null
}

/** A day's cap beside sessions: none when blank, else a whole number of
 *  minutes (0 included: the vault takes it, and it closes the sites). */
function capOf(n: number | null): number | null {
  return n !== null && Number.isFinite(n) && n >= 0 ? Math.round(n) : null
}

/** Whether a form names no websites and no apps: allowed, since on an
 *  iPhone such a limit covers what is chosen for it there, but worth saying
 *  so beside the form. */
export function namesNothing(d: LimitDraft): boolean {
  return parseSites(d.sites).length === 0 && d.apps.length === 0
}

/** The limit a form describes. The vault has the last word on it. `apps`
 *  is always sent, empty when there are none: the vault takes a limit with
 *  no `apps` at all as one from a client older than apps, and keeps the
 *  apps it holds for that limit, so leaving it out here would make the
 *  last app of a limit impossible to take away. The vault leaves it out of
 *  what it hands back when there are none. */
export function limitOf(d: LimitDraft): SiteLimit {
  const sessions = d.kind === 'sessions'
  const apps = [...new Set(d.apps.map(cleanApp).filter((a): a is string => a !== null))]
  return {
    id: d.id,
    name: d.name.trim(),
    sites: parseSites(d.sites),
    apps,
    enabled: d.enabled,
    dailyMinutes:
      d.kind === 'block'
        ? 0
        : d.kind === 'minutes'
          ? Math.round(d.dailyMinutes)
          : capOf(d.sessionDailyMinutes),
    sessionMinutes: sessions ? whole(d.sessionMinutes) : null,
    sessionsPerDay: sessions ? whole(d.sessionsPerDay) : null,
    cooldownMinutes: sessions ? whole(d.cooldownMinutes) : null,
    days: [...new Set(d.days)].sort((a, b) => a - b),
    windowStart: d.useWindow ? d.windowStart : null,
    windowEnd: d.useWindow ? d.windowEnd : null,
  }
}

/** `09:00` → `9:00`. */
function clock(hhmm: string): string {
  return hhmm.replace(/^0/, '')
}

/** "weekdays", "weekends", "Mon, Wed" -- nothing for every day. */
export function daysWords(days: number[]): string {
  const set = [...new Set(days)].sort((a, b) => a - b)
  if (set.length === 0 || set.length === 7) return ''
  const key = set.join('')
  if (key === '12345') return 'weekdays'
  if (key === '67') return 'weekends'
  return set.map((n) => WEEKDAYS.find((w) => w.n === n)?.short ?? '').join(', ')
}

function whenWords(limit: SiteLimit): string {
  const days = daysWords(limit.days)
  const hours =
    limit.windowStart != null && limit.windowEnd != null
      ? `${clock(limit.windowStart)}–${clock(limit.windowEnd)}`
      : ''
  return [days, hours].filter(Boolean).join(' ')
}

function count(n: number, one: string, many: string): string {
  return `${n} ${n === 1 ? one : many}`
}

/** What a limit asks, without what it covers: "30 min a day", "3 sessions of
 *  15 min, 10 min apart", "Blocked on weekdays 9:00–17:00". */
export function limitDetail(limit: SiteLimit): string {
  const when = whenWords(limit)
  const parts: string[] = []
  if (limit.sessionMinutes) {
    const each = `${limit.sessionMinutes} min`
    let s = limit.sessionsPerDay
      ? `${count(limit.sessionsPerDay, 'session', 'sessions')} of ${each}`
      : `Sessions of ${each}`
    if (limit.cooldownMinutes) s += `, ${limit.cooldownMinutes} min apart`
    parts.push(s)
  }
  if (limit.dailyMinutes === 0 && !limit.sessionMinutes) {
    return when ? `Blocked on ${when}` : 'Blocked'
  }
  if (limit.dailyMinutes) parts.push(`${limit.dailyMinutes} min a day`)
  const what = parts.join(', ')
  return when ? `${what}, ${when}` : what
}

/** An app id as itself, for when no friendlier name is known. */
const asId = (id: string): string => id

/** What a limit covers, in words: its sites, then its apps by `nameOf`
 *  (the id itself unless told better). Empty for a limit that names
 *  nothing. */
export function limitTargets(limit: SiteLimit, nameOf: (id: string) => string = asId): string[] {
  return [...limit.sites, ...(limit.apps ?? []).map(nameOf)]
}

/** One line for the list: "youtube.com, Instagram · 30 min a day". */
export function limitSummary(limit: SiteLimit, nameOf: (id: string) => string = asId): string {
  const what = limitTargets(limit, nameOf).join(', ') || IPHONE_ONLY
  return `${what} · ${limitDetail(limit)}`
}

/** What the list calls a limit: its name, or what it covers. */
export function limitTitle(limit: SiteLimit, nameOf: (id: string) => string = asId): string {
  return limit.name.trim() || limitTargets(limit, nameOf).join(', ') || IPHONE_ONLY
}

// ── Choosing apps ────────────────────────────────────────────────────────

/** An app the Apps field offers. */
export interface AppChoice {
  /** The id a limit keeps (`com.instagram.android`). */
  id: string
  /** What Screen time calls it: its label's name, else the name its
   *  collector gave (a phone sends the launcher's), else the id. */
  name: string
  /** Seen on a phone in the last thirty days. */
  phone: boolean
}

/**
 * Every app the Apps field can offer: those seen on a phone first, most
 * used first, then every other app Screen time has seen, in the list's own
 * order (most used first). `phone` is a report narrowed to the phones
 * (`screentime.phoneApps`), `rows` the list of everything
 * (`list_screen_apps`). Sites are left out, and any key that does not make
 * an id a limit could keep.
 *
 * A phone's apps come first because the Android guard is what keeps to a
 * limit's apps: a desktop program named in one is harmless, and allowed,
 * but seldom what was meant.
 */
export function appChoices(rows: ScreenAppRow[], phone: ScreenItem[]): AppChoice[] {
  const out = new Map<string, AppChoice>()
  for (const item of phone) {
    if (item.kind !== 'app') continue
    const id = cleanApp(item.key)
    if (id !== null && !out.has(id)) out.set(id, { id, name: item.name || id, phone: true })
  }
  for (const row of rows) {
    if (row.kind !== 'app') continue
    const id = cleanApp(row.key)
    if (id === null || out.has(id)) continue
    out.set(id, { id, name: row.label?.name || row.defaultName || id, phone: false })
  }
  return [...out.values()]
}

/**
 * What the Apps field lists under its box: the choices whose name or id
 * holds `query` (in any case), less those already `chosen`, a phone's
 * first, at most `max`. With nothing typed, only a phone's: the likeliest
 * picks, where a desktop's programs would be a list to wade through.
 */
export function matchApps(
  choices: AppChoice[],
  query: string,
  chosen: readonly string[],
  max = 8,
): AppChoice[] {
  const q = query.trim().toLowerCase()
  const open = choices.filter((c) => !chosen.includes(c.id))
  const hits = q
    ? open.filter((c) => c.name.toLowerCase().includes(q) || c.id.includes(q))
    : open.filter((c) => c.phone)
  return [...hits.filter((c) => c.phone), ...hits.filter((c) => !c.phone)].slice(0, max)
}

/** What a chosen app is shown as: its name among `choices`, else its id. */
export function appName(id: string, choices: readonly AppChoice[]): string {
  return choices.find((c) => c.id === id)?.name || id
}
