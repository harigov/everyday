// Administering a server, for the mock backend: Settings → Server without a
// server.
//
// `?multiuser` makes the mock a person on a shared server (see `mock.ts`);
// add `&admin` and that person's computer also holds an administrator's
// token, so Settings shows the Server tab. Without `&admin` the token is
// not held, and pasting `mock-admin-token` into Settings → Vault → Sharing
// holds it. `&systemlocked` draws the server's own vault as locked, to review
// the banner; `&nousage` leaves out the Usage tab, as a server that does not
// count yet would.
//
// The state is four people -- asha (the administrator, and you), ravi (active,
// two devices, a lot of data), meera (invited, two days left) and dev
// (disabled) -- and writes change it, so the page can be walked through
// end to end. Nothing in here is a secret: the token is a fixed word and the
// invitation code is a made-up one.

import { VaultError } from './types'
import type { ModelSettings, ModelSettingsView, ModelSlot } from './types'
import { endpointOf } from './accounts'
import type {
  AdminDevice,
  AdminHealth,
  AdminOp,
  AdminStatus,
  AdminToken,
  AdminUser,
  AdminWhoami,
  BackupOverview,
  Invited,
  Removed,
  UsageOverview,
} from './admin'

/** The commands this file answers, all the shell's: locked or not. */
export const MOCK_ADMIN_SHELL_COMMANDS: ReadonlySet<string> = new Set([
  'admin_status',
  'set_admin_token',
  'clear_admin_token',
  'admin_call',
])

const MOCK_TOKEN = 'mock-admin-token'
const HOUR = 3_600_000
const DAY = 24 * HOUR

const params = new URLSearchParams(location.search)
const MULTI_USER = params.has('multiuser')
const SYSTEM_LOCKED = params.has('systemlocked')
const NO_USAGE = params.has('nousage')

interface MockAdmin {
  held: boolean
  users: AdminUser[]
  devices: Record<string, AdminDevice[]>
  tokens: AdminToken[]
  settings: ModelSettings
  keys: Set<string>
  startedAt: string
}

let state: MockAdmin | null = null

const ago = (ms: number) => new Date(Date.now() - ms).toISOString()
const ahead = (ms: number) => new Date(Date.now() + ms).toISOString()

function seed(): MockAdmin {
  return {
    held: params.has('admin'),
    startedAt: ago(9 * DAY + 3 * HOUR),
    users: [
      {
        handle: 'asha',
        displayName: 'Asha',
        state: 'active',
        isAdmin: true,
        createdAt: ago(60 * DAY),
        lastLogin: ago(2 * HOUR),
        lastSeen: ago(5 * 60_000),
        devices: 1,
        open: true,
        deviceUnlock: true,
        storage: { vaultBytes: 410_000_000, filesBytes: 2_100_000_000, measuredAt: ago(HOUR) },
      },
      {
        handle: 'ravi',
        displayName: 'Ravi',
        state: 'active',
        isAdmin: false,
        createdAt: ago(40 * DAY),
        lastLogin: ago(DAY),
        lastSeen: ago(3 * HOUR),
        devices: 2,
        open: false,
        deviceUnlock: false,
        storage: { vaultBytes: 300_000_000, filesBytes: 900_000_000, measuredAt: ago(HOUR) },
      },
      {
        handle: 'meera',
        displayName: 'Meera',
        state: 'invited',
        inviteExpiresAt: ahead(2 * DAY + HOUR),
        isAdmin: false,
        createdAt: ago(DAY),
        devices: 0,
        open: false,
        deviceUnlock: false,
      },
      {
        handle: 'dev',
        displayName: 'Dev',
        state: 'disabled',
        disabledSince: ago(12 * DAY),
        isAdmin: false,
        createdAt: ago(90 * DAY),
        lastLogin: ago(30 * DAY),
        lastSeen: ago(30 * DAY),
        devices: 0,
        open: false,
        deviceUnlock: false,
        storage: { vaultBytes: 12_000_000, filesBytes: 0, measuredAt: ago(HOUR) },
      },
    ],
    devices: {
      asha: [
        {
          id: 'd-asha-1',
          name: 'Asha’s laptop',
          desktop: true,
          created: ago(50 * DAY),
          lastSeen: ago(5 * 60_000),
          expired: false,
          unlock: true,
        },
      ],
      ravi: [
        {
          id: 'd-ravi-1',
          name: 'Ravi’s phone',
          desktop: false,
          created: ago(30 * DAY),
          lastSeen: ago(3 * HOUR),
          expired: false,
          unlock: false,
        },
        {
          id: 'd-ravi-2',
          name: 'Ravi’s desktop',
          desktop: true,
          created: ago(20 * DAY),
          lastSeen: ago(2 * DAY),
          expired: true,
          unlock: false,
        },
      ],
    },
    tokens: [
      {
        id: 't-1',
        name: 'Asha, this laptop',
        created: ago(20 * DAY),
        lastSeen: ago(60_000),
        current: true,
      },
      { id: 't-2', name: 'spare', created: ago(80 * DAY), lastSeen: null, current: false },
    ],
    settings: {
      large: null,
      medium: {
        provider: 'openAi',
        baseUrl: null,
        model: 'gpt-5.1-mini',
        temperature: null,
        maxTokens: null,
        reasoningEffort: null,
      },
      small: {
        provider: 'openAi',
        baseUrl: null,
        model: 'gpt-5.1-nano',
        temperature: 0,
        maxTokens: 1024,
        reasoningEffort: null,
      },
      decision: null,
      speech: null,
      voice: null,
      image: null,
    },
    keys: new Set(['https://api.openai.com/v1']),
  }
}

