// The mock backend's memory topics and the log of what the assistant changed
// on its own: `jatayu_core::agent::{topics, changes}`, standing in.
//
// The memories themselves are in `mock.ts`, which answers `file_memory`
// beside `save_memory` and hands its list to `attachMockMemories` so that
// deleting a topic and undoing a change can move them.

import { VaultError } from './types'
import type {
  AssistantChange,
  ChangeId,
  ChangeQuery,
  Memory,
  MemoryTopic,
  MemoryTopicId,
} from './types'

export const MOCK_MEMORY_TOPIC_COMMANDS: ReadonlySet<string> = new Set([
  'list_memory_topics',
  'new_memory_topic',
  'save_memory_topic',
  'delete_memory_topic',
  'list_changes',
  'undo_change',
])

/** The real rules: `MAX_TOPIC_DEPTH`, `MAX_TOPIC_NAME_CHARS`, `MAX_TOPIC_SUMMARY_CHARS`. */
const MAX_DEPTH = 3
const MAX_NAME = 60
const MAX_SUMMARY = 1_200

function ago(days: number, hour = 12): string {
  const d = new Date()
  d.setDate(d.getDate() - days)
  d.setHours(hour, 0, 0, 0)
  return d.toISOString()
}

const topic = (
  id: string,
  name: string,
  parentId: string | null,
  summary: string,
  sortOrder: number,
  pinned = false,
): MemoryTopic => ({
  id,
  parentId,
  name,
  summary,
  pinned,
  sortOrder,
  createdAt: ago(60),
  updatedAt: ago(1, 3),
})

function seedTopics(): MemoryTopic[] {
  return [
    topic(
      'topic-work',
      'Work',
      null,
      'Runs a small product team and plans quarterly. Prefers short replies and a plan written down before a meeting. Tends to take on new work before closing what is open.',
      0,
    ),
    topic(
      'topic-family',
      'Family',
      null,
      'Lives with Anita; their daughter Maya is in year 4. Evenings are for family, and weekends are kept free of work.',
      1,
      true,
    ),
    topic(
      'topic-tastes',
      'Tastes',
      null,
      'Likes things that are patient and a little strange, in films and in books.',
      2,
    ),
    topic(
      'topic-films',
      'Films',
      'topic-tastes',
      'Science fiction that asks what is real, slow films over loud ones. Watches on Friday evenings.',
      0,
    ),
    topic(
      'topic-books',
      'Books',
      'topic-tastes',
      'Long narrative history over business books; reads before bed.',
      1,
    ),
    topic(
      'topic-health',
      'Health and habits',
      null,
      'Writes in the journal late at night. Runs most mornings in the week; sleep slips after a late night.',
      3,
    ),
    topic(
      'topic-about',
      'In a nutshell',
      null,
      'Careful and warm, rather private. Plans ahead, then over-commits. What they say matters most is time with family and work they can be proud of.',
      4,
    ),
  ]
}

let topics: MemoryTopic[] = seedTopics()

/** The mock's memory list, handed over by `mock.ts` so a deleted topic can move them. */
let memories: Memory[] = []

export function attachMockMemories(list: Memory[]): void {
  memories = list
}

function oldMemory(id: string, text: string): Memory {
  return {
    id,
    text,
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    topicId: 'topic-health',
    createdAt: ago(20),
    updatedAt: ago(5),
  }
}

