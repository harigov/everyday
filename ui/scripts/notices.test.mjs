// Behaviour checks for the words notices are shown in -- see `lib/notices.ts`.
//
// Every clock is passed in, and every time a sentence names is worked out
// with `format.ts`'s own helpers rather than written out here, so this reads
// the same on a 12-hour clock and a 24-hour one, and in any time zone: the
// dates are made in local time, never in UTC.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

stubBrowser({ window: globalThis, location: new URL('http://localhost/'), navigator: true })

const {
  modules: [lib, format, time],
  close,
} = await load(['/src/lib/notices.ts', '/src/lib/format.ts', '/src/lib/time.ts'])
const {
  URGENCIES,
  CHOOSABLE_CHANNELS,
  UNTIL_CHOICES,
  channelLabel,
  urgencyLabel,
  urgencyHint,
  stateLabel,
  whenText,
  untilText,
  sourceName,
  requestText,
  activeRequests,
  isAway,
  awayText,
  deliveryLine,
  answeredText,
  needsYou,
  sortNotices,
  recommendedAnswer,
  mayEscalate,
  answerWay,
} = lib
const { timeOfDay, friendlyDate } = format
const { isoDate } = time

/** Three in the afternoon on 3 December 2026, wherever this runs. */
const now = new Date(2026, 11, 3, 15, 0, 0)
const minutesBefore = (n) => new Date(now.getTime() - n * 60_000).toISOString()

const SOURCES = [
  {
    key: 'helpers',
    name: 'Agents and helpers',
    urgency: 'normal',
    about: '',
    ownAction: false,
  },
  { key: 'jobs', name: 'Background work', urgency: 'normal', about: '', ownAction: false },
  { key: 'mail', name: 'Mail', urgency: 'normal', about: '', ownAction: false },
]

/** A notice with only what a case is about filled in. */
function notice(extra = {}) {
  return {
    id: 'n',
    source: 'helpers',
    title: 'brave chipmunk · Paseo',
    text: 'It finished.',
    urgency: 'normal',
    state: 'open',
    createdAt: minutesBefore(10),
    updatedAt: minutesBefore(10),
    ...extra,
  }
}

// ── Labels ─────────────────────────────────────────────────────────────

assert.deepEqual(URGENCIES, ['low', 'normal', 'high', 'critical'])
assert.ok(!CHOOSABLE_CHANNELS.includes('thread'), 'the thread is a record, not a way to be told')
assert.ok(CHOOSABLE_CHANNELS.includes('voice') && CHOOSABLE_CHANNELS.includes('chat'))
assert.equal(UNTIL_CHOICES[0].type, 'voiceEnds')

assert.equal(channelLabel('voice'), 'Voice')
assert.equal(channelLabel('chat'), 'Your chat')
assert.equal(channelLabel(null), 'Wherever you are', 'no channel is the router choosing')
assert.equal(channelLabel(undefined), 'Wherever you are')

assert.equal(urgencyLabel('low'), 'Low')
assert.equal(urgencyLabel('high'), 'Needs you')
assert.equal(urgencyLabel('critical'), 'Must reach you')
assert.equal(urgencyLabel(null), 'Normal', 'no urgency is the default one')
assert.match(urgencyHint('critical'), /call/)

assert.equal(stateLabel('answered'), 'Answered')
assert.equal(stateLabel('resolved'), 'Over')

assert.equal(sourceName('helpers', SOURCES), 'Agents and helpers')
assert.equal(sourceName('*', SOURCES), 'Everything')
assert.equal(sourceName('nope', SOURCES), 'nope', 'an unknown key is shown as it is')

// ── When ───────────────────────────────────────────────────────────────

assert.equal(whenText(minutesBefore(0), now), 'just now')
assert.equal(whenText(minutesBefore(2), now), '2 min ago')
assert.equal(whenText(minutesBefore(150), now), '2 hours ago')
{
  const old = new Date(2026, 11, 1, 9, 41)
  assert.equal(
    whenText(old.toISOString(), now),
    `${friendlyDate(isoDate(old), now)}, ${timeOfDay(old)}`,
    'older than a day: the day and the time, in the person’s own clock',
  )
}
assert.equal(whenText('not a time', now), '')

