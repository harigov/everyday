// The words for a website limit, and the form turned into one.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: m, close } = await load('/src/lib/site-limits.ts')
const {
  limitSummary,
  limitDetail,
  limitTitle,
  daysWords,
  parseSites,
  limitOf,
  draftOf,
  blankDraft,
  newLimitId,
  kindOf,
} = m

const base = {
  id: 'a',
  name: '',
  sites: ['youtube.com'],
  enabled: true,
  dailyMinutes: null,
  sessionMinutes: null,
  sessionsPerDay: null,
  cooldownMinutes: null,
  days: [],
  windowStart: null,
  windowEnd: null,
}

assert.equal(
  limitSummary({ ...base, sites: ['youtube.com', 'reddit.com'], dailyMinutes: 30 }),
  'youtube.com, reddit.com · 30 min a day',
)
assert.equal(
  limitSummary({
    ...base,
    sites: ['news.ycombinator.com'],
    sessionMinutes: 15,
    sessionsPerDay: 3,
    days: [1, 2, 3, 4, 5],
    windowStart: '09:00',
    windowEnd: '17:00',
  }),
  'news.ycombinator.com · 3 sessions of 15 min, weekdays 9:00–17:00',
)
assert.equal(
  limitDetail({
    ...base,
    dailyMinutes: 0,
    days: [1, 2, 3, 4, 5],
    windowStart: '09:00',
    windowEnd: '17:00',
  }),
  'Blocked on weekdays 9:00–17:00',
)
assert.equal(limitDetail({ ...base, dailyMinutes: 0 }), 'Blocked')
assert.equal(limitDetail({ ...base, sessionMinutes: 10 }), 'Sessions of 10 min')
assert.equal(
  limitDetail({ ...base, sessionMinutes: 10, sessionsPerDay: 1, cooldownMinutes: 30 }),
  '1 session of 10 min, 30 min apart',
)
assert.equal(
  limitDetail({ ...base, sessionMinutes: 10, sessionsPerDay: 2, dailyMinutes: 20 }),
  '2 sessions of 10 min, 20 min a day',
)
assert.equal(limitDetail({ ...base, dailyMinutes: 45, days: [6, 7] }), '45 min a day, weekends')
assert.equal(limitDetail({ ...base, dailyMinutes: 45, days: [1, 3] }), '45 min a day, Mon, Wed')
assert.equal(daysWords([1, 2, 3, 4, 5, 6, 7]), '')
assert.equal(limitTitle({ ...base, name: ' Social ' }), 'Social')
assert.equal(limitTitle({ ...base, sites: ['a.com', 'b.com'] }), 'a.com, b.com')

assert.deepEqual(parseSites('https://www.youtube.com/watch?v=1, Reddit.com\nreddit.com  x.org'), [
  'https://www.youtube.com/watch?v=1',
  'Reddit.com',
  'x.org',
])

assert.match(newLimitId(), /^[A-Za-z0-9]{1,12}$/)

// Form → limit → form.
const d = {
  ...blankDraft(),
  sites: 'a.com, b.com',
  kind: 'sessions',
  cooldownMinutes: 0,
  days: [5, 1],
  useWindow: true,
}
const made = limitOf(d)
assert.deepEqual(made.sites, ['a.com', 'b.com'])
assert.equal(made.sessionMinutes, 15)
assert.equal(made.sessionsPerDay, 3)
assert.equal(made.cooldownMinutes, null, 'no break is none')
assert.equal(made.dailyMinutes, null)
assert.deepEqual(made.days, [1, 5])
assert.equal(made.windowStart, '09:00')
assert.equal(kindOf(made), 'sessions')
assert.equal(limitOf({ ...blankDraft(), sites: 'a.com', kind: 'block' }).dailyMinutes, 0)
const minutes = limitOf({ ...blankDraft(), sites: 'a.com', kind: 'minutes', dailyMinutes: 20 })
assert.equal(minutes.sessionMinutes, null)
assert.equal(minutes.windowStart, null)
assert.equal(draftOf(made).kind, 'sessions')
assert.equal(draftOf(made).sites, 'a.com\nb.com')

// A limit with sessions and a day's minutes too (the core allows both) keeps
// both through an edit that changes nothing else.
const both = { ...made, dailyMinutes: 30 }
assert.equal(limitOf(draftOf(both)).dailyMinutes, 30, 'the daily cap survives an edit')
assert.equal(limitOf(draftOf({ ...made, dailyMinutes: 0 })).dailyMinutes, 0)
assert.equal(limitOf(draftOf(made)).dailyMinutes, null)

await close()
console.log('site-limits: all checks passed')
