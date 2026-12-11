// The mock backend's memory topics and the log of what the assistant changed
// on its own: `jatayu_core::agent::{topics, changes}`, standing in.
//
// The memories themselves are in `mock.ts`, which answers `file_memory`
// beside `save_memory`; this holds the topic tree and the changes.

import type { AssistantChange, ChangeId, ChangeQuery, MemoryTopic, MemoryTopicId } from './types'

export const MOCK_MEMORY_TOPIC_COMMANDS: ReadonlySet<string> = new Set([
  'list_memory_topics',
  'new_memory_topic',
  'save_memory_topic',
  'delete_memory_topic',
  'list_changes',
  'undo_change',
])

let topics: MemoryTopic[] = []
let changes: AssistantChange[] = []

/** The topics, for `mock.ts`'s own commands that need to look one up. */
export function mockMemoryTopics(): MemoryTopic[] {
  return topics
}

export function mockMemoryTopicCommands(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'list_memory_topics':
      return topics
    case 'new_memory_topic': {
      const now = new Date().toISOString()
      return {
        id: crypto.randomUUID(),
        parentId: null,
        name: '',
        summary: '',
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      } satisfies MemoryTopic
    }
    case 'save_memory_topic': {
      const topic = args.topic as MemoryTopic
      topics = [...topics.filter((t) => t.id !== topic.id), topic]
      return topic
    }
    case 'delete_memory_topic': {
      const id = args.id as MemoryTopicId
      topics = topics.filter((t) => t.id !== id)
      return null
    }
    case 'list_changes': {
      const query = (args.query ?? {}) as ChangeQuery
      return changes.filter((c) => query.includeUndone || !c.undoneAt)
    }
    case 'undo_change': {
      const id = args.id as ChangeId
      const found = changes.find((c) => c.id === id)
      if (!found) throw { code: 'not_found', message: 'That change is gone.' }
      found.undoneAt = new Date().toISOString()
      changes = [...changes]
      return found
    }
    default:
      throw new Error(`mock-memory-topics cannot answer ${cmd}`)
  }
}
