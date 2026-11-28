// The counts the top bar can show beside the search field, and how each reads.
//
// Pure, with no store and no Svelte in it, so the three decisions worth
// getting wrong quietly -- which names a stored list still means, how a pick
// is added or taken away when four are already chosen, and what "the next
// event" says at ten to nine against a quarter past -- are checked by
// `scripts/glance.test.mjs` rather than by watching the bar for a day.
//
// The numbers come from the service's `glance` command, which answers only
// for what was asked and only what the vault can; a stat the answer lacks
// reads as nothing here (`null`), never as a zero that lies. A count that is
// really zero is a different matter, and reads "0".

import type { Section } from './apps'
import { daysApart, isoDate, startOfDay } from './time'
import { dateFormat, formatClock, plural, timeOfDay, weekdayShort } from './format'
import { signed } from './karma'
import type { IconName } from './icons'
import type { Glance, GlanceStat } from './types'

/** The most counts the bar will carry. More than this crowds the search field. */
export const MAX_GLANCE = 4

/** What a fresh install shows: what is next, what is due, what is waiting. */
export const DEFAULT_GLANCE: GlanceStat[] = ['nextEvent', 'tasksToday', 'unreadMail']

export interface GlanceKind {
  stat: GlanceStat
  /** The menu's wording, which says what is counted. */
  label: string
  icon: IconName
  /** The app a click on it opens. */
  app: Section
}

/**
 * Every count on offer, in the order the menu lists them -- and the order
 * the bar draws whatever is chosen in, so picking a fourth never reshuffles
 * the three already there beyond slotting it in.
 */
export const GLANCE_STATS: readonly GlanceKind[] = [
  { stat: 'nextEvent', label: 'Next event', icon: 'calendar', app: 'calendar' },
  { stat: 'tasksToday', label: 'Tasks due today', icon: 'check', app: 'todo' },
  { stat: 'overdue', label: 'Overdue tasks', icon: 'alert', app: 'todo' },
  { stat: 'timeSensitive', label: 'Time-sensitive tasks', icon: 'hourglass', app: 'todo' },
  { stat: 'inboxTasks', label: 'Tasks in the inbox', icon: 'inbox', app: 'todo' },
  { stat: 'unreadMail', label: 'Unread mail', icon: 'mail', app: 'mail' },
  { stat: 'needsYou', label: 'Mail that needs you', icon: 'reply', app: 'mail' },
  { stat: 'karmaToday', label: 'Karma today', icon: 'sparkle', app: 'overview' },
  { stat: 'karmaWeek', label: 'Karma this week', icon: 'sparkle', app: 'overview' },
  { stat: 'goalProgress', label: 'Goal progress', icon: 'target', app: 'todo' },
]

const KNOWN: ReadonlySet<string> = new Set(GLANCE_STATS.map((k) => k.stat))

/** The catalogue entry for one stat. */
export function glanceKind(stat: GlanceStat): GlanceKind {
  return GLANCE_STATS.find((k) => k.stat === stat) ?? GLANCE_STATS[0]!
}

/**
 * Read what is stored: a JSON list of names. Names this version does not
 * know (one a later version offered) and repeats are dropped, and no more
 * than `MAX_GLANCE` are kept. Nothing stored means the usual three; a list
 * somebody emptied on purpose stays empty, which is not the same thing.
 * Anything that does not parse is nothing stored.
 */
export function parseGlance(raw: string | null): GlanceStat[] {
  if (raw === null) return [...DEFAULT_GLANCE]
  let stored: unknown
  try {
    stored = JSON.parse(raw)
  } catch {
    return [...DEFAULT_GLANCE]
  }
  if (!Array.isArray(stored)) return [...DEFAULT_GLANCE]
  const kept: GlanceStat[] = []
  for (const name of stored) {
    if (typeof name !== 'string' || !KNOWN.has(name)) continue
    if (kept.includes(name as GlanceStat)) continue
    if (kept.length >= MAX_GLANCE) break
    kept.push(name as GlanceStat)
  }
  return kept
}

