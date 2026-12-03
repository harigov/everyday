// The words for a limit, the form turned into one, and the apps a limit
// may name.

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
  cleanApp,
  parseApps,
  namesNothing,
  limitTargets,
  appChoices,
  matchApps,
  appName,
  IPHONE_ONLY,
  MAX_APP_ID,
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

// Apps, tidied as the core's `limits::clean_app` tidies them.
for (const [raw, want] of [
  ['com.instagram.android', 'com.instagram.android'],
  ['  com.burbn.instagram  ', 'com.burbn.instagram'],
  ['net.whatsapp.WhatsApp', 'net.whatsapp.whatsapp'],
  ['app:com.whatsapp', 'com.whatsapp'],
  ['APP:Com.WhatsApp', 'com.whatsapp'],
  ['app: org.telegram.messenger ', 'org.telegram.messenger'],
  ['my_app-2', 'my_app-2'],
  ['x', 'x'],
]) {
  assert.equal(cleanApp(raw), want, raw)
}
for (const raw of [
  '',
  '   ',
  'app:',
  'app:   ',
  'com.instagram android',
  'https://instagram.com',
  'instagram.com/explore',
  '/usr/bin/firefox',
  'com.instagram:android',
  'com.ïnstagram.android',
  'com.instagram.android\u200b',
  'app:app:com.x',
  'com+instagram',
  // The Kelvin sign lower-cases to a plain k: refused before it can.
  'com.\u212aindle',
]) {
  assert.equal(cleanApp(raw), null, JSON.stringify(raw))
}
assert.equal(cleanApp('a'.repeat(MAX_APP_ID)), 'a'.repeat(MAX_APP_ID))
assert.equal(cleanApp('a'.repeat(MAX_APP_ID + 1)), null)

assert.deepEqual(parseApps('com.whatsapp, App:Com.WhatsApp\napp: org.telegram.messenger  ://x'), {
  apps: ['com.whatsapp', 'org.telegram.messenger'],
  bad: ['://x'],
})
assert.deepEqual(parseApps('   '), { apps: [], bad: [] })

// A form with apps round-trips them; with none it sends them empty, which
// the vault takes as cleared -- a limit with no `apps` at all is one from a
// client older than apps, and keeps what the vault holds for it.
assert.deepEqual(blankDraft().apps, [])
const withApps = limitOf({
  ...blankDraft(),
  sites: 'instagram.com',
  apps: ['com.instagram.android', 'com.instagram.android', 'com.burbn.instagram'],
})
assert.deepEqual(withApps.apps, ['com.instagram.android', 'com.burbn.instagram'], 'repeats go')
assert.deepEqual(draftOf(withApps).apps, ['com.instagram.android', 'com.burbn.instagram'])
assert.deepEqual(limitOf(draftOf(withApps)), withApps, 'an edit that changes nothing keeps them')
assert.deepEqual(limitOf({ ...blankDraft(), sites: 'a.com' }).apps, [], 'no apps: sent empty')
assert.deepEqual(made.apps, [])
assert.deepEqual(
  limitOf({ ...draftOf(withApps), apps: [] }).apps,
  [],
  'the last app taken away is sent as none, not left out',
)
assert.deepEqual(draftOf({ ...base }).apps, [], 'a limit saved before apps existed')
const draftCopy = draftOf(withApps)
draftCopy.apps.push('com.x')
assert.deepEqual(withApps.apps, ['com.instagram.android', 'com.burbn.instagram'], 'a copy')

// Apps alone, and nothing at all: the second covers what an iPhone chose.
const appsOnly = limitOf({ ...blankDraft(), apps: ['com.whatsapp'], dailyMinutes: 20 })
assert.deepEqual(appsOnly.sites, [])
assert.equal(namesNothing({ ...blankDraft(), apps: ['com.whatsapp'] }), false)
assert.equal(namesNothing({ ...blankDraft(), sites: ' , ' }), true)
assert.equal(namesNothing(blankDraft()), true)
const names = { 'com.whatsapp': 'WhatsApp', 'com.instagram.android': 'Instagram' }
const nameOf = (id) => names[id] ?? id
assert.deepEqual(limitTargets(withApps), [
  'instagram.com',
  'com.instagram.android',
  'com.burbn.instagram',
])
assert.equal(limitSummary(appsOnly), 'com.whatsapp · 20 min a day')
assert.equal(limitSummary(appsOnly, nameOf), 'WhatsApp · 20 min a day')
assert.equal(limitTitle(withApps, nameOf), 'instagram.com, Instagram, com.burbn.instagram')
const nothing = { ...base, sites: [], dailyMinutes: 0 }
assert.equal(limitTitle(nothing), IPHONE_ONLY)
assert.equal(limitSummary(nothing), `${IPHONE_ONLY} · Blocked`)
assert.equal(limitTitle({ ...nothing, name: 'Evenings' }), 'Evenings')

// What the Apps field offers: a phone's first, then everything else Screen
// time has seen; sites never.
const row = (key, defaultName, label = null, kind = key.startsWith('site:') ? 'site' : 'app') => ({
  key,
  kind,
  defaultName,
  label,
  suggested: null,
  hosts: [],
  recentSecs: 0,
  lastSeen: null,
})
const item = (key, name) => ({
  key,
  kind: key.startsWith('site:') ? 'site' : 'app',
  name,
  category: null,
  suggested: false,
  secs: 60,
  browserRest: false,
  appId: null,
})
const choices = appChoices(
  [
    row('app:dev.zed.zed', 'Zed'),
    row('site:youtube.com', 'youtube.com'),
    row('app:com.whatsapp', 'WhatsApp'),
    row('app:spotify', 'Spotify', { name: 'Music' }),
    row('app:has space', 'Broken'),
  ],
  [item('app:com.whatsapp', 'WhatsApp'), item('app:com.instagram.android', 'Instagram')],
)
assert.deepEqual(
  choices.map((c) => [c.id, c.name, c.phone]),
  [
    ['com.whatsapp', 'WhatsApp', true],
    ['com.instagram.android', 'Instagram', true],
    ['dev.zed.zed', 'Zed', false],
    ['spotify', 'Music', false],
  ],
)
assert.deepEqual(
  matchApps(choices, '', []).map((c) => c.id),
  ['com.whatsapp', 'com.instagram.android'],
  'with nothing typed, only a phone’s',
)
assert.deepEqual(
  matchApps(choices, '', ['com.whatsapp']).map((c) => c.id),
  ['com.instagram.android'],
  'less what is chosen',
)
assert.deepEqual(
  matchApps(choices, 'MUS', []).map((c) => c.id),
  ['spotify'],
  'by name, any case',
)
assert.deepEqual(
  matchApps(choices, 'o', []).map((c) => c.id),
  ['com.whatsapp', 'com.instagram.android', 'spotify'],
  'by id too, a phone’s first',
)
assert.equal(matchApps(choices, 'o', [], 1).length, 1)
assert.equal(appName('com.instagram.android', choices), 'Instagram')
assert.equal(appName('com.unknown', choices), 'com.unknown')

await close()
console.log('site-limits: all checks passed')
