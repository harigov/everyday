// Behaviour checks for the Memory view's logic and the mock that stands in
// for the service under it: the topic tree as rows, which memories sit where,
// the rules a saved topic keeps, what deleting one does to its memories, and
// putting a change back.
//
// The components are not mounted; what they do is call these.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

stubBrowser({
  window: globalThis,
  localStorage: true,
  matchMedia: true,
  document: {
    querySelector: () => null,
    documentElement: {
      style: { setProperty: () => {} },
      classList: { toggle: () => {} },
      setAttribute: () => {},
      removeAttribute: () => {},
    },
    addEventListener: () => {},
  },
  navigator: { userAgent: 'node', language: 'en-GB' },
  location: new URL('http://localhost/?unlocked=1'),
  createObjectURL: () => 'blob:stub',
})

const {
  modules: [lib, assistantModule, stateModule, apiModule],
  close,
} = await load(
  [
    '/src/lib/memory-topics.ts',
    '/src/lib/assistant.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/api.ts',
  ],
  { svelte: true },
)
const { topicRows, topicPath, withDescendants, memoriesIn, topicCounts, groupByKind, trackRecord } =
  lib
const { assistant } = assistantModule
const { app } = stateModule
const { api } = apiModule

await app.start()
await assistant.start()
await assistant.refreshTopics()
await assistant.refreshChanges()

// ── the tree as rows ─────────────────────────────────────────────────

const rows = topicRows(assistant.topics)
assert.deepEqual(
  rows.map((r) => [r.path, r.depth]),
  [
    ['Work', 0],
    ['Family', 0],
    ['Tastes', 0],
    ['Tastes › Films', 1],
    ['Tastes › Books', 1],
    ['Health and habits', 0],
    ['In a nutshell', 0],
  ],
  'topics in their order, children under their parent',
)
const films = assistant.topics.find((t) => t.name === 'Films')
assert.equal(topicPath(assistant.topics, films.id), 'Tastes › Films')
assert.equal(topicPath(assistant.topics, 'gone'), '')
const tastes = assistant.topics.find((t) => t.name === 'Tastes')
assert.deepEqual(
  [...withDescendants(assistant.topics, tastes.id)].sort(),
  [tastes.id, films.id, assistant.topics.find((t) => t.name === 'Books').id].sort(),
)

// ── where memories sit ───────────────────────────────────────────────

const inbox = memoriesIn(assistant.memories, assistant.topics, 'inbox')
assert.deepEqual(
  inbox.map((m) => m.id),
  ['mem-9'],
  'the unfiled one, and not the struck-out one',
)
const struck = memoriesIn(assistant.memories, assistant.topics, 'struck')
assert.deepEqual(
  struck.map((m) => m.id),
  ['mem-3'],
)
const counts = topicCounts(assistant.memories, assistant.topics)
assert.equal(counts.get('topic-health'), 2, 'a struck-out memory is not counted under its topic')
assert.equal(counts.get('topic-films'), 1)

const work = groupByKind(memoriesIn(assistant.memories, assistant.topics, 'topic-work'))
assert.deepEqual(
  work.worked.map((m) => m.kind),
  ['judgment'],
)
assert.deepEqual(
  work.plain.map((m) => m.kind ?? 'fact'),
  ['instruction', 'fact'],
  'judgments first, then instructions, then facts',
)

const taste = assistant.memories.find((m) => m.id === 'mem-5')
assert.equal(trackRecord(taste), 'Held 2 of 3 times')
assert.equal(trackRecord(assistant.memories.find((m) => m.id === 'mem-1')), null)

// ── saving a topic ───────────────────────────────────────────────────

const refused = async (topic) => (await assistant.saveTopic(topic)) ?? ''
const work1 = assistant.topics.find((t) => t.name === 'Work')

assert.match(
  await refused({ ...work1, name: 'Family' }),
  /already a topic called/,
  'a name is unique among its siblings',
)
assert.equal(
  await refused({ ...work1, name: 'Screens', parentId: tastes.id }),
  '',
  'under another parent it is fine',
)
assert.match(await refused({ ...work1, name: '  ' }), /needs a name/)
assert.match(await refused({ ...tastes, parentId: films.id }), /under its own subtopic/)