// ── Until ──────────────────────────────────────────────────────────────

assert.equal(untilText({ type: 'stop' }, now), 'until you tell me to stop')
assert.equal(untilText({ type: 'endOfDay' }, now), 'until the end of your day')
assert.equal(untilText({ type: 'voiceEnds' }, now), 'until you end voice mode')
assert.equal(untilText({ type: 'backAtDesk' }, now), "until you're back at your desk")
{
  const later = new Date(2026, 11, 3, 18, 40)
  assert.equal(
    untilText({ type: 'at', at: later.toISOString() }, now),
    `until ${timeOfDay(later)}`,
    'today: only the time',
  )
  const tomorrow = new Date(2026, 11, 4, 9, 0)
  assert.equal(
    untilText({ type: 'at', at: tomorrow.toISOString() }, now),
    `until tomorrow ${timeOfDay(tomorrow)}`,
  )
  const friday = new Date(2026, 11, 11, 9, 0)
  assert.equal(
    untilText({ type: 'at', at: friday.toISOString() }, now),
    `until ${friendlyDate(isoDate(friday), now)}, ${timeOfDay(friday)}`,
  )
}

// ── Standing requests ─────────────────────────────────────────────────

// Word for word `StandingRequest::in_words`.
assert.equal(
  requestText({ source: 'helpers', channel: 'voice', until: { type: 'voiceEnds' } }, SOURCES, now),
  'Agents and helpers, by voice, until you end voice mode',
)
assert.equal(
  requestText(
    { source: 'helpers', about: 'brave chipmunk', channel: 'chat', until: { type: 'endOfDay' } },
    SOURCES,
    now,
  ),
  'Agents and helpers (brave chipmunk), in your chat, until the end of your day',
)
assert.equal(
  requestText({ source: '*', until: { type: 'stop' } }, SOURCES, now),
  'everything, wherever you are, until you tell me to stop',
)
assert.equal(
  requestText({ source: 'gone', channel: 'call', until: { type: 'backAtDesk' } }, SOURCES, now),
  "gone, by calling you, until you're back at your desk",
)
assert.equal(
  requestText({ source: 'jobs', channel: 'brief', until: { type: 'stop' } }, SOURCES, now),
  'Background work, in your brief, until you tell me to stop',
)

{
  const settings = {
    standing: [
      { id: 'a', source: 'jobs', until: { type: 'stop' }, createdAt: minutesBefore(60) },
      {
        id: 'b',
        source: 'helpers',
        until: { type: 'stop' },
        createdAt: minutesBefore(5),
        endedAt: minutesBefore(1),
        endedWhy: 'you asked me to stop',
      },
      { id: 'c', source: 'mail', until: { type: 'stop' }, createdAt: minutesBefore(20) },
    ],
    prefs: [],
    limitPerHour: 8,
  }
  assert.deepEqual(
    activeRequests(settings).map((r) => r.id),
    ['c', 'a'],
    'the ones that hold, newest first',
  )
  assert.deepEqual(activeRequests(null), [])

  assert.equal(isAway(settings, now), false)
  assert.equal(isAway({ ...settings, away: { since: minutesBefore(30) } }, now), true)
  const back = new Date(2026, 11, 3, 17, 0)
  const out = { since: minutesBefore(30), until: back.toISOString(), said: 'out until five' }
  assert.equal(isAway({ ...settings, away: out }, now), true)
  assert.equal(
    isAway({ ...settings, away: { ...out, until: minutesBefore(1) } }, now),
    false,
    'the time they gave has come',
  )
  assert.equal(awayText(out, now), `Away until ${timeOfDay(back)}`)
  const left = new Date(2026, 11, 3, 13, 15)
  assert.equal(awayText({ since: left.toISOString() }, now), `Away since ${timeOfDay(left)}`)
}

// ── Where a notice went ───────────────────────────────────────────────

