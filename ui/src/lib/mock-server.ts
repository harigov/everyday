// What a person on a shared server sees of the server, for the mock backend:
// the copy of their files on this computer, the notice when the server
// restarts, and their month in the server's models.
//
// All three only draw anything in the `?multiuser` mock (see `mock.ts`); the
// mirror also works on a personal server, so it answers whatever the address.
//
// # The mirror's pass is worked out from the clock
//
// Turning it on notes the moment; every `mirror_status` after that works out
// where the first pass would be by now -- three seconds of syncing, then idle
// with the figures of the pretend library. No timer is set, so this file
// cannot hold a test process open. `?mirror=held` ends the first pass with
// removals held back, to review the banner.

import { VaultError } from './types'
import type { MirrorSettings, MirrorStatus } from './mirror'
import type { UsageSummary } from './usage'
import type { WakeChange, WakeContact, WakeTest } from './wake'

/** Commands that want the vault open: this person's own month. The mirror's
 *  index and replace are the sync engine's, not the interface's, so the mock
 *  only has to say there are no files to list. */
export const MOCK_SERVER_COMMANDS: ReadonlySet<string> = new Set([
  'usage_this_month',
  'list_file_index',
  'replace_file_content',
])

/** The shell's own: this computer's mirror and this person's contact. */
export const MOCK_SERVER_SHELL_COMMANDS: ReadonlySet<string> = new Set([
  'mirror_status',
  'mirror_save_settings',
  'mirror_pick_root',
  'mirror_sync_now',
  'mirror_confirm_held_back',
  'mirror_reveal',
  'get_wake_contact',
  'set_wake_contact',
  'rotate_wake_topic',
  'test_wake_contact',
])

const params = new URLSearchParams(location.search)
const MULTI_USER = params.has('multiuser')

// ── The mirror ───────────────────────────────────────────────────────────

const PASS_MS = 3_000
const FOLDERS = [
  { name: 'Docs', count: 120, bytes: 340_000_000 },
  { name: 'Feed', count: 40, bytes: 1_400_000_000 },
  { name: 'Notes', count: 30, bytes: 2_000_000 },
  { name: 'Photos', count: 900, bytes: 2_100_000_000 },
]

let mirrorSettings: MirrorSettings = {
  enabled: false,
  root: null,
  include: [],
  exclude: ['Feed'],
  maxMb: null,
}
let passStarted: number | null = null
let heldBackConfirmed = false
const ADOPT_ROOT = '/home/you/Existing files'

function kept(name: string): boolean {
  if (mirrorSettings.exclude.includes(name)) return false
  return mirrorSettings.include.length === 0 || mirrorSettings.include.includes(name)
}

function mirrorStatus(): MirrorStatus {
  const folders = FOLDERS.filter((f) => kept(f.name))
  const files = folders.reduce((n, f) => n + f.count, 0)
  const bytes = folders.reduce((n, f) => n + f.bytes, 0)
  const elapsed = passStarted == null ? Infinity : Date.now() - passStarted
  const syncing = mirrorSettings.enabled && elapsed < PASS_MS
  const held = params.get('mirror') === 'held' && !heldBackConfirmed
  return {
    available: true,
    includesSealed: MULTI_USER,
    settings: structuredClone(mirrorSettings),
    root: mirrorSettings.root ?? '/home/you/Jatayu',
    state: !mirrorSettings.enabled
      ? 'off'
      : syncing
        ? { state: 'syncing', done: Math.floor((elapsed / PASS_MS) * files), total: files }
        : 'idle',
    lastPass:
      mirrorSettings.enabled && passStarted != null && !syncing
        ? new Date(passStarted + PASS_MS).toISOString()
        : null,
    files: mirrorSettings.enabled && !syncing ? files : 0,
    bytes: mirrorSettings.enabled && !syncing ? bytes : 0,
    topFolders: FOLDERS.map((f) => ({ ...f })),
    report:
      mirrorSettings.enabled && !syncing
        ? {
            conflicts: [
              {
                path: 'Docs/report.docx',
                conflictPath: 'Docs/report (conflict laptop 2026-11-28).docx',
              },
            ],
            heldBack: held ? { deletesLocal: 0, trashesRemote: 24, present: 30 } : null,
            errors: [],
          }
        : null,
  }
}

