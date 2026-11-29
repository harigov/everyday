// Settings → Server: administering a server that holds several people's vaults.
//
// Types and pure helpers only; the state is in `admin.svelte.ts`. Mirrors
// `jatayu_server::admin::wire`, written by hand like `types.ts` and kept apart
// from it because the whole seam is one feature that one person reads at a
// time. The rule the page is built around is the plan's: the administrator
// sees names, sizes, dates, devices and counts -- never anybody's entries,
// mail, files or prompts. There is deliberately no field in this file that
// could hold one, and `admin.test.mjs` reads the page's sources to check that
// none of them reaches for the vault's own door.
//
// # One door
//
// The webview names an operation, never a path: `AdminOp` is a closed set the
// shell turns into a fixed request, and asks the person natively before it
// sends the ones that change who can reach the server or where the shared
// models go. The token never comes up into the page after it is pasted.

import { humanBytes, plural, relativeTime } from './format'
import { locale } from './time'
import { tokenLabel, usageShare } from './usage'
import type { ModelSettings, ModelSlot, ModelTier } from './types'

export { tokenLabel, usageShare }

/** An RFC 3339 instant, as the server writes it. */
export type Timestamp = string

// ── The operations ───────────────────────────────────────────────────────

/** Every operation the shell's `admin_call` takes, by its `op` tag. The array
 *  is the declaration and the type derives from it, as `types.ts` does. */
export const ADMIN_OPS = [
  'whoami',
  'health',
  'users',
  'invite',
  'reinvite',
  'disable',
  'enable',
  'remove',
  'devices',
  'revokeDevice',
  'tokens',
  'revokeToken',
  'models',
  'saveModels',
  'setModelKey',
  'clearModelKey',
  'backups',
  'usage',
] as const
export type AdminOpName = (typeof ADMIN_OPS)[number]

/**
 * One request to the server's administration routes, as the shell's
 * `jatayu_server::admin::wire::AdminOp` reads it: the tag is `op`, every
 * field camelCase.
 */
export type AdminOp =
  | { op: 'whoami' }
  | { op: 'health' }
  | { op: 'users' }
  | {
      op: 'invite'
      handle: string
      displayName?: string
      days?: number
      /** The address the invitation's link names, when the administrator
       *  edited it; the shell otherwise uses the one it connected by. */
      host?: string
    }
  | { op: 'reinvite'; handle: string; host?: string }
  | { op: 'disable'; handle: string }
  | { op: 'enable'; handle: string }
  | { op: 'remove'; handle: string }
  | { op: 'devices'; handle: string }
  | { op: 'revokeDevice'; handle: string; deviceId: string }
  | { op: 'tokens' }
  | { op: 'revokeToken'; id: string; force?: boolean }
  | { op: 'models' }
  | { op: 'saveModels'; settings: ModelSettings }
  | { op: 'setModelKey'; tier: ModelSlot; key: string }
  | { op: 'clearModelKey'; tier: ModelSlot }
  | { op: 'backups' }
  | { op: 'usage' }

// Both directions at compile time: a name in `ADMIN_OPS` that the union lacks,
// and a variant the array forgot, are each a type error here.
const _listed: readonly AdminOp['op'][] = ADMIN_OPS
const _complete: Exclude<AdminOp['op'], AdminOpName> extends never ? true : never = true
void _listed
void _complete

// ── What the routes answer ───────────────────────────────────────────────

/** What the shell knows without asking the server. */
export interface AdminStatus {
  /** This window is on a server that holds several people, so it can offer
   *  the page at all. */
  supported: boolean
  /** This computer holds an administrator's token for that server. */
  held: boolean
}

/** What a server says about itself to an administrator. */
export interface AdminServerInfo {
  name: string
  version: string
  protocol: number
  startedAt: Timestamp
}

/** The answer to `GET /v1/admin/whoami`, which is also what pasting a token checks. */
export interface AdminWhoami {
  tokenName: string
  /** `token` when it arrived with a token; `socket` for the server's own account. */
  via: 'token' | 'socket'
  server: AdminServerInfo
}

export const ADMIN_STATES = ['invited', 'active', 'disabled'] as const
export type AdminState = (typeof ADMIN_STATES)[number]

/** How much room one person's data takes: metadata only, measured, never read. */
export interface StorageUse {
  vaultBytes: number
  filesBytes: number
  measuredAt: Timestamp
}

/** One person, as the directory and the device list know them. */
export interface AdminUser {
  handle: string
  displayName: string
  state: AdminState
  inviteExpiresAt?: Timestamp | null
  disabledSince?: Timestamp | null
  isAdmin: boolean
  createdAt: Timestamp
  /** Set only at a password sign-in. */
  lastLogin?: Timestamp | null
  /** The latest any of their devices was heard from. */
  lastSeen?: Timestamp | null
  devices: number
  /** Their vault has been open since the server last started: a fact about
   *  the process, not about what is in it. */
  open: boolean
  /** One of their devices will reopen it by itself after a restart. */
  deviceUnlock: boolean
  storage?: StorageUse | null
}

