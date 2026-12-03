// Website limits (Settings → Screen time): the words for a limit, and the
// editor's form turned into one. What a limit *means* is `SiteLimit`'s doc
// comment in the core; the vault checks and tidies every limit on save and
// refuses a bad one in plain words, which the editor shows as they come.

import type { SiteLimit } from './types'

export type LimitKind = 'minutes' | 'sessions' | 'block'

/** What the editor holds while a limit is being made or changed. */
export interface LimitDraft {
  id: string
  name: string
  /** One per line, or separated by commas; pasted addresses are fine. */
  sites: string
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

/** The limit a form describes. The vault has the last word on it. */
export function limitOf(d: LimitDraft): SiteLimit {
  const sessions = d.kind === 'sessions'
  return {
    id: d.id,
    name: d.name.trim(),
    sites: parseSites(d.sites),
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

/** What a limit asks, without the sites: "30 min a day", "3 sessions of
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

/** One line for the list: "youtube.com, reddit.com · 30 min a day". */
export function limitSummary(limit: SiteLimit): string {
  return `${limit.sites.join(', ')} · ${limitDetail(limit)}`
}

/** What the list calls a limit: its name, or the sites. */
export function limitTitle(limit: SiteLimit): string {
  return limit.name.trim() || limit.sites.join(', ')
}