/**
 * Take `stat` off the bar if it is on it; put it on, in catalogue order, if
 * there is room. With four chosen and a fifth asked for, the list is
 * returned unchanged: the menu disables those rows, and this is the same
 * rule for a caller that did not look.
 */
export function toggleGlance(list: readonly GlanceStat[], stat: GlanceStat): GlanceStat[] {
  if (list.includes(stat)) return list.filter((s) => s !== stat)
  if (list.length >= MAX_GLANCE) return [...list]
  const next = new Set([...list, stat])
  return GLANCE_STATS.map((k) => k.stat).filter((s) => next.has(s))
}

export type GlanceTone = 'warn' | 'danger' | 'good'

/** One count as the bar draws it. */
export interface GlanceReading {
  /** The figure: "12", "+42", "9:30 AM", "in 12 min", "38%". */
  value: string
  /** The small words after it: "unread", "due today", the event's title. */
  caption: string
  /** The whole sentence, for the tooltip and the screen reader. */
  title: string
  tone: GlanceTone | null
}

export interface GlanceOptions {
  /** The longest an event's or task's title may be before it is cut, with an ellipsis. */
  titleMax?: number
}

const TITLE_MAX = 22

function shorten(text: string, max: number): string {
  const t = text.trim()
  return t.length <= max ? t : `${t.slice(0, Math.max(1, max - 1)).trimEnd()}…`
}

/** "Today", "Tomorrow", a weekday within the week, otherwise a short date. */
function dayWord(day: string, today: string): string {
  const apart = daysApart(today, day)
  // A day already past (a multi-day all-day event under way) is on today.
  if (apart <= 0) return 'Today'
  if (apart === 1) return 'Tomorrow'
  if (apart > 1 && apart < 7) return weekdayShort(day)
  return dateFormat({ month: 'short', day: 'numeric' }).format(startOfDay(day))
}

/** The day as a phrase inside a sentence: "today", "tomorrow", "on Fri". */
function dayPhrase(day: string, today: string): string {
  const word = dayWord(day, today)
  return word === 'Today' || word === 'Tomorrow' ? word.toLowerCase() : `on ${word}`
}

/** When a deadline falls, for a sentence: "today at 5:00 PM", "3 days overdue", "Fri". */
function dueWord(dueDate: string, dueTime: string | undefined, today: string): string {
  const apart = daysApart(today, dueDate)
  const at = dueTime ? ` at ${formatClock(dueTime)}` : ''
  if (apart === 0) return `today${at}`
  if (apart === -1) return 'yesterday'
  if (apart < 0) return `${-apart} days overdue`
  if (apart === 1) return `tomorrow${at}`
  return `${dayWord(dueDate, today)}${at}`
}

function count(n: number): string {
  return n.toLocaleString()
}

function nextEvent(data: Glance, now: Date, max: number): GlanceReading | null {
  const ev = data.nextEvent
  if (!ev) return null
  const today = isoDate(now)
  const caption = shorten(ev.title, max)
  const when = (value: string, sentence: string): GlanceReading => ({
    value,
    caption,
    title: `Next event: ${ev.title}, ${sentence}`,
    tone: null,
  })
  if (ev.allDay) {
    // An all-day event has no hour to count down to; the day is all there is.
    return when(dayWord(ev.day, today), `${dayPhrase(ev.day, today)}, all day`)
  }
  const start = new Date(ev.start)
  const end = new Date(ev.end)
  // One that has ended since the answer was read is not next any more: say
  // nothing until the minute's refresh brings the one after it.
  if (end.getTime() <= now.getTime()) return null
  if (start.getTime() <= now.getTime()) return when('Now', 'on now')
  const minutes = Math.ceil((start.getTime() - now.getTime()) / 60_000)
  if (minutes < 60)
    return when(`in ${minutes} min`, `in ${minutes} ${minutes === 1 ? 'minute' : 'minutes'}`)
  const clock = timeOfDay(start)
  if (isoDate(start) === today) return when(clock, `today at ${clock}`)
  return when(dayWord(ev.day, today), `${dayPhrase(ev.day, today)} at ${clock}`)
}