/** One device a person signed in on. */
export interface AdminDevice {
  id: string
  name: string
  desktop: boolean
  created: Timestamp
  lastSeen: Timestamp
  expired: boolean
  /** It holds a wrap that lets the vault reopen after a restart. */
  unlock: boolean
}

/** A new invitation: shown once, and the server keeps only a fingerprint of the code. */
export interface Invited {
  handle: string
  displayName: string
  code: string
  expiresAt: Timestamp
  /** The link to give them, composed by the shell from the address this
   *  computer reached the server by. */
  link?: string
  /** The same link as a picture to scan. */
  qrSvg?: string
}

/** What removing a person leaves behind: their files, in a folder the administrator deletes. */
export interface Removed {
  handle: string
  folder: string
}

/** One administrator's token. */
export interface AdminToken {
  id: string
  name: string
  created: Timestamp
  lastSeen?: Timestamp | null
  /** The one this computer is using. */
  current: boolean
}

export interface AdminHealth {
  server: AdminServerInfo
  people: { total: number; active: number; invited: number; disabled: number; open: number }
  systemVault: { unlocked: boolean }
  sharedModels: { slots: ModelSlot[]; usable: boolean }
  backup: { configured: boolean; failing: number }
  disk: { free: number; total: number }
}

/** One person's line in the backups table: dates and a short reason, never contents. */
export interface BackupLine {
  handle: string
  lastAttempt?: Timestamp | null
  lastSuccess?: Timestamp | null
  lastError?: string | null
  failingSince?: Timestamp | null
  open: boolean
}

export interface BackupOverview {
  configured: boolean
  enabled: boolean
  /** Where copies go, by name: never a credential. */
  destination?: string | null
  everyHours?: number | null
  keep?: number | null
  people: BackupLine[]
}

/** One person's month in the models, as counts. */
export interface UsageLine {
  handle: string
  calls: number
  inputTokens: number
  outputTokens: number
  /** Their share of tokens for the month, when the server has set one. */
  limitTokens?: number | null
}

export interface UsageOverview {
  /** False until the server counts usage; the page then draws no Usage tab. */
  available: boolean
  /** `2026-11`. */
  month: string
  people: UsageLine[]
}

// ── Handles, the same rule as the command line's ─────────────────────────

/** The longest an invitation may last, as the command line allows. */
export const MAX_INVITE_DAYS = 90
/** What the form starts at. */
export const DEFAULT_INVITE_DAYS = 3

/**
 * Whether `handle` is one the server will accept: lower-case letters, digits,
 * `.`, `_` and `-`, starting with a letter or a digit, one to thirty-two long.
 * The same rule as `jatayu users`, so a form cannot offer one the shell then
 * refuses.
 */
export function validHandle(handle: string): boolean {
  return /^[a-z0-9][a-z0-9._-]{0,31}$/.test(handle)
}

/** Why a handle being typed is not one yet, or `null`. Quiet for an empty box. */
export function handleProblem(raw: string): string | null {
  if (raw === '') return null
  if (raw !== raw.toLowerCase()) return 'Use lower-case letters.'
  if (raw.length > 32) return 'Thirty-two characters at most.'
  if (!/^[a-z0-9]/.test(raw)) return 'Start with a letter or a digit.'
  if (!validHandle(raw)) return 'Letters, digits, dots, dashes and underscores only.'
  return null
}

/** Whether an invitation length is one the server accepts. */
export function validDays(days: number): boolean {
  return Number.isInteger(days) && days >= 1 && days <= MAX_INVITE_DAYS
}

// ── Op builders: components never spell an operation out ─────────────────

