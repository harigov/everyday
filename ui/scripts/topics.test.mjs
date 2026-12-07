// `lib/topics.ts`, the pure rules behind an episode's topics and ads in the
// player, and the mock's half of them (`lib/mock-feed.ts`): the topics the
// demo's episodes have, and Find landing as `story.topics`.
//
// None of these rules throws when it is wrong. A topic named a second early,
// an ad drawn a stretch too long, a "previous" that goes nowhere, a skip that
// lands inside the next ad: each is something somebody sees or hears wrongly,
// and the only place it shows is here.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const {
  modules: [rules, mock],
  close,
} = await load(['/src/lib/topics.ts', '/src/lib/mock-feed.ts'])

const {
  adAt,
  adLeftLabel,
  endOf,
  heardMs,
  nextStart,
  previousStart,
  segmentsOf,
  skippedLabel,
  topicIndexAt,
  topicsState,
} = rules
const { mockFindTopics, mockGetStory, mockListeningWork, mockRemoveEpisodeDownload } = mock

const S = 1000
const list = [
  { startMs: 0, title: 'Opening' },
  { startMs: 100 * S, title: 'Second' },
  { startMs: 200 * S, title: 'Third' },
]

/** Every stretch as `kind:index start-end` in seconds, to read a list at a glance. */
const shown = (segments) =>
  segments.map((s) => `${s.kind}:${s.index} ${s.startMs / S}-${s.endMs / S}`)

/** Whether `segments` cover `[0, duration]` once: no gap, no overlap, nothing empty. */
function covers(segments, duration) {
  let at = 0
  for (const s of segments) {
    assert.equal(s.startMs, at, `a stretch begins where the last ended: ${shown(segments)}`)
    assert.ok(s.endMs > s.startMs, 'nothing empty is drawn')
    at = s.endMs
  }
  assert.equal(at, duration, 'and the last ends at the end')
}

// ── which topic ──────────────────────────────────────────────────────────

{
  assert.equal(topicIndexAt([], 0), -1, 'no topics, no topic')
  assert.equal(topicIndexAt(list, 0), 0)
  assert.equal(topicIndexAt(list, 100 * S - 1), 0, 'a moment before the next, still the first')
  assert.equal(topicIndexAt(list, 100 * S), 1, 'a topic is playing from its first moment')
  assert.equal(topicIndexAt(list, 150 * S), 1)
  assert.equal(topicIndexAt(list, 200 * S), 2)
  assert.equal(topicIndexAt(list, 10_000 * S), 2, 'the last runs to the end')
  const late = [{ startMs: 5 * S, title: 'Late' }, ...list.slice(1)]
  assert.equal(topicIndexAt(late, 2 * S), -1, 'before the first is no topic')
  // A long list, so the search has more than a step or two to take.
  const many = Array.from({ length: 60 }, (_, i) => ({ startMs: i * 60 * S, title: `T${i}` }))
  for (const i of [0, 1, 29, 30, 58, 59]) {
    assert.equal(topicIndexAt(many, i * 60 * S), i)
    assert.equal(topicIndexAt(many, i * 60 * S + 59 * S), i)
  }
}

// ── where a topic ends ───────────────────────────────────────────────────

{
  assert.equal(endOf(list, 0, 300 * S), 100 * S, 'where the next begins')
  assert.equal(endOf(list, 1, 300 * S), 200 * S)
  assert.equal(endOf(list, 2, 300 * S), 300 * S, 'the last, at the end')
  assert.equal(endOf(list, 2, 0), 200 * S, 'the length not known yet: never before it began')
  assert.equal(endOf(list, 3, 300 * S), 0, 'no such topic')
  assert.equal(endOf(list, -1, 300 * S), 0)
  assert.equal(endOf([], 0, 300 * S), 0)
}

// ── which ad ─────────────────────────────────────────────────────────────

{
  const ads = [
    { startMs: 90 * S, endMs: 120 * S, sponsor: 'Acme' },
    { startMs: 250 * S, endMs: 280 * S },
  ]
  assert.equal(adAt([], 0), null)
  assert.equal(adAt(ads, 90 * S - 1), null, 'not before it begins')
  assert.equal(adAt(ads, 90 * S), ads[0], 'from its first moment')
  assert.equal(adAt(ads, 120 * S - 1), ads[0])
  assert.equal(adAt(ads, 120 * S), null, 'where the show carries on is not the ad')
  assert.equal(adAt(ads, 200 * S), null, 'between two')
  assert.equal(adAt(ads, 260 * S), ads[1])
}

// ── the scrubber's stretches ─────────────────────────────────────────────