assert.equal(
  deliveryLine(notice({ deliveries: [{ channel: 'voice', at: minutesBefore(2), ok: true }] }), now),
  'Told by voice · 2 min ago',
)
assert.equal(
  deliveryLine(
    notice({
      deliveries: [
        { channel: 'desktop', at: minutesBefore(9), ok: true },
        { channel: 'thread', at: minutesBefore(1), ok: true },
        { channel: 'chat', at: minutesBefore(4), ok: true },
      ],
    }),
    now,
  ),
  'Sent to your chat · 4 min ago',
  'the newest place that counts; a thread line does not',
)
assert.equal(deliveryLine(notice({ held: true }), now), 'Kept for your brief')
assert.equal(
  deliveryLine(notice({ deliveries: [{ channel: 'brief', at: minutesBefore(3), ok: true }] }), now),
  'Kept for your brief',
)
assert.equal(deliveryLine(notice({ legacy: true }), now), 'Delivered as before')
assert.equal(
  deliveryLine(
    notice({ legacy: true, deliveries: [{ channel: 'desktop', at: minutesBefore(5), ok: true }] }),
    now,
  ),
  'Shown on the desktop · 5 min ago',
  'where today’s path delivered it, when it said',
)
assert.equal(
  deliveryLine(
    notice({
      deliveries: [{ channel: 'voice', at: minutesBefore(1), ok: false, detail: 'no voice open' }],
    }),
    now,
  ),
  'Could not reach you by voice: no voice open',
)
assert.equal(
  deliveryLine(
    notice({ legacy: true, deliveries: [{ channel: 'voice', at: minutesBefore(1), ok: false }] }),
    now,
  ),
  'Delivered as before',
  'a failure on top of today’s own delivery is not the headline',
)
assert.equal(
  deliveryLine(
    notice({ deliveries: [{ channel: 'thread', at: minutesBefore(0), ok: true }] }),
    now,
  ),
  'Written in the thread · just now',
)
assert.equal(deliveryLine(notice(), now), 'Not told yet')

// ── Answers ────────────────────────────────────────────────────────────

const asked = notice({
  answers: [
    { label: 'Allow', value: 'allow' },
    { label: 'Deny', value: 'deny' },
  ],
  recommended: 0,
})
assert.deepEqual(recommendedAnswer(asked), { label: 'Allow', value: 'allow' })
assert.equal(recommendedAnswer(notice()), undefined)
assert.equal(recommendedAnswer({ ...asked, recommended: 5 }), undefined)

assert.equal(answeredText(asked), '', 'nothing said before it is answered')
assert.equal(
  answeredText({
    ...asked,
    state: 'answered',
    answer: { value: 'allow', by: 'voice', at: minutesBefore(1), outcome: 'It went ahead.' },
  }),
  'You answered “Allow” · It went ahead.',
)
assert.equal(
  answeredText({
    ...notice(),
    state: 'answered',
    answer: { value: 'Ship it', by: 'desktop', at: minutesBefore(1) },
  }),
  'You answered “Ship it”',
)

// ── What needs the person, and the order ──────────────────────────────

assert.equal(needsYou(asked), true, 'open with answers')
assert.equal(needsYou(notice({ urgency: 'high' })), true, 'open and high')
assert.equal(needsYou(notice({ urgency: 'critical' })), true)
assert.equal(needsYou(notice()), false, 'open, normal, nothing to answer')
assert.equal(needsYou(notice({ answers: [] })), false)
assert.equal(needsYou({ ...asked, state: 'answered' }), false, 'answered needs nothing')
assert.equal(needsYou(notice({ urgency: 'critical', state: 'expired' })), false)
assert.equal(
  needsYou(notice({ urgency: 'high', legacy: true })),
  false,
  'a plain notification the old path showed is never waiting on them',
)
assert.equal(
  needsYou(notice({ urgency: 'high', legacy: true, reply: { type: 'question', id: 'c1' } })),
  true,
  'a question a turn waits on is, legacy or not',
)

