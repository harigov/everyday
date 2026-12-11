// Small, pure pieces of the Memory view: the topic tree laid out as rows,
// which memories belong where, and the words about a judgment's track
// record. Kept out of the components so they can be checked without them.

import type { Memory, MemoryKind, MemoryTopic, MemoryTopicId } from './types'

/** What each kind of memory is called beside its text. */
export const MEMORY_KIND_LABELS: Record<MemoryKind, string> = {
  fact: 'Fact',
  instruction: 'Instruction',
  pattern: 'Pattern',
  taste: 'Taste',
  value: 'Value',
  judgment: 'Judgment',
}

/** The kinds that are worked out from the rest, drawn above plain facts. */
const GENERALIZATIONS: ReadonlySet<MemoryKind> = new Set(['taste', 'judgment', 'value', 'pattern'])

/** The two places that are not a topic. */
export type Shelf = 'inbox' | 'struck'

export interface TopicRow {
  topic: MemoryTopic
  /** 0 at the top. */
  depth: number
  /** "Tastes › Films". */
  path: string
}

const byOrder = (a: MemoryTopic, b: MemoryTopic) =>
  a.sortOrder - b.sortOrder || a.name.localeCompare(b.name)

/** The tree as the rows it is drawn in: each topic, then what is under it. */
export function topicRows(topics: MemoryTopic[]): TopicRow[] {
  const ids = new Set(topics.map((t) => t.id))
  const out: TopicRow[] = []
  const walk = (parent: MemoryTopicId | null, depth: number, prefix: string) => {
    const kids = topics
      .filter((t) => (t.parentId && ids.has(t.parentId) ? t.parentId : null) === parent)
      .sort(byOrder)
    for (const topic of kids) {
      const path = prefix ? `${prefix} › ${topic.name}` : topic.name
      out.push({ topic, depth, path })
      if (depth < 8) walk(topic.id, depth + 1, path)
    }
  }
  walk(null, 0, '')
  return out
}

/** A topic's path, "Tastes › Films"; empty for one that is gone. */
export function topicPath(topics: MemoryTopic[], id: MemoryTopicId | null | undefined): string {
  return topicRows(topics).find((r) => r.topic.id === id)?.path ?? ''
}

/** A topic and everything under it. */
export function withDescendants(topics: MemoryTopic[], id: MemoryTopicId): Set<MemoryTopicId> {
  const out = new Set<MemoryTopicId>([id])
  for (let grew = true; grew;) {
    grew = false
    for (const t of topics) {
      if (t.parentId && out.has(t.parentId) && !out.has(t.id)) {
        out.add(t.id)
        grew = true
      }
    }
  }
  return out
}

const isStruck = (m: Memory) => m.origin === 'rejected'

/** Whether a memory sits in the inbox: no topic, or one that is gone. */
function unfiled(m: Memory, topics: MemoryTopic[]): boolean {
  return !m.topicId || !topics.some((t) => t.id === m.topicId)
}

/** The memories on one shelf or under one topic. Struck-out ones are only on theirs. */
export function memoriesIn(
  memories: Memory[],
  topics: MemoryTopic[],
  where: Shelf | (string & {}),
): Memory[] {
  if (where === 'struck') return memories.filter(isStruck)
  if (where === 'inbox') return memories.filter((m) => !isStruck(m) && unfiled(m, topics))
  return memories.filter((m) => !isStruck(m) && m.topicId === where)
}

/** How many memories each topic holds directly. */
export function topicCounts(memories: Memory[], topics: MemoryTopic[]): Map<MemoryTopicId, number> {
  const out = new Map<MemoryTopicId, number>()
  for (const m of memories) {
    if (isStruck(m) || unfiled(m, topics)) continue
    out.set(m.topicId!, (out.get(m.topicId!) ?? 0) + 1)
  }
  return out
}

export interface KindGroups {
  /** Tastes, judgments, values and patterns: what it has made of the rest. */
  worked: Memory[]
  /** Facts and instructions. */
  plain: Memory[]
}

/** Worked-out memories first, then facts and instructions; each by kind order, then newest. */
export function groupByKind(memories: Memory[]): KindGroups {
  const rank: Record<MemoryKind, number> = {
    taste: 0,
    judgment: 1,
    value: 2,
    pattern: 3,
    instruction: 4,
    fact: 5,
  }
  const sorted = [...memories].sort(
    (a, b) =>
      rank[a.kind ?? 'fact'] - rank[b.kind ?? 'fact'] || b.updatedAt.localeCompare(a.updatedAt),
  )
  return {
    worked: sorted.filter((m) => GENERALIZATIONS.has(m.kind ?? 'fact')),
    plain: sorted.filter((m) => !GENERALIZATIONS.has(m.kind ?? 'fact')),
  }
}

/** "Held 2 of 3 times", or `null` when its prediction has not been tried. */
export function trackRecord(m: Memory): string | null {
  const tests = m.tests ?? []
  if (tests.length === 0) return null
  const held = tests.filter((t) => t.held).length
  return `Held ${held} of ${tests.length} ${tests.length === 1 ? 'time' : 'times'}`
}

/** Whether a memory has anything to show beneath its text. */
export function hasReasons(m: Memory): boolean {
  return (m.evidence?.length ?? 0) > 0 || !!m.prediction
}