{
  assert.deepEqual(segmentsOf(list, [], 0), [], 'nothing while the length is not known')
  assert.deepEqual(
    segmentsOf([], [{ startMs: 0, endMs: 10 * S }], 300 * S),
    [],
    'nor with no topics',
  )

  // No ads: one stretch a topic.
  const plain = segmentsOf(list, [], 300 * S)
  assert.deepEqual(shown(plain), ['topic:0 0-100', 'topic:1 100-200', 'topic:2 200-300'])
  covers(plain, 300 * S)

  // An ad inside a topic cuts it in two, both halves the same topic.
  const inside = segmentsOf(list, [{ startMs: 130 * S, endMs: 160 * S }], 300 * S)
  assert.deepEqual(shown(inside), [
    'topic:0 0-100',
    'topic:1 100-130',
    'ad:0 130-160',
    'topic:1 160-200',
    'topic:2 200-300',
  ])
  covers(inside, 300 * S)

  // An ad across a boundary takes the end of one and the start of the next.
  const across = segmentsOf(list, [{ startMs: 90 * S, endMs: 120 * S }], 300 * S)
  assert.deepEqual(shown(across), [
    'topic:0 0-90',
    'ad:0 90-120',
    'topic:1 120-200',
    'topic:2 200-300',
  ])
  covers(across, 300 * S)

  // At the very start, and running to the end; an ad's place is its place in `ads`.
  const edges = segmentsOf(
    list,
    [
      { startMs: 0, endMs: 20 * S },
      { startMs: 280 * S, endMs: 300 * S },
    ],
    300 * S,
  )
  assert.deepEqual(shown(edges), [
    'ad:0 0-20',
    'topic:0 20-100',
    'topic:1 100-200',
    'topic:2 200-280',
    'ad:1 280-300',
  ])
  covers(edges, 300 * S)

  // An ad that covers a whole topic leaves nothing of it.
  const whole = segmentsOf(list, [{ startMs: 100 * S, endMs: 200 * S }], 300 * S)
  assert.deepEqual(shown(whole), ['topic:0 0-100', 'ad:0 100-200', 'topic:2 200-300'])
  covers(whole, 300 * S)

  // A recording shorter than its topics say: nothing past its end.
  const short = segmentsOf(list, [{ startMs: 140 * S, endMs: 400 * S }], 150 * S)
  assert.deepEqual(shown(short), ['topic:0 0-100', 'topic:1 100-140', 'ad:0 140-150'])
  covers(short, 150 * S)

  // Ads out of order, one overlapping another: in time order, never on top of each other.
  const tangled = segmentsOf(
    list,
    [
      { startMs: 220 * S, endMs: 240 * S },
      { startMs: 50 * S, endMs: 70 * S },
      { startMs: 60 * S, endMs: 80 * S },
    ],
    300 * S,
  )
  assert.deepEqual(shown(tangled), [
    'topic:0 0-50',
    'ad:1 50-70',
    'ad:2 70-80',
    'topic:0 80-100',
    'topic:1 100-200',
    'topic:2 200-220',
    'ad:0 220-240',
    'topic:2 240-300',
  ])
  covers(tangled, 300 * S)

  // A first topic that begins late still draws from the start: nothing is left blank.
  const late = segmentsOf([{ startMs: 5 * S, title: 'Late' }], [], 60 * S)
  assert.deepEqual(shown(late), ['topic:0 0-60'])
}

// ── next and previous ────────────────────────────────────────────────────

{
  assert.equal(nextStart(list, 0), 100 * S)
  assert.equal(nextStart(list, 150 * S), 200 * S)
  assert.equal(nextStart(list, 250 * S), null, 'nothing after the last')
  assert.equal(nextStart([], 0), null)

  assert.equal(previousStart(list, 150 * S), 100 * S, 'well into a topic: back to its start')
  assert.equal(previousStart(list, 103 * S), 0, 'only just begun: the one before')
  assert.equal(previousStart(list, 105 * S), 0, 'five seconds in is still only just begun')
  assert.equal(previousStart(list, 106 * S), 100 * S)
  assert.equal(previousStart(list, 2 * S), 0, 'the first goes to its own start')
  assert.equal(previousStart(list, 60 * S), 0)
  assert.equal(previousStart([{ startMs: 10 * S, title: 'Late' }], 3 * S), 0)
  assert.equal(previousStart([], 50 * S), null)
}

// ── the state ────────────────────────────────────────────────────────────

{
  const found = { topics: list, ads: [], origin: 'model', from: 'f', madeAt: '' }
  const work = (kind, state, extra = {}) => ({ kind, storyId: 's', title: 't', state, ...extra })
  const base = { episode: true, topics: null, on: true }

  assert.equal(topicsState({ ...base, episode: false }), 'none', 'no episode, nothing to say')
  assert.equal(topicsState({ ...base, episode: false, topics: found }), 'none')
  assert.equal(topicsState({ ...base, topics: found }), 'ready')
  assert.equal(topicsState({ ...base, topics: found, on: false }), 'ready', 'found ones are kept')
  assert.equal(topicsState(base), 'waiting')
  assert.equal(topicsState({ ...base, on: false }), 'off')
  assert.equal(
    topicsState({ ...base, on: false, transcript: work('transcript', 'working') }),
    'off',
    'a transcript made for its own sake brings no topics while they are off',
  )
  assert.equal(topicsState({ ...base, transcript: work('transcript', 'working') }), 'transcribing')
  assert.equal(
    topicsState({ ...base, transcript: work('transcript', 'failed') }),
    'failed',
    'the topics wait on a transcript that could not be made: said, with Find to try both again',
  )
  assert.equal(topicsState({ ...base, finding: work('topics', 'waiting') }), 'finding')
  assert.equal(topicsState({ ...base, finding: work('topics', 'working') }), 'finding')
  assert.equal(topicsState({ ...base, asking: true }), 'finding', 'Find pressed, list not read')
  assert.equal(topicsState({ ...base, finding: work('topics', 'failed') }), 'failed')
  assert.equal(
    topicsState({ ...base, on: false, asking: true }),
    'finding',
    'Find asks whatever the setting says',
  )
  assert.equal(topicsState({ ...base, on: false, finding: work('topics', 'failed') }), 'failed')
  assert.equal(
    topicsState({
      ...base,
      transcript: work('transcript', 'working'),
      finding: work('topics', 'waiting'),
    }),
    'transcribing',
    'the topics wait on the transcript',
  )
}