{
  const list = [
    notice({ id: 'old-info', createdAt: minutesBefore(50) }),
    notice({ id: 'high-old', urgency: 'high', createdAt: minutesBefore(40) }),
    notice({ id: 'new-info', createdAt: minutesBefore(1) }),
    notice({ id: 'critical', urgency: 'critical', createdAt: minutesBefore(30) }),
    notice({ id: 'high-new', urgency: 'high', createdAt: minutesBefore(5) }),
    notice({ id: 'done', urgency: 'critical', state: 'answered', createdAt: minutesBefore(2) }),
    { ...asked, id: 'asks', createdAt: minutesBefore(3) },
  ]
  const before = list.map((n) => n.id)
  assert.deepEqual(
    sortNotices(list).map((n) => n.id),
    ['critical', 'high-new', 'high-old', 'asks', 'new-info', 'done', 'old-info'],
    'what needs you, most urgent then newest; then the rest, newest first',
  )
  assert.deepEqual(
    list.map((n) => n.id),
    before,
    'the list handed in is left alone',
  )
}

// ── What may be escalating, and so is never marked seen by being drawn ──

{
  const settings = (extra = {}) => ({
    standing: [],
    prefs: [],
    away: null,
    limitPerHour: 8,
    ...extra,
  })
  assert.equal(mayEscalate(notice({ urgency: 'critical' }), settings()), true, 'critical itself')
  assert.equal(mayEscalate(notice({ urgency: 'critical' }), null), true, 'before settings are read')
  assert.equal(
    mayEscalate(notice({ urgency: 'high' }), settings()),
    false,
    'high does not escalate',
  )
  assert.equal(mayEscalate(notice(), null), false)
  assert.equal(
    mayEscalate(notice({ urgency: 'critical', state: 'answered' }), settings()),
    false,
    'an answered one is over',
  )
  assert.equal(
    mayEscalate(
      notice({ urgency: 'critical', answer: { value: 'allow', by: 'chat', at: minutesBefore(1) } }),
      settings(),
    ),
    false,
  )

  // The person's choice for the source makes it must-reach, whatever its own.
  const chose = settings({ prefs: [{ source: 'helpers', urgency: 'critical' }] })
  assert.equal(mayEscalate(notice({ urgency: 'high' }), chose), true, 'Must reach you, chosen')
  assert.equal(mayEscalate(notice({ source: 'mail' }), chose), false, 'another source')

  // A standing request that held when the notice came, ended since or not.
  const request = (extra) => ({
    id: 'r',
    source: 'helpers',
    until: { type: 'stop' },
    urgency: 'critical',
    createdAt: minutesBefore(30),
    ...extra,
  })
  const holding = (r) => settings({ standing: [r] })
  assert.equal(mayEscalate(notice(), holding(request())), true, 'a must-reach standing request')
  assert.equal(mayEscalate(notice(), holding(request({ source: '*' }))), true, 'about everything')
  assert.equal(mayEscalate(notice(), holding(request({ urgency: 'high' }))), false)
  assert.equal(
    mayEscalate(notice(), holding(request({ endedAt: minutesBefore(5) }))),
    true,
    'ended after it came: the router decided while it held',
  )
  assert.equal(
    mayEscalate(notice(), holding(request({ endedAt: minutesBefore(20) }))),
    false,
    'ended before it came',
  )
  assert.equal(
    mayEscalate(notice(), holding(request({ createdAt: minutesBefore(5) }))),
    false,
    'made after it came',
  )
}

// ── How a notice is answered from Settings ────────────────────────────

{
  assert.deepEqual(answerWay(asked), { way: 'buttons' }, 'its answers')
  assert.deepEqual(
    answerWay(
      notice({ reply: { type: 'helper', connection: 'Paseo', helper: 'a', ask: 'words' } }),
    ),
    { way: 'words' },
    'a helper that takes words',
  )
  const question = answerWay(notice({ reply: { type: 'question', id: 'call-1' } }))
  assert.equal(question.way, 'none', 'a question is answered where it was asked')
  assert.match(question.note, /on its card, or in your chat/)
  assert.match(answerWay(notice({ reply: { type: 'job', job: 'j' } })).note, /about a job/)
  assert.match(
    answerWay(notice({ reply: { type: 'conversation', conversation: 'c' } })).note,
    /its conversation/,
  )
  assert.match(answerWay(notice({ reply: { type: 'none' } })).note, /clears by itself/)
  assert.match(answerWay(notice()).note, /clears by itself/, 'no reply at all')
}

console.log('notices: all checks passed')
await close()