function current(): MockAdmin {
  state ??= seed()
  return state
}

/** The one place an answer says the server's own vault is shut. */
function requireSystemVault(): void {
  if (SYSTEM_LOCKED) {
    throw new VaultError(
      'locked',
      'The server’s own vault is locked. Run `jatayu admin unlock` on the server.',
    )
  }
}

function findUser(handle: unknown): AdminUser {
  const user = current().users.find((u) => u.handle === handle)
  if (!user) throw new VaultError('not_found', 'There is nobody by that name on this server.')
  return user
}

/** The endpoints the three tiers point at, which is what a key is filed under. */
function endpointsOf(settings: ModelSettings): string[] {
  return [settings.large, settings.medium, settings.small]
    .filter((t): t is NonNullable<typeof t> => t != null)
    .map((t) => endpointOf(t.baseUrl))
}

function modelsView(): ModelSettingsView {
  const s = current()
  return {
    settings: structuredClone(s.settings),
    keyed: [...new Set(endpointsOf(s.settings))].filter((e) => s.keys.has(e)).sort(),
    acknowledgement: [...new Set(endpointsOf(s.settings))].sort().join(', '),
    localDecisions: false,
    localSpeech: false,
    localVoice: false,
  }
}

function slotEndpoint(tier: unknown): string {
  const s = current().settings
  const config = tier === 'large' || tier === 'medium' || tier === 'small' ? s[tier] : null
  if (!config) throw new VaultError('invalid', 'That slot is not set to a model.')
  return endpointOf(config.baseUrl)
}

function health(): AdminHealth {
  const s = current()
  const active = s.users.filter((u) => u.state === 'active')
  return {
    server: serverInfo(),
    people: {
      total: s.users.length,
      active: active.length,
      invited: s.users.filter((u) => u.state === 'invited').length,
      disabled: s.users.filter((u) => u.state === 'disabled').length,
      open: active.filter((u) => u.open).length,
    },
    systemVault: { unlocked: !SYSTEM_LOCKED },
    sharedModels: { slots: ['medium', 'small'] as ModelSlot[], usable: !SYSTEM_LOCKED },
    backup: { configured: true, failing: 1 },
    disk: { free: 310_000_000_000, total: 500_000_000_000 },
  }
}

function serverInfo() {
  return { name: 'Home', version: '0.9.0', protocol: 14, startedAt: current().startedAt }
}

function backups(): BackupOverview {
  const s = current()
  return {
    configured: true,
    enabled: true,
    destination: 'Folder /mnt/backups/jatayu',
    everyHours: 24,
    keep: 7,
    people: s.users
      .filter((u) => u.state === 'active')
      .map((u) =>
        u.handle === 'ravi'
          ? {
              handle: u.handle,
              lastAttempt: ago(2 * HOUR),
              lastSuccess: ago(2 * DAY),
              lastError: 'The folder is not there. Is the disk plugged in?',
              failingSince: ago(2 * DAY),
              open: u.open,
            }
          : {
              handle: u.handle,
              lastAttempt: ago(5 * HOUR),
              lastSuccess: ago(5 * HOUR),
              lastError: null,
              failingSince: null,
              open: u.open,
            },
      ),
  }
}

function usage(): UsageOverview {
  const month = new Date().toISOString().slice(0, 7)
  if (NO_USAGE) return { available: false, month, people: [] }
  return {
    available: true,
    month,
    people: [
      {
        handle: 'asha',
        calls: 1240,
        inputTokens: 3_400_000,
        outputTokens: 610_000,
        limitTokens: 10_000_000,
      },
      {
        handle: 'ravi',
        calls: 410,
        inputTokens: 8_200_000,
        outputTokens: 1_400_000,
        limitTokens: 10_000_000,
      },
    ],
  }
}

/** A stand-in for the picture a real invitation carries: not a code anybody can scan. */
const QR_PLACEHOLDER =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21" width="168" height="168">' +
  '<rect width="21" height="21" fill="#fff"/>' +
  '<path d="M1 1h7v7H1zM13 1h7v7h-7zM1 13h7v7H1zM10 10h3v3h-3zM15 15h5v5h-5z" fill="#000"/></svg>'