// ── listening, and words ─────────────────────────────────────────────────

{
  assert.equal(heardMs(undefined), 0)
  assert.equal(heardMs([]), 0)
  assert.equal(
    heardMs([
      { startMs: 0, endMs: 15 * S },
      { startMs: 60 * S, endMs: 70 * S },
    ]),
    25 * S,
  )

  assert.equal(adLeftLabel(42 * S), 'Ad · 0:42 left')
  assert.equal(adLeftLabel(41_200), 'Ad · 0:42 left', 'rounded up')
  assert.equal(adLeftLabel(300), 'Ad · 0:01 left', 'never 0:00 while it still plays')
  assert.equal(adLeftLabel(-5), 'Ad · 0:00 left')
  assert.equal(adLeftLabel(95 * S), 'Ad · 1:35 left')

  assert.equal(skippedLabel({ sponsor: '  Acme \n Tea ' }), 'Skipped an ad for Acme Tea')
  assert.equal(skippedLabel({}), 'Skipped an ad')
  assert.equal(skippedLabel({ sponsor: '   ' }), 'Skipped an ad')
}

// ── the mock ─────────────────────────────────────────────────────────────

/** Ask the list of work until a piece of it is over, which is how the mock moves it along. */
function finish(kind, story) {
  for (let i = 0; i < 20; i++) {
    if (!mockListeningWork().some((w) => w.kind === kind && w.storyId === story)) return
  }
  assert.fail(`${kind} work for ${story} never finished`)
}

{
  // Episode 40 came with its own chapters: topics and an ad, where it was left.
  const night = mockGetStory('st-18')
  assert.equal(night.topics.origin, 'chapters')
  assert.equal(night.topics.from, night.files.media, 'read from the recording')
  assert.ok(night.topics.topics.length >= 4 && night.topics.topics.length <= 6)
  assert.equal(night.topics.topics[0].startMs, 0, 'the first from the start')
  const length = night.media.durationMs
  for (const [i, t] of night.topics.topics.entries()) {
    assert.ok(t.startMs < length, 'every topic inside the episode')
    if (i > 0) assert.ok(t.startMs > night.topics.topics[i - 1].startMs, 'in order')
  }
  assert.equal(night.topics.ads.length, 1)
  const [ad] = night.topics.ads
  assert.ok(adAt(night.topics.ads, 3 * 60 * S), 'the place it was left, 3:00, is in the ad')
  assert.ok(
    night.topics.topics.some((t) => t.startMs === ad.endMs),
    'a topic begins where the ad ends, not inside it',
  )

  // Episode 41 has none until Find.
  assert.equal(mockGetStory('st-17').topics, undefined)
  mockFindTopics('st-17')
  const asked = mockListeningWork().find((w) => w.kind === 'topics' && w.storyId === 'st-17')
  assert.ok(asked, 'Find is work, which the list shows')
  assert.equal(mockGetStory('st-17').topics, undefined, 'and is not there yet')
  finish('topics', 'st-17')
  const clocks = mockGetStory('st-17')
  assert.equal(clocks.topics.origin, 'model', 'read from its transcript')
  assert.equal(clocks.topics.from, clocks.files.transcript)
  assert.ok(clocks.topics.topics.length >= 2)
  assert.equal(clocks.topics.topics[0].startMs, 0)
  assert.equal(clocks.topics.ads.length, 1)
  const span = clocks.media.durationMs
  const drawn = segmentsOf(clocks.topics.topics, clocks.topics.ads, span)
  covers(drawn, span)
  assert.ok(drawn.some((s) => s.kind === 'ad'))

  // Refused, in a sentence, for what is no episode and for one with nothing to find them in.
  assert.throws(() => mockFindTopics('st-1'), { code: 'invalid', message: /not an episode/ })
  mockRemoveEpisodeDownload('st-18')
  assert.equal(mockGetStory('st-18').topics, undefined, 'topics go with the last file')
  assert.throws(() => mockFindTopics('st-18'), { code: 'invalid', message: /nothing to find/ })
}

await close()
console.log('topics: all checks passed')