/** Every operation the page sends, built in one place so the shape is tested once. */
export const adminOps = {
  whoami: (): AdminOp => ({ op: 'whoami' }),
  health: (): AdminOp => ({ op: 'health' }),
  users: (): AdminOp => ({ op: 'users' }),
  invite: (
    handle: string,
    opts: { displayName?: string; days?: number; host?: string } = {},
  ): AdminOp => {
    const name = opts.displayName?.trim()
    const host = opts.host?.trim()
    return {
      op: 'invite',
      handle,
      ...(name ? { displayName: name } : {}),
      ...(opts.days ? { days: opts.days } : {}),
      ...(host ? { host } : {}),
    }
  },
  reinvite: (handle: string, host?: string): AdminOp => {
    const at = host?.trim()
    return { op: 'reinvite', handle, ...(at ? { host: at } : {}) }
  },
  disable: (handle: string): AdminOp => ({ op: 'disable', handle }),
  enable: (handle: string): AdminOp => ({ op: 'enable', handle }),
  remove: (handle: string): AdminOp => ({ op: 'remove', handle }),
  devices: (handle: string): AdminOp => ({ op: 'devices', handle }),
  revokeDevice: (handle: string, deviceId: string): AdminOp => ({
    op: 'revokeDevice',
    handle,
    deviceId,
  }),
  tokens: (): AdminOp => ({ op: 'tokens' }),
  revokeToken: (id: string, force = false): AdminOp => ({
    op: 'revokeToken',
    id,
    ...(force ? { force: true } : {}),
  }),
  models: (): AdminOp => ({ op: 'models' }),
  saveModels: (settings: ModelSettings): AdminOp => ({ op: 'saveModels', settings }),
  setModelKey: (tier: ModelSlot, key: string): AdminOp => ({ op: 'setModelKey', tier, key }),
  clearModelKey: (tier: ModelSlot): AdminOp => ({ op: 'clearModelKey', tier }),
  backups: (): AdminOp => ({ op: 'backups' }),
  usage: (): AdminOp => ({ op: 'usage' }),
}

// ── Words ────────────────────────────────────────────────────────────────

const DAY = 86_400_000

/** A short date, "Nov 3", in the reader's own language. */
export function shortDate(iso: string): string {
  const at = new Date(iso)
  if (Number.isNaN(at.getTime())) return ''
  return at.toLocaleDateString(locale(), { month: 'short', day: 'numeric' })
}

/** How long an invitation has left: "expires in 2 days", "expires today", "expired". */
export function inviteExpiry(expiresAt: string | null | undefined, now = Date.now()): string {
  if (!expiresAt) return 'invited'
  const left = new Date(expiresAt).getTime() - now
  if (Number.isNaN(left)) return 'invited'
  if (left <= 0) return 'code expired'
  const days = Math.floor(left / DAY)
  if (days < 1) return 'expires today'
  return `expires in ${plural(days, 'day')}`
}

/** What the state pill says. */
export function stateLabel(user: AdminUser, now = Date.now()): string {
  switch (user.state) {
    case 'invited':
      return `Invited, ${inviteExpiry(user.inviteExpiresAt, now)}`
    case 'disabled': {
      const since = user.disabledSince ? shortDate(user.disabledSince) : ''
      return since ? `Disabled since ${since}` : 'Disabled'
    }
    default:
      return 'Active'
  }
}

/** The last time any of their devices was heard from. */
export function lastSeenLabel(iso: string | null | undefined): string {
  return iso ? relativeTime(iso) : 'Never'
}

/** How much room they take. */
export function storageLabel(storage: StorageUse | null | undefined): string {
  if (!storage) return 'Not measured yet'
  return humanBytes(storage.vaultBytes + storage.filesBytes)
}

/** Whether their vault is open, and what happens after a restart. */
export function vaultLabel(user: Pick<AdminUser, 'open' | 'deviceUnlock' | 'state'>): string {
  if (user.state !== 'active') return '–'
  if (user.open) return 'Open'
  return user.deviceUnlock ? 'Locked since restart, will reopen by itself' : 'Locked since restart'
}

/** Their last copy, from the backups table. */
export function backupLabel(line: BackupLine | undefined): string {
  if (!line) return 'No copies yet'
  if (line.failingSince) return `Failing since ${shortDate(line.failingSince)}`
  if (!line.lastSuccess) return 'No copies yet'
  return relativeTime(line.lastSuccess)
}

/** How often copies are made. */
export function everyLabel(hours: number | null | undefined): string {
  if (!hours) return 'Not scheduled'
  if (hours === 1) return 'Every hour'
  if (hours === 24) return 'Every day'
  if (hours === 168) return 'Every week'
  return `Every ${hours} hours`
}

/** How long the server has been up. */
export function upFor(startedAt: string | null | undefined, now = Date.now()): string {
  if (!startedAt) return ''
  const ms = now - new Date(startedAt).getTime()
  if (Number.isNaN(ms) || ms < 0) return ''
  const minutes = Math.floor(ms / 60_000)
  if (minutes < 60) return `up ${plural(Math.max(minutes, 1), 'minute')}`
  const hours = Math.floor(minutes / 60)
  if (hours < 48) return `up ${plural(hours, 'hour')}`
  return `up ${plural(Math.floor(hours / 24), 'day')}`
}

/** The people line of the header: "3 active, 1 invited". Nothing for a section at zero. */
export function peopleLine(p: AdminHealth['people']): string {
  const parts = [
    p.active > 0 ? `${p.active} active` : '',
    p.invited > 0 ? `${p.invited} invited` : '',
    p.disabled > 0 ? `${p.disabled} disabled` : '',
  ].filter(Boolean)
  return parts.length > 0 ? parts.join(', ') : 'Nobody yet'
}