function seedChanges(): AssistantChange[] {
  return [
    {
      id: 'chg-1',
      at: ago(0, 3),
      runId: null,
      tool: 'update_task',
      area: 'schedule',
      summary: 'Moved “Draft the Q1 plan” from Tuesday to Thursday',
      why: 'Tuesday has three meetings and no room; Thursday morning is clear.',
      before: [],
      after: [],
      undoneAt: null,
    },
    {
      id: 'chg-2',
      at: ago(0, 3),
      runId: null,
      tool: 'update_task',
      area: 'schedule',
      summary: 'Moved the reminder for “Book the dentist” to Friday at 9:00',
      why: 'You said Friday mornings are for errands.',
      before: [],
      after: [],
      undoneAt: null,
    },
    {
      id: 'chg-3',
      at: ago(0, 3),
      runId: null,
      tool: 'merge_memories',
      area: 'memory',
      summary: 'Merged two memories about running into one',
      why: 'Both said you run in the morning; the second added that it is on weekdays.',
      before: [
        { kind: 'memory', value: oldMemory('mem-run-a', 'Runs in the morning.') },
        { kind: 'memory', value: oldMemory('mem-run-b', 'Runs before work on weekdays.') },
      ],
      created: [{ kind: 'memory', id: 'mem-run-merged' }],
      after: [],
      undoneAt: null,
    },
    {
      id: 'chg-4',
      at: ago(1, 3),
      runId: null,
      tool: 'remember',
      area: 'memory',
      summary: 'Wrote a taste: likes science fiction that asks what is real',
      why: 'You rated three such films five stars and wrote about one of them in your journal.',
      created: [{ kind: 'memory', id: 'mem-5' }],
      after: [],
      undoneAt: null,
    },
    {
      id: 'chg-5',
      at: ago(2, 3),
      runId: null,
      tool: 'create_time_block',
      area: 'schedule',
      summary: 'Set aside Saturday 7:30 to 9:00 for the long run',
      why: 'Your marathon plan has a long run this weekend and Saturday morning is free.',
      created: [{ kind: 'block', id: 'blk-long-run' }],
      after: [],
      undoneAt: null,
    },
    {
      id: 'chg-6',
      at: ago(3, 3),
      runId: null,
      tool: 'update_time_block',
      area: 'schedule',
      summary: 'Moved “Plan the week” from Sunday 17:00 to 19:00',
      why: 'Sunday dinner moved to 17:30.',
      before: [],
      after: [],
      undoneAt: ago(3, 9),
    },
  ]
}

let changes: AssistantChange[] = seedChanges()

/** Changes the mock refuses to put back, as the real one does when a record moved on. */
const STALE: Record<ChangeId, string> = {
  'chg-1': '“Draft the Q1 plan” has changed since. Put it back by hand if you want it.',
}

/** The topics, for `mock.ts`'s own commands that need to look one up. */
export function mockMemoryTopics(): MemoryTopic[] {
  return topics
}

/** Back to the seed, for a test that wants a known tree. */
export function resetMockMemoryTopics(): void {
  topics = seedTopics()
  changes = seedChanges()
}

function invalid(message: string): never {
  throw new VaultError('invalid', message)
}

function depthOf(list: MemoryTopic[], id: MemoryTopicId | null | undefined): number {
  let depth = 0
  let at = id ?? null
  while (at && depth < 10) {
    depth++
    at = list.find((t) => t.id === at)?.parentId ?? null
  }
  return depth
}

/** The deepest chain of children under `id`, itself included. */
function heightOf(list: MemoryTopic[], id: MemoryTopicId): number {
  const kids = list.filter((t) => t.parentId === id)
  return 1 + Math.max(0, ...kids.map((k) => heightOf(list, k.id)))
}

