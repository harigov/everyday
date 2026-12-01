// The words feedback is shown in: the talk-time line and what a note is about.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: fmt, close } = await load('/src/lib/growth-format.ts')
const { talkLine, aboutLabel } = fmt

const stats = {
  minutes: 30,
  speakers: 3,
  yourShare: 0.64,
  yourWords: 640,
  theirWords: 360,
  yourQuestions: 3,
  theirQuestions: 9,
  longestMinutes: 4.2,
}

assert.equal(
  talkLine(stats),
  'You spoke 64% of the words · asked 3 questions (others 9) · longest stretch 4 min',
)
assert.match(talkLine({ ...stats, yourQuestions: 1 }), /asked 1 question \(/)
assert.match(talkLine({ ...stats, yourQuestions: 0 }), /asked 0 questions/)
assert.match(talkLine({ ...stats, longestMinutes: 0.4 }), /longest stretch under a minute$/)
assert.doesNotMatch(talkLine({ ...stats, longestMinutes: 0 }), /longest/)
assert.match(talkLine({ ...stats, yourWords: 0, yourShare: 0 }), /^You did not speak/)
assert.match(talkLine({ ...stats, yourShare: 0.6449 }), /65%|64%/)

assert.equal(aboutLabel({ type: 'person', email: 'sam@example.com', name: 'Sam Lee' }), 'Sam Lee')
assert.equal(
  aboutLabel({ type: 'person', email: 'sam@example.com', name: null }),
  'sam@example.com',
)
assert.equal(
  aboutLabel({ type: 'person', email: 'sam@example.com', name: '  ' }),
  'sam@example.com',
)
assert.equal(
  aboutLabel({ type: 'meeting', noteId: 'n', title: 'Weekly sync' }),
  'the meeting “Weekly sync”',
)
assert.equal(aboutLabel({ type: 'story', key: 'k', title: 'The pre-mortem' }), '“The pre-mortem”')

await close()
console.log('growth-format: all checks passed')
