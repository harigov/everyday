// A copy of the person's files on this computer, kept in step with the server.
//
// Mirrors the desktop shell's `mirror::` module (`jatayu-app`). Client-only:
// the settings are in this computer's own config, keyed by connection, and the
// server is only asked for its index. The mirror is opt-in per connection and
// off until somebody turns it on, so a personal install never draws any of it.
//
// What the person must be told, and the panel says: on a server their files are
// sealed, but here they are ordinary files, readable by anyone who can open
// this account on this computer.

import { humanBytes, plural, relativeTime } from './format'

/** What this computer keeps of one connection's files. */
export interface MirrorSettings {
  enabled: boolean
  /** Where the copy is; `null` is the default, `~/Jatayu`. */
  root: string | null
  /** Folders to keep; empty keeps all. */
  include: string[]
  /** Folders to leave out; starts as the Feed's downloads. */
  exclude: string[]
  /** Skip files over this many megabytes, both ways; `null` is no cap. */
  maxMb: number | null
}

/** One top-level folder of the last index, for the list of what to keep. */
export interface MirrorFolder {
  name: string
  count: number
  bytes: number
}

/** A file kept both ways because each side changed it. */
export interface MirrorConflict {
  path: string
  conflictPath: string
}

/** Removals the pass held back because they looked like a drive that went away. */
export interface MirrorHeldBack {
  deletesLocal: number
  trashesRemote: number
  present: number
}

export interface MirrorReport {
  conflicts?: MirrorConflict[]
  heldBack?: MirrorHeldBack | null
  errors?: string[]
}

/**
 * Where the pass is. The shell writes it as a tagged object (`state`), or as a
 * bare word for the ones with nothing to say; both read the same here.
 */
export type MirrorStateWire =
  | string
  | {
      state?: string
      kind?: string
      type?: string
      reason?: string
      done?: number
      total?: number
      message?: string
    }

export const MIRROR_STATES = ['off', 'unavailable', 'idle', 'syncing', 'error'] as const
export type MirrorStateKind = (typeof MIRROR_STATES)[number]

export interface MirrorState {
  kind: MirrorStateKind
  reason?: string
  done?: number
  total?: number
  message?: string
}

/** Read the shell's state in either spelling. An unknown word reads as idle. */
export function mirrorState(wire: MirrorStateWire | null | undefined): MirrorState {
  if (wire == null) return { kind: 'off' }
  const word = typeof wire === 'string' ? wire : (wire.state ?? wire.kind ?? wire.type ?? 'idle')
  const kind = (MIRROR_STATES as readonly string[]).includes(word)
    ? (word as MirrorStateKind)
    : 'idle'
  if (typeof wire === 'string') return { kind }
  return { kind, reason: wire.reason, done: wire.done, total: wire.total, message: wire.message }
}

/** What `mirror_status` answers. */
export interface MirrorStatus {
  /** This window is on a server that can be mirrored. */
  available: boolean
  /** The server's sealed files come down too: true on a shared server. */
  includesSealed: boolean
  settings: MirrorSettings
  /** Where the copy is, resolved. */
  root: string
  state: MirrorStateWire
  lastPass?: string | null
  files: number
  bytes: number
  topFolders: MirrorFolder[]
  report?: MirrorReport | null
}

/** The folder the Feed's downloads are in: left out unless somebody asks. */
export const FEED_FOLDER = 'Feed'

/** The size caps the select offers, in megabytes; `null` is no cap. */
export const SIZE_CAPS: { mb: number | null; label: string }[] = [
  { mb: null, label: 'No limit' },
  { mb: 100, label: '100 MB' },
  { mb: 500, label: '500 MB' },
  { mb: 1024, label: '1 GB' },
  { mb: 5120, label: '5 GB' },
]

/** The caps offered, with the one saved added when it is none of them. */
export function sizeCapChoices(mb: number | null): { mb: number | null; label: string }[] {
  if (mb == null || SIZE_CAPS.some((c) => c.mb === mb)) return SIZE_CAPS
  return [...SIZE_CAPS, { mb, label: `${mb.toLocaleString()} MB` }].sort(
    (a, b) => (a.mb ?? 0) - (b.mb ?? 0),
  )
}

/** Whether `name` is kept: nothing is excluded by name, and with an include
 *  list only the ones on it are. */
export function folderKept(name: string, s: Pick<MirrorSettings, 'include' | 'exclude'>): boolean {
  if (s.exclude.includes(name)) return false
  return s.include.length === 0 || s.include.includes(name)
}

/**
 * The lists after ticking or unticking `name`, given every top folder.
 * Ticking everything is the same as no include list, which is what "all of
 * it" means, so the list is cleared rather than left naming every folder: a
 * folder added on the server later is then kept too.
 */
export function toggleFolder(
  s: Pick<MirrorSettings, 'include' | 'exclude'>,
  all: string[],
  name: string,
  on: boolean,
): { include: string[]; exclude: string[] } {
  const kept = new Set(all.filter((f) => folderKept(f, s)))
  if (on) kept.add(name)
  else kept.delete(name)
  const exclude = on ? s.exclude.filter((f) => f !== name) : s.exclude
  const everything = all.filter((f) => !exclude.includes(f)).every((f) => kept.has(f))
  return { include: everything ? [] : [...kept].sort(), exclude }
}

/** The line under the switch while it is on. */
export function statusLine(status: MirrorStatus): string {
  const st = mirrorState(status.state)
  switch (st.kind) {
    case 'off':
      return 'Off.'
    case 'unavailable':
      return `Not available: ${st.reason ?? 'the folder cannot be reached'}.`
    case 'error':
      return st.message ? `It stopped: ${st.message}` : 'It stopped with an error.'
    case 'syncing': {
      const total = st.total ?? 0
      return total > 0
        ? `Syncing ${(st.done ?? 0).toLocaleString()} of ${total.toLocaleString()}…`
        : 'Syncing…'
    }
    default: {
      const held = `${plural(status.files, 'file')}, ${humanBytes(status.bytes)}`
      if (!status.lastPass) return `${held}. Not synced yet.`
      return `${held}, synced ${relativeTime(status.lastPass)}.`
    }
  }
}

/** What "Kept both" says for one conflict. */
export function conflictSentence(c: MirrorConflict): string {
  return `Kept both: ${baseName(c.path)} and ${baseName(c.conflictPath)}`
}

function baseName(path: string): string {
  const i = path.lastIndexOf('/')
  return i < 0 ? path : path.slice(i + 1)
}

/** The banner when a pass held removals back. */
export function heldBackSentence(h: MirrorHeldBack): string {
  const n = h.deletesLocal + h.trashesRemote
  const what =
    h.trashesRemote > 0 && h.deletesLocal > 0
      ? 'on this computer and on the server'
      : h.trashesRemote > 0
        ? 'on this computer'
        : 'on the server'
  return `${plural(n, 'file')} disappeared ${what} at once. Nothing was removed.`
}

/** Whether a failure is an old server not knowing the mirror's commands. */
export function tooOld(code: string): boolean {
  return code === 'unknown_command' || code === 'unsupported'
}
