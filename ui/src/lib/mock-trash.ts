// The mock backend's Recently deleted: `jatayu_service::domains::trash`,
// standing in for the list of what was deleted lately. The Rust is the
// authority (`jatayu_core::trash`); this is a handful of seeded entries, one
// from each app that keeps a trash, so the sheets and the Settings page can be
// driven in a browser. Restoring answers the entry and drops it from the list,
// as the real one does -- but the mock's own notes, tasks and the rest are not
// put back, since the mock never took them out.

import type { TrashSummary } from './types'

export const MOCK_TRASH_COMMANDS: ReadonlySet<string> = new Set([
  'list_trash',
  'restore_trash',
  'delete_trash',
  'empty_trash',
])

const DAY_MS = 86_400_000

function ago(days: number): string {
  return new Date(Date.now() - days * DAY_MS).toISOString()
}

function inDays(days: number): string {
  return new Date(Date.now() + days * DAY_MS).toISOString()
}

let entries: TrashSummary[] = [
  {
    id: 'trash-1',
    kind: 'note',
    recordId: 'n-gone-1',
    title: 'Trip ideas',
    detail: 'with its 2 attached files',
    deletedAt: ago(0),
    purgeAt: inDays(30),
  },
  {
    id: 'trash-2',
    kind: 'project',
    recordId: 'p-gone-1',
    title: 'Kitchen refit',
    detail: 'with 5 tasks',
    deletedAt: ago(3),
    purgeAt: inDays(27),
  },
  {
    id: 'trash-3',
    kind: 'entry',
    recordId: 'e-gone-1',
    title: 'A slow Sunday',
    deletedAt: ago(9),
    purgeAt: inDays(21),
  },
  {
    id: 'trash-4',
    kind: 'shelf',
    recordId: 's-gone-1',
    title: 'Wine',
    detail: 'with 14 items',
    deletedAt: ago(20),
    purgeAt: inDays(10),
  },
  {
    id: 'trash-5',
    kind: 'medication',
    recordId: 'm-gone-1',
    title: 'Vitamin D',
    detail: 'with 40 doses',
    deletedAt: ago(29),
    purgeAt: inDays(1),
  },
]

export function mockTrash(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'list_trash':
      return [...entries].sort((a, b) => b.deletedAt.localeCompare(a.deletedAt))
    case 'restore_trash': {
      const found = entries.find((t) => t.id === args.id)
      if (!found) throw new Error('That is no longer in Recently deleted.')
      entries = entries.filter((t) => t.id !== args.id)
      return found
    }
    case 'delete_trash':
      entries = entries.filter((t) => t.id !== args.id)
      return null
    case 'empty_trash': {
      const n = entries.length
      entries = []
      return n
    }
    default:
      throw new Error(`mock-trash does not answer ${cmd}`)
  }
}