/** What to tell an administrator to pass to a person just invited. */
export function inviteSentence(invited: Pick<Invited, 'handle' | 'code' | 'expiresAt'>): string {
  const when = shortDate(invited.expiresAt)
  const until = when ? ` It works until ${when}.` : ''
  return `Give @${invited.handle} the code ${invited.code}.${until} It is shown once; the server keeps only a fingerprint of it.`
}

/** The notice after removing somebody: it never claims their files are gone. */
export function removedSentence(removed: Removed): string {
  return `@${removed.handle} is removed. Their files are still on the server in ${removed.folder}; delete that folder yourself when you are sure.`
}

/** The month in words: `2026-11` is "November 2026". */
export function monthLabel(month: string): string {
  const m = /^(\d{4})-(\d{2})$/.exec(month)
  if (!m) return month
  const at = new Date(Date.UTC(Number(m[1]), Number(m[2]) - 1, 1))
  return at.toLocaleDateString(locale(), { month: 'long', year: 'numeric', timeZone: 'UTC' })
}

// ── Shared models ────────────────────────────────────────────────────────

/** The three language tiers the page edits. Decision, speech, voice and image
 *  are shown read-only and edited with `jatayu admin models` on the server. */
export const EDITABLE_TIERS: readonly ModelTier[] = ['large', 'medium', 'small']

/**
 * The settings to send after editing the three tiers: a deep copy of what the
 * server holds with only those three replaced, so a slot nobody touched here
 * -- decision, speech, voice, image -- goes back exactly as it came.
 */
export function withTiers(
  current: ModelSettings,
  edited: Pick<ModelSettings, 'large' | 'medium' | 'small'>,
): ModelSettings {
  const copy = structuredClone(current)
  copy.large = edited.large ? { ...edited.large } : null
  copy.medium = { ...edited.medium }
  copy.small = edited.small ? { ...edited.small } : null
  return copy
}

/** The host part of an endpoint, for saying where models are without a long address. */
export function endpointHost(url: string | null | undefined): string {
  if (!url) return 'the default provider'
  try {
    return new URL(url).host || url
  } catch {
    return url
  }
}

/** Whether the endpoint of a tier differs between two settings: what the shell asks about natively. */
export function endpointsChanged(before: ModelSettings, after: ModelSettings): boolean {
  for (const tier of EDITABLE_TIERS) {
    const a = before[tier]?.baseUrl ?? null
    const b = after[tier]?.baseUrl ?? null
    if ((before[tier] == null) !== (after[tier] == null) || a !== b) return true
  }
  return false
}

/** One line for a read-only slot: "Set: gpt-image-1 at api.openai.com" or "Not set". */
export function slotSummary(settings: ModelSettings, slot: ModelSlot): string {
  switch (slot) {
    case 'decision': {
      const d = settings.decision
      return d
        ? `Set: ${d.model} at ${d.api === 'local' ? 'this server' : endpointHost(d.url)}`
        : 'Not set'
    }
    case 'speech':
      return settings.speech ? 'Set' : 'Not set'
    case 'voice':
      return settings.voice ? 'Set' : 'Not set'
    case 'image':
      return settings.image ? 'Set' : 'Not set'
    default: {
      const c = settings[slot]
      return c ? `Set: ${c.model} at ${endpointHost(c.baseUrl)}` : 'Not set'
    }
  }
}

// ── Errors the page treats as states ─────────────────────────────────────

/** The `code` of a failure, or an empty string for one that carries none. */
export function codeOf(e: unknown): string {
  const code = (e as { code?: unknown } | null)?.code
  return typeof code === 'string' ? code : ''
}

/** A line to say where a pasted token is wrong before it is sent. */
export function tokenProblem(raw: string): string | null {
  const token = raw.trim()
  if (token === '') return null
  if (token.length > 512) return 'That is too long to be a token.'
  // eslint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f]/.test(token))
    return 'A token has no line breaks or control characters.'
  return null
}

// ── Who sees the page ────────────────────────────────────────────────────

/** What decides whether Settings offers the Server tab. */
export interface AdminVisibility {
  /** This window is on a connection to a server holding several people. */
  sharedServer: boolean
  web: boolean
  mobile: boolean
  /** The shell says this connection can be administered. */
  supported: boolean
  /** This computer holds an administrator's token for the server. */
  held: boolean
}

/**
 * The Server tab is drawn only on a computer's own window onto a shared
 * server, with a token in hand. A browser holds no token and a phone has no
 * place for the page, and a personal server has no administration at all, so
 * for every one of those the rail is the list it always was.
 */
export function adminVisible(v: AdminVisibility): boolean {
  return v.sharedServer && !v.web && !v.mobile && v.supported && v.held
}
