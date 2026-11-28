// Behaviour checks for the top bar's counts: what a stored list still means,
// how a pick is added or removed, and how each count reads.
//
// The three that would cost somebody something quietly:
//
//   a lost choice   `parseGlance` reads a string that outlives builds. A name
//                   a later version offered, a repeat, a list longer than the
//                   bar carries: none may throw away the names that are good,
//                   and a list somebody emptied on purpose must not come back
//                   as the defaults.
//   a lying zero    a count the answer lacks reads as nothing, not as "0";
//                   a count that is really zero reads "0".
//   a wrong clock   "Now", "in 12 min" and "Tomorrow" are worked out against
//                   a `now` passed in, built here from local dates so the
//                   checks hold at any time of day and in any time zone.

import { load, makeCheck, stubBrowser } from './harness.mjs'

stubBrowser({ navigator: { language: 'en-US' } })

const {
  modules: [glance, format],
  close,
} = await load(['/src/lib/glance.ts', '/src/lib/format.ts'])
const { DEFAULT_GLANCE, GLANCE_STATS, MAX_GLANCE, formatGlance, parseGlance, toggleGlance } = glance
const { dateFormat, timeOfDay, weekdayShort } = format

const { check, ok, finish } = makeCheck()

// ── the catalogue ───────────────────────────────────────────────────────

check('four at most', MAX_GLANCE, 4)
check('the usual three', DEFAULT_GLANCE, ['nextEvent', 'tasksToday', 'unreadMail'])
check('every stat is in the catalogue once', GLANCE_STATS.map((k) => k.stat).sort(), [
  'goalProgress',
  'inboxTasks',
  'karmaToday',
  'karmaWeek',
  'needsYou',
  'nextEvent',
  'overdue',
  'tasksToday',
  'timeSensitive',
  'unreadMail',
])
ok(
  'each has a label, an icon and an app',
  GLANCE_STATS.every((k) => k.label && k.icon && k.app),
)

// ── parse ───────────────────────────────────────────────────────────────

check('nothing stored is the usual three', parseGlance(null), DEFAULT_GLANCE)
check('junk is nothing stored', parseGlance('not json'), DEFAULT_GLANCE)
check('a stored object is junk', parseGlance('{"a":1}'), DEFAULT_GLANCE)
check('an emptied list stays empty', parseGlance('[]'), [])
check('what is stored is kept, in order', parseGlance('["unreadMail","overdue"]'), [
  'unreadMail',
  'overdue',
])
check(
  'unknown names and non-strings are dropped',
  parseGlance('["unreadMail","nope",3,null,"overdue"]'),
  ['unreadMail', 'overdue'],
)
check('repeats are dropped', parseGlance('["overdue","overdue","unreadMail","overdue"]'), [
  'overdue',
  'unreadMail',
])
check(
  'capped at four, first four kept',
  parseGlance('["nextEvent","tasksToday","overdue","unreadMail","needsYou","karmaToday"]'),
  ['nextEvent', 'tasksToday', 'overdue', 'unreadMail'],
)
const defaults = parseGlance(null)
defaults.push('overdue')
check('the defaults are a copy', DEFAULT_GLANCE.length, 3)

// ── toggle ──────────────────────────────────────────────────────────────

check('adds into catalogue order', toggleGlance(['unreadMail', 'nextEvent'], 'overdue'), [
  'nextEvent',
  'overdue',
  'unreadMail',
])
check('removes what is there', toggleGlance(['nextEvent', 'overdue'], 'nextEvent'), ['overdue'])
check('adds to an empty list', toggleGlance([], 'karmaWeek'), ['karmaWeek'])
const four = ['nextEvent', 'tasksToday', 'overdue', 'unreadMail']
check('a fifth is refused', toggleGlance(four, 'needsYou'), four)
check('but one of four can come off', toggleGlance(four, 'overdue'), [
  'nextEvent',
  'tasksToday',
  'unreadMail',
])
const original = ['nextEvent']
toggleGlance(original, 'overdue')
check('the list passed in is not changed', original, ['nextEvent'])

// ── format ──────────────────────────────────────────────────────────────

// Local dates, at a fixed moment: Saturday 28 November 2026, ten in the morning.
const now = new Date(2026, 10, 28, 10, 0, 0)
const at = (minutes) => new Date(now.getTime() + minutes * 60_000)
const pad = (n) => String(n).padStart(2, '0')
const day = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
const event = (start, end, rest = {}) => ({
  id: 'e1',
  title: 'Standup',
  start: start.toISOString(),
  end: end.toISOString(),
  day: day(start),
  allDay: false,
  ...rest,
})
const read = (stat, data) => formatGlance(stat, data, now)

check(
  'missing data reads as nothing, for every stat',
  GLANCE_STATS.map((k) => read(k.stat, {})),
  GLANCE_STATS.map(() => null),
)