function karma(n: number | undefined, span: 'today' | 'this week'): GlanceReading | null {
  if (n === undefined) return null
  return {
    value: signed(n),
    caption: span,
    title: `Karma ${span}: ${signed(n)}`,
    tone: n > 0 ? 'good' : n < 0 ? 'danger' : null,
  }
}

function counted(
  n: number | undefined,
  caption: string,
  title: (n: number) => string,
  tone: (n: number) => GlanceTone | null = () => null,
): GlanceReading | null {
  if (n === undefined) return null
  return { value: count(n), caption, title: title(n), tone: tone(n) }
}

function timeSensitive(data: Glance, now: Date, max: number): GlanceReading | null {
  const ts = data.timeSensitive
  if (!ts) return null
  const today = isoDate(now)
  const soonest = ts.next
  let tone: GlanceTone | null = null
  let title = `${count(ts.count)} time-sensitive ${ts.count === 1 ? 'task' : 'tasks'} due within a week or late`
  if (ts.count === 0) title = 'No time-sensitive tasks due within a week'
  if (soonest) {
    const apart = daysApart(today, soonest.dueDate)
    tone = apart <= 0 ? 'danger' : apart <= 3 ? 'warn' : null
    title += `; soonest is ${shorten(soonest.title, max * 2)}, due ${dueWord(soonest.dueDate, soonest.dueTime, today)}`
  }
  return { value: count(ts.count), caption: 'time-sensitive', title, tone }
}

function goalProgress(data: Glance): GlanceReading | null {
  const g = data.goalProgress
  if (!g) return null
  if (g.total <= 0) {
    return {
      value: '—',
      caption: 'of goal tasks',
      title: 'No tasks under any goal yet',
      tone: null,
    }
  }
  const percent = Math.round((g.done / g.total) * 100)
  return {
    value: `${percent}%`,
    caption: 'of goal tasks',
    title: `${g.done} of ${g.total} tasks done across ${g.goals} ${g.goals === 1 ? 'goal' : 'goals'}`,
    tone: null,
  }
}

/**
 * How one count reads on the bar, or `null` when the answer does not have
 * it. `now` is passed in rather than read, so what "in 12 min" says is the
 * caller's clock and a test's, never this file's.
 */
export function formatGlance(
  stat: GlanceStat,
  data: Glance,
  now: Date,
  opts: GlanceOptions = {},
): GlanceReading | null {
  const max = opts.titleMax ?? TITLE_MAX
  switch (stat) {
    case 'nextEvent':
      return nextEvent(data, now, max)
    case 'karmaToday':
      return karma(data.karmaToday, 'today')
    case 'karmaWeek':
      return karma(data.karmaWeek, 'this week')
    case 'tasksToday':
      return counted(data.tasksToday, 'due today', (n) => `${plural(n, 'task')} due today`)
    case 'overdue':
      return counted(
        data.overdue,
        'overdue',
        (n) => `${plural(n, 'task')} overdue`,
        (n) => (n > 0 ? 'danger' : null),
      )
    case 'timeSensitive':
      return timeSensitive(data, now, max)
    case 'inboxTasks':
      return counted(data.inboxTasks, 'in inbox', (n) => `${plural(n, 'task')} in the inbox`)
    case 'unreadMail':
      return counted(
        data.unreadMail,
        'unread',
        (n) => `${count(n)} unread ${n === 1 ? 'email' : 'emails'}`,
      )
    case 'needsYou':
      return counted(
        data.needsYou,
        'need you',
        (n) => `${count(n)} ${n === 1 ? 'email needs' : 'emails need'} a reply from you`,
        (n) => (n > 0 ? 'warn' : null),
      )
    case 'goalProgress':
      return goalProgress(data)
  }
}