// The owner's own summary pins; handing it back unpins.
assert.equal(work1.pinned, false)
assert.equal(
  await assistant.saveTopic({ ...work1, name: 'Work and projects', summary: 'Mine.' }),
  null,
)
let saved = assistant.topics.find((t) => t.id === work1.id)
assert.equal(saved.name, 'Work and projects')
assert.equal(saved.pinned, true, 'a summary edit sets pinned')
assert.equal(await assistant.unpinTopic(saved), null)
saved = assistant.topics.find((t) => t.id === work1.id)
assert.equal(saved.pinned, false, 'an unchanged summary lets the pin go')
assert.equal(saved.summary, 'Mine.')

// Three levels at most.
assert.equal(await assistant.addTopic('Sci-fi', films.id), null)
const scifi = assistant.topics.find((t) => t.name === 'Sci-fi')
assert.match((await assistant.addTopic('Too deep', scifi.id)) ?? '', /levels deep/)

// ── deleting a topic moves its memories ──────────────────────────────

await assistant.file('mem-5', scifi.id)
assert.equal(assistant.memories.find((m) => m.id === 'mem-5').topicId, scifi.id)
assert.equal(await assistant.removeTopic(scifi.id, null), null)
assert.equal(
  assistant.memories.find((m) => m.id === 'mem-5').topicId,
  films.id,
  'to the parent when no destination is named',
)
assert.equal(await assistant.removeTopic(films.id, 'topic-about'), null)
assert.equal(
  assistant.memories.find((m) => m.id === 'mem-5').topicId,
  'topic-about',
  'or where it is told',
)
assert.equal(
  assistant.topics.some((t) => t.id === films.id),
  false,
)
assert.match((await assistant.removeTopic(tastes.id, tastes.id)) ?? '', /under itself/)
assert.equal(await assistant.removeTopic('topic-books', null), null)
assert.equal(
  assistant.memories.find((m) => m.id === 'mem-10').topicId,
  tastes.id,
  'to its parent topic',
)
await assistant.removeTopic(tastes.id, null)
assert.equal(
  assistant.memories.find((m) => m.id === 'mem-10').topicId ?? null,
  null,
  'a top topic empties into the inbox',
)

// A new fact goes to the topic that was open.
await assistant.remember('Takes the train on Fridays.', 'topic-health')
const added = assistant.memories.find((m) => m.text === 'Takes the train on Fridays.')
assert.equal(added.topicId, 'topic-health')
assert.equal(added.origin ?? 'told', 'told')

// ── the change log ───────────────────────────────────────────────────

assert.equal(assistant.changes.length, 6, 'the put-back one is listed too')
const undone = assistant.changes.find((c) => c.undoneAt)
assert.ok(undone, 'one is already put back')
assert.match((await assistant.undoChange(undone.id)) ?? '', /already put back/, 'not twice')

const stale = await assistant.undoChange('chg-1')
assert.match(
  stale ?? '',
  /“Draft the Q1 plan” has changed since/,
  "the refusal is the row's to show",
)
assert.equal(assistant.changes.find((c) => c.id === 'chg-1').undoneAt ?? null, null)

const memoryChanges = await api.assistantChanges({ area: 'memory' })
assert.deepEqual(
  memoryChanges.map((c) => c.id),
  ['chg-3', 'chg-4'],
)

// Undoing the merge brings the two back and removes the merged one.
assert.ok(assistant.memories.some((m) => m.id === 'mem-run-merged'))
assert.equal(await assistant.undoChange('chg-3'), null)
assert.equal(
  assistant.memories.some((m) => m.id === 'mem-run-merged'),
  false,
)
assert.ok(assistant.memories.some((m) => m.id === 'mem-run-a'))
assert.ok(assistant.memories.some((m) => m.id === 'mem-run-b'))
assert.ok(assistant.changes.find((c) => c.id === 'chg-3').undoneAt, 'and it is marked put back')

// "Changed last night" opens the log on memory.
assistant.showChanges('memory')
assert.equal(assistant.didView, 'changes')
assert.equal(assistant.changeArea, 'memory')

await close()
console.log('memory-topics: all checks passed')

// Unlocking arms the app's idle-vault poll; see `jobs-store.test.mjs`.
process.exit(0)