function saveMirror(args: Record<string, unknown>): MirrorStatus {
  const next = args.settings as MirrorSettings
  // As the shell does: the folder's own record, written by the first pass,
  // means a folder already agreed to is not asked about again.
  if (next.root === ADOPT_ROOT && mirrorSettings.root !== ADOPT_ROOT && !args.adoptExisting) {
    throw new VaultError(
      'confirm_required',
      '12 items are already in that folder. Everything in it will be uploaded to your account.',
    )
  }
  const turnedOn = next.enabled && !mirrorSettings.enabled
  mirrorSettings = structuredClone(next)
  if (turnedOn) passStarted = Date.now()
  return mirrorStatus()
}

// ── The restart notice ───────────────────────────────────────────────────

let contact: WakeContact = {
  ntfyTopic: null,
  ntfyServer: 'https://ntfy.example',
  email: null,
  remindHours: null,
  ntfyAvailable: MULTI_USER && !params.has('nowake'),
  emailAvailable: MULTI_USER && !params.has('nowake'),
  serverName: 'Home',
}

function newTopic(): string {
  const alphabet = 'abcdefghijklmnopqrstuvwxyz234567'
  let out = 'jatayu-'
  for (let i = 0; i < 26; i++) out += alphabet[Math.floor(Math.random() * alphabet.length)]
  return out
}

function changeContact(change: WakeChange): WakeContact {
  if (change.ntfy === true && !contact.ntfyTopic) contact = { ...contact, ntfyTopic: newTopic() }
  if (change.ntfy === false) contact = { ...contact, ntfyTopic: null }
  if (change.email !== undefined) {
    const email = change.email.trim()
    if (email !== '' && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(email)) {
      throw new VaultError('invalid', 'That does not look like an email address.')
    }
    contact = { ...contact, email: email === '' ? null : email }
  }
  if (change.remindHours !== undefined) contact = { ...contact, remindHours: change.remindHours }
  return { ...contact }
}

function testContact(): WakeTest {
  const outcomes: WakeTest['outcomes'] = []
  if (contact.ntfyTopic) outcomes.push({ channel: 'ntfy', sent: true })
  if (contact.email) outcomes.push({ channel: 'email', sent: false, error: 'smtp refused' })
  return { outcomes }
}

// ── This month ───────────────────────────────────────────────────────────

function usageThisMonth(): UsageSummary {
  if (!MULTI_USER) return { shared: false, month: '', resetsAt: '', kinds: [] }
  const now = new Date()
  const month = now.toISOString().slice(0, 7)
  const resets = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1))
  return {
    shared: true,
    month,
    resetsAt: resets.toISOString(),
    kinds: [
      {
        kind: 'medium',
        counts: { requests: 410, inputTokens: 3_400_000, outputTokens: 610_000 },
        used: 4_010_000,
        cap: 5_000_000,
        metric: 'units',
      },
      {
        kind: 'small',
        counts: { requests: 2200 },
        used: 2200,
        cap: null,
        metric: 'requests',
      },
      {
        kind: 'speech',
        counts: { audioMs: 1_800_000 },
        used: 1800,
        cap: 7200,
        metric: 'seconds',
      },
    ],
    heavyUsed: 600_000,
    heavyCap: 2_000_000,
  }
}

export function mockServer(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'usage_this_month':
      return usageThisMonth()
    case 'list_file_index':
      return { rows: [], next: null, includeSealed: MULTI_USER }
    case 'replace_file_content':
      throw new VaultError('unsupported', 'The browser preview does not sync files.')
    case 'mirror_status':
      return mirrorStatus()
    case 'mirror_save_settings':
      return saveMirror(args)
    case 'mirror_pick_root':
      return ADOPT_ROOT
    case 'mirror_sync_now':
      if (mirrorSettings.enabled) passStarted = Date.now()
      return undefined
    case 'mirror_confirm_held_back':
      heldBackConfirmed = true
      return undefined
    case 'mirror_reveal':
      return undefined
    case 'get_wake_contact':
      return { ...contact }
    case 'set_wake_contact':
      return changeContact(args)
    case 'rotate_wake_topic':
      contact = { ...contact, ntfyTopic: newTopic() }
      return { ...contact }
    case 'test_wake_contact':
      return testContact()
    default:
      throw new VaultError('unknown_command', `the mock has no ${cmd}`)
  }
}