function saveTopic(sent: MemoryTopic): MemoryTopic {
  const name = sent.name.trim()
  if (!name) invalid('a topic needs a name')
  if (name.length > MAX_NAME) invalid(`a topic's name is at most ${MAX_NAME} characters`)
  if (name.includes('\n') || name.includes('›')) {
    invalid('a topic\'s name is one line, without "›"')
  }
  if (sent.summary.length > MAX_SUMMARY) {
    invalid(
      `a topic's summary is at most ${MAX_SUMMARY} characters; this one is ${sent.summary.length}. Keep the gist there and the detail in its memories.`,
    )
  }
  const parent = sent.parentId ?? null
  if (parent === sent.id) invalid('a topic cannot sit under itself')
  if (parent && !topics.some((t) => t.id === parent)) invalid('that parent topic is gone')
  // A cycle: the parent is somewhere under the topic itself.
  for (let at = parent; at; at = topics.find((t) => t.id === at)?.parentId ?? null) {
    if (at === sent.id) invalid('a topic cannot sit under its own subtopic')
  }
  const old = topics.find((t) => t.id === sent.id)
  const rest = topics.filter((t) => t.id !== sent.id)
  const twin = rest.some(
    (t) => (t.parentId ?? null) === parent && t.name.trim().toLowerCase() === name.toLowerCase(),
  )
  if (twin) invalid(`there is already a topic called “${name}” there`)
  if (depthOf(rest, parent) + (old ? heightOf(topics, sent.id) : 1) > MAX_DEPTH) {
    invalid(`topics go ${MAX_DEPTH} levels deep at most`)
  }
  // The owner's rewritten summary is theirs from then on.
  let pinned = sent.pinned ?? false
  if (old ? old.summary.trim() !== sent.summary.trim() : sent.summary.trim()) pinned = true
  const saved: MemoryTopic = {
    ...sent,
    name,
    parentId: parent,
    pinned,
    createdAt: old?.createdAt ?? sent.createdAt,
    updatedAt: new Date().toISOString(),
  }
  topics = [...rest, saved]
  return saved
}

function deleteTopic(id: MemoryTopicId, intoArg: MemoryTopicId | null | undefined): null {
  const found = topics.find((t) => t.id === id)
  if (!found) throw new VaultError('not_found', 'no such topic')
  const into = intoArg ?? found.parentId ?? null
  if (into) {
    if (!topics.some((t) => t.id === into)) throw new VaultError('not_found', 'no such topic')
    for (let at: MemoryTopicId | null = into; at;) {
      if (at === id) invalid('its memories cannot move under itself')
      at = topics.find((t) => t.id === at)?.parentId ?? null
    }
  }
  for (const m of memories) if (m.topicId === id) m.topicId = into
  topics = topics
    .filter((t) => t.id !== id)
    .map((t) => (t.parentId === id ? { ...t, parentId: into } : t))
  return null
}

function undo(id: ChangeId): AssistantChange {
  const found = changes.find((c) => c.id === id)
  if (!found) throw new VaultError('not_found', 'That change is gone.')
  if (found.undoneAt) throw new VaultError('invalid', 'That change was already put back.')
  const stale = STALE[id]
  if (stale) throw new VaultError('conflict', stale)
  const made = new Set((found.created ?? []).filter((r) => r.kind === 'memory').map((r) => r.id))
  if (made.size > 0) {
    const kept = memories.filter((m) => !made.has(m.id))
    memories.splice(0, memories.length, ...kept)
  }
  for (const was of found.before ?? []) {
    if (was.kind !== 'memory') continue
    const at = memories.findIndex((m) => m.id === was.value.id)
    if (at >= 0) memories[at] = was.value
    else memories.push(was.value)
  }
  found.undoneAt = new Date().toISOString()
  changes = [...changes]
  return found
}

export function mockMemoryTopicCommands(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'list_memory_topics':
      return [...topics].sort((a, b) => a.sortOrder - b.sortOrder)
    case 'new_memory_topic': {
      const now = new Date().toISOString()
      return {
        id: crypto.randomUUID(),
        parentId: null,
        name: '',
        summary: '',
        pinned: false,
        sortOrder: topics.length,
        createdAt: now,
        updatedAt: now,
      } satisfies MemoryTopic
    }
    case 'save_memory_topic':
      return saveTopic(args.topic as MemoryTopic)
    case 'delete_memory_topic':
      return deleteTopic(args.id as MemoryTopicId, args.into as MemoryTopicId | null | undefined)
    case 'list_changes': {
      const query = (args.query ?? {}) as ChangeQuery
      return changes
        .filter((c) => query.includeUndone || !c.undoneAt)
        .filter((c) => !query.area || c.area === query.area)
        .filter((c) => !query.since || c.at >= query.since)
        .slice(0, query.limit ?? 200)
    }
    case 'undo_change':
      return undo(args.id as ChangeId)
    default:
      throw new Error(`mock-memory-topics cannot answer ${cmd}`)
  }
}