function invitation(user: AdminUser, host: string | undefined): Invited {
  const code = 'K7QM-2XPD'
  user.state = 'invited'
  user.inviteExpiresAt = ahead(3 * DAY)
  const at = host?.trim() || 'server.example:7397'
  return {
    handle: user.handle,
    displayName: user.displayName,
    code,
    expiresAt: user.inviteExpiresAt,
    link: `jatayu://enroll?host=${encodeURIComponent(at)}&code=${code}&user=${user.handle}&name=Jatayu`,
    qrSvg: QR_PLACEHOLDER,
  }
}

/** One administration request, answered the way the route would. */
function call(op: AdminOp): unknown {
  const s = current()
  switch (op.op) {
    case 'whoami':
      return whoami()
    case 'health':
      return health()
    case 'users':
      return { users: structuredClone(s.users) }
    case 'invite': {
      if (s.users.some((u) => u.handle === op.handle)) {
        throw new VaultError('conflict', 'Somebody already has that handle.')
      }
      const user: AdminUser = {
        handle: op.handle,
        displayName: op.displayName ?? op.handle,
        state: 'invited',
        isAdmin: false,
        createdAt: new Date().toISOString(),
        devices: 0,
        open: false,
        deviceUnlock: false,
      }
      s.users.push(user)
      return invitation(user, op.host)
    }
    case 'reinvite': {
      const user = findUser(op.handle)
      if (user.state === 'active') {
        throw new VaultError('conflict', 'They have already joined.')
      }
      return invitation(user, op.host)
    }
    case 'disable': {
      const user = findUser(op.handle)
      user.state = 'disabled'
      user.disabledSince = new Date().toISOString()
      user.open = false
      user.devices = 0
      user.deviceUnlock = false
      s.devices[user.handle] = []
      return structuredClone(user)
    }
    case 'enable': {
      const user = findUser(op.handle)
      user.state = 'active'
      user.disabledSince = null
      return structuredClone(user)
    }
    case 'remove': {
      const user = findUser(op.handle)
      s.users = s.users.filter((u) => u !== user)
      const removed: Removed = { handle: user.handle, folder: `users/${user.handle}-01` }
      return removed
    }
    case 'devices':
      return { devices: structuredClone(s.devices[findUser(op.handle).handle] ?? []) }
    case 'revokeDevice': {
      const user = findUser(op.handle)
      const list = s.devices[user.handle] ?? []
      if (!list.some((d) => d.id === op.deviceId)) {
        throw new VaultError('not_found', 'That device is not theirs.')
      }
      const kept = list.filter((d) => d.id !== op.deviceId)
      s.devices[user.handle] = kept
      user.devices = kept.length
      user.deviceUnlock = kept.some((d) => d.unlock)
      return { ok: true }
    }
    case 'tokens':
      return { tokens: structuredClone(s.tokens) }
    case 'revokeToken': {
      const token = s.tokens.find((t) => t.id === op.id)
      if (!token) throw new VaultError('not_found', 'There is no such token.')
      if (token.current && !op.force) {
        throw new VaultError('conflict', 'That is the token this computer is using.')
      }
      s.tokens = s.tokens.filter((t) => t !== token)
      if (token.current) s.held = false
      return { ok: true }
    }
    case 'models':
      requireSystemVault()
      return modelsView()
    case 'saveModels': {
      requireSystemVault()
      if (!op.settings.medium.model.trim()) {
        throw new VaultError('invalid', 'The Medium model needs a model name.')
      }
      s.settings = structuredClone(op.settings)
      return modelsView()
    }
    case 'setModelKey': {
      requireSystemVault()
      if (!op.key.trim()) throw new VaultError('invalid', 'A key cannot be blank.')
      s.keys.add(slotEndpoint(op.tier))
      return modelsView()
    }
    case 'clearModelKey': {
      requireSystemVault()
      s.keys.delete(slotEndpoint(op.tier))
      return modelsView()
    }
    case 'backups':
      return backups()
    case 'usage':
      return usage()
  }
}

function whoami(): AdminWhoami {
  return { tokenName: 'Asha, this laptop', via: 'token', server: serverInfo() }
}

function status(): AdminStatus {
  return { supported: MULTI_USER, held: current().held }
}

/** The shell's four admin commands. */
export function mockAdmin(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'admin_status':
      return status()
    case 'set_admin_token': {
      if (!MULTI_USER) throw new VaultError('unsupported', 'This server has no administration.')
      const token = typeof args.token === 'string' ? args.token.trim() : ''
      if (token !== MOCK_TOKEN) {
        throw new VaultError('unauthorized', 'The server does not accept that token.')
      }
      current().held = true
      return whoami()
    }
    case 'clear_admin_token':
      current().held = false
      return undefined
    case 'admin_call': {
      if (!MULTI_USER) throw new VaultError('unsupported', 'This server has no administration.')
      if (!current().held) {
        throw new VaultError('unauthorized', 'This computer holds no administrator’s token.')
      }
      return call(args.op as AdminOp)
    }
    default:
      throw new VaultError('unknown_command', `the mock has no ${cmd}`)
  }
}