// next event
const soon = read('nextEvent', { nextEvent: event(at(12), at(42)) })
check('under an hour away counts down', soon.value, 'in 12 min')
check('the caption is the title', soon.caption, 'Standup')
ok('the title says it all', soon.title.includes('Standup') && soon.title.includes('12 minutes'))
check(
  'one minute is singular',
  read('nextEvent', { nextEvent: event(at(1), at(30)) }).title.includes('1 minute'),
  true,
)
check(
  'a partial minute rounds up',
  read('nextEvent', { nextEvent: event(new Date(now.getTime() + 30_000), at(30)) }).value,
  'in 1 min',
)
check(
  'an hour away is a time of day',
  read('nextEvent', { nextEvent: event(at(90), at(120)) }).value,
  timeOfDay(at(90)),
)
check('it is on now', read('nextEvent', { nextEvent: event(at(-10), at(20)) }).value, 'Now')
check(
  'one that has ended is not next',
  read('nextEvent', { nextEvent: event(at(-60), at(-30)) }),
  null,
)
const tomorrowAt = new Date(2026, 10, 29, 9, 0, 0)
check(
  'tomorrow is named',
  read('nextEvent', { nextEvent: event(tomorrowAt, new Date(2026, 10, 29, 10, 0, 0)) }).value,
  'Tomorrow',
)
const laterAt = new Date(2026, 11, 1, 9, 0, 0)
check(
  'later in the week is the weekday',
  read('nextEvent', { nextEvent: event(laterAt, new Date(2026, 11, 1, 10, 0, 0)) }).value,
  weekdayShort('2026-12-01'),
)
check(
  'an all-day event today',
  read('nextEvent', {
    nextEvent: event(new Date(2026, 10, 28), new Date(2026, 10, 29), { allDay: true }),
  }).value,
  'Today',
)
check(
  'an all-day event in three days is the weekday',
  read('nextEvent', {
    nextEvent: event(new Date(2026, 11, 1), new Date(2026, 11, 2), { allDay: true }),
  }).value,
  weekdayShort('2026-12-01'),
)
const longTitle = read('nextEvent', {
  nextEvent: event(at(5), at(35), { title: 'Quarterly planning review with the whole team' }),
})
ok('a long title is cut', longTitle.caption.length <= 22 && longTitle.caption.endsWith('…'))
ok(
  'but the tooltip has all of it',
  longTitle.title.includes('Quarterly planning review with the whole team'),
)

check(
  "beyond the week is a short date in the locale's own order",
  read('nextEvent', {
    nextEvent: event(new Date(2026, 11, 10, 9), new Date(2026, 11, 10, 10), { allDay: true }),
  }).value,
  dateFormat({ month: 'short', day: 'numeric' }).format(new Date(2026, 11, 10)),
)
check(
  'an all-day event that began before today is on today',
  read('nextEvent', {
    nextEvent: event(new Date(2026, 10, 26), new Date(2026, 10, 30), { allDay: true }),
  }).value,
  'Today',
)

// karma
check('karma is signed with a plus', read('karmaToday', { karmaToday: 42 }), {
  value: '+42',
  caption: 'today',
  title: 'Karma today: +42',
  tone: 'good',
})
const down = read('karmaWeek', { karmaWeek: -5 })
check('and a real minus', down.value, '−5')
check('a minus is not a hyphen', down.value.includes('-'), false)
check('this week', down.caption, 'this week')
check('a bad week is danger', down.tone, 'danger')
check('nothing earned is plain', read('karmaToday', { karmaToday: 0 }).tone, null)
check('nothing earned reads 0', read('karmaToday', { karmaToday: 0 }).value, '0')

// task counts
const due = read('tasksToday', { tasksToday: 3 })
check('tasks today', [due.value, due.caption, due.tone], ['3', 'due today', null])
check('one task is singular', read('tasksToday', { tasksToday: 1 }).title, '1 task due today')
check('none due is a real 0', read('tasksToday', { tasksToday: 0 }).value, '0')
check('overdue is danger', read('overdue', { overdue: 2 }).tone, 'danger')
check('none overdue is calm', read('overdue', { overdue: 0 }).tone, null)
check('the inbox', read('inboxTasks', { inboxTasks: 7 }).caption, 'in inbox')

// time-sensitive
const ts = (dueDate, extra = {}) => ({
  timeSensitive: { count: 2, next: { id: 't1', title: 'File taxes', dueDate, ...extra } },
})
check('due today is danger', read('timeSensitive', ts('2026-11-28')).tone, 'danger')
check('overdue is danger', read('timeSensitive', ts('2026-11-26')).tone, 'danger')
check('three days is a warning', read('timeSensitive', ts('2026-12-01')).tone, 'warn')
check('further off is calm', read('timeSensitive', ts('2026-12-04')).tone, null)
const overdueTs = read('timeSensitive', ts('2026-11-26'))
ok(
  'it names the soonest and says how late',
  overdueTs.title.includes('File taxes') && overdueTs.title.includes('2 days overdue'),
)
check('count and caption', [overdueTs.value, overdueTs.caption], ['2', 'time-sensitive'])
ok(
  'a time is part of when',
  read('timeSensitive', ts('2026-11-28', { dueTime: '17:00:00' })).title.includes(' at '),
)
check('none coming is a real 0', read('timeSensitive', { timeSensitive: { count: 0 } }).value, '0')
check('and calm', read('timeSensitive', { timeSensitive: { count: 0 } }).tone, null)

// mail
check('unread', read('unreadMail', { unreadMail: 12 }).caption, 'unread')
const needs = read('needsYou', { needsYou: 4 })
check('needs you', [needs.value, needs.caption, needs.tone], ['4', 'need you', 'warn'])
check('none need you is calm', read('needsYou', { needsYou: 0 }).tone, null)

// goals
const goals = read('goalProgress', { goalProgress: { goals: 4, done: 12, total: 31 } })
check('goal progress as a percentage', goals.value, '39%')
check('says what of', goals.caption, 'of goal tasks')
check('the tooltip counts', goals.title, '12 of 31 tasks done across 4 goals')
check(
  'one goal is singular',
  read('goalProgress', { goalProgress: { goals: 1, done: 1, total: 2 } }).title,
  '1 of 2 tasks done across 1 goal',
)
const none = read('goalProgress', { goalProgress: { goals: 0, done: 0, total: 0 } })
check('no goal tasks is a dash', none.value, '—')
check('and not a percentage', none.value.includes('%'), false)

await close()
finish('glance')
